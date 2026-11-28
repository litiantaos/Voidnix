//! Agent loop runner —— 后台 task 主循环。
//!
//! 数据流：
//! ```
//! loop {
//!   stream_openai_request(messages, tools) → outcome
//!   match outcome {
//!     Text(s)     → emit Completed, break
//!     ToolCalls(c) 预算内   → for each call {
//!                              execute tool; scrub output; emit ToolResult
//!                              append tool message to history
//!                            }
//!                            continue
//!     ToolCalls(c) 预算耗尽 → 丢弃这批调用；emit ToolTurnsExhausted
//!                            → 不带工具再请求一轮（收尾回答）
//!                            → emit Completed, break
//!   }
//! }
//! ```

use std::sync::Arc;

use tauri::ipc::Channel;
use tokio::select;
use tokio_util::sync::CancellationToken;

use crate::extensions::agent::engine::cancellation::SessionRegistry;
use crate::extensions::agent::engine::tool_registry::ToolRegistry;
use crate::extensions::agent::engine::AgentEvent;
use crate::runtime::llm::parser::FinalizedToolCall;
use crate::runtime::llm::{self, LlmMessage, LlmToolCall, StreamConfig};

use super::secret_scrub::scrub_secret;

/// Agent loop 的输入配置。
pub struct LoopInput<R: tauri::Runtime = tauri::Wry> {
    pub app: tauri::AppHandle<R>,
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    pub messages: Vec<LlmMessage>,
    /// system prompt（前端 config 直传，空串则不注入 system 消息）。
    pub system_prompt: String,
    /// 单次 agent run 的最多工具调用轮次（防失控）。收尾回答轮不计；
    /// 预算耗尽后不再执行新的工具调用，改为不带工具收尾作答。
    pub max_turns: usize,
    pub tools_schema: Vec<serde_json::Value>,
    pub tool_registry: Arc<ToolRegistry>,
    pub channel: Channel<AgentEvent>,
    pub cancel: CancellationToken,
    /// 会话 id（审批决策通道挂到 SessionRegistry 的键）。
    pub session_id: String,
    /// 会话注册中心（审批回填；cheap clone）。
    pub sessions: SessionRegistry,
    /// 需审批工具（run_command）执行前等用户放行（设置「免审批」= false）。
    pub require_approval: bool,
}

/// 主循环。所有错误通过 `AgentEvent::Error` 推给前端后退出。
pub async fn run_loop<R: tauri::Runtime>(mut input: LoopInput<R>) {
    if let Err(e) = run_loop_inner(&mut input).await {
        let _ = input.channel.send(AgentEvent::Error { message: e });
    }
}

async fn run_loop_inner<R: tauri::Runtime>(input: &mut LoopInput<R>) -> Result<(), String> {
    let mut messages = std::mem::take(&mut input.messages);

    // 注入 system prompt（前端 config 直传，空串跳过）
    // 仅当用户消息里没有自己的 system 消息时注入（避免重复）
    let has_system = messages
        .first()
        .map(|m| m.role == "system")
        .unwrap_or(false);
    if !has_system {
        let sys = input.system_prompt.trim();
        if !sys.is_empty() {
            messages.insert(0, LlmMessage::system(sys.to_string()));
        }
    }

    // 安全校验：endpoint/model/key 在单次 run 内不变，循环外一次校验
    let safe_endpoint = llm::validate_ai_request(&input.endpoint, &input.model, &input.api_key)?;
    // tools_schema 循环内不变，循环外克隆一次
    let tools_schema = input.tools_schema.clone();
    // 已执行的工具轮数（只有「响应含 tool_calls 且已执行」才计数，收尾回答轮不计）
    let mut tool_rounds = 0usize;

    loop {
        // 每轮开头检查 cancel
        if input.cancel.is_cancelled() {
            return Ok(());
        }

        let trimmed = super::trim::trim_conversation(&messages);
        let outcome = stream_round(input, &safe_endpoint, &trimmed, Some(&tools_schema)).await?;

        // 取消检查（stream 期间可能被 cancel）
        if input.cancel.is_cancelled() {
            return Ok(());
        }

        // 无 tool_calls：本轮结束
        if outcome.tool_calls.is_empty() {
            // 把 assistant 文本消息塞进历史（保持完整上下文）
            if !outcome.full_text.is_empty() {
                messages.push(LlmMessage::assistant(outcome.full_text.clone()));
            }
            let _ = input.channel.send(AgentEvent::Completed);
            return Ok(());
        }

        // 预算耗尽：丢弃这批新的 tool_calls（不执行、不落历史），改为无工具收尾轮
        if tool_rounds >= input.max_turns {
            return wrap_up_exhausted(input, &messages, &safe_endpoint).await;
        }
        tool_rounds += 1;

        // 有 tool_calls：先把 assistant 消息（含 tool_calls）塞进历史
        let tool_calls_llm: Vec<LlmToolCall> =
            outcome.tool_calls.iter().map(LlmToolCall::from).collect();
        messages.push(LlmMessage {
            role: "assistant".into(),
            content: if outcome.full_text.is_empty() {
                None
            } else {
                Some(outcome.full_text)
            },
            tool_calls: Some(tool_calls_llm),
            tool_call_id: None,
        });

        // 逐个处理 tool_call
        for call in &outcome.tool_calls {
            if input.cancel.is_cancelled() {
                return Ok(());
            }
            process_tool_call(input, &mut messages, call).await;
        }
    }
}

/// 发一轮流式请求（text / reasoning 增量直接推前端）。
/// `tools = None` 即「无工具轮」——模型只能产出文本，用于预算耗尽后的收尾。
async fn stream_round<R: tauri::Runtime>(
    input: &LoopInput<R>,
    endpoint: &str,
    messages: &[LlmMessage],
    tools: Option<&[serde_json::Value]>,
) -> Result<llm::StreamOutcome, String> {
    let channel_for_text = input.channel.clone();
    let mut on_text = move |delta: &str| {
        let _ = channel_for_text.send(AgentEvent::TextDelta {
            text: delta.to_string(),
        });
    };
    let channel_for_reasoning = input.channel.clone();
    let mut on_reasoning = move |delta: &str| {
        let _ = channel_for_reasoning.send(AgentEvent::ReasoningDelta {
            text: delta.to_string(),
        });
    };

    llm::stream_openai_request(StreamConfig {
        app: &input.app,
        endpoint,
        api_key: &input.api_key,
        model: &input.model,
        messages,
        tools,
        tool_choice: tools.map(|_| "auto"),
        on_text_delta: Some(&mut on_text),
        on_reasoning_delta: Some(&mut on_reasoning),
        on_tool_calls_delta: None,
        chunk_event: "", // agent loop 不走旧 emit 路径
        done_event: "",
        request_id: "",
        abort_flag: None,
        extra_body: None,
    })
    .await
}

/// 工具轮次预算耗尽后的收尾轮：不再下发工具，让模型基于已有工具结果直接作答。
/// 正常以 `Completed` 收尾（不按错误终止）；收尾指令仅本次请求可见，不落会话历史。
async fn wrap_up_exhausted<R: tauri::Runtime>(
    input: &LoopInput<R>,
    messages: &[LlmMessage],
    endpoint: &str,
) -> Result<(), String> {
    if input.cancel.is_cancelled() {
        return Ok(());
    }

    // 先提示预算耗尽（中性状态行）：解释为何不再执行工具，同时隔开被丢弃调用
    // 之前已流出的前言文本与收尾回答（否则两段文本会拼进同一个 text part）。
    let _ = input.channel.send(AgentEvent::ToolTurnsExhausted {
        rounds: input.max_turns,
    });

    let mut final_messages = messages.to_vec();
    final_messages.push(LlmMessage::user(exhausted_prompt(input.max_turns)));
    let trimmed = super::trim::trim_conversation(&final_messages);

    let outcome = stream_round(input, endpoint, &trimmed, None).await?;

    if input.cancel.is_cancelled() {
        return Ok(());
    }

    if outcome.full_text.trim().is_empty() {
        return Err(format!(
            "已达到 {} 轮工具调用上限，但模型未给出文本回答。",
            input.max_turns
        ));
    }

    // 收尾文本之后正常完成（状态行已在收尾轮开始前发出）
    let _ = input.channel.send(AgentEvent::Completed);
    Ok(())
}

/// 预算耗尽时的收尾指令（仅追加到收尾请求）。
fn exhausted_prompt(rounds: usize) -> String {
    format!(
        "本次运行可用的 {rounds} 轮工具调用已经用完，不能再调用工具。\
         请基于以上已经获得的工具结果直接给出最终回答：明确结论与已完成的部分；\
         未能完成的部分说明原因和下一步；不要编造未执行过的结果。"
    )
}

/// 处理单个 tool_call：执行 → 回灌结果。
async fn process_tool_call<R: tauri::Runtime>(
    input: &mut LoopInput<R>,
    messages: &mut Vec<LlmMessage>,
    call: &FinalizedToolCall,
) {
    // H14：args 经 scrub_secret 后再 emit 给前端，避免 LLM 在 ToolCallArgs
    // 中复述用户 secret（UI v-html 渲染）。call.arguments 是 LLM 构造的 JSON，
    // secret 不应出现于此；若出现则可能是 prompt injection 复述，打码更安全。
    let scrubbed_args = scrub_secret(&call.arguments.to_string()).into_owned();
    let scrubbed_args_value: serde_json::Value =
        serde_json::from_str(&scrubbed_args).unwrap_or(serde_json::Value::Null);

    // emit 工具调用开始事件
    let _ = input.channel.send(AgentEvent::ToolCallStart {
        id: call.id.clone(),
        name: call.name.clone(),
    });
    let _ = input.channel.send(AgentEvent::ToolCallArgs {
        id: call.id.clone(),
        args: scrubbed_args_value.clone(),
    });

    // 查找工具
    let Some(tool) = input.tool_registry.find(&call.name) else {
        let msg = format!("未知工具：{}", call.name);
        let _ = input.channel.send(AgentEvent::ToolResult {
            id: call.id.clone(),
            ok: false,
            output: msg.clone(),
        });
        messages.push(LlmMessage::tool_result(&call.id, msg));
        return;
    };

    // 审批门：需审批工具在执行点前等用户放行（防 prompt 注入执行恶意命令）。
    // 决策经 SessionRegistry 上的 oneshot 回填；abort / 会话移除时 sender drop
    // → rx err → 视为拒绝。拒绝结果照常回灌 LLM（告知不要原样重试）。
    if input.require_approval && tool.requires_approval() {
        let (tx, rx) = tokio::sync::oneshot::channel();
        input
            .sessions
            .register_approval(&input.session_id, &call.id, tx);
        let _ = input.channel.send(AgentEvent::ApprovalRequest {
            id: call.id.clone(),
        });
        let approved = select! {
            r = rx => r.unwrap_or(false),
            _ = input.cancel.cancelled() => {
                let msg = "工具调用已被用户中断".to_string();
                let _ = input.channel.send(AgentEvent::ToolResult {
                    id: call.id.clone(),
                    ok: false,
                    output: msg.clone(),
                });
                messages.push(LlmMessage::tool_result(&call.id, msg));
                return;
            }
        };
        if !approved {
            let msg = "用户拒绝了本次命令执行。不要原样重试该命令，请改用其他方式或向用户说明。"
                .to_string();
            let _ = input.channel.send(AgentEvent::ToolResult {
                id: call.id.clone(),
                ok: false,
                output: msg.clone(),
            });
            messages.push(LlmMessage::tool_result(&call.id, msg));
            return;
        }
    }

    // 执行工具（取消感知：abort 时 drop future，run_command 的 kill_on_drop 终结子进程）
    let result = select! {
        r = tool.call(call.arguments.clone()) => r,
        _ = input.cancel.cancelled() => {
            let msg = "工具调用已被用户中断".to_string();
            let _ = input.channel.send(AgentEvent::ToolResult {
                id: call.id.clone(),
                ok: false,
                output: msg.clone(),
            });
            messages.push(LlmMessage::tool_result(&call.id, msg));
            return;
        }
    };

    // 净化输出（防 secret 泄露给 LLM）
    let scrubbed = scrub_secret(&result.output).into_owned();

    let _ = input.channel.send(AgentEvent::ToolResult {
        id: call.id.clone(),
        ok: result.ok,
        output: scrubbed.clone(),
    });

    // 回灌给 LLM
    messages.push(LlmMessage::tool_result(&call.id, scrubbed));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::agent::engine::tool_registry::{AgentTool, ToolRegistry, ToolResult};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio_util::sync::CancellationToken;

    /// 假工具：只计数，用于断言预算内实际执行次数。
    struct FakeTool {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl AgentTool for FakeTool {
        fn name(&self) -> &'static str {
            "fake_tool"
        }

        fn schema(&self) -> serde_json::Value {
            serde_json::json!({
                "type": "function",
                "function": {
                    "name": "fake_tool",
                    "description": "test tool",
                    "parameters": { "type": "object", "properties": {} }
                }
            })
        }

        async fn call(&self, _args: serde_json::Value) -> ToolResult {
            self.calls.fetch_add(1, Ordering::SeqCst);
            ToolResult::ok("fake result")
        }
    }

    /// 按连接顺序回放的脚本项（loop 每轮一次 LLM 请求 = 一条新连接）。
    enum Script {
        ToolCall { id: &'static str },
        Text(&'static str),
    }

    struct Harness {
        events: Vec<serde_json::Value>,
        /// 每个 LLM 请求的原始 body（按顺序）
        requests: Vec<serde_json::Value>,
        tool_calls: usize,
    }

    /// 本地 SSE 服务端：逐连接回放脚本；录制请求体供断言（工具 schema / 收尾指令）。
    async fn spawn_server(script: Vec<Script>) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/v1", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = requests.clone();
        tokio::spawn(async move {
            for step in script {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                if let Some(body) = read_request_body(&mut sock).await {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
                        captured.lock().unwrap().push(json);
                    }
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                if sock.write_all(head.as_bytes()).await.is_err() {
                    return;
                }
                for frame in sse_frames(step) {
                    if sock
                        .write_all(format!("data: {frame}\n\n").as_bytes())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                let _ = sock.write_all(b"data: [DONE]\n\n").await;
                let _ = sock.flush().await;
                let _ = sock.shutdown().await;
            }
        });
        (endpoint, requests)
    }

    /// 一个脚本项 → 若干 SSE data 帧（finish_reason 决定 finalize 成文本还是工具调用）。
    fn sse_frames(step: Script) -> Vec<String> {
        match step {
            Script::Text(text) => vec![
                serde_json::json!({
                    "choices": [{ "index": 0, "delta": { "content": text }, "finish_reason": null }]
                })
                .to_string(),
                serde_json::json!({
                    "choices": [{ "index": 0, "delta": {}, "finish_reason": "stop" }]
                })
                .to_string(),
            ],
            Script::ToolCall { id } => vec![
                serde_json::json!({
                    "choices": [{
                        "index": 0,
                        "delta": {
                            "tool_calls": [{
                                "index": 0,
                                "id": id,
                                "type": "function",
                                "function": { "name": "fake_tool", "arguments": "{\"x\":1}" }
                            }]
                        },
                        "finish_reason": null
                    }]
                })
                .to_string(),
                serde_json::json!({
                    "choices": [{ "index": 0, "delta": {}, "finish_reason": "tool_calls" }]
                })
                .to_string(),
            ],
        }
    }

    /// 读完整 HTTP 请求并取 body（reqwest 对 JSON body 必带 Content-Length）。
    async fn read_request_body(sock: &mut tokio::net::TcpStream) -> Option<String> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
            let content_len = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    if name.trim() == "content-length" {
                        value.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            if buf.len() >= head_end + 4 + content_len {
                return Some(String::from_utf8_lossy(&buf[head_end + 4..]).to_string());
            }
        }
    }

    async fn run_loop_with(script: Vec<Script>, max_turns: usize) -> Harness {
        let (endpoint, requests) = spawn_server(script).await;
        let app = tauri::test::mock_app();
        let calls = Arc::new(AtomicUsize::new(0));
        let registry = ToolRegistry::new().register(FakeTool {
            calls: calls.clone(),
        });
        let tools_schema = registry.collect_tools_schema();

        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let channel = Channel::<AgentEvent>::new(move |body| {
            if let tauri::ipc::InvokeResponseBody::Json(json) = body {
                if let Ok(event) = serde_json::from_str::<serde_json::Value>(&json) {
                    sink.lock().unwrap().push(event);
                }
            }
            Ok(())
        });

        tokio::time::timeout(
            std::time::Duration::from_secs(10),
            run_loop(LoopInput {
                app: app.handle().clone(),
                endpoint,
                api_key: "k".into(),
                model: "m".into(),
                messages: vec![LlmMessage::user("do it")],
                system_prompt: "sys".into(),
                max_turns,
                tools_schema,
                tool_registry: Arc::new(registry),
                channel,
                cancel: CancellationToken::new(),
                session_id: "s1".into(),
                sessions: SessionRegistry::default(),
                require_approval: false,
            }),
        )
        .await
        .expect("loop timed out");

        let captured_events = events.lock().unwrap().clone();
        let captured_requests = requests.lock().unwrap().clone();
        Harness {
            events: captured_events,
            requests: captured_requests,
            tool_calls: calls.load(Ordering::SeqCst),
        }
    }

    fn event_types(h: &Harness) -> Vec<&str> {
        h.events.iter().filter_map(|e| e["type"].as_str()).collect()
    }

    #[tokio::test]
    async fn budget_exhaustion_discards_extra_calls_and_wraps_up() {
        let h = run_loop_with(
            vec![
                Script::ToolCall { id: "call_1" },
                Script::ToolCall { id: "call_2" },
                Script::ToolCall { id: "call_3" },
                Script::Text("final answer"),
            ],
            2,
        )
        .await;

        // 只有预算内两轮工具被执行；超预算的 call_3 不执行也不进事件流
        assert_eq!(h.tool_calls, 2, "工具执行次数应等于预算");
        assert!(
            !h.events.iter().any(|e| e["id"] == "call_3"),
            "超预算的 tool_call 不得出现在前端事件里"
        );
        assert_eq!(
            h.events
                .iter()
                .filter(|e| e["type"] == "toolCallStart")
                .count(),
            2
        );

        let types = event_types(&h);
        assert_eq!(types.last(), Some(&"completed"), "预算耗尽应正常收尾");
        assert!(!types.contains(&"error"));
        assert_eq!(
            types.iter().filter(|t| **t == "toolTurnsExhausted").count(),
            1
        );

        // 状态行先于收尾回答（回答不得与上一轮前言文本挤进同一 text part）
        let notice_at = types
            .iter()
            .position(|t| *t == "toolTurnsExhausted")
            .expect("应有预算耗尽状态行");
        let answer_at = types
            .iter()
            .position(|t| *t == "textDelta")
            .expect("应有收尾回答");
        assert!(notice_at < answer_at);

        // 四次请求：两轮工具 + 被丢弃的一轮 + 收尾轮
        assert_eq!(h.requests.len(), 4);
        assert!(h.requests[0]["tools"].is_array(), "工具轮应下发 tools");
        assert!(
            h.requests[3].get("tools").is_none(),
            "收尾轮不得下发 tools（模型只能作答）"
        );
        let messages = h.requests[3]["messages"].as_array().unwrap();
        let last = messages.last().unwrap();
        assert_eq!(last["role"], "user");
        assert!(last["content"]
            .as_str()
            .unwrap()
            .contains("工具调用已经用完"));
        assert!(
            !h.requests[3].to_string().contains("call_3"),
            "被丢弃的调用不得进入会话历史"
        );
    }

    #[tokio::test]
    async fn wrap_up_without_text_is_error() {
        let h = run_loop_with(
            vec![
                Script::ToolCall { id: "call_1" },
                Script::ToolCall { id: "call_2" },
                Script::Text(""),
            ],
            1,
        )
        .await;

        assert_eq!(h.tool_calls, 1);
        let types = event_types(&h);
        assert_eq!(types.last(), Some(&"error"), "收尾轮无文本应按错误收尾");
        assert!(!types.contains(&"completed"));
        let message = h.events.last().unwrap()["message"].as_str().unwrap();
        assert!(
            message.contains("未给出文本回答"),
            "错误需说明原因：{message}"
        );
    }

    #[tokio::test]
    async fn under_budget_completes_without_notice() {
        let h = run_loop_with(
            vec![Script::ToolCall { id: "call_1" }, Script::Text("done")],
            5,
        )
        .await;

        assert_eq!(h.tool_calls, 1);
        let types = event_types(&h);
        assert_eq!(types.last(), Some(&"completed"));
        assert!(!types.contains(&"toolTurnsExhausted"));
    }
}
