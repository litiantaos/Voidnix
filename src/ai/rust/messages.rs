use super::FinalizedToolCall;
use serde::Serialize;

/// 对话消息。请求发送时由 messages_to_json 截断正文并生成协议字段。
#[derive(Debug, Clone)]
pub struct LlmMessage {
    pub role: String,
    pub content: Option<String>,
    /// assistant 消息携带的 tool_calls（role=assistant 且触发了工具时）
    pub tool_calls: Option<Vec<LlmToolCall>>,
    /// role=tool 时必填，对应 tool_call.id
    pub tool_call_id: Option<String>,
}

impl LlmMessage {
    fn text(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: Some(content.into()),
            tool_calls: None,
            tool_call_id: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::text("user", content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::text("assistant", content)
    }

    /// 实时调用和恢复历史共用消息格式。纯工具调用省略空正文。
    pub fn assistant_with_tools(content: String, calls: Vec<LlmToolCall>) -> Self {
        let mut message = Self::assistant(content);
        message.content = message.content.filter(|s| !s.is_empty());
        message.tool_calls = Some(calls);
        message
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::text("system", content)
    }

    /// role=tool 的结果回灌消息。
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            tool_call_id: Some(tool_call_id.into()),
            ..Self::text("tool", content)
        }
    }
}

/// Chat Completions 兼容的 tool_call 结构（用于回灌 assistant 消息）。
#[derive(Debug, Serialize, Clone)]
pub struct LlmToolCall {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub function: LlmToolCallFunction,
}

#[derive(Debug, Serialize, Clone)]
pub struct LlmToolCallFunction {
    pub name: String,
    pub arguments: String,
}

impl LlmToolCall {
    pub fn function(id: &str, name: &str, arguments: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: "function".into(),
            function: LlmToolCallFunction {
                name: name.into(),
                arguments: arguments.into(),
            },
        }
    }
}

impl From<&FinalizedToolCall> for LlmToolCall {
    fn from(call: &FinalizedToolCall) -> Self {
        Self::function(&call.id, &call.name, call.arguments.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn llm_message_helpers() {
        let u = LlmMessage::user("hi");
        assert_eq!(u.role, "user");
        assert_eq!(u.content.as_deref(), Some("hi"));
        assert!(u.tool_calls.is_none());

        let t = LlmMessage::tool_result("call_1", "result");
        assert_eq!(t.role, "tool");
        assert_eq!(t.tool_call_id.as_deref(), Some("call_1"));
    }
}
