//! 每次请求独占审批表和有界输出队列。
mod composer;
mod engine;
mod policy;
mod tools;

use crate::runtime::{
    llm::{self, types::LlmToolCallFunction, LlmMessage, LlmToolCall},
    TASKS,
};
use engine::{
    cancellation::SessionRegistry,
    loop_runner::{run_loop, LoopInput},
    tool_registry::ToolRegistry,
    AgentEvent,
};
use std::{collections::VecDeque, sync::Arc};
use tokio::sync::{
    mpsc::{self, Receiver},
    Mutex,
};
use tokio_util::sync::CancellationToken;

#[derive(uniffi::Record)]
pub struct AgentToolHistory {
    pub id: String,
    pub name: String,
    pub arguments: String,
    pub output: String,
}

#[derive(uniffi::Record)]
pub struct AgentTurn {
    pub user: bool,
    pub text: String,
    pub tools: Vec<AgentToolHistory>,
}

fn history(turns: Vec<AgentTurn>) -> Vec<LlmMessage> {
    let mut messages = Vec::with_capacity(turns.len());
    for turn in turns {
        if turn.user {
            if !turn.text.is_empty() {
                messages.push(LlmMessage::user(turn.text));
            }
            continue;
        }
        if turn.tools.is_empty() {
            if !turn.text.is_empty() {
                messages.push(LlmMessage::assistant(turn.text));
            }
            continue;
        }
        let mut reply = LlmMessage::assistant(turn.text);
        reply.content = reply.content.filter(|s| !s.is_empty());
        reply.tool_calls = Some(
            turn.tools
                .iter()
                .map(|tool| LlmToolCall {
                    id: tool.id.clone(),
                    kind: "function".into(),
                    function: LlmToolCallFunction {
                        name: tool.name.clone(),
                        arguments: tool.arguments.clone(),
                    },
                })
                .collect(),
        );
        messages.push(reply);
        messages.extend(turn.tools.into_iter().map(|t| {
            LlmMessage::tool_result(
                t.id,
                if t.output.is_empty() {
                    "(无输出)".to_string()
                } else {
                    t.output
                },
            )
        }));
    }
    messages
}

#[derive(uniffi::Record)]
pub struct AgentRequest {
    pub endpoint: String,
    pub api_key: String,
    pub model: String,
    pub messages: Vec<AgentTurn>,
    pub prompt: String,
    pub search_key: String,
    pub require_approval: bool,
    pub max_turns: u32,
    pub max_cpu_seconds: u64,
    pub max_memory_mb: u64,
    pub max_open_files: u64,
    pub execution_timeout: u64,
    pub max_output_bytes: u32,
}

impl AgentRequest {
    fn prepare(
        self,
        sessions: &SessionRegistry,
    ) -> Result<(LoopInput, Receiver<AgentEvent>), String> {
        let endpoint = llm::validate_ai_request(&self.endpoint, &self.model, &self.api_key)?;
        let limits = policy::ExecPolicy::resolve(
            self.max_cpu_seconds,
            self.max_memory_mb,
            self.max_open_files,
            self.execution_timeout,
            self.max_output_bytes as usize,
        );
        let tools = ToolRegistry::new()
            .register(tools::web_search::WebSearchTool::new(self.search_key))
            .register(tools::run_command::RunCommandTool::new(limits));
        let (channel, events) = mpsc::channel(32);
        let input = LoopInput {
            endpoint,
            api_key: self.api_key,
            model: self.model,
            messages: history(self.messages),
            system_prompt: self.prompt,
            max_turns: (self.max_turns as usize).clamp(policy::MAX_TURNS.0, policy::MAX_TURNS.1),
            tools_schema: tools.collect_tools_schema(),
            tool_registry: Arc::new(tools),
            channel,
            cancel: CancellationToken::new(),
            session_id: SESSION.into(),
            sessions: sessions.clone(),
            require_approval: self.require_approval,
        };
        Ok((input, events))
    }
}

#[derive(Debug, uniffi::Enum)]
pub enum AgentDelta {
    Text { text: String },
    Reasoning { text: String },
    Start { id: String, name: String },
    Arguments { id: String, json: String },
    Approval { id: String },
    Output { id: String, text: String },
    Result { id: String, ok: bool },
    Limit { rounds: u32 },
    Complete,
    Cancelled,
    Failure { message: String },
}

#[derive(uniffi::Record)]
pub struct AgentBatch {
    pub sequence: u64,
    pub changes: Vec<AgentDelta>,
}

const BYTES: usize = 32 * 1024;
const COUNT: usize = 32;

struct Feed {
    events: Receiver<AgentEvent>,
    pending: VecDeque<AgentDelta>,
    sequence: u64,
    finished: bool,
}

impl AgentDelta {
    fn size(&self) -> usize {
        match self {
            Self::Text { text } | Self::Reasoning { text } | Self::Output { text, .. } => {
                text.len()
            }
            Self::Arguments { json, .. } => json.len(),
            Self::Failure { message } => message.len(),
            _ => 0,
        }
    }
}

impl Feed {
    fn split(&mut self, mut value: String, make: impl Fn(String) -> AgentDelta) {
        let mut start = 0;
        while value.len() - start > BYTES {
            let end = value.floor_char_boundary(start + BYTES);
            self.pending.push_back(make(value[start..end].to_owned()));
            start = end;
        }
        if start != 0 {
            value.drain(..start);
            value.shrink_to_fit();
        }
        self.pending.push_back(make(value));
    }
    fn push(&mut self, event: AgentEvent) {
        use AgentDelta as D;
        use AgentEvent as E;
        let delta = match event {
            E::TextDelta { text } => return self.split(text, |text| D::Text { text }),
            E::ReasoningDelta { text } => return self.split(text, |text| D::Reasoning { text }),
            E::ToolCallStart { id, name } => D::Start { id, name },
            E::ToolCallArgs { id, args } => {
                return self.split(args.to_string(), |json| D::Arguments {
                    id: id.clone(),
                    json,
                })
            }
            E::ApprovalRequest { id } => D::Approval { id },
            E::ToolResult { id, ok, output } => {
                self.split(output, |text| D::Output {
                    id: id.clone(),
                    text,
                });
                D::Result { id, ok }
            }
            E::ToolTurnsExhausted { rounds } => D::Limit {
                rounds: rounds as u32,
            },
            E::Completed => D::Complete,
            E::Error { message } => D::Failure {
                message: message[..message.floor_char_boundary(BYTES.min(message.len()))]
                    .to_owned(),
            },
        };
        self.pending.push_back(delta);
    }

    async fn next(&mut self) -> Option<AgentBatch> {
        if self.finished {
            return None;
        }
        let mut bytes = 0;
        let mut changes = Vec::new();
        for _ in 0..COUNT {
            if self.pending.is_empty() {
                let item = if changes.is_empty() {
                    self.events.recv().await
                } else {
                    match self.events.try_recv() {
                        Ok(event) => Some(event),
                        Err(_) => break,
                    }
                };
                if let Some(event) = item {
                    self.push(event)
                } else {
                    self.pending.push_back(AgentDelta::Cancelled);
                }
            }
            let Some(delta) = self.pending.front() else {
                break;
            };
            if bytes + delta.size() > BYTES {
                break;
            }
            bytes += delta.size();
            let delta = self.pending.pop_front().unwrap();
            self.finished = matches!(
                delta,
                AgentDelta::Complete | AgentDelta::Failure { .. } | AgentDelta::Cancelled
            );
            match (changes.last_mut(), delta) {
                (Some(AgentDelta::Text { text }), AgentDelta::Text { text: more })
                | (Some(AgentDelta::Reasoning { text }), AgentDelta::Reasoning { text: more }) => {
                    text.push_str(&more)
                }
                (_, delta) => changes.push(delta),
            }
            if self.finished {
                break;
            }
        }
        self.sequence += 1;
        Some(AgentBatch {
            sequence: self.sequence,
            changes,
        })
    }
}

#[derive(uniffi::Object)]
pub struct AgentJob {
    sessions: SessionRegistry,
    feed: Mutex<Feed>,
}

// 每个任务一个注册表。旧任务的审批与新任务即使同名也不会相互命中。
const SESSION: &str = "run";

#[uniffi::export]
impl AgentJob {
    #[uniffi::constructor]
    pub fn new(request: AgentRequest) -> Self {
        let sessions = SessionRegistry::default();
        let events = match request.prepare(&sessions) {
            Ok((input, events)) => {
                sessions.register(SESSION.into(), input.cancel.clone());
                let cleanup = sessions.clone();
                let handle = TASKS.spawn(async move {
                    run_loop(input).await;
                    cleanup.unregister(SESSION);
                });
                sessions.set_handle(SESSION, handle);
                events
            }
            Err(message) => {
                let (tx, rx) = tokio::sync::mpsc::channel(1);
                let _ = tx.try_send(AgentEvent::Error { message });
                rx
            }
        };
        Self {
            sessions,
            feed: Mutex::new(Feed {
                events,
                pending: VecDeque::new(),
                sequence: 0,
                finished: false,
            }),
        }
    }
    pub async fn next(&self) -> Option<AgentBatch> {
        self.feed.lock().await.next().await
    }
    pub fn approve(&self, id: String, approved: bool) -> bool {
        self.sessions.respond(SESSION, &id, approved)
    }
    pub fn cancel(&self) -> bool {
        self.sessions.cancel(SESSION)
    }
}

impl Drop for AgentJob {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests;
