//! 两个入口共用的 Bria 协议。凭据只用于提交，结果流直接写给调用方。
use base64::Engine;
use serde::Deserialize;
use tokio::io::{AsyncWrite, AsyncWriteExt};
const ENDPOINT: &str = "https://engine.prod.bria-api.com/v2/image/edit/remove_background";

/// 云端输入像素上限（保守值，Bria 大图上限随套餐；超出缩小以免 406）。
pub(super) const MAX_INPUT_PIXELS: u64 = 20_000_000;
/// 超过此大小先重编码 JPEG（不降分辨率也能少传 30–50%）。
pub(super) const RECOMPRESS_BYTES: usize = 2 * 1024 * 1024;
/// 上传 JPEG 质量（抠图输入不需要更高，体积换速度）。
pub(super) const JPEG_QUALITY: f64 = 0.9;
#[derive(Deserialize)]
struct BriaResponse {
    result: Option<BriaResult>,
}

#[derive(Deserialize)]
struct BriaResult {
    image_url: Option<String>,
}

fn route(raw: &str) -> Result<reqwest::Url, String> {
    let url = crate::http::validate_url(raw)?;
    if url.scheme() != "https" {
        return Err("Bria 返回的图片地址不安全（非 HTTPS）".into());
    }
    #[cfg(feature = "fixtures")]
    let url = {
        let path = if raw == ENDPOINT {
            "bria"
        } else {
            "result.png"
        };
        reqwest::Url::parse(&crate::http::fixture_url(path)?).map_err(|e| e.to_string())?
    };
    Ok(url)
}

pub async fn transfer(
    token: &str,
    prepared: Vec<u8>,
    out: &mut (impl AsyncWrite + Unpin),
    stage: impl Fn(&str),
) -> Result<(), String> {
    // Base64 字母表不含 JSON 转义符。避免把长图再经过一棵 JSON 树。
    let mut body = String::with_capacity(prepared.len().div_ceil(3) * 4 + 64);
    body.push_str(r#"{"image":""#);
    base64::engine::general_purpose::STANDARD.encode_string(prepared, &mut body);
    body.push_str(r#"","sync":true,"preserve_alpha":true}"#);

    stage("uploading");
    let response = crate::http::client()
        .post(route(ENDPOINT)?)
        .header("api_token", token)
        .header("Content-Type", "application/json")
        .body(body)
        .send()
        .await
        .map_err(|e| format!("请求 Bria 失败: {}", e.without_url()))?;
    let status = response.status();
    let text = response
        .text()
        .await
        .map_err(|e| format!("读取 Bria 响应失败: {e}"))?;
    if !status.is_success() {
        return Err(api_error(status.as_u16(), &text));
    }
    let parsed: BriaResponse =
        serde_json::from_str(&text).map_err(|e| format!("解析 Bria 响应失败: {e}"))?;
    let url = parsed
        .result
        .and_then(|r| r.image_url)
        .ok_or_else(|| "Bria 未返回图片地址".to_string())?;

    let url = route(&url)?;
    stage("downloading");
    let mut image = crate::http::stream_client()
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载 Bria 结果失败: {}", e.without_url()))?;
    if !image.status().is_success() {
        return Err(format!("下载 Bria 结果失败（HTTP {}）", image.status()));
    }
    let mut header = Vec::with_capacity(24);
    while let Some(chunk) = image
        .chunk()
        .await
        .map_err(|e| format!("读取 Bria 结果失败: {}", e.without_url()))?
    {
        if header.len() < 24 {
            header.extend_from_slice(&chunk[..(24 - header.len()).min(chunk.len())]);
        }
        out.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    if !header.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        || header.len() < 24
        || header[16..20] == [0; 4]
        || header[20..24] == [0; 4]
    {
        return Err("Bria 未返回有效 PNG".into());
    }
    out.flush().await.map_err(|e| e.to_string())
}

/// 计算等比缩放系数：`max_edge`（0 = 不按边长限制）与 20MP 像素上限取更小者。
pub(super) fn target_scale(width: u32, height: u32, max_edge: u32) -> f64 {
    let pixels = width as u64 * height as u64;
    if pixels == 0 {
        return 1.0;
    }
    let mut scale = 1.0f64;
    if max_edge > 0 {
        let longest = width.max(height) as f64;
        if longest > max_edge as f64 {
            scale = max_edge as f64 / longest;
        }
    }
    if pixels as f64 * scale * scale > MAX_INPUT_PIXELS as f64 {
        scale = scale.min((MAX_INPUT_PIXELS as f64 / pixels as f64).sqrt());
    }
    scale
}
/// HTTP 错误 → 可读文案（提取 Bria 错误契约里的 details / message）。
fn api_error(status: u16, body: &str) -> String {
    let detail = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            let err = v.get("error")?;
            err.get("details")
                .and_then(|d| d.as_str())
                .or_else(|| err.get("message").and_then(|m| m.as_str()))
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(200).collect());

    let hint = match status {
        401 => "Token 无效或已失效",
        402 | 403 => "额度不足或无权使用该接口",
        406 | 413 => "图片过大",
        415 => "图片格式不受支持",
        429 => "请求过于频繁，请稍后再试",
        500..=599 => "Bria 服务暂时不可用",
        _ => "请求失败",
    };
    format!("Bria {hint}（HTTP {status}）：{detail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_uses_details_and_hint() {
        let body = r#"{"error":{"code":401,"message":"invalid_api_token","details":"Api token provided is invalid"},"request_id":"x"}"#;
        let msg = api_error(401, body);
        assert!(msg.contains("Token"));
        assert!(msg.contains("Api token provided is invalid"));
    }

    #[test]
    fn api_error_falls_back_to_body() {
        let msg = api_error(500, "upstream exploded");
        assert!(msg.contains("upstream exploded"));
        assert!(msg.contains("HTTP 500"));
    }
    #[test]
    fn target_scale_caps_long_edge() {
        let scale = target_scale(4032, 3024, 2048);
        assert!((scale - 2048.0 / 4032.0).abs() < 1e-9);
    }

    #[test]
    fn target_scale_keeps_small_images() {
        assert_eq!(target_scale(1024, 768, 2048), 1.0);
        assert_eq!(target_scale(4032, 3024, 0), 1.0);
    }

    #[test]
    fn target_scale_applies_pixel_cap_without_edge_limit() {
        let scale = target_scale(8000, 6000, 0);
        let pixels = 8000.0 * scale * 6000.0 * scale;
        assert!(pixels <= MAX_INPUT_PIXELS as f64 + 1.0);
        assert!(pixels > MAX_INPUT_PIXELS as f64 * 0.99);
    }
}
