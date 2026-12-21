//! 只在验证包编译。文本请求按固定地址回放，未知请求直接失败。
pub use crate::runtime::http::*;
use std::time::Duration;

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
    if let Some(q) = url
        .strip_prefix("http://ip-api.com/json/")
        .and_then(|v| v.strip_suffix("?lang=zh-CN"))
    {
        if q == "192.0.2.2" {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if q == "::1" {
            return Ok(r#"{"status":"fail","message":"private range"}"#.into());
        }
        if q == "192.0.2.5" {
            use std::sync::atomic::{AtomicBool, Ordering};
            static FIRST: AtomicBool = AtomicBool::new(true);
            if FIRST.swap(false, Ordering::Relaxed) {
                return std::future::pending().await;
            }
        }
        if q == "192.0.2.4" {
            return Err("Offline fixture".to_owned());
        }
        return Ok(serde_json::json!({"status":"success","query":if q.is_empty(){"192.0.2.1"}else{q},"country":"中国","regionName":"上海","city":"上海","isp":"Example ISP","org":"Voidnix"}).to_string());
    }
    Err("验证包未配置该文本响应".to_owned())
}
