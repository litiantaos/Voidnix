use super::parser::{ChoiceDelta, ToolCallAccumulator};
use super::{FinalizedToolCall, LlmMessage};
use futures_util::StreamExt;
use reqwest::Url;
use serde::Deserialize;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

// ── 请求管道常量（agent + translate 共享）────
/// SSE 缓冲上限（1 MiB），防止无界 buffer 增长
const MAX_SSE_BUFFER: usize = 1_048_576;
/// 单条消息内容上限（字符数）
const MAX_MESSAGE_CONTENT_LEN: usize = 32_768;

/// 扩展字段负缓存：「URL + 模型 + 扩展字段内容」→ 服务端拒绝该字段。
///
/// 只在「带扩展字段被 400/422 拒绝、剥掉后重试**成功**」时写入——重试成功才证明
/// 失败由扩展字段导致，避免把上下文超长 / 限流等无关 4xx 误记为「不支持」（这类
/// 重试同样失败，不写缓存）。命中时后续请求直接不发扩展字段，把严格服务端的
/// 「每次翻译多一次失败往返」降为「每个进程生命周期一次探测」。
///
/// 进程级、不落盘：重启后重新探测；缓存只在 4xx 拒绝路径产生，字段被静默忽略的
/// 服务端不受影响（也无法通过此机制感知）。
static EXTRA_BODY_REJECTED: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn extra_body_cache_key(url: &Url, model: &str, extra: &serde_json::Value) -> String {
    // 不同消费者可能传不同扩展字段，键必须含字段内容，不能只按 endpoint/model
    format!("{url}\n{}\n{}", model.trim(), extra)
}

fn is_extra_body_rejected(key: &str) -> bool {
    EXTRA_BODY_REJECTED
        .lock()
        .map(|set| set.contains(key))
        .unwrap_or(false)
}

fn remember_extra_body_rejected(key: String) {
    if let Ok(mut set) = EXTRA_BODY_REJECTED.lock() {
        set.insert(key);
    }
}

/// 每次调用只校验一次。后续轮次和重试复用已校验的请求地址。
pub fn validate_ai_request(endpoint: &str, model: &str, api_key: &str) -> Result<Url, String> {
    let base = crate::http::validate_endpoint_url(endpoint)?;
    if model.trim().is_empty() {
        return Err("模型名称不能为空".into());
    }
    if api_key.trim().is_empty() {
        return Err("API Key 不能为空".into());
    }
    Ok(super::api_url(&base, super::CHAT_PATH))
}

/// 转换成 Chat Completions 消息格式。
fn messages_to_json(messages: &[LlmMessage]) -> Vec<serde_json::Value> {
    messages
        .iter()
        .map(|m| {
            let mut obj = serde_json::json!({ "role": m.role });
            if let Some(c) = &m.content {
                obj["content"] = serde_json::Value::String(truncate_message(c));
            }
            if let Some(tc) = &m.tool_calls {
                obj["tool_calls"] = serde_json::to_value(tc).unwrap_or(serde_json::Value::Null);
            }
            if let Some(id) = &m.tool_call_id {
                obj["tool_call_id"] = serde_json::Value::String(id.clone());
            }
            obj
        })
        .collect()
}

/// HTTP 错误状态码 → 用户友好消息。
fn map_api_error(status: reqwest::StatusCode) -> String {
    log::error!("API HTTP error: {}", status);
    match status.as_u16() {
        401 => "Authentication failed. Please check your API key.".into(),
        403 => "Access denied. Your API key may not have permission.".into(),
        429 => "Rate limited. Please wait and try again.".into(),
        500.. => "API server error. Please try again later.".into(),
        _ => format!("API returned HTTP {}", status),
    }
}

/// 按字符数限制单条消息长度，避免截断多字节字符。
fn truncate_message(content: &str) -> String {
    if content.chars().count() <= MAX_MESSAGE_CONTENT_LEN {
        return content.to_string();
    }
    let mut truncated: String = content.chars().take(MAX_MESSAGE_CONTENT_LEN).collect();
    truncated.push_str("\n\n[消息过长，已截断]");
    truncated
}

/// 本轮流式的最终结局（无工具调用时 tool_calls 为空）。
#[derive(Debug)]
pub struct StreamOutcome {
    pub full_text: String,
    pub tool_calls: Vec<FinalizedToolCall>,
}

/// SSE 流式请求配置。
pub struct StreamConfig<'a> {
    pub endpoint: &'a Url,
    pub api_key: &'a str,
    pub model: &'a str,
    pub messages: &'a [LlmMessage],
    pub tools: Option<&'a [serde_json::Value]>,
    pub tool_choice: Option<&'a str>,
    /// 提供商专有的额外请求体字段（顶层浅合并），如 translate 关思考的
    /// `thinking: {"type": "disabled"}`。服务端严格反序列化、以 400/422 拒绝
    /// 未知字段时自动剥掉重试一次，并在重试成功后把该 endpoint/model 记入
    /// 进程级负缓存（后续请求不再发送）——这类参数是锦上添花，不能让它把请求
    /// 整体打挂，也不该让严格服务端每次多付一次失败往返。
    pub extra_body: Option<&'a serde_json::Value>,
}

/// 组装流式 chat/completions 请求体（协议核心字段）。
fn build_chat_body(
    messages: Vec<serde_json::Value>,
    model: &str,
    tools: Option<&[serde_json::Value]>,
    tool_choice: Option<&str>,
) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model": model.trim(),
        "messages": messages,
        "stream": true
    });
    if let Some(tools) = tools {
        body["tools"] = serde_json::Value::Array(tools.to_vec());
    }
    if let Some(choice) = tool_choice {
        body["tool_choice"] = serde_json::Value::String(choice.to_string());
    }
    body
}

/// 把 `extra_body` 的对象字段浅合并进请求体，返回是否合并了至少一个字段。
/// 协议核心字段（model / messages / stream）不可被扩展字段覆盖。
fn merge_extra_body(body: &mut serde_json::Value, extra: Option<&serde_json::Value>) -> bool {
    let Some(extra) = extra.and_then(serde_json::Value::as_object) else {
        return false;
    };
    let mut merged = false;
    for (key, value) in extra {
        if matches!(key.as_str(), "model" | "messages" | "stream") {
            continue;
        }
        body[key] = value.clone();
        merged = true;
    }
    merged
}

/// 发出流式 POST（不含响应状态处理）。
async fn send_stream_request(
    url: &Url,
    api_key: &str,
    body: &serde_json::Value,
) -> Result<reqwest::Response, String> {
    crate::http::stream_client()
        .post(url.clone())
        .header("Authorization", format!("Bearer {}", api_key.trim()))
        .header("Content-Type", "application/json")
        .json(body)
        .send()
        .await
        .map_err(|_| {
            log::error!("Stream request network error");
            "Failed to connect to API. Check your endpoint and network.".to_string()
        })
}

/// 发起 Chat Completions 兼容的流式请求。
pub async fn stream_chat_request<F: std::future::Future<Output = ()> + Send>(
    config: StreamConfig<'_>,
    mut on_delta: impl FnMut(ChoiceDelta) -> F + Send,
) -> Result<StreamOutcome, String> {
    let url = config.endpoint;

    let mut body = build_chat_body(
        messages_to_json(config.messages),
        config.model,
        config.tools,
        config.tool_choice,
    );
    let extra_key = config
        .extra_body
        .map(|extra| extra_body_cache_key(url, config.model, extra));
    let extra_applied = match &extra_key {
        // 负缓存命中：服务端已明确拒绝过该字段，直接不带，省掉每次失败往返
        Some(key) if is_extra_body_rejected(key) => false,
        _ => merge_extra_body(&mut body, config.extra_body),
    };

    // LLM 流式总时长不可控（长推理 + 工具轮次 + 长输出远超 120s），走无整体超时的
    // 流式 client；读间隙超时兜底 stalled 连接
    let mut response = send_stream_request(url, config.api_key, &body).await?;

    // 移除扩展字段后重试一次。仅在重试成功时记住该端点和模型不支持这些字段。
    if !response.status().is_success()
        && extra_applied
        && matches!(response.status().as_u16(), 400 | 422)
    {
        log::warn!(
            "LLM extra_body rejected ({}), retrying without it",
            response.status()
        );
        // 消费完错误流以便重用连接，无需缓存或解码响应正文。
        while let Ok(Some(_)) = response.chunk().await {}
        body = build_chat_body(
            messages_to_json(config.messages),
            config.model,
            config.tools,
            config.tool_choice,
        );
        response = send_stream_request(url, config.api_key, &body).await?;
        if response.status().is_success() {
            if let Some(key) = extra_key {
                remember_extra_body_rejected(key);
            }
        }
    }

    if !response.status().is_success() {
        return Err(map_api_error(response.status()));
    }

    let mut stream = response.bytes_stream();
    // SSE 字节缓冲：网络分片边界可能切在多字节 UTF-8 序列中间，chunk 级
    // from_utf8_lossy 会把切开的字符替换成 U+FFFD 损坏字符。必须在字节层缓冲、
    // 按事件边界（\n\n）分割后才解码——事件内容是语义完整的 JSON 文本行，
    // \n 是 ASCII 字节不会出现在多字节序列内部（UTF-8 自同步），事件不会在
    // 字符中间被切断
    let mut buffer: Vec<u8> = Vec::new();
    let mut full_text = String::new();
    let mut tool_acc = ToolCallAccumulator::default();
    let mut finish_reason = String::new();

    while let Some(item) = stream.next().await {
        let chunk = item.map_err(|_| {
            log::error!("Stream read error");
            "Stream connection interrupted.".to_string()
        })?;

        if buffer.len() + chunk.len() > MAX_SSE_BUFFER {
            log::error!(
                "SSE buffer exceeded {} bytes, dropping connection.",
                MAX_SSE_BUFFER
            );
            return Ok(StreamOutcome {
                full_text,
                tool_calls: Vec::new(),
            });
        }

        push_sse_chunk(&mut buffer, &chunk);

        while let Some(event_end) = buffer.windows(2).position(|w| w == b"\n\n") {
            let event_data = String::from_utf8_lossy(&buffer[..event_end]).into_owned();
            buffer.drain(..event_end + 2);

            let mut data_content = String::new();
            for line in event_data.lines() {
                // SSE 规范：冒号后单个空格可选（"data:{}" 与 "data: {}" 等价），只剥一个
                if let Some(rest) = line
                    .strip_prefix("data:")
                    .map(|r| r.strip_prefix(' ').unwrap_or(r))
                {
                    if !data_content.is_empty() {
                        data_content.push('\n');
                    }
                    data_content.push_str(rest);
                }
            }

            if data_content == "[DONE]" {
                return Ok(finalize_stream(finish_reason, full_text, tool_acc));
            }

            if data_content.is_empty() {
                // 裸 JSON 行（无 data: 前缀）也可能是服务端错误负载（GLM 1301 内容审查等）
                if let Some(msg) = extract_stream_error(&event_data) {
                    return Err(msg);
                }
                continue;
            }

            #[derive(Deserialize)]
            struct Chunk {
                #[serde(default)]
                choices: Vec<ChunkChoice>,
            }
            #[derive(Deserialize)]
            struct ChunkChoice {
                #[serde(default)]
                delta: ChoiceDelta,
                #[serde(default)]
                finish_reason: Option<String>,
            }

            let Ok(chunk) = serde_json::from_str::<Chunk>(&data_content) else {
                continue;
            };
            let Some(choice) = chunk.choices.into_iter().next() else {
                // choices 为空的事件可能是 `{"error":{...}}` 负载（Chunk 宽松反序列化
                // 下 choices 默认空，错误负载会被当 keepalive 静默吞掉）——提取后上抛
                if let Some(msg) = extract_stream_error(&data_content) {
                    return Err(msg);
                }
                continue;
            };

            if let Some(fr) = choice.finish_reason {
                finish_reason = fr;
            }

            let delta = choice.delta;

            if let Some(text) = &delta.content {
                full_text.push_str(text);
            }
            if !delta.tool_calls.is_empty() {
                tool_acc.process_delta(&delta);
            }
            // 写端感知消费者速度，慢客户端通过有界队列将背压传回网络流。
            on_delta(delta).await;
        }
    }

    // 流在此自然结束（EOF）= 服务端未发 [DONE]（[DONE] 分支已提前 return）。
    // 先查残留 buffer：服务端中断常以错误负载收尾（GLM 内容审查 1301 等以裸 JSON 行
    // 下发，无 data: 前缀也无终止空行，构不成完整事件）——提取出真实原因上抛，
    // 而非笼统的 premature。若连 finish_reason 也没收到，才是无信号的提前断流——
    // 曾按正常完成静默收尾，截断的 partial 文本以 Completed 终结（表现为「输出莫名
    // 其妙中断」）。必须显式 Err：前端保留已流出的 partial 文本并以 error notice 收尾
    if let Some(msg) = extract_stream_error(&String::from_utf8_lossy(&buffer)) {
        return Err(msg);
    }
    if finish_reason.is_empty() {
        log::error!("SSE stream ended without [DONE] or finish_reason, treating as truncated");
        return Err("Stream ended prematurely. The reply may be incomplete.".to_string());
    }
    Ok(finalize_stream(finish_reason, full_text, tool_acc))
}

/// 追加网络分片到 SSE 字节缓冲，归一化 `\r\n` / `\r` 为 `\n`。
/// 字节层处理：UTF-8 自同步，多字节序列不含 ASCII 字节，`\r` 不会误伤中文字符；
/// 跨分片的 `\r`（尾缀）归一化为 `\n` 后与后续分片首字节 `\n` 组成 `\n\n`，仍是有效行界
fn push_sse_chunk(buffer: &mut Vec<u8>, chunk: &[u8]) {
    if !chunk.contains(&b'\r') {
        buffer.extend_from_slice(chunk);
        return;
    }
    let mut normalized = Vec::with_capacity(chunk.len());
    let mut i = 0;
    while i < chunk.len() {
        if chunk[i] == b'\r' {
            if chunk.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
            normalized.push(b'\n');
        } else {
            normalized.push(chunk[i]);
        }
        i += 1;
    }
    buffer.extend_from_slice(&normalized);
}

/// 从 SSE 原始文本提取服务端错误负载（`{"error":{"code","message"}}`）。
/// 兼容三种形态：完整事件的 data 体、无 data: 前缀的裸 JSON 行、EOF 残留 buffer。
/// 逐候选（整体 / 倒序逐行）尝试解析，命中返回 `[code] message`，无错误负载返回 None。
fn extract_stream_error(raw: &str) -> Option<String> {
    let candidates = std::iter::once(raw.trim()).chain(
        raw.lines()
            .rev()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty()),
    );
    for candidate in candidates {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(candidate) else {
            continue;
        };
        let Some(err) = v.get("error") else {
            continue;
        };
        log::error!("LLM stream error event");
        let msg = err
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("LLM stream error");
        return Some(match err.get("code").and_then(|c| c.as_str()) {
            Some(code) => format!("[{code}] {msg}"),
            None => msg.to_string(),
        });
    }
    None
}

fn finalize_stream(
    finish_reason: String,
    full_text: String,
    acc: ToolCallAccumulator,
) -> StreamOutcome {
    let tool_calls = if finish_reason == "tool_calls" {
        match acc.finalize() {
            Ok(calls) => calls,
            Err(_) => {
                log::warn!("tool_calls finalize failed, falling back to lenient");
                acc.finalize_lenient()
            }
        }
    } else {
        // finish_reason 非 tool_calls 但 accumulator 有未完成的 tool_calls 分片时提示
        // （LLM 异常输出 tool_calls 却以 stop 结束的边缘情况）
        let lenient = acc.finalize_lenient();
        if !lenient.is_empty() {
            log::warn!(
                "discarded {} tool_calls with unexpected finish_reason",
                lenient.len()
            );
        }
        Vec::new()
    };
    StreamOutcome {
        full_text,
        tool_calls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_ai_request_rejects_private_network() {
        // H3：SSRF 校验复用 http::validate_endpoint_url（单一真相源）
        assert!(validate_ai_request("https://192.168.1.1/v1", "demo", "k").is_err());
        assert!(validate_ai_request("https://10.0.0.1/v1", "demo", "k").is_err());
        assert!(validate_ai_request("https://metadata.google.internal/v1", "demo", "k").is_err());
    }

    #[test]
    fn validate_ai_request_accepts_https() {
        assert!(validate_ai_request("https://api.example.com/v1", "demo", "k").is_ok());
    }

    #[test]
    fn validate_ai_request_rejects_remote_http() {
        assert!(validate_ai_request("http://api.example.com/v1", "demo", "k").is_err());
    }

    #[test]
    fn validate_ai_request_accepts_localhost_http() {
        // 开发场景：本地 LLM endpoint 允许 http
        assert!(validate_ai_request("http://localhost:8080/v1", "demo", "k").is_ok());
    }

    #[test]
    fn validate_ai_request_rejects_ipv6_private() {
        // H3：IPv6 解析由 http::validate_endpoint_url 处理，覆盖 [fc00::1] 私网
        assert!(validate_ai_request("https://[fc00::1]/v1", "demo", "k").is_err());
        assert!(validate_ai_request("https://[fe80::1]/v1", "demo", "k").is_err());
        // loopback（[::1]）按 endpoint 策略属 localhost，允许 http 开发
        assert!(validate_ai_request("http://[::1]:8080/v1", "demo", "k").is_ok());
    }

    #[test]
    fn truncate_message_respects_limit() {
        let short = "hi";
        assert_eq!(truncate_message(short), "hi");
        let long = "a".repeat(MAX_MESSAGE_CONTENT_LEN + 100);
        let t = truncate_message(&long);
        assert!(t.ends_with("[消息过长，已截断]"));
        assert!(t.len() < long.len());
    }

    // ── SSE 断流回归测试（本地 mock server 回放事件后关连接）──────────────────

    #[test]
    fn extra_body_merges_provider_fields() {
        let mut body = build_chat_body(vec![], "m", None, None);
        let merged = merge_extra_body(
            &mut body,
            Some(&serde_json::json!({ "thinking": { "type": "disabled" } })),
        );
        assert!(merged);
        assert_eq!(body["thinking"]["type"], "disabled");
        assert_eq!(body["stream"], true);
    }

    #[test]
    fn extra_body_cannot_override_protocol_fields() {
        let mut body = build_chat_body(vec![], "m", None, None);
        let merged = merge_extra_body(
            &mut body,
            Some(&serde_json::json!({
                "model": "evil",
                "messages": [],
                "stream": false,
                "temperature": 0
            })),
        );
        assert!(merged);
        assert_eq!(body["model"], "m");
        assert_eq!(body["stream"], true);
        assert_eq!(body["temperature"], 0);
    }

    #[test]
    fn extra_body_empty_or_missing_is_not_merged() {
        let mut body = build_chat_body(vec![], "m", None, None);
        assert!(!merge_extra_body(&mut body, None));
        assert!(!merge_extra_body(&mut body, Some(&serde_json::json!({}))));
        assert!(!merge_extra_body(&mut body, Some(&serde_json::json!(null))));
    }

    /// 起一个一次性 SSE mock：接受单连接、丢弃请求、原样回放 events、关闭连接。
    /// 返回 endpoint（http://127.0.0.1:port/v1）。
    async fn spawn_sse_server(events: &str) -> String {
        spawn_sse_server_segments(vec![events.as_bytes().to_vec()]).await
    }

    /// 分段回放版：每段 write + flush 后间隔 100ms，确保客户端 bytes_stream
    /// 按段分多次 yield（模拟 TCP 分片边界切在任意字节处的真实网络）。
    async fn spawn_sse_server_segments(segments: Vec<Vec<u8>>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 8192];
            let _ = sock.read(&mut buf).await;
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.flush().await;
            for seg in segments {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                let _ = sock.write_all(&seg).await;
                let _ = sock.flush().await;
            }
            let _ = sock.shutdown().await;
        });
        format!("http://{addr}/v1")
    }

    async fn run_stream(
        endpoint: &str,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> Result<StreamOutcome, String> {
        stream_chat_request(
            StreamConfig {
                endpoint: &validate_ai_request(endpoint, "m", "k")?,
                api_key: "k",
                model: "m",
                messages: &[LlmMessage::user("hi")],
                tools: None,
                tool_choice: None,
                extra_body: None,
            },
            |delta| {
                if let Some(text) = delta.content.as_deref() {
                    on_text(text);
                }
                std::future::ready(())
            },
        )
        .await
    }

    async fn run_stream_with_extra(
        endpoint: &str,
        extra: Option<&serde_json::Value>,
    ) -> Result<StreamOutcome, String> {
        stream_chat_request(
            StreamConfig {
                endpoint: &validate_ai_request(endpoint, "m", "k")?,
                api_key: "k",
                model: "m",
                messages: &[LlmMessage::user("hi")],
                tools: None,
                tool_choice: None,
                extra_body: extra,
            },
            |delta| {
                let _ = delta;
                std::future::ready(())
            },
        )
        .await
    }

    // ── extra_body 降级回归（严格反序列化服务端拒绝未知字段）──────────────

    /// 读取一个完整 HTTP 请求（头 + Content-Length 指定长度的体）。
    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> Vec<u8> {
        use tokio::io::AsyncReadExt;
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        loop {
            let n = sock.read(&mut tmp).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            let Some(head_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                continue;
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
            let content_len = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if buf.len() >= head_end + 4 + content_len {
                break;
            }
        }
        buf
    }

    #[tokio::test]
    async fn model_path_preserves_query_and_refuses_local_redirects() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!(
            "http://{}/api%2Fv1///?user=a@b&key=x%2By#note",
            listener.local_addr().unwrap()
        );
        let url = validate_ai_request(&base, "m", "k").unwrap();
        assert_eq!(validate_ai_request(url.as_str(), "m", "k").unwrap(), url);
        let server = async {
            let (mut sock, _) = listener.accept().await.unwrap();
            let request = read_http_request(&mut sock).await;
            assert!(request
                .starts_with(b"POST /api%2Fv1/chat/completions?user=a@b&key=x%2By HTTP/1.1\r\n"));
            sock.write_all(b"HTTP/1.1 307 Temporary Redirect\r\nLocation: /redirect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await.unwrap();
        };
        let request = crate::http::stream_client().post(url).send();
        let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(request, server)
        })
        .await
        .unwrap();
        assert!(response.unwrap_err().is_redirect());
    }

    /// 拒绝带 `thinking` 扩展字段的请求（422），对剥掉扩展字段的重试回放 SSE。
    /// 持续接受连接（调用次数由测试断言）；返回 (endpoint, 请求计数)。
    async fn spawn_extra_body_rejecting_server(
        events: &str,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let events = events.to_string();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let request = read_http_request(&mut sock).await;
                counter.fetch_add(1, Ordering::SeqCst);
                if String::from_utf8_lossy(&request).contains("\"thinking\"") {
                    let payload = r#"{"error":{"message":"unknown field thinking"}}"#;
                    let resp = format!(
                        "HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload.len(),
                        payload
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                } else {
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(events.as_bytes()).await;
                }
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}/v1"), requests)
    }

    /// 对任何请求都返回 422（模拟与扩展字段无关的持续失败）。
    async fn spawn_always_rejecting_server(
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let _ = read_http_request(&mut sock).await;
                counter.fetch_add(1, Ordering::SeqCst);
                let payload = r#"{"error":{"message":"unprocessable"}}"#;
                let resp = format!(
                    "HTTP/1.1 422 Unprocessable Entity\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        (format!("http://{addr}/v1"), requests)
    }

    #[tokio::test]
    async fn stream_retries_without_extra_body_when_rejected() {
        let events = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (url, requests) = spawn_extra_body_rejecting_server(events).await;
        let extra = serde_json::json!({ "thinking": { "type": "disabled" } });
        let mut got = String::new();
        let outcome = stream_chat_request(
            StreamConfig {
                endpoint: &validate_ai_request(&url, "m", "k").unwrap(),
                api_key: "k",
                model: "m",
                messages: &[LlmMessage::user("hi")],
                tools: None,
                tool_choice: None,
                extra_body: Some(&extra),
            },
            |delta| {
                if let Some(text) = delta.content.as_deref() {
                    got.push_str(text);
                }
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(outcome.full_text, "你好");
        assert_eq!(got, "你好");
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn stream_skips_extra_body_after_rejection_is_learned() {
        // 首次：带字段 422 → 剥掉重试成功 → 记入负缓存；
        // 第二次：命中缓存直接不带字段（单请求），不再为探测付一次失败往返。
        let events = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let (url, requests) = spawn_extra_body_rejecting_server(events).await;
        // 缓存键含 extra 内容：加测试标记，避免端口被其它测试复用时跨测试命中
        let extra = serde_json::json!({ "thinking": { "type": "disabled" }, "cache_probe": true });

        let first = run_stream_with_extra(&url, Some(&extra)).await.unwrap();
        let second = run_stream_with_extra(&url, Some(&extra)).await.unwrap();
        assert_eq!(first.full_text, "你好");
        assert_eq!(second.full_text, "你好");
        // 两次调用合计 3 个请求：首次 422 + 剥掉重试 200，第二次命中缓存仅 1 个
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn stream_does_not_cache_rejection_when_retry_also_fails() {
        // 与扩展字段无关的持续 422：重试同样失败 → 不得写负缓存，
        // 否则后续调用会误以为字段不支持、永久放弃关思考。
        let (url, requests) = spawn_always_rejecting_server().await;
        let extra =
            serde_json::json!({ "thinking": { "type": "disabled" }, "nocache_probe": true });

        let first = run_stream_with_extra(&url, Some(&extra)).await;
        let second = run_stream_with_extra(&url, Some(&extra)).await;
        assert!(first.is_err(), "持续 422 必须返回错误: {first:?}");
        assert!(second.is_err(), "持续 422 必须返回错误: {second:?}");
        // 两次调用各「带字段 → 422 + 剥掉重试 → 422」= 4 个请求；
        // 若误把失败重试记入缓存，第二次只有 1 个请求（合计 3）
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn stream_eof_without_done_or_finish_is_error() {
        // 服务端/代理中途断流：只有 content 增量，无 [DONE] 无 finish_reason
        let url =
            spawn_sse_server("data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n").await;
        let mut got = String::new();
        let res = run_stream(&url, &mut |d: &str| got.push_str(d)).await;
        assert!(res.is_err(), "premature EOF must be Err, got Ok: {res:?}");
        // partial 文本仍须经回调流出（前端气泡保留已生成内容）
        assert_eq!(got, "你好");
    }

    #[tokio::test]
    async fn stream_with_done_is_ok() {
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        ))
        .await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
        assert_eq!(got, "你好");
    }

    #[tokio::test]
    async fn stream_eof_with_finish_reason_is_ok() {
        // finish_reason 已收到即生成完成，[DONE] 丢失不影响正确性
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
        ))
        .await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
        assert_eq!(got, "你好");
    }

    #[tokio::test]
    async fn stream_error_event_yields_server_message() {
        // 服务端错误负载走完整事件（data: 前缀 + 终止空行）——真实原因上抛，partial 保留
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"部分\"}}]}\n\n",
            "data: {\"error\":{\"code\":\"1301\",\"message\":\"系统检测到敏感内容\"}}\n\n",
        ))
        .await;
        let mut got = String::new();
        let res = run_stream(&url, &mut |d: &str| got.push_str(d)).await;
        let err = res.expect_err("error payload must surface");
        assert!(
            err.contains('[') && err.contains("1301") && err.contains("敏感内容"),
            "{err}"
        );
        assert_eq!(got, "部分");
    }

    #[tokio::test]
    async fn stream_bare_error_line_at_eof_yields_server_message() {
        // GLM 形态：错误以裸 JSON 行下发（无 data: 前缀、无终止空行），残留在 EOF buffer
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"部分\"}}]}\n\n",
            "{\"error\":{\"code\":\"1301\",\"message\":\"系统检测到敏感内容\"}}\n",
        ))
        .await;
        let mut got = String::new();
        let res = run_stream(&url, &mut |d: &str| got.push_str(d)).await;
        let err = res.expect_err("bare error line must surface");
        assert!(err.contains("1301") && err.contains("敏感内容"), "{err}");
        assert_eq!(got, "部分");
    }

    #[tokio::test]
    async fn stream_keepalive_empty_choices_is_not_error() {
        // 空 choices 事件（keepalive 等）不误判为错误
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        ))
        .await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
    }

    #[tokio::test]
    async fn stream_multibyte_char_split_across_chunks_stays_intact() {
        // 回归：TCP 分片边界切在多字节 UTF-8 序列中间（"你" 的 3 字节切成 1+2）。
        // 旧实现 chunk 级 from_utf8_lossy 会把切开的两半各替换成 U+FFFD
        // 损坏字符（"你" → "���"），JSON 仍合法故静默流到前端
        let raw = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let prefix = "data: {\"choices\":[{\"delta\":{\"content\":\"";
        // 切在 "你" 首字节之后：前段以 E4 结尾、后段以 BD A0 开头（字节层切割，
        // str 切片会因非字符边界 panic）
        let bytes = raw.as_bytes();
        let split = prefix.len() + 1;
        let url =
            spawn_sse_server_segments(vec![bytes[..split].to_vec(), bytes[split..].to_vec()]).await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
        assert_eq!(got, "你好");
    }

    #[tokio::test]
    async fn stream_tiny_chunks_stays_intact() {
        // 极端网络：整个响应按 4 字节一段慢放（\n\n 分隔符、多字节字符、
        // JSON 结构全部被切开），任意切割点下事件组装与解码必须无损
        let raw = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好世界\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n",
        );
        let segments: Vec<Vec<u8>> = raw.as_bytes().chunks(4).map(<[u8]>::to_vec).collect();
        let url = spawn_sse_server_segments(segments).await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好世界");
        assert_eq!(got, "你好世界");
    }

    #[tokio::test]
    async fn stream_data_field_without_space_is_accepted() {
        // SSE 规范：冒号后单个空格可选——"data:{}" 与 "data: {}" 等价
        let url = spawn_sse_server(concat!(
            "data:{\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\n",
            "data:{\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
            "data:[DONE]\n\n",
        ))
        .await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
    }

    #[tokio::test]
    async fn stream_crlf_line_endings_are_normalized() {
        // \r\n 行尾的服务器：事件分割与 data 提取不受影响
        let url = spawn_sse_server(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\r\n\r\n",
            "data: [DONE]\r\n\r\n",
        ))
        .await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
    }

    #[tokio::test]
    async fn stream_crlf_split_across_chunks_is_handled() {
        // \r\n 跨分片：前段以 \r 结尾、后段以 \n 开头。\r 归一化为 \n 后与后段
        // 首 \n 组成 \n\n，仍是有效事件分隔（与旧 String 层实现行为一致）
        let raw = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\r\n\r\n",
            "data: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\r\n\r\n",
            "data: [DONE]\r\n\r\n",
        );
        let split = raw.find('\r').unwrap() + 1; // 前段恰以孤立 \r 结尾
        let bytes = raw.as_bytes();
        let url =
            spawn_sse_server_segments(vec![bytes[..split].to_vec(), bytes[split..].to_vec()]).await;
        let mut got = String::new();
        let outcome = run_stream(&url, &mut |d: &str| got.push_str(d))
            .await
            .unwrap();
        assert_eq!(outcome.full_text, "你好");
    }
}
