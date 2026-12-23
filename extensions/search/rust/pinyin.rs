//! 文件只用基本汉字区的首选读音，工具搜索仍匹配全部读音。
use crate::launcher::pinyin_readings;

const CJK_START: char = '\u{4e00}';
const SEP: char = '\x1f';

fn file_reading(c: char) -> Option<&'static str> {
    if c < CJK_START {
        return None;
    }
    // 文件名中的「了」沿用 liao，词表的第一读音是 le。
    if c == '了' {
        return Some("liao");
    }
    pinyin_readings(c)?.split(' ').next()
}

/// 分隔首字母和全拼，避免查询跨段匹配。
pub(super) fn pinyin_key(name: &str) -> String {
    let mut initials = String::new();
    let mut full = String::new();
    let mut found_cjk = false;
    for syllable in name.chars().filter_map(file_reading) {
        found_cjk = true;
        if let Some(initial) = syllable.chars().next() {
            initials.push(initial);
            full.push_str(syllable);
        }
    }
    if found_cjk {
        initials.push(SEP);
        initials.push_str(&full);
    }
    initials
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_cover_cjk_range() {
        for c in CJK_START..='\u{9fff}' {
            let syllable = file_reading(c).unwrap();
            assert!(syllable.bytes().all(|b| b.is_ascii_lowercase()));
        }
        assert_eq!(file_reading('\u{4dff}'), None);
        assert_eq!(file_reading('\u{a000}'), None);
    }

    #[test]
    fn file_keys_keep_preferred_readings_and_empty_slots() {
        assert_eq!(
            pinyin_key("了解重庆银行.md"),
            "ljzqyx\x1fliaojiezhongqingyinxing"
        );
        assert_eq!(pinyin_key("乥"), "\x1f");
        assert_eq!(pinyin_key("㑇"), "");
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
