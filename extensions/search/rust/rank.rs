//! 按名称、拼音和使用频率为搜索候选打分。
pub(super) fn frequency_score(count: u32) -> i32 {
    ((count as f64 + 1.0).log2() * 150.0).round().min(1500.0) as i32
}

pub(super) fn recency_score(last: i64, now: i64) -> i32 {
    if last <= 0 {
        0
    } else {
        age_score(now - last)
    }
}

pub(super) fn age_score(hours: i64) -> i32 {
    match hours {
        ..=0 => 300,
        1..24 => 200,
        24..168 => 100,
        168..720 => 50,
        _ => 0,
    }
}

pub(super) fn candidate(name: &str, pinyin: &str, q: &str, ascii: bool) -> Option<i32> {
    let by_name = name
        .find(q)
        .map(|i| if i == 0 { 1000 } else { 600 - i as i32 * 4 });
    let by_sound = (ascii && !pinyin.is_empty() && pinyin.contains(q)).then_some(300);
    by_name.max(by_sound)
}
