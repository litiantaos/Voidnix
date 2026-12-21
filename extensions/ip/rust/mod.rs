use crate::{
    launcher::{query_text, Hit, SearchBatch},
    runtime::lock_or_recover,
};
use serde::Deserialize;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Info {
    status: String,
    query: String,
    message: String,
    country: String,
    region_name: String,
    city: String,
    isp: String,
    org: String,
}
fn valid(q: &str) -> bool {
    if q.contains(':') {
        return q.len() >= 2 && q.bytes().all(|b| b == b':' || b.is_ascii_hexdigit());
    }
    let mut parts = q.split('.');
    (0..4).all(|_| {
        parts
            .next()
            .is_some_and(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
    }) && parts.next().is_none()
}
fn rows(info: &Info, english: bool) -> Vec<Hit> {
    if info.status != "success" || info.query.is_empty() {
        let detail = if !info.message.is_empty() {
            &info.message
        } else if english {
            "Unknown error"
        } else {
            "未知错误"
        };
        return vec![Hit::problem(
            "ip",
            "ip-err",
            if english {
                "Query failed"
            } else {
                "查询失败"
            },
            detail,
        )];
    }
    let location = [&info.country, &info.region_name, &info.city]
        .into_iter()
        .filter(|v| !v.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let mut hits = vec![Hit::answer(
        "ip",
        "ip-addr",
        "global-line",
        &info.query,
        if english { "IP Address" } else { "IP 地址" },
    )
    .highlight()];
    for (id, icon, value, zh, en) in [
        ("ip-loc", "map-pin-line", &location, "地理位置", "Location"),
        ("ip-isp", "router-line", &info.isp, "运营商 (ISP)", "ISP"),
        (
            "ip-org",
            "building-line",
            &info.org,
            "组织 (Org)",
            "Organization",
        ),
    ] {
        if !value.is_empty() {
            hits.push(Hit::answer(
                "ip",
                id,
                icon,
                value,
                if english { en } else { zh },
            ));
        }
    }
    hits
}
#[derive(Default, uniffi::Object)]
pub struct IpLookup {
    cache: Mutex<Option<(String, Instant, Info)>>,
}
impl IpLookup {
    fn accept(&self, q: String, english: bool, response: Result<String, String>) -> Vec<Hit> {
        let Some(data) = response
            .ok()
            .and_then(|text| serde_json::from_str::<Info>(&text).ok())
        else {
            let title = if english {
                "Network request failed"
            } else {
                "网络请求失败"
            };
            return vec![Hit::retry("ip", "ip-err", title, english)];
        };
        let result = rows(&data, english);
        if !q.is_empty() && data.status == "success" && !data.query.is_empty() {
            *lock_or_recover(&self.cache) = Some((q, Instant::now(), data))
        }
        result
    }
}
#[uniffi::export]
impl IpLookup {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn lookup(self: Arc<Self>, input: String, english: bool) -> SearchBatch {
        let q = input.trim().to_owned();
        if !q.is_empty() && !valid(&q) {
            return SearchBatch::default();
        }
        if let Some((cached, when, info)) = &*lock_or_recover(&self.cache) {
            if *cached == q && when.elapsed() < Duration::from_secs(60) {
                return rows(info, english).into();
            }
        }
        SearchBatch::later(async move {
            let url = format!("http://ip-api.com/json/{q}?lang=zh-CN");
            let response = query_text(url).await;
            self.accept(q, english, response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_ip_shapes_trigger_and_local_result_never_cached() {
        for q in [
            "127.0.0.1",
            "255.123.123.123",
            "::1",
            "2001:DB8:1::1",
            "::",
            "999.999.999.999",
        ] {
            assert!(valid(q))
        }
        let client = Arc::new(IpLookup::new());
        for q in [":", "1.2.3", "1.2.3.4/24", "abc", "x::1", "evil.test"] {
            assert!(client.clone().lookup(q.into(), false).pending.is_none())
        }
        let data = r#"{"status":"success","query":"192.0.2.1","country":"中国","city":"上海","org":"测试"}"#;
        let q = "192.0.2.1";
        assert_eq!(client.accept("".into(), false, Ok(data.into())).len(), 3);
        assert!(client.clone().lookup("".into(), false).pending.is_some());
        assert_eq!(
            client.accept(q.into(), false, Ok(data.into()))[1].title,
            "中国 上海"
        );
        let cached = client.clone().lookup(q.into(), true);
        assert_eq!(cached.hits[0].detail, "IP Address");
        assert!(cached.pending.is_none());
        lock_or_recover(&client.cache).as_mut().unwrap().1 -= Duration::from_secs(61);
        assert!(client.clone().lookup(q.into(), false).pending.is_some());
        assert_eq!(
            client.accept(
                q.into(),
                false,
                Ok(r#"{"status":"fail","message":"private"}"#.into())
            )[0]
            .detail,
            "private"
        );
        assert!(client.lookup(q.into(), false).pending.is_some());
    }
}
