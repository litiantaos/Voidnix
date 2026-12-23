//! Agent 历史消息裁剪。

use std::borrow::Cow;

use crate::ai::LlmMessage;

/// 历史消息条数硬上限
const MAX_CONVERSATION_MESSAGES: usize = 100;

/// 保留最近的完整轮次。只有被裁掉的系统提示需要占用一个位置并拼回开头。
pub fn trim_conversation(messages: &[LlmMessage]) -> Cow<'_, [LlmMessage]> {
    if messages.len() <= MAX_CONVERSATION_MESSAGES {
        return Cow::Borrowed(messages);
    }
    let start = messages.len() - MAX_CONVERSATION_MESSAGES;
    let system = messages[..start].iter().find(|m| m.role == "system");
    let tail = trim_boundary(&messages[start + usize::from(system.is_some())..]);
    match system {
        Some(prompt) => Cow::Owned(std::iter::once(prompt).chain(tail).cloned().collect()),
        None => Cow::Borrowed(tail),
    }
}

/// 裁剪点可能落在调用与结果之间，跳过开头孤立的结果或缺少结果的调用。
fn trim_boundary(mut tail: &[LlmMessage]) -> &[LlmMessage] {
    while let Some((first, rest)) = tail.split_first() {
        let missing_result = first.role == "assistant"
            && first
                .tool_calls
                .as_ref()
                .is_some_and(|calls| !calls.is_empty())
            && !rest.first().is_some_and(|next| next.role == "tool");
        if first.role != "tool" && !missing_result {
            break;
        }
        tail = rest;
    }
    tail
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_conversation_preserves_system_msg() {
        let mut msgs = vec![LlmMessage::system("sys")];
        for i in 0..150 {
            msgs.push(LlmMessage::user(format!("u{}", i)));
        }
        let trimmed = trim_conversation(&msgs);
        assert!(trimmed.len() <= MAX_CONVERSATION_MESSAGES);
        assert_eq!(trimmed[0].role, "system");
    }

    #[test]
    fn trim_conversation_short_input_unchanged() {
        let msgs = vec![LlmMessage::user("hi"), LlmMessage::assistant("hello")];
        let trimmed = trim_conversation(&msgs);
        assert_eq!(trimmed.len(), 2);
    }

    #[test]
    fn without_system_prompt_all_slots_are_available() {
        let msgs: Vec<_> = (0..=MAX_CONVERSATION_MESSAGES)
            .map(|i| LlmMessage::user(i.to_string()))
            .collect();
        let trimmed = trim_conversation(&msgs);
        assert_eq!(trimmed.len(), MAX_CONVERSATION_MESSAGES);
        assert_eq!(trimmed[0].content.as_deref(), Some("1"));
        assert!(matches!(trimmed, Cow::Borrowed(_)));
    }

    #[test]
    fn trim_strips_orphan_tool_at_start() {
        let mut msgs = vec![
            LlmMessage::system("sys"),
            LlmMessage::assistant_with_tools(
                String::new(),
                vec![crate::ai::LlmToolCall::function("c", "run_command", "{}")],
            ),
            LlmMessage::tool_result("c", "ok"),
        ];
        msgs.extend((0..MAX_CONVERSATION_MESSAGES - 2).map(|_| LlmMessage::user("next")));
        let trimmed = trim_conversation(&msgs);
        assert_eq!(trimmed.len(), MAX_CONVERSATION_MESSAGES - 1);
        assert_eq!(trimmed[0].role, "system");
        assert_eq!(trimmed[1].role, "user");
    }

    #[test]
    fn trim_strips_orphan_assistant_tool_calls_at_start() {
        let orphan = LlmMessage::assistant_with_tools(
            "call".into(),
            vec![crate::ai::LlmToolCall::function("c", "run_command", "{}")],
        );
        let simulated = [orphan, LlmMessage::user("next")];
        assert_eq!(trim_boundary(&simulated)[0].role, "user");
    }
}
