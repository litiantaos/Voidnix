use crate::launcher::score;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AgentCommand {
    NewChat,
    Model,
    History,
}

/// 英文只接受词首，中文沿用全局搜索的全拼和首字母打分。
#[uniffi::export]
pub fn agent_commands(query: String) -> Vec<AgentCommand> {
    use AgentCommand::*;
    const TERMS: [(AgentCommand, &[&str]); 3] = [
        (NewChat, &["new", "chat", "新会话", "新建"]),
        (Model, &["model", "models", "switch", "模型", "切换模型"]),
        (History, &["history", "hist", "jump", "历史", "历史消息"]),
    ];
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return TERMS.map(|(cmd, _)| cmd).to_vec();
    }
    let mut matches = Vec::new();
    for (cmd, words) in TERMS {
        let best = words
            .iter()
            .filter(|w| !w.is_ascii() || w.starts_with(&q))
            .map(|w| score(w, &q))
            .max()
            .unwrap_or(0);
        if best > 0 {
            matches.push((Reverse(best), cmd));
        }
    }
    matches.sort_by_key(|item| item.0);
    matches.into_iter().map(|(_, cmd)| cmd).collect()
}

#[cfg(test)]
mod tests {
    use super::{agent_commands as commands, AgentCommand::*};
    #[test]
    fn orders_by_word_prefix_or_phonetic_score() {
        assert_eq!(commands(String::new()), [NewChat, Model, History]);
        for (queries, expected) in [
            ("History hist 历史 lishi lsxx h l ls jump", History),
            ("mod 模型 moxing qiehuanmoxing mx q s", Model),
            ("NEW 新建 新会话 xinhui xh c", NewChat),
        ] {
            for q in queries.split_whitespace() {
                assert_eq!(commands(q.into()).first(), Some(&expected), "{q}");
            }
        }
        for q in ["is", "witch", "a", "xyz"] {
            assert!(commands(q.into()).is_empty(), "{q}");
        }
    }
}
