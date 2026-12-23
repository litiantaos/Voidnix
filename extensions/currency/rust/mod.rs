use crate::{
    launcher::{query_text, Hit, SearchBatch},
    runtime::lock_or_recover,
};
use regex::Regex;
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};

const CURRENCIES: [(&str, &str); 8] = [
    ("CNY", "人民币"),
    ("USD", "美元"),
    ("EUR", "欧元"),
    ("JPY", "日元"),
    ("GBP", "英镑"),
    ("HKD", "港币"),
    ("KRW", "韩元"),
    ("TWD", "台币"),
];
const TTL: Duration = Duration::from_secs(600);
static INPUT: LazyLock<Regex> = LazyLock::new(|| {
    let number = r"[0-9]+(?:\.[0-9]+)?";
    let unit = "万亿|万|亿|[WwKk]";
    let currency = format!(
        "[A-Za-z]{{3}}|{}",
        CURRENCIES
            .iter()
            .map(|(_, name)| *name)
            .collect::<Vec<_>>()
            .join("|")
    );
    Regex::new(&format!(
        r"^({number})\s*({unit})?\s*({currency})$|^({currency})\s*({number})\s*({unit})?$"
    ))
    .unwrap()
});
#[derive(Debug, PartialEq)]
struct Amount {
    value: f64,
    code: String,
}
fn parse(q: &str) -> Option<Amount> {
    let q = q.trim();
    if !q.bytes().any(|b| b.is_ascii_digit()) || q.len() < 4 {
        return None;
    }
    let m = INPUT.captures(q)?;
    let (amount, unit, currency) = if m.get(1).is_some() {
        (1, 2, 3)
    } else {
        (5, 6, 4)
    };
    let value = m[amount].parse::<f64>().ok()?
        * match m.get(unit).map(|v| v.as_str()) {
            Some("万亿") => 1e12,
            Some("亿") => 1e8,
            Some("万" | "w" | "W") => 1e4,
            Some("k" | "K") => 1e3,
            _ => 1.,
        };
    let code = CURRENCIES
        .iter()
        .find(|(_, zh)| *zh == &m[currency])
        .map_or_else(
            || m[currency].to_ascii_uppercase(),
            |(code, _)| code.to_string(),
        );
    value.is_finite().then_some(Amount { value, code })
}

/// 金额恰好处于舍入中点时向上取整，Rust 默认取偶数。
/// 只有小数部分的二进制分母恰为 2^(places+1) 才可能是十进制中点。
fn fixed(value: f64, places: usize) -> String {
    debug_assert!(value >= 0. && matches!(places, 2 | 4));
    if value >= 1e21 {
        return format!("{value:e}").replace('e', "e+");
    }
    let factor = 1_u32 << places;
    let scaled = value * f64::from(factor);
    if scaled.fract() == 0.5 {
        let units = ((scaled * 2.) as u128 * 5_u128.pow(places as u32)).div_ceil(2);
        let base = 10_u128.pow(places as u32);
        return format!("{}.{:0places$}", units / base, units % base);
    }
    format!("{value:.places$}")
}

#[derive(Deserialize)]
struct Rates {
    rates: HashMap<String, f64>,
}
impl Rates {
    fn render(&self, request: Option<&Amount>, inside: bool) -> Vec<Hit> {
        let (amount, code) = request.map_or((1., "USD"), |a| (a.value, a.code.as_str()));
        let Some(&rate) = self.rates.get(code).filter(|v| **v > 0.) else {
            return vec![];
        };
        let mut hits = Vec::new();
        for (to, name) in CURRENCIES.into_iter().filter(|(to, _)| *to != code) {
            let Some(target) = self.rates.get(to) else {
                continue;
            };
            let v = amount / rate * target;
            if !v.is_finite() || *target <= 0. {
                continue;
            }
            let mut description = format!("{name} {to}");
            let (id, title) = if request.is_some() {
                for (n, suffix) in [(1e12, "万亿"), (1e8, "亿"), (1e4, "万")] {
                    if v.abs() >= n {
                        description.push_str(&format!(" · {}{suffix}", fixed(v / n, 2)));
                        break;
                    }
                }
                (format!("currency-{to}"), fixed(v, 2))
            } else {
                (format!("ref-USD-{to}"), fixed(v, 4))
            };
            hits.push(Hit::answer(
                "currency",
                &id,
                "exchange-cny-line",
                title,
                description,
            ));
            if !inside {
                break;
            }
        }
        hits
    }
}

#[derive(Default, uniffi::Object)]
pub struct CurrencyBook {
    cache: Mutex<Option<(Instant, Rates)>>,
    // 快速连续输入时只保留一个在途请求，等待者再次检查缓存。
    fetching: tokio::sync::Mutex<()>,
}
impl CurrencyBook {
    fn cached(&self, amount: Option<&Amount>, inside: bool) -> Option<Vec<Hit>> {
        let cache = lock_or_recover(&self.cache);
        let (when, rates) = cache.as_ref()?;
        (when.elapsed() < TTL).then(|| rates.render(amount, inside))
    }
    fn fallback(&self, amount: Option<&Amount>, inside: bool, english: bool) -> Vec<Hit> {
        if let Some((when, rates)) = &*lock_or_recover(&self.cache) {
            let mut rows = rates.render(amount, inside);
            let minutes = when.elapsed().as_secs() / 60;
            let age = if english {
                format!("Cached {minutes} min ago")
            } else {
                format!("{minutes} 分钟前的缓存")
            };
            for row in &mut rows {
                row.detail = format!("{age} · {}", row.detail);
            }
            return rows;
        }
        let title = if english {
            "Failed to fetch exchange rates"
        } else {
            "汇率获取失败"
        };
        vec![Hit::retry("currency", "rates-err", title, english)]
    }
    fn accept(&self, text: &str) -> bool {
        let Ok(rates) = serde_json::from_str::<Rates>(text) else {
            return false;
        };
        if rates.rates.get("USD").is_none_or(|usd| *usd <= 0.)
            || !CURRENCIES.iter().any(|(code, _)| {
                *code != "USD" && rates.rates.get(*code).is_some_and(|value| *value > 0.)
            })
        {
            return false;
        }
        *lock_or_recover(&self.cache) = Some((Instant::now(), rates));
        true
    }
}
#[uniffi::export]
impl CurrencyBook {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn lookup(self: Arc<Self>, input: String, inside: bool, english: bool) -> SearchBatch {
        self.search(&input, inside, english)
    }
}
impl CurrencyBook {
    pub(crate) fn search(
        self: &Arc<Self>,
        input: &str,
        inside: bool,
        english: bool,
    ) -> SearchBatch {
        let q = input.trim();
        let amount = parse(q);
        if amount.is_none() && !(inside && q.is_empty()) {
            return SearchBatch::default();
        }
        if let Some(rows) = self.cached(amount.as_ref(), inside) {
            return rows.into();
        }
        let book = self.clone();
        SearchBatch::later(async move {
            let _guard = book.fetching.lock().await;
            if let Some(rows) = book.cached(amount.as_ref(), inside) {
                return rows;
            }
            // 首次拉取尚无结果可用，沿用 HTTP 客户端的总时限。已有旧值时尽快回退。
            let url = "https://open.er-api.com/v6/latest/USD".into();
            let response = if lock_or_recover(&book.cache).is_some() {
                query_text(url).await
            } else {
                crate::http::get_text(url).await
            };
            if let Ok(text) = response {
                if book.accept(&text) {
                    return book.cached(amount.as_ref(), inside).unwrap_or_default();
                }
            }
            book.fallback(amount.as_ref(), inside, english)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounds_exact_midpoints_up_at_display_precision() {
        for (value, p, out) in [
            (1.125, 2, "1.13"),
            (1.375, 2, "1.38"),
            (1.005, 2, "1.00"),
            (2.675, 2, "2.67"),
            (1.03125, 4, "1.0313"),
            (0., 2, "0.00"),
            (1e21, 2, "1e+21"),
        ] {
            assert_eq!(fixed(value, p), out);
        }
    }
    #[test]
    fn parses_currency_before_or_after_amount_with_unit_multipliers() {
        for (q, expected, code) in [
            (" 1 万 USD ", 1e4, "USD"),
            ("1.5亿 CNY", 1.5e8, "CNY"),
            ("3万日元", 3e4, "JPY"),
            ("5万亿美元", 5e12, "USD"),
            ("10w美元", 1e5, "USD"),
            ("10K usd", 1e4, "USD"),
            ("usd10w", 1e5, "USD"),
            ("美元10万", 1e5, "USD"),
            ("人民币 1.5", 1.5, "CNY"),
            ("KRW0", 0., "KRW"),
        ] {
            assert_eq!(
                parse(q),
                Some(Amount {
                    value: expected,
                    code: code.into()
                }),
                "{q}"
            );
        }
        for q in [
            "",
            "100",
            "usd",
            "aapl",
            "100USDT",
            "1.2.3 USD",
            "-1 USD",
            "hello",
            "1. USD",
            "HKD",
        ] {
            assert!(parse(q).is_none(), "{q}");
        }
    }
    #[test]
    fn failed_refresh_labels_the_last_valid_prices_without_renewing_them() {
        let book = CurrencyBook::new();
        let usd = parse("2 USD");
        let cold = book.fallback(usd.as_ref(), true, true);
        assert_eq!(cold[0].kind, crate::launcher::Category::Retry);
        assert!(cold[0].detail.contains("Return"));
        assert!(book.accept(r#"{"rates":{"USD":1,"CNY":7.25}}"#));
        lock_or_recover(&book.cache).as_mut().unwrap().0 -= TTL;
        for invalid in [
            "invalid",
            r#"{"rates":{"USD":1}}"#,
            r#"{"rates":{"USD":1,"CNY":0}}"#,
        ] {
            assert!(!book.accept(invalid));
        }
        let cached = book.fallback(usd.as_ref(), false, false);
        assert_eq!(cached[0].title, "14.50");
        assert!(cached[0].detail.starts_with("10 分钟前的缓存"));
        assert!(book.fallback(None, true, true)[0].detail.contains("Cached"));
        assert!(book.cached(usd.as_ref(), true).is_none());
        assert!(book.accept(r#"{"rates":{"USD":1,"CNY":7.5}}"#));
        let fresh = book.cached(usd.as_ref(), true).unwrap();
        assert_eq!(fresh[0].title, "15.00");
        assert_eq!(fresh[0].detail, "人民币 CNY");
    }

    #[test]
    fn cold_queries_stay_offline_until_consumed_and_cache_is_shared() {
        let book = Arc::new(CurrencyBook::new());
        for input in ["", "Safari", "EUR", "hello", "中文", "2+2", "1234"] {
            let result = book.clone().lookup(input.into(), false, false);
            assert!(result.pending.is_none() && result.hits.is_empty());
        }
        assert!(book
            .clone()
            .lookup("1美元".into(), false, false)
            .pending
            .is_some());
        assert!(book.clone().lookup("".into(), true, true).pending.is_some());
        assert!(!book.accept("{}"));
        assert!(book.accept(r#"{"rates":{"USD":1,"CNY":7.25,"JPY":130.75,"GBP":0.82,"EUR":0.91,"HKD":7.8,"KRW":1320,"TWD":30.12}}"#));
        let batch = book.clone().lookup("1万美元".into(), false, false);
        assert!(batch.pending.is_none());
        assert_eq!(batch.hits.len(), 1);
        assert_eq!(batch.hits[0].title, "72500.00");
        assert_eq!(batch.hits[0].detail, "人民币 CNY · 7.25万");
        let batch = book.clone().lookup("725 CNY".into(), true, false);
        assert_eq!(batch.hits.len(), 7);
        assert_eq!(batch.hits[0].title, "100.00");
        assert_eq!(
            book.clone().lookup(String::new(), true, false).hits[0].title,
            "7.2500"
        );
        lock_or_recover(&book.cache).as_mut().unwrap().0 -= TTL;
        assert!(book.lookup("1美元".into(), false, false).pending.is_some());
    }
}
