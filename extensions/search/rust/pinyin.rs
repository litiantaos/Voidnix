//! CJK 拼音索引：启动时为文件名预计算拼音首字母 + 全拼，供 search_files 匹配拼音查询。
//!
//! 内嵌 U+4E00..U+9FFF 的全拼表，首字母直接取自对应读音。

use std::sync::LazyLock;

/// 空读音仍占一个位置，保持码点与数组下标一一对应。
static READINGS: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| include_str!("data/pinyin_full.txt").split(' ').collect());

const CJK_START: u32 = 0x4E00;
const CJK_END: u32 = 0x9FFF;

/// pinyin_key 内部分隔符：不可打印字符，杜绝含空格的查询跨首字母段与全拼段误匹配。
const SEP: char = '\x1f';

/// 为文件名计算拼音键：`"首字母串\x1f全拼串"`（如 "设计文档" → "sjwd\x1fshejiwendang"）。
/// 非 CJK 文件名返回空串。用不可打印分隔符隔离首字母段与全拼段——ASCII 查询不含 \x1f，
/// 不可能跨段匹配；首字母（sjwd）与全拼（sheji）各自独立命中。
pub fn pinyin_key(name: &str) -> String {
    let mut initials = String::new();
    let mut full = String::new();
    let mut found_cjk = false;
    for ch in name.chars() {
        let cp = ch as u32;
        if (CJK_START..=CJK_END).contains(&cp) {
            found_cjk = true;
            let idx = (cp - CJK_START) as usize;
            let syllable = READINGS[idx];
            if let Some(initial) = syllable.chars().next() {
                initials.push(initial);
                full.push_str(syllable);
            }
        }
    }
    if found_cjk {
        format!("{initials}{SEP}{full}")
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_cover_cjk_range() {
        assert_eq!(READINGS.len(), (CJK_END - CJK_START + 1) as usize);
        assert!(READINGS
            .iter()
            .all(|s| s.bytes().all(|b| b.is_ascii_lowercase())));
    }

    #[test]
    fn pinyin_key_chinese_name() {
        let key = pinyin_key("设计文档");
        assert!(key.contains("sjwd"));
        assert!(key.contains("shejiwendang"));
    }

    #[test]
    fn pinyin_key_mixed() {
        let key = pinyin_key("测试.md");
        assert!(key.contains("cs"));
        assert!(key.contains("ceshi"));
    }

    #[test]
    fn pinyin_key_no_cjk_returns_empty() {
        assert_eq!(pinyin_key("readme.md"), "");
        assert_eq!(pinyin_key("hello world"), "");
    }

    #[test]
    fn pinyin_key_uv_handling() {
        // ü → v 约定：绿(lv)、女(nv)
        let key = pinyin_key("绿色");
        assert!(key.contains("lvse") || key.contains("lse"));
    }
}
