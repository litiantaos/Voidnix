use crate::launcher::{Hit, SearchBatch};
use ::base64::{
    alphabet,
    engine::{
        general_purpose::{GeneralPurpose, STANDARD},
        GeneralPurposeConfig,
    },
    Engine as _,
};

// atob 接受末字节的无效尾位，但只有合法的 UTF-8 可作为文本结果。
const DECODE: GeneralPurpose = GeneralPurpose::new(
    &alphabet::STANDARD,
    GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
);
fn readable(input: &str) -> Option<String> {
    if input.is_empty() || !input.len().is_multiple_of(4) || !input.is_ascii() {
        return None;
    }
    let text = String::from_utf8(DECODE.decode(input.as_bytes()).ok()?).ok()?;
    if text.is_empty() || text.bytes().any(|c| matches!(c,0..=8|11..=12|14..=31|127)) {
        return None;
    }
    Some(text)
}
pub(crate) fn decoded(q: &str, english: bool) -> Option<Hit> {
    let text = readable(q)?;
    Some(
        Hit::answer(
            "base64",
            "base64-decode",
            "text",
            text,
            if english {
                "Base64 Decode"
            } else {
                "Base64 解码"
            },
        )
        .highlight(),
    )
}
#[uniffi::export]
pub fn base64_answers(input: String, english: bool) -> SearchBatch {
    let q = input.trim();
    if q.is_empty() {
        return SearchBatch::default();
    }
    let mut hits = Vec::with_capacity(2);
    hits.extend(decoded(q, english));
    hits.push(Hit::answer(
        "base64",
        "base64-encode",
        "code-s-slash-line",
        STANDARD.encode(q.as_bytes()),
        if english {
            "Base64 Encode"
        } else {
            "Base64 编码"
        },
    ));
    hits.into()
}
pub(crate) fn global(q: &str, english: bool) -> Option<Hit> {
    if q.len() < 8 {
        return None;
    }
    decoded(q, english)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decode_only_readable_utf8_with_aligned_padding() {
        for value in ["中文 😀", "test", "line 1\r\nline 2\t", "\u{00a0}", "a"] {
            let encoded = STANDARD.encode(value);
            let batch = base64_answers(encoded.clone(), false);
            assert_eq!(batch.hits[0].title, value);
            assert_eq!(batch.hits[1].title, STANDARD.encode(&encoded));
            assert_eq!(global(&encoded, false).is_some(), encoded.len() >= 8);
        }
        for bad in [
            "",
            "A===",
            "====",
            "/w==",
            "AA==",
            "fw==",
            "abc",
            "hello world!",
            "Y WJj",
            "AA=A",
            "ab-c",
            "test",
        ] {
            assert!(readable(bad).is_none(), "{bad}");
        }
        assert_eq!(readable("Yf==").as_deref(), Some("a"));
        assert!(base64_answers("  ".into(), false).hits.is_empty());
    }
}
