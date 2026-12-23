use crate::{
    launcher::{query_text, Hit, SearchBatch},
    runtime::{
        http::{special_ip, SpecialIp},
        lock_or_recover,
    },
};
use serde::Deserialize;
use std::{
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Connection {
    isp: String,
    org: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Info {
    success: bool,
    ip: String,
    message: String,
    country: String,
    region: String,
    city: String,
    connection: Connection,
}

// 地址在公网可路由，并不保证它适合做归属地查询。协议专用、共享和测试地址也留在本机。
fn local_kind(ip: IpAddr) -> Option<SpecialIp> {
    special_ip(ip).or_else(|| {
        let special = match ip {
            IpAddr::V4(v4) => matches!(
                v4.octets(),
                [0 | 240.., ..]
                    | [100, 64..=127, ..]
                    | [192, 0, 0, _]
                    | [192, 88, 99, _]
                    | [198, 18..=19, ..]
            ),
            IpAddr::V6(v6) => {
                !matches!(v6.segments()[0], 0x2000..=0x3fff)
                    || matches!(
                        v6.segments(),
                        [0x2001, 0..=0x1ff, ..] | [0x2002, ..] | [0x3fff, 0..=0xfff, ..]
                    )
            }
        };
        special.then_some(SpecialIp::Reserved)
    })
}

fn address_row(ip: impl Into<String>, detail: &str) -> Hit {
    Hit::answer("ip", "ip-addr", "global-line", ip, detail).highlight()
}

fn local_result(ip: IpAddr, kind: SpecialIp, english: bool) -> Vec<Hit> {
    let (zh, en) = match kind {
        SpecialIp::Loopback => ("回环地址", "Loopback address"),
        SpecialIp::Unspecified => ("未指定地址", "Unspecified address"),
        SpecialIp::Multicast => ("多播地址", "Multicast address"),
        SpecialIp::Private => ("私有地址", "Private address"),
        SpecialIp::LinkLocal => ("链路本地地址", "Link-local address"),
        SpecialIp::Reserved => ("特殊用途地址", "Special-purpose address"),
    };
    vec![address_row(ip.to_string(), if english { en } else { zh })]
}

fn rows(info: &Info, english: bool) -> Vec<Hit> {
    if !info.success {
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
    let location = [&info.country, &info.region, &info.city]
        .into_iter()
        .filter(|v| !v.is_empty())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" ");
    let mut hits = vec![address_row(
        &info.ip,
        if english { "IP Address" } else { "IP 地址" },
    )];
    for (id, icon, value, zh, en) in [
        ("ip-loc", "map-pin-line", &location, "地理位置", "Location"),
        (
            "ip-isp",
            "router-line",
            &info.connection.isp,
            "运营商 (ISP)",
            "ISP",
        ),
        (
            "ip-org",
            "building-line",
            &info.connection.org,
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

const CACHE_TTL: Duration = Duration::from_secs(60);

struct Cached {
    address: IpAddr,
    english: bool,
    saved: Instant,
    info: Info,
}

#[derive(Default, uniffi::Object)]
pub struct IpLookup {
    cache: Mutex<Option<Cached>>,
}

impl IpLookup {
    fn accept(
        &self,
        address: Option<IpAddr>,
        english: bool,
        response: Result<String, String>,
    ) -> Vec<Hit> {
        let Some(data) = response
            .ok()
            .and_then(|text| serde_json::from_str::<Info>(&text).ok())
            .filter(|data| {
                !data.success
                    || data
                        .ip
                        .parse::<IpAddr>()
                        .is_ok_and(|ip| address.is_none_or(|q| q == ip.to_canonical()))
            })
        else {
            let title = if english {
                "Network request failed"
            } else {
                "网络请求失败"
            };
            return vec![Hit::retry("ip", "ip-err", title, english)];
        };
        let result = rows(&data, english);
        // 留空查询的公网地址可能随网络切换而变化，失败也不能挡住下一次重试。
        if let Some(address) = address.filter(|_| data.success) {
            *lock_or_recover(&self.cache) = Some(Cached {
                address,
                english,
                saved: Instant::now(),
                info: data,
            });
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
        let address = match input.trim() {
            "" => None,
            value => match value.parse::<IpAddr>() {
                Ok(ip) => {
                    let ip = ip.to_canonical();
                    if let Some(kind) = local_kind(ip) {
                        return local_result(ip, kind, english).into();
                    }
                    Some(ip)
                }
                Err(_) => return SearchBatch::default(),
            },
        };
        if let Some(cached) = &*lock_or_recover(&self.cache) {
            if Some(cached.address) == address
                && cached.english == english
                && cached.saved.elapsed() < CACHE_TTL
            {
                return rows(&cached.info, english).into();
            }
        }
        SearchBatch::later(async move {
            let query = address.map(|ip| ip.to_string()).unwrap_or_default();
            let lang = if english { "en" } else { "zh-CN" };
            let response = query_text(format!("https://ipwho.is/{query}?lang={lang}")).await;
            self.accept(address, english, response)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn special_addresses_never_start_a_request() {
        let client = Arc::new(IpLookup::new());
        for (input, kind) in [
            ("127.0.0.1", "回环地址"),
            ("::1", "回环地址"),
            ("::", "未指定地址"),
            ("::ffff:192.168.1.1", "私有地址"),
            ("fd00::1", "私有地址"),
            ("169.254.1.2", "链路本地地址"),
            ("fe80::1", "链路本地地址"),
            ("224.0.0.1", "多播地址"),
            ("ff02::1", "多播地址"),
            (" 192.0.2.1 ", "特殊用途地址"),
            ("::ffff:192.0.2.1", "特殊用途地址"),
            ("2001:DB8:1::1", "特殊用途地址"),
            ("255.123.123.123", "特殊用途地址"),
            ("100.64.0.1", "特殊用途地址"),
            ("100.127.255.255", "特殊用途地址"),
            ("198.19.1.1", "特殊用途地址"),
            ("3fff:fff::1", "特殊用途地址"),
        ] {
            let r = client.clone().lookup(input.into(), false);
            assert!(r.pending.is_none(), "{input}");
            assert_eq!(r.hits[0].detail, kind, "{input}");
            assert_eq!(
                r.hits[0].title,
                input
                    .trim()
                    .parse::<IpAddr>()
                    .unwrap()
                    .to_canonical()
                    .to_string()
            );
        }
    }

    #[test]
    fn only_public_addresses_or_blank_input_trigger_requests() {
        let client = Arc::new(IpLookup::new());
        let pending = |input: &str| client.clone().lookup(input.into(), false).pending.is_some();
        for q in [
            "",
            "  ",
            " 8.8.8.8 ",
            "2606:4700:4700::1111",
            "100.63.255.255",
            "100.128.0.0",
        ] {
            assert!(pending(q), "{q}");
        }
        for q in [
            ":",
            "1.2.3",
            "1.2.3.4/24",
            "abc",
            "x::1",
            "evil.test",
            "999.999.999.999",
            "256.1.2.3",
            "1::2::3",
            "2001:db8",
            "192.0.2.001",
            "[::1]",
            "::1%en0",
        ] {
            assert!(!pending(q), "{q}");
        }
    }

    #[test]
    fn only_successful_explicit_lookups_are_cached_by_address_and_language() {
        let client = Arc::new(IpLookup::new());
        let data = r#"{"success":true,"ip":"8.8.8.8","country":"中国","city":"上海","connection":{"org":"测试"}}"#;
        let q = "8.8.8.8";
        let ip = Some(q.parse().unwrap());
        let lookup = |english| client.clone().lookup(q.into(), english);
        assert_eq!(client.accept(None, false, Ok(data.into())).len(), 3);
        assert!(client.clone().lookup("".into(), false).pending.is_some());
        assert_eq!(
            client.accept(ip, false, Ok(data.into()))[1].title,
            "中国 上海"
        );
        assert_eq!(lookup(false).hits[1].title, "中国 上海");
        assert!(lookup(true).pending.is_some());
        let en = r#"{"success":true,"ip":"8.8.8.8","country":"China","city":"Shanghai"}"#;
        client.accept(ip, true, Ok(en.into()));
        let cached = lookup(true);
        assert_eq!(cached.hits[0].detail, "IP Address");
        assert_eq!(cached.hits[1].title, "China Shanghai");
        assert!(cached.pending.is_none());
        assert!(lookup(false).pending.is_some());
        lock_or_recover(&client.cache).as_mut().unwrap().saved -= CACHE_TTL;
        assert!(lookup(true).pending.is_some());
        assert_eq!(
            client.accept(
                ip,
                false,
                Ok(r#"{"success":false,"message":"private"}"#.into())
            )[0]
            .detail,
            "private"
        );
        assert!(lookup(false).pending.is_some());
        for response in [
            Ok("invalid".into()),
            Err("offline".into()),
            Ok(r#"{"success":true,"ip":"8.8.4.4"}"#.into()),
            Ok(r#"{"success":true,"ip":"bad"}"#.into()),
        ] {
            assert_eq!(
                client.accept(ip, true, response)[0].title,
                "Network request failed"
            );
            assert!(lookup(true).pending.is_some());
        }
    }

    #[test]
    fn equivalent_ipv6_spellings_share_a_cache_entry() {
        let client = Arc::new(IpLookup::new());
        let address = Some("2606:4700::1".parse().unwrap());
        let data = r#"{"success":true,"ip":"2606:4700::1"}"#;
        client.accept(address, false, Ok(data.into()));
        let cached = client.clone().lookup("2606:4700:0:0:0:0:0:1".into(), false);
        assert!(cached.pending.is_none());
        assert_eq!(cached.hits[0].title, "2606:4700::1");
        assert!(client
            .lookup("2606:4700::2".into(), false)
            .pending
            .is_some());
    }
}
