//! 只在验证包编译。视觉回放固定动态样本，其他回放保留真实时钟和随机值。
pub use crate::runtime::http::*;
use std::{sync::LazyLock, time::Duration};

pub static VISUAL: LazyLock<bool> = LazyLock::new(|| {
    std::env::args_os()
        .nth(1)
        .is_some_and(|mode| mode == "test-visual")
});

pub fn fixture_url(path: &str) -> Result<String, String> {
    let port = std::env::var("VOIDNIX_REPLAY_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .ok_or("回放服务未启动")?;
    Ok(format!("http://127.0.0.1:{port}/{path}"))
}

pub async fn get_text(url: String) -> Result<String, String> {
    if url == crate::runtime::update::MANIFEST {
        tokio::time::sleep(Duration::from_millis(120)).await;
        return Ok(r#"{"version":"0.0.1","platforms":{}}"#.to_owned());
    }
    if url == "https://open.er-api.com/v6/latest/USD" {
        tokio::time::sleep(Duration::from_millis(90)).await;
        return Ok(r#"{"rates":{"USD":1,"CNY":7.25,"JPY":130.75,"GBP":0.82,"EUR":0.91,"HKD":7.8,"KRW":1320,"TWD":30.12}}"#.into());
    }
    if let Some((q, lang)) = url
        .strip_prefix("https://ipwho.is/")
        .and_then(|v| v.split_once("?lang="))
    {
        let (country, city) = match lang {
            "zh-CN" => ("中国", "上海"),
            "en" => ("China", "Shanghai"),
            _ => return Err("验证包未配置该查询语言".into()),
        };
        if q == "8.8.8.2" {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if q == "8.8.8.6" {
            return Ok(r#"{"success":false,"message":"Invalid IP address"}"#.into());
        }
        if q == "8.8.8.5" {
            use std::sync::atomic::{AtomicBool, Ordering};
            static FIRST: AtomicBool = AtomicBool::new(true);
            if FIRST.swap(false, Ordering::Relaxed) {
                return std::future::pending().await;
            }
        }
        if q == "8.8.8.4" {
            return Err("Offline fixture".to_owned());
        }
        return Ok(serde_json::json!({
            "success": true, "ip": if q.is_empty() { "192.0.2.1" } else { q },
            "country": country, "region": city, "city": city,
            "connection":{"isp": "Example ISP", "org": "Voidnix"}
        })
        .to_string());
    }
    Err("验证包未配置该文本响应".to_owned())
}
