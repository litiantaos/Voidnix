use super::*;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

#[test]
fn native_history_keeps_calls_paired_with_results() {
    let turns = vec![AgentTurn {
        user: false,
        text: "thinking".into(),
        tools: vec![AgentToolHistory {
            id: "call_1".into(),
            name: "run_command".into(),
            arguments: r#"{"program":"ls"}"#.into(),
            output: "ok".into(),
        }],
    }];
    let messages = history(turns);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].role, "assistant");
    assert_eq!(messages[0].content.as_deref(), Some("thinking"));
    let calls = messages[0].tool_calls.as_ref().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].id, "call_1");
    assert_eq!(calls[0].kind, "function");
    assert_eq!(calls[0].function.name, "run_command");
    assert_eq!(calls[0].function.arguments, r#"{"program":"ls"}"#);
    assert_eq!(messages[1].role, "tool");
    assert_eq!(messages[1].tool_call_id.as_deref(), Some("call_1"));
    assert_eq!(messages[1].content.as_deref(), Some("ok"));
}

#[tokio::test]
async fn bounded_output_is_lossless_and_preserves_control_edges() {
    let (sender, events) = tokio::sync::mpsc::channel(32);
    let expected = "连续输出".repeat(32000);
    let mut feed = Feed {
        events,
        pending: VecDeque::new(),
        sequence: 0,
        finished: false,
    };
    let writer = {
        let value = expected.clone();
        tokio::spawn(async move {
            for text in value.chars().take(400) {
                sender
                    .send(AgentEvent::TextDelta {
                        text: text.to_string(),
                    })
                    .await
                    .unwrap();
            }
            sender
                .send(AgentEvent::ToolResult {
                    id: "1".into(),
                    ok: true,
                    output: value,
                })
                .await
                .unwrap();
            sender.send(AgentEvent::Completed).await.unwrap();
        })
    };
    tokio::time::sleep(Duration::from_millis(8)).await;
    assert!(!writer.is_finished());
    assert_eq!(feed.events.len(), 32);
    let (mut text, mut output) = (String::new(), String::new());
    let mut sequence = 0;
    let mut completed = false;
    let mut result = false;
    while let Some(batch) = feed.next().await {
        sequence += 1;
        assert_eq!(sequence, batch.sequence);
        assert!(batch.changes.len() <= COUNT);
        assert!(batch.changes.iter().map(AgentDelta::size).sum::<usize>() <= BYTES);
        for item in batch.changes {
            assert!(!completed);
            match item {
                AgentDelta::Text { text: value } => text.push_str(&value),
                AgentDelta::Output { text: value, .. } => {
                    assert!(!result);
                    output.push_str(&value);
                }
                AgentDelta::Result { ok, .. } => {
                    assert!(ok);
                    result = true;
                }
                AgentDelta::Complete => completed = true,
                _ => panic!("不应出现其他事件"),
            }
        }
    }
    writer.await.unwrap();
    assert!(completed && result && sequence < 50);
    assert_eq!(text, "连续输出".repeat(100));
    assert_eq!(output, expected);
}

fn request(endpoint: String) -> AgentRequest {
    AgentRequest {
        endpoint,
        api_key: "local".into(),
        model: "test".into(),
        messages: vec![AgentTurn {
            user: true,
            text: "测试".into(),
            tools: vec![],
        }],
        prompt: "".into(),
        search_key: "".into(),
        require_approval: true,
        max_turns: 2,
        max_cpu_seconds: 1,
        max_memory_mb: 256,
        max_open_files: 64,
        execution_timeout: 3,
        max_output_bytes: 1024,
    }
}

async fn local_service(decision: Option<bool>) -> (AgentJob, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        for round in 0..if decision.is_some() { 2 } else { 1 } {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut data = Vec::new();
            loop {
                let mut buf = [0; 8192];
                let read = stream.read(&mut buf).await.unwrap();
                assert!(read > 0);
                data.extend_from_slice(&buf[..read]);
                let Some(split) = data.windows(4).position(|s| s == b"\r\n\r\n") else {
                    continue;
                };
                let headers = std::str::from_utf8(&data[..split]).unwrap().to_lowercase();
                let n = headers
                    .lines()
                    .find_map(|s| s.strip_prefix("content-length: "))
                    .unwrap()
                    .parse::<usize>()
                    .unwrap();
                if data.len() < split + 4 + n {
                    continue;
                }
                if round == 1 {
                    let body: serde_json::Value =
                        serde_json::from_slice(&data[split + 4..]).unwrap();
                    let outcome = body["messages"].as_array().unwrap().last().unwrap();
                    assert_eq!(outcome["role"], "tool");
                    assert_eq!(outcome["tool_call_id"], "call");
                    let calls = body["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find_map(|m| m.get("tool_calls"))
                        .unwrap();
                    assert_eq!(calls[0]["id"], "call");
                    assert_eq!(calls[0]["type"], "function");
                    assert_eq!(calls[0]["function"]["name"], "run_command");
                    assert!(outcome["content"]
                        .as_str()
                        .unwrap()
                        .contains(if decision.unwrap() {
                            "native-check"
                        } else {
                            "拒绝"
                        }));
                }
                break;
            }
            let choice = if round == 0 {
                serde_json::json!({"delta":{"reasoning_content":"正在检查","tool_calls":[{"index":0,"id":"call","type":"function","function":{"name":"run_command","arguments":r#"{"cmd":"echo","args":["native-check"]}"#}}]},"finish_reason":"tool_calls"})
            } else {
                serde_json::json!({"delta":{"content":"完毕"},"finish_reason":"stop"})
            };
            let payload = format!("data: {{\"choices\":[{choice}]}}\n\ndata: [DONE]\n\n");
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{payload}",payload.len());
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (AgentJob::new(request(url)), handle)
}

#[tokio::test]
async fn decisions_are_single_use_and_cancellation_wakes_the_consumer() {
    timeout(Duration::from_secs(12), async {
        for decision in [None, Some(false), Some(true)] {
            let (job, server) = local_service(decision).await;
            let mut approvals = 0;
            let mut terminal = 0;
            let mut result = None;
            while let Some(batch) = job.next().await {
                for item in batch.changes {
                    match item {
                        AgentDelta::Approval { id } => {
                            approvals += 1;
                            assert!(!job.approve("stale".into(), true));
                            if let Some(allow) = decision {
                                assert!(job.approve(id.clone(), allow));
                            } else {
                                assert!(job.cancel());
                                assert!(!job.cancel());
                            }
                            assert!(!job.approve(id, true));
                        }
                        AgentDelta::Result { ok, .. } => result = Some(ok),
                        AgentDelta::Complete => {
                            assert!(decision.is_some());
                            terminal += 1;
                        }
                        AgentDelta::Cancelled => {
                            assert!(decision.is_none());
                            terminal += 1;
                        }
                        AgentDelta::Failure { message } => panic!("{message}"),
                        _ => {}
                    }
                }
            }
            assert_eq!(approvals, 1);
            assert_eq!(terminal, 1);
            assert_eq!(decision, result);
            server.await.unwrap();
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn invalid_credentials_finish_without_network() {
    let job = AgentJob::new(request("bad".into()));
    assert!(!job.sessions.has_active());
    assert!(matches!(
        &job.next().await.unwrap().changes[..],
        [AgentDelta::Failure { .. }]
    ));
    assert!(job.next().await.is_none());
}

#[tokio::test]
async fn cancelling_the_pending_channel_never_becomes_a_denial() {
    timeout(Duration::from_secs(10), async {
        for _ in 0..96 {
            let (job, server) = local_service(None).await;
            let mut terminal = false;
            while let Some(batch) = job.next().await {
                for delta in batch.changes {
                    match delta {
                        AgentDelta::Approval { .. } => assert!(job.cancel()),
                        AgentDelta::Result { .. }
                        | AgentDelta::Complete
                        | AgentDelta::Failure { .. } => panic!("中止不能生成工具或回复结果"),
                        AgentDelta::Cancelled => {
                            assert!(!terminal);
                            terminal = true;
                        }
                        _ => {}
                    }
                }
            }
            assert!(terminal);
            server.await.unwrap();
        }
    })
    .await
    .unwrap()
}
