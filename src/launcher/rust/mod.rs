use std::sync::atomic::{AtomicBool, Ordering};
mod phonetic;
pub(crate) use phonetic::pinyin_readings;

#[derive(uniffi::Object, Default)]
pub struct Ticket(AtomicBool, tokio::sync::Notify);
#[uniffi::export]
impl Ticket {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
        self.1.notify_waiters();
    }
}
impl Ticket {
    pub(crate) fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub(crate) async fn wait(&self) {
        let signal = self.1.notified();
        if !self.cancelled() {
            signal.await
        }
    }
}

#[derive(Clone, Copy, Debug, uniffi::Enum, PartialEq)]
pub enum Category {
    Application,
    Folder,
    File,
    Tool,
    Instant,
    Answer,
    Problem,
    Retry,
    History,
    Clipboard,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Hit {
    pub owner: String,
    pub identity: String,
    pub title: String,
    pub detail: String,
    pub kind: Category,
    pub value: String,
    pub icon: String,
}
#[derive(uniffi::Record)]
pub struct Entry {
    pub order: Option<u32>,
    pub id: String,
    pub name: String,
    pub description: String,
    pub aliases: Vec<String>,
}
fn substring(text: &str, q: &str, minimum: i32) -> i32 {
    if q.is_empty() {
        return 0;
    }
    let Some(offset) = text.find(q) else { return 0 };
    let base = if offset == 0 { 1000 } else { 600 };
    let ratio = q.encode_utf16().count() as f64 / text.encode_utf16().count() as f64;
    (base + (200.0 * ratio).round() as i32 - 4 * text[..offset].encode_utf16().count() as i32)
        .max(minimum)
}

#[cfg(feature = "fixtures")]
#[uniffi::export]
pub fn fixture_score(text: String, query: String) -> i32 {
    score(&text, &query)
}

pub fn score(text: &str, q: &str) -> i32 {
    score_with_minimum(text, q, 0)
}

// 全文检索需要保留位置靠后的命中。未命中仍返回 0。
pub(crate) fn score_with_minimum(text: &str, q: &str, minimum: i32) -> i32 {
    let text = text.to_lowercase();
    let value = substring(&text, q, minimum);
    if q.is_empty() || !q.is_ascii() || text.is_ascii() || value >= 1000 {
        return value;
    }
    value.max(phonetic::score(&text, q, minimum))
}

pub(crate) fn score_fields(title: &str, description: &str, q: &str) -> i32 {
    let title = score(title, q);
    if title >= 1020 {
        return title;
    }
    title.max((score(description, q) as f64 * 0.85).round() as i32)
}

/// 全局搜索中，工具入口和即时答案共用的条数上限。
#[uniffi::export]
pub const fn global_tool_limit() -> u32 {
    12
}

pub(crate) fn tools(entries: &[Entry], q: &str, answers: Option<Vec<(i32, Hit)>>) -> Vec<Hit> {
    // / 按可见工具的展示顺序打破平局。全局搜索按扩展注册顺序，混排即时答案。
    let global = answers.is_some();
    let mut rows = Vec::with_capacity(entries.len());
    let mut dynamic = answers.unwrap_or_default();
    for item in entries {
        if !global && item.order.is_none() || dynamic.iter().any(|(_, row)| row.owner == item.id) {
            continue;
        }
        let mut rank = score_fields(&item.name, &item.id, q)
            .max((score(&item.description, q) as f64 * 0.85_f64.powi(2)).round() as i32);
        for alias in &item.aliases {
            rank = rank
                .max(score(alias, q))
                .max((substring(q, &alias.to_lowercase(), 0) + 1) / 2)
        }
        if q.is_empty() || rank > 0 {
            rows.push((rank, item));
        }
    }
    if !global {
        rows.sort_by_key(|(_, item)| item.order);
    }
    dynamic.extend(rows.into_iter().map(|(rank, item)| {
        (
            rank + 500,
            Hit {
                owner: item.id.clone(),
                identity: item.id.clone(),
                title: item.name.clone(),
                detail: item.description.clone(),
                kind: Category::Tool,
                value: String::new(),
                icon: String::new(),
            },
        )
    }));
    dynamic.sort_by_key(|v| -v.0);
    if global {
        dynamic.truncate(global_tool_limit() as usize);
    }
    dynamic.into_iter().map(|v| v.1).collect()
}

mod session;
pub(crate) use session::{Revision, Session};
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pinyin_matches() {
        for (t, q) in [
            ("计算器", "jisq"),
            ("计算器", "jsq"),
            ("计算器", "jisuanqi"),
            ("重庆", "cq"),
            ("银行", "yh"),
            ("了", "le"),
            ("了", "liao"),
            ("㑇", "zhou"),
            ("绿色", "lvse"),
        ] {
            assert!(score(t, q) > 0, "{t} {q}")
        }
        assert_eq!(score("微信", "ixin"), 0);
        assert!(score(&"行".repeat(200), &"x".repeat(200)) > 0);
        assert_eq!(score(&"行".repeat(200), &("x".repeat(199) + "z")), 0);
    }
}

mod batch;
pub(crate) use batch::query_text;
pub use batch::SearchBatch;
impl Hit {
    pub(crate) fn answer(
        owner: &str,
        id: &str,
        icon: &str,
        title: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            owner: owner.to_owned(),
            identity: id.to_owned(),
            title: title.into(),
            detail: detail.into(),
            kind: Category::Answer,
            value: String::new(),
            icon: icon.to_owned(),
        }
    }
    pub(crate) fn highlight(mut self) -> Self {
        self.kind = Category::Instant;
        self
    }
    pub(crate) fn problem(owner: &str, id: &str, title: &str, detail: &str) -> Self {
        let mut row = Self::answer(owner, id, "error-warning-line", title, detail);
        row.kind = Category::Problem;
        row
    }
    pub(crate) fn retry(owner: &str, id: &str, title: &str, english: bool) -> Self {
        let hint = if english {
            "Press Return to retry"
        } else {
            "按回车重试"
        };
        let mut row = Self::problem(owner, id, title, hint);
        row.kind = Category::Retry;
        row
    }
}

/// 按真实 Hit 类型来回传输，保守计入 Swift → Rust 的输入编码与分配。
#[cfg(feature = "fixtures")]
#[uniffi::export]
pub fn fixture_roundtrip(hits: Vec<Hit>) -> SearchBatch {
    hits.into()
}
