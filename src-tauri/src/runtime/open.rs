//! 外部链接打开（框架命令）。
//!
//! 前端打开的 URL（markdown 外链 / 设置页官网 / 网络搜索）统一走这里，与 app 启动
//! 共用 `platform::process::open_path()`：`open` 会把启动器自身环境透传给被打开的
//! 应用（浏览器 / URL handler），清空后才不会把启动器继承的 shell / agent 变量带出去
//! （见 AGENTS.md「应用启动静默失败」决策记录）。

use crate::platform::process::open_path;

/// 允许交给 LaunchServices 的 scheme：仅对外的浏览器 / 邮件协议。
/// 前端来源是 markdown 链接与固定网址，`file:` 等本地协议一律拒绝（防诱导打开本地文件）。
const ALLOWED_SCHEMES: &[&str] = &["http", "https", "mailto"];

/// 取 URL scheme（RFC 3986：字母开头，后接字母 / 数字 / `+-.`）。
fn scheme_of(url: &str) -> Option<&str> {
    let (scheme, _) = url.split_once(':')?;
    let mut chars = scheme.chars();
    if !chars.next()?.is_ascii_alphabetic() {
        return None;
    }
    chars
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        .then_some(scheme)
}

/// 打开前端传入的外部 URL；白名单之外的 scheme 直接拒绝。
#[tauri::command]
pub async fn open_external(url: String) -> Result<(), String> {
    let url = url.trim();
    let Some(scheme) = scheme_of(url) else {
        return Err(format!("Invalid URL: {url}"));
    };
    if !ALLOWED_SCHEMES
        .iter()
        .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
    {
        return Err(format!("Scheme not allowed: {scheme}"));
    }
    let target = url.to_string();
    tokio::task::spawn_blocking(move || open_path(&target))
        .await
        .map_err(|e| format!("open task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3986_schemes() {
        assert_eq!(scheme_of("https://a.b/c"), Some("https"));
        assert_eq!(scheme_of("mailto:x@y.z"), Some("mailto"));
        assert_eq!(scheme_of("file:///etc/passwd"), Some("file"));
        assert_eq!(scheme_of("/Users/a/b"), None);
        assert_eq!(scheme_of("1http://x"), None);
        assert_eq!(scheme_of("ht tp://x"), None);
    }

    #[tokio::test]
    async fn rejects_disallowed_scheme_without_launching() {
        // 拒绝发生在 spawn 之前，测试不触碰 LaunchServices
        assert!(open_external("file:///etc/passwd".to_string())
            .await
            .is_err());
        assert!(open_external(
            "x-apple.systempreferences:com.apple.preference.security".to_string()
        )
        .await
        .is_err());
        assert!(open_external("not a url".to_string()).await.is_err());
        assert!(open_external(String::new()).await.is_err());
    }

    #[test]
    fn whitelist_is_case_insensitive() {
        for scheme in ["http", "HTTPS", "MailTo"] {
            assert!(
                ALLOWED_SCHEMES
                    .iter()
                    .any(|allowed| scheme.eq_ignore_ascii_case(allowed)),
                "{scheme}"
            );
        }
    }
}
