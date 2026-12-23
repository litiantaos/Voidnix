use crate::launcher::{Hit, SearchBatch};

const ALPHABET: &[u8; 64] = b"useandom-26T198340PX75pxJACKVERYMINDBUSHWOLF_GQZbfghjklqvwyzrict";

#[uniffi::export]
pub fn uuid_answers() -> SearchBatch {
    #[cfg(feature = "fixtures")]
    if *crate::fixtures::VISUAL {
        return answers(
            "8516f5bc-1c5b-4b12-bb09-da594fb6abfe".into(),
            "zB9r2dA_sEx96Hl-1gKqP".into(),
        );
    }
    let mut bytes = [0u8; 21];
    if getrandom::fill(&mut bytes).is_err() {
        return SearchBatch::default();
    }
    let nano: String = bytes
        .iter()
        .map(|b| ALPHABET[(b & 63) as usize] as char)
        .collect();
    answers(::uuid::Uuid::new_v4().to_string(), nano)
}

fn answers(uuid: String, nano: String) -> SearchBatch {
    vec![
        Hit::answer("uuid", "uuid-v4", "fingerprint-line", uuid, "UUID v4"),
        Hit::answer("uuid", "nanoid", "shield-keyhole-line", nano, "NanoID"),
    ]
    .into()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_v4_and_url_safe_21() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..256 {
            let hits = uuid_answers().hits;
            assert_eq!(hits.len(), 2);
            let v = ::uuid::Uuid::parse_str(&hits[0].title).unwrap();
            assert_eq!(v.get_version_num(), 4);
            assert_eq!(v.get_variant(), ::uuid::Variant::RFC4122);
            assert_eq!(hits[1].title.len(), 21);
            assert!(hits[1]
                .title
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
            for hit in hits {
                assert!(seen.insert(hit.title));
            }
        }
    }
}
