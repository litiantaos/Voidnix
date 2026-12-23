//! 每次 AgentJob 通过事件通道返回文本和工具进度。
//! 工具结果脱敏后加入下一轮上下文。轮次耗尽时只再请求一次无工具的收尾回答。

use std::sync::Arc;

use tokio::select;
use tokio::sync::mpsc;

use super::{
    cancellation::Session,
    secret_scrub::scrub_secret,
    tool_registry::{ToolRegistry, ToolResult},
    AgentEvent,
};
use crate::ai::{self, FinalizedToolCall, LlmMessage, LlmToolCall, StreamConfig};

/// Agent loop 的输入配置。
pub struct LoopInput {
    pub endpoint: reqwest::Url,
    pub api_key: String,
    pub model: String,
    pub messages: Vec<LlmMessage>,
    /// 会话未提供 system 消息时使用的提示词。
    pub system_prompt: String,
    /// 单次 agent run 的最多工具调用轮次（防失控）。收尾回答轮不计；
    /// 预算耗尽后不再执行新的工具调用，改为不带工具收尾作答。
    pub max_turns: usize,
    pub tool_registry: ToolRegistry,
    pub channel: mpsc::Sender<AgentEvent>,
    pub session: Arc<Session>,
    /// 需审批工具（run_command）执行前等用户放行（设置「免审批」= false）。
    pub require_approval: bool,
}

/// 接收端关闭时停止处理，结束时释放会话持有的任务和待审批请求。
pub async fn run_loop(mut input: LoopInput) {
    let channel = input.channel.clone();
    select! {
        biased;
        _ = channel.closed() => {}
        result = run_loop_inner(&mut input) => {
            if let Err(message) = result {
                let _ = channel.send(AgentEvent::Error { message }).await;
            }
        }
    }
    input.session.finish();
}

async fn run_loop_inner(input: &mut LoopInput) -> Result<(), String> {
    let mut messages = std::mem::take(&mut input.messages);

    let sys = input.system_prompt.trim();
    if !sys.is_empty() && !messages.first().is_some_and(|m| m.role == "system") {
        messages.insert(0, LlmMessage::system(sys));
    }

    let tools = input.tool_registry.collect_tools_schema();
    // 已执行的工具轮数（只有「响应含 tool_calls 且已执行」才计数，收尾回答轮不计）
    let mut tool_rounds = 0usize;

    loop {
        // 每轮开头检查 cancel
        if input.session.token.is_cancelled() {
            return Ok(());
        }

        let trimmed = super::trim::trim_conversation(&messages);
        let outcome = stream_round(input, &trimmed, Some(&tools)).await?;

        // 取消检查（stream 期间可能被 cancel）
        if input.session.token.is_cancelled() {
            return Ok(());
        }

        // 无 tool_calls：本轮结束
        if outcome.tool_calls.is_empty() {
            let _ = input.channel.send(AgentEvent::Completed).await;
            return Ok(());
        }

        // 预算耗尽：丢弃这批新的 tool_calls（不执行、不落历史），改为无工具收尾轮
        if tool_rounds >= input.max_turns {
            return wrap_up_exhausted(input, &messages).await;
        }
        tool_rounds += 1;

        let calls = outcome.tool_calls.iter().map(LlmToolCall::from).collect();
        messages.push(LlmMessage::assistant_with_tools(outcome.full_text, calls));

        // 逐个处理 tool_call
        for call in outcome.tool_calls {
            if input.session.token.is_cancelled() {
                return Ok(());
            }
            process_tool_call(input, &mut messages, call).await;
        }
    }
}

/// 文本和推理增量通过同一事件通道交给 AgentJob。
/// `tools = None` 即「无工具轮」——模型只能产出文本，用于预算耗尽后的收尾。
async fn stream_round(
    input: &LoopInput,
    messages: &[LlmMessage],
    tools: Option<&[serde_json::Value]>,
) -> Result<ai::StreamOutcome, String> {
    let channel = &input.channel;
    ai::stream_chat_request(
        StreamConfig {
            endpoint: &input.endpoint,
            api_key: &input.api_key,
            model: &input.model,
            messages,
            tools,
            tool_choice: tools.map(|_| "auto"),
            extra_body: None,
        },
        |delta| async move {
            if let Some(text) = delta.content.filter(|s| !s.is_empty()) {
                let _ = channel.send(AgentEvent::TextDelta { text }).await;
            }
            if let Some(text) = delta.reasoning_content.filter(|s| !s.is_empty()) {
                let _ = channel.send(AgentEvent::ReasoningDelta { text }).await;
            }
        },
    )
    .await
}

/// 工具轮次预算耗尽后的收尾轮：不再下发工具，让模型基于已有工具结果直接作答。
/// 正常以 `Completed` 收尾（不按错误终止）；收尾指令仅本次请求可见，不落会话历史。
async fn wrap_up_exhausted(input: &LoopInput, messages: &[LlmMessage]) -> Result<(), String> {
    if input.session.token.is_cancelled() {
        return Ok(());
    }

    // 先提示预算耗尽（中性状态行）：解释为何不再执行工具，同时隔开被丢弃调用
    // 之前已流出的前言文本与收尾回答（否则两段文本会拼进同一个 text part）。
    let _ = input
        .channel
        .send(AgentEvent::ToolTurnsExhausted {
            rounds: input.max_turns,
        })
        .await;

    let mut final_messages = messages.to_vec();
    final_messages.push(LlmMessage::user(exhausted_prompt(input.max_turns)));
    let trimmed = super::trim::trim_conversation(&final_messages);

    let outcome = stream_round(input, &trimmed, None).await?;

    if input.session.token.is_cancelled() {
        return Ok(());
    }

    if outcome.full_text.trim().is_empty() {
        return Err(format!(
            "已达到 {} 轮工具调用上限，但模型未给出文本回答。",
            input.max_turns
        ));
    }

    // 收尾文本之后正常完成（状态行已在收尾轮开始前发出）
    let _ = input.channel.send(AgentEvent::Completed).await;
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
async fn process_tool_call(
    input: &LoopInput,
    messages: &mut Vec<LlmMessage>,
    call: FinalizedToolCall,
) {
    // 模型可能在参数中复述密钥。展示与审批使用脱敏后的 JSON，执行工具保留原值。
    let args = serde_json::from_str(&scrub_secret(&call.arguments.to_string()))
        .unwrap_or(serde_json::Value::Null);

    let _ = input
        .channel
        .send(AgentEvent::ToolCallStart {
            id: call.id.clone(),
            name: call.name.clone(),
        })
        .await;
    let _ = input
        .channel
        .send(AgentEvent::ToolCallArgs {
            id: call.id.clone(),
            args,
        })
        .await;

    let id = call.id.clone();
    let Some(result) = invoke_tool(input, call).await else {
        return;
    };
    // 界面和下一轮模型请求使用同一份脱敏结果，包括未知工具与用户拒绝。
    let output = scrub_secret(&result.output).into_owned();
    let _ = input
        .channel
        .send(AgentEvent::ToolResult {
            id: id.clone(),
            ok: result.ok,
            output: output.clone(),
        })
        .await;
    messages.push(LlmMessage::tool_result(id, output));
}

/// 只有实际执行或明确失败才回传结果。取消和审批通道关闭都结束等待。
async fn invoke_tool(input: &LoopInput, call: FinalizedToolCall) -> Option<ToolResult> {
    let Some(tool) = input.tool_registry.find(&call.name) else {
        return Some(ToolResult::err(format!("未知工具：{}", call.name)));
    };

    if input.require_approval && tool.requires_approval() {
        let rx = input.session.approval(&call.id);
        input
            .channel
            .send(AgentEvent::ApprovalRequest { id: call.id })
            .await
            .ok()?;
        let approved = select! {
            biased;
            _ = input.session.token.cancelled() => return None,
            result = rx => result.ok()?,
        };
        if !approved {
            return Some(ToolResult::err(
                "用户拒绝了本次命令执行。不要原样重试该命令，请改用其他方式或向用户说明。",
            ));
        }
    }

    select! {
        biased;
        _ = input.session.token.cancelled() => None,
        result = tool.call(call.arguments) => Some(result),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::agent::engine::tool_registry::AgentTool;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const SAMPLE_HEADER: &str = "Bearer sample_for_redaction_tests";

    /// 使用合成参数检查执行次数与原始入参。
    struct FakeTool {
        calls: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl AgentTool for FakeTool {
        fn name(&self) -> &'static str {
            "fake_tool"
        }

        fn requires_approval(&self) -> bool {
            true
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

        async fn call(&self, args: serde_json::Value) -> ToolResult {
            if args.get("cmd").is_some() {
                assert_eq!(args["args"], serde_json::json!(["sample", SAMPLE_HEADER]));
            }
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
        events: Vec<AgentEvent>,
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

    fn fake_input(
        endpoint: String,
        max_turns: usize,
        calls: &Arc<AtomicUsize>,
    ) -> (LoopInput, mpsc::Receiver<AgentEvent>) {
        let registry = ToolRegistry::new().register(FakeTool {
            calls: calls.clone(),
        });
        let (channel, events) = mpsc::channel(128);
        (
            LoopInput {
                endpoint: ai::validate_ai_request(&endpoint, "m", "k").unwrap(),
                api_key: "k".into(),
                model: "m".into(),
                messages: vec![LlmMessage::user("do it")],
                system_prompt: "sys".into(),
                max_turns,
                tool_registry: registry,
                channel,
                session: Arc::new(Session::new()),
                require_approval: false,
            },
            events,
        )
    }

    #[tokio::test]
    async fn unknown_tool_reports_one_failure_matching_the_history() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (mut input, mut events) = fake_input("http://localhost/v1".into(), 1, &calls);
        input.require_approval = true;
        let mut messages = vec![];
        let call = FinalizedToolCall {
            id: "unknown".into(),
            name: "missing".into(),
            arguments: serde_json::json!({}),
        };
        process_tool_call(&input, &mut messages, call).await;
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].tool_call_id.as_deref(), Some("unknown"));
        assert_eq!(messages[0].content.as_deref(), Some("未知工具：missing"));
        assert!(matches!(
            events.try_recv(),
            Ok(AgentEvent::ToolCallStart { .. })
        ));
        assert!(matches!(
            events.try_recv(),
            Ok(AgentEvent::ToolCallArgs { .. })
        ));
        assert!(
            matches!(events.try_recv(), Ok(AgentEvent::ToolResult { id, ok: false, output })
            if id == "unknown" && Some(output.as_str()) == messages[0].content.as_deref())
        );
        assert!(events.is_empty());
    }

    #[tokio::test]
    async fn approval_applies_to_both_read_and_write_commands() {
        for enabled in [true, false] {
            let calls = Arc::new(AtomicUsize::new(0));
            let (mut input, mut events) = fake_input("http://localhost/v1".into(), 1, &calls);
            input.require_approval = enabled;
            let session = input.session.clone();
            let task = tokio::spawn(async move {
                let mut messages = vec![];
                for cmd in ["ls", "touch"] {
                    let call = FinalizedToolCall {
                        id: cmd.into(),
                        name: "fake_tool".into(),
                        arguments: serde_json::json!({"cmd": cmd, "args":["sample", SAMPLE_HEADER]}),
                    };
                    process_tool_call(&input, &mut messages, call).await;
                }
            });
            let mut displayed = vec![];
            let mut approvals = vec![];
            let mut results = vec![];
            while let Some(event) =
                tokio::time::timeout(std::time::Duration::from_secs(3), events.recv())
                    .await
                    .unwrap()
            {
                match event {
                    AgentEvent::ToolCallArgs { id, args } => {
                        assert_eq!(args["args"], serde_json::json!(["sample", "[REDACTED]"]));
                        displayed.push(id);
                    }
                    AgentEvent::ApprovalRequest { id } => {
                        assert!(enabled);
                        assert!(session.respond(&id, id == "ls"));
                        approvals.push(id);
                    }
                    AgentEvent::ToolResult { ok, .. } => results.push(ok),
                    _ => {}
                }
            }
            task.await.unwrap();
            assert_eq!(displayed, ["ls", "touch"]);
            if enabled {
                assert_eq!(approvals, ["ls", "touch"]);
            } else {
                assert!(approvals.is_empty());
            }
            assert_eq!(results, [true, !enabled]);
            assert_eq!(calls.load(Ordering::SeqCst), if enabled { 1 } else { 2 });
        }
    }

    async fn run_loop_with(script: Vec<Script>, max_turns: usize) -> Harness {
        let (endpoint, requests) = spawn_server(script).await;
        let calls = Arc::new(AtomicUsize::new(0));
        let (input, mut events) = fake_input(endpoint, max_turns, &calls);

        tokio::time::timeout(std::time::Duration::from_secs(10), run_loop(input))
            .await
            .expect("loop timed out");

        let mut captured_events = Vec::new();
        while let Some(event) = events.recv().await {
            captured_events.push(event);
        }
        let captured_requests = requests.lock().unwrap().clone();
        Harness {
            events: captured_events,
            requests: captured_requests,
            tool_calls: calls.load(Ordering::SeqCst),
        }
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
        use AgentEvent::*;
        assert!(!h.events.iter().any(|e| matches!(e,
            ToolCallStart { id, .. } | ToolCallArgs { id, .. } | ApprovalRequest { id }
            | ToolResult { id, .. } if id == "call_3"
        )));
        assert_eq!(
            h.events
                .iter()
                .filter(|e| matches!(e, ToolCallStart { .. }))
                .count(),
            2
        );
        assert!(matches!(h.events.last(), Some(Completed)));
        assert!(!h.events.iter().any(|e| matches!(e, Error { .. })));
        let notices: Vec<_> = h
            .events
            .iter()
            .enumerate()
            .filter_map(|(i, e)| matches!(e, ToolTurnsExhausted { .. }).then_some(i))
            .collect();
        assert_eq!(notices.len(), 1);
        let answer = h
            .events
            .iter()
            .position(|e| matches!(e, TextDelta { .. }))
            .unwrap();
        assert!(notices[0] < answer);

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
        assert!(!h.events.iter().any(|e| matches!(e, AgentEvent::Completed)));
        let Some(AgentEvent::Error { message }) = h.events.last() else {
            panic!("收尾轮无文本应按错误收尾");
        };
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
        assert!(matches!(h.events.last(), Some(AgentEvent::Completed)));
        assert!(!h
            .events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolTurnsExhausted { .. })));
    }
}
