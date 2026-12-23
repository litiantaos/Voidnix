use reqwest::{Client, Url};
use std::net::IpAddr;
use std::sync::LazyLock;
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
const READ_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_REDIRECTS: usize = 3;

fn build_client(request_timeout: Option<Duration>) -> Client {
    let mut builder = Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        // 本机模型只允许显式配置。重定向逐跳按公网规则复核。
        .redirect(reqwest::redirect::Policy::custom(
            |attempt| match check_redirect(attempt.previous(), attempt.url()) {
                Ok(()) => attempt.follow(),
                Err(reason) => attempt.error(reason),
            },
        ))
        .pool_max_idle_per_host(3);
    if let Some(t) = request_timeout {
        builder = builder.timeout(t);
    }
    builder.build().expect("Failed to build HTTP client")
}

static HTTP_CLIENT: LazyLock<Client> = LazyLock::new(|| build_client(Some(READ_TIMEOUT)));

static STREAM_CLIENT: LazyLock<Client> = LazyLock::new(|| build_client(None));

pub fn client() -> &'static Client {
    &HTTP_CLIENT
}

/// 模型流式响应和大文件下载共用，只限制两次读取之间的等待时间。
pub fn stream_client() -> &'static Client {
    &STREAM_CLIENT
}

/// 每次新建独立的流式 client（无整体超时、不复用全局连接池与旧的系统代理快照）。
/// 用于大文件按需下载等低频场景，确保中途开启/切换系统代理后重试能立即生效。
pub fn fresh_stream_client() -> Client {
    build_client(None)
}

/// 保留对带内网地址前缀域名的限制。这里只检查 URL，不进行 DNS 查询。
const BLOCKED_HOST_PREFIXES: &[&str] = &[
    "127.", "10.", "192.168.", "172.16.", "172.17.", "172.18.", "172.19.", "172.20.", "172.21.",
    "172.22.", "172.23.", "172.24.", "172.25.", "172.26.", "172.27.", "172.28.", "172.29.",
    "172.30.", "172.31.", "169.254.",
];

pub(crate) enum SpecialIp {
    Loopback,
    Unspecified,
    Multicast,
    Private,
    LinkLocal,
    Reserved,
}

pub(crate) fn special_ip(ip: IpAddr) -> Option<SpecialIp> {
    use SpecialIp::*;
    Some(match ip.to_canonical() {
        ip if ip.is_loopback() => Loopback,
        ip if ip.is_unspecified() => Unspecified,
        ip if ip.is_multicast() => Multicast,
        IpAddr::V4(ip) if ip.is_private() => Private,
        IpAddr::V6(ip) if ip.is_unique_local() => Private,
        IpAddr::V4(ip) if ip.is_link_local() => LinkLocal,
        IpAddr::V6(ip) if ip.is_unicast_link_local() => LinkLocal,
        IpAddr::V4(ip) if ip.is_broadcast() || ip.is_documentation() => Reserved,
        IpAddr::V6(ip) if ip.segments()[..2] == [0x2001, 0xdb8] => Reserved,
        _ => return None,
    })
}

enum Target {
    Public,
    Model,
}

impl Target {
    fn parse(&self, raw: &str) -> Result<Url, String> {
        let raw = raw.trim();
        // Url 会补齐缺失的斜线、抹去空凭据。这里要求输入是完整的绝对地址。
        let invalid = match self {
            Self::Public => "Invalid URL.",
            Self::Model => "Invalid endpoint URL.",
        };
        let mut url = Url::parse(raw).map_err(|_| invalid)?;
        let rest = raw
            .get(url.scheme().len()..)
            .and_then(|s| s.strip_prefix("://"))
            .ok_or(invalid)?;
        if rest.starts_with(['/', '\\', '@']) || rest.starts_with(":@") {
            return Err(invalid.into());
        }
        self.check(&url)?;
        url.set_fragment(None);
        Ok(url)
    }

    fn check(&self, url: &Url) -> Result<(), String> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!(
                "Unsupported scheme '{}' (only http/https)",
                url.scheme()
            ));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(match self {
                Self::Public => "URL must not contain credentials.",
                Self::Model => "Endpoint URL must not contain credentials.",
            }
            .into());
        }
        // reqwest 已将 IDN、缩写及不同进制的 IP 规范化，校验与发送使用同一个 Url。
        let host = url
            .host_str()
            .ok_or("Missing host.")?
            .trim_matches(['[', ']']);
        let host = host.trim_end_matches('.');
        let ip = host.parse::<IpAddr>().ok();
        let local =
            host == "localhost" || ip.is_some_and(|ip| ip.is_loopback() || ip.is_unspecified());
        if matches!(self, Self::Model) {
            if local {
                return Ok(());
            }
            if url.scheme() != "https" {
                return Err("HTTP is not allowed for remote endpoints. Use HTTPS or localhost for development.".into());
            }
        }
        let blocked = local
            || match ip {
                Some(ip) => special_ip(ip).is_some(),
                None => {
                    matches!(
                        host,
                        "" | "metadata.google.internal" | "metadata.tencentyun.com"
                    ) || BLOCKED_HOST_PREFIXES
                        .iter()
                        .any(|prefix| host.starts_with(prefix))
                }
            };
        if blocked {
            return Err(match self {
                Self::Public => format!("Blocked host for security: '{host}'"),
                Self::Model => {
                    format!("Private/internal network endpoints are not allowed: '{host}'.")
                }
            });
        }
        Ok(())
    }
}

fn check_redirect(previous: &[Url], next: &Url) -> Result<(), String> {
    Target::Public.check(next)?;
    if previous.len() >= MAX_REDIRECTS {
        return Err("too many redirects".into());
    }
    if next.scheme() == "http" && previous.last().is_some_and(|from| from.scheme() == "https") {
        return Err("HTTPS redirect cannot downgrade to HTTP".into());
    }
    Ok(())
}

pub fn validate_url(raw: &str) -> Result<Url, String> {
    Target::Public.parse(raw)
}

pub fn validate_endpoint_url(raw: &str) -> Result<Url, String> {
    Target::Model.parse(raw)
}

/// 通用文本请求，发出前和重定向后分别验证地址。
#[cfg(not(feature = "fixtures"))]
pub async fn get_text(url: String) -> Result<String, String> {
    const BROWSER_UA: &str =
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
    HTTP_CLIENT
        .get(validate_url(&url)?)
        .header(reqwest::header::USER_AGENT, BROWSER_UA)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_preserve_https_and_public_scope() {
        let http = Url::parse("http://example.com/").unwrap();
        let https = Url::parse("https://example.com/").unwrap();
        let local = Url::parse("https://127.0.0.1/").unwrap();
        assert!(check_redirect(std::slice::from_ref(&http), &https).is_ok());
        assert!(check_redirect(std::slice::from_ref(&https), &https).is_ok());
        assert!(check_redirect(std::slice::from_ref(&https), &local).is_err());
        assert!(check_redirect(&[http.clone(), https.clone()], &http).is_err());
        assert!(check_redirect(&vec![https.clone(); MAX_REDIRECTS], &https).is_err());
    }

    fn assert_parts(raw: &str, scheme: &str, host: &str) {
        let url = Url::parse(raw).unwrap();
        assert_eq!(url.scheme(), scheme);
        let parsed = url.host_str().unwrap().trim_matches(['[', ']']);
        match host.parse::<IpAddr>() {
            Ok(ip) => assert_eq!(parsed.parse::<IpAddr>().unwrap(), ip),
            Err(_) => assert_eq!(parsed, host),
        }
    }

    #[test]
    fn parse_scheme_host_basic() {
        assert_parts("https://api.example.com/v1", "https", "api.example.com");
        assert_parts("http://localhost:8080", "http", "localhost");
        assert_parts("ftp://x.com", "ftp", "x.com");
        assert!(Url::parse("not-a-url").is_err());
    }

    #[test]
    fn parse_scheme_host_ipv6() {
        assert_parts("http://[::1]:8080/", "http", "::1");
        assert_parts("http://[fe80::1]/", "http", "fe80::1");
        assert_parts("http://[fc00::1]/", "http", "fc00::1");
        assert_parts("http://[::ffff:127.0.0.1]/", "http", "::ffff:127.0.0.1");
    }

    fn is_blocked_host(host: &str) -> bool {
        let raw = if host.contains(':') && !host.starts_with('[') {
            format!("https://[{host}]")
        } else {
            format!("https://{host}")
        };
        validate_url(&raw).is_err()
    }

    #[test]
    fn blocked_hosts_detected() {
        assert!(is_blocked_host("192.168.1.1"));
        assert!(is_blocked_host("10.0.0.5"));
        assert!(is_blocked_host("169.254.169.254"));
        assert!(is_blocked_host("metadata.google.internal"));
        assert!(is_blocked_host("localhost"));
        assert!(!is_blocked_host("api.example.com"));
    }

    #[test]
    fn ipv6_loopback_and_private_blocked() {
        assert!(is_blocked_host("::1"));
        assert!(is_blocked_host("[::1]"));
        assert!(is_blocked_host("fe80::1"));
        assert!(is_blocked_host("fc00::1"));
        assert!(is_blocked_host("fd00::1"));
        assert!(is_blocked_host("::ffff:127.0.0.1"));
    }

    #[test]
    fn integer_encoded_ipv4_blocked() {
        for host in [
            "2130706433",
            "0x7f000001",
            "017700000001",
            "0",
            "127.1",
            "0177.0.0.1",
        ] {
            assert!(is_blocked_host(host), "{host}");
        }
    }

    #[test]
    fn legitimate_hosts_not_false_positive() {
        // 历史 `fc`/`fd` 前缀误杀已消除
        assert!(!is_blocked_host("fda.gov"));
        assert!(!is_blocked_host("fc.google.com"));
        assert!(!is_blocked_host("fdroid.org"));
        assert!(!is_blocked_host("api.example.com"));
    }

    #[test]
    fn validation_uses_the_host_seen_by_the_http_client() {
        let url = validate_url(" https://例子.测试:443/图%2F片?q=a@localhost#ignore ").unwrap();
        assert_eq!(url.host_str(), Some("xn--fsqu00a.xn--0zwm56d"));
        assert_eq!(url.port(), None);
        assert_eq!(url.path(), "/%E5%9B%BE%2F%E7%89%87");
        assert_eq!(url.query(), Some("q=a@localhost"));
        assert_eq!(url.fragment(), None);
        for raw in [
            "https://127.0.0.1?q=a@example.com",
            "https://localhost./@example.com",
            "https://metadata.google.internal./?q=@example.com",
            "https://[::ffff:192.168.1.2]/",
            "https://user@example.com",
            "https://@example.com",
            "https://:password@example.com",
            "https://example.com:99999/",
            "https:example.com?url=https://example.org",
            "https:///example.com",
        ] {
            assert!(validate_url(raw).is_err(), "{raw}");
        }
        for raw in [
            "http://localhost:8080",
            "http://[::1]:80/",
            "http://127.0.0.1:9988/v1",
        ] {
            assert!(validate_endpoint_url(raw).is_ok());
            let url = Url::parse(raw).unwrap();
            assert!(Target::Public.check(&url).is_err());
        }
        assert!(validate_endpoint_url("https://[::ffff:127.0.0.1]/").is_err());
        assert!(validate_endpoint_url("http://remote.example?q=@localhost").is_err());
    }

    #[test]
    fn validate_url_rejects_private() {
        assert!(validate_url("https://192.168.1.1").is_err());
        assert!(validate_url("https://169.254.169.254/latest").is_err());
        assert!(validate_url("ftp://example.com").is_err());
        assert!(validate_url("https://user:pass@example.com").is_err());
        // IPv6 私网 / loopback
        assert!(validate_url("http://[::1]/").is_err());
        assert!(validate_url("http://[fe80::1]/").is_err());
        assert!(validate_url("http://[fc00::1]/").is_err());
        // 整数编码
        assert!(validate_url("http://2130706433/").is_err());
        assert!(validate_url("http://0x7f000001/").is_err());
        // 合法
        assert!(validate_url("https://api.example.com/v1").is_ok());
        assert!(validate_url("http://api.example.com").is_ok());
        // 历史误杀修复
        assert!(validate_url("https://fda.gov").is_ok());
    }
}
