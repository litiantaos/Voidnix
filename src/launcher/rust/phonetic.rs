//! 匹配现版的连续拼音前缀。索引范围和覆盖率以 UTF-16 计，ASCII 空格可跨越。
use std::sync::LazyLock;

static READINGS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    include_str!("../../../.native/pinyin.txt")
        .split('\n')
        .collect()
});

#[derive(Clone, Copy)]
struct Span {
    start: usize,
    count: usize,
}

pub(super) fn score(text: &str, q: &str) -> i32 {
    if !q.bytes().all(|b| b.is_ascii_lowercase() || b == b' ')
        || !text.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
    {
        return 0;
    }
    let clean;
    let q = if q.contains(' ') {
        clean = q.replace(' ', "");
        clean.as_bytes()
    } else {
        q.as_bytes()
    };
    let length = text.encode_utf16().count();
    if q.is_empty() || q.len() > length * 6 {
        return 0;
    }

    let mut active: Vec<(usize, Span)> = Vec::new();
    let mut next = Vec::new();
    // 记录当前字符已经产生的偏移。长串同音字不再逐个遍历下一轮的状态。
    let mut seen = vec![0; q.len()];
    let mut pos = 0;
    for c in text.chars() {
        let i = pos;
        pos += c.len_utf16();
        if c == ' ' {
            continue;
        }
        let mut utf8 = [0; 4];
        let readings = match c {
            'a'..='z' => c.encode_utf8(&mut utf8) as &str,
            '\u{3400}'..='\u{9fff}' => READINGS[c as usize - 0x3400],
            _ => "",
        };
        if readings.is_empty() {
            active.clear();
            continue;
        }
        let first = (0, Span { start: i, count: 0 });
        for (offset, prev) in active.drain(..).chain([first]) {
            let span = Span {
                count: prev.count + 1,
                ..prev
            };
            for syllable in readings.split(' ') {
                for (j, (a, b)) in syllable.as_bytes().iter().zip(&q[offset..]).enumerate() {
                    if a != b {
                        break;
                    }
                    let end = offset + j + 1;
                    if end == q.len() {
                        let gaps = i + 1 - span.start - span.count;
                        let covered = (200.0 * span.count as f64 / length as f64).round() as i32;
                        return (400 + covered + if span.start == 0 { 80 } else { 0 }
                            - 12 * gaps as i32)
                            .max(0);
                    }
                    if seen[end] != pos {
                        seen[end] = pos;
                        next.push((end, span));
                    }
                }
            }
        }
        std::mem::swap(&mut active, &mut next);
    }
    0
}
