use serde_json::Value;
use std::error::Error;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// mihomo controller 独立 HTTP 客户端（不经 http::client() 的 SSRF 防护——controller 固定
/// 127.0.0.1 本地回环，且 http::client 的重定向策略会拦截 localhost）。
///
/// pool_max_idle_per_host(0)：禁用空闲连接复用。mihomo 热重启后旧连接变 stale，
/// 复用会触发 "error sending request"（reqwest 不自动重试）。localhost 每次新建连接开销可忽略。
static CONTROLLER: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(0)
        .build()
        .expect("Failed to build mihomo controller client")
});

/// 测速探测 URL：HTTPS Cloudflare generate_204（cp.cloudflare.com）——全球 anycast CDN
/// 海外节点访问延迟最低最稳。**必须 HTTPS**：mihomo 自警告 HTTP 测速 URL 会被机场/ISP 劫持
/// （"some proxy providers hijacking test addresses and not being compatible with repeated
/// HEAD requests, using HTTP may result in failed tests"），致测速失败/数值偏高 3-4 倍。
/// **不用 gstatic**：gstatic.com 国内 DNS 污染到中国移动 IP（120.253.x.x），海外节点访问
/// 该污染 IP 跨海高延迟；cp.cloudflare.com 国内 DNS 解析得 Cloudflare 真实 IP（104.16.x.x）。
///
/// `pub(crate)`：subscription.rs 合并订阅时复用同一定义（单一真相），避免双份常量漂移。
pub(crate) const DELAY_TEST_URL: &str = "https://cp.cloudflare.com/generate_204";
const DELAY_TIMEOUT_MS: u64 = 5000;

/// GET /proxies → 完整代理树（含 selector/url-test 分组与各节点）。
pub async fn get_proxies(base: &str, secret: &str) -> Result<Value, String> {
    CONTROLLER
        .get(format!("{base}/proxies"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| format!("controller 请求失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("controller 响应错误: {e}"))?
        .json::<Value>()
        .await
        .map_err(|e| format!("解析 proxies 失败: {e}"))
}

/// PUT /proxies/{group} → 在 selector 分组中选择节点。
pub async fn select_proxy(base: &str, secret: &str, group: &str, name: &str) -> Result<(), String> {
    let g = urlencoding::encode(group);
    CONTROLLER
        .put(format!("{base}/proxies/{g}"))
        .bearer_auth(secret)
        .json(&serde_json::json!({ "name": name }))
        .send()
        .await
        .map_err(|e| format!("切换节点失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("切换节点错误: {e}"))?;
    Ok(())
}

/// GET /proxies/{name}/delay → 延迟测速，返回 ms（失败/超时返回 0）。
pub async fn test_delay(base: &str, secret: &str, name: &str) -> Result<u32, String> {
    let n = urlencoding::encode(name);
    let test_url = urlencoding::encode(DELAY_TEST_URL);
    let url = format!("{base}/proxies/{n}/delay?url={test_url}&timeout={DELAY_TIMEOUT_MS}");
    let resp = CONTROLLER
        .get(&url)
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| format!("测速请求失败: {e}"))?;
    if !resp.status().is_success() {
        return Ok(0);
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|e| format!("解析测速响应失败: {e}"))?;
    Ok(v.get("delay")
        .and_then(|d| d.as_u64())
        .map(|d| d as u32)
        .unwrap_or(0))
}

/// GET /configs → 当前运行配置快照（含 tun.enable）。
pub async fn get_configs(base: &str, secret: &str) -> Result<Value, String> {
    CONTROLLER
        .get(format!("{base}/configs"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| format!("controller 请求失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("controller 响应错误: {e}"))?
        .json::<Value>()
        .await
        .map_err(|e| format!("解析 configs 失败: {e}"))
}

/// PATCH /configs → 切换规则模式（rule | global | direct）。
pub async fn set_mode(base: &str, secret: &str, mode: &str) -> Result<(), String> {
    CONTROLLER
        .patch(format!("{base}/configs"))
        .bearer_auth(secret)
        .json(&serde_json::json!({ "mode": mode }))
        .send()
        .await
        .map_err(|e| format!("切换模式失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("切换模式错误: {e}"))?;
    Ok(())
}

/// 请求已发出但没有收到答复时，不能断言核心仍在用原配置。
#[derive(Debug)]
pub(super) struct ReloadError {
    pub message: String,
    pub uncertain: bool,
}

/// PUT /configs {path} → 从磁盘 config.yaml 热重载（用于 root 运行时切换 tun，免重启免提权）。
///
/// **重试**（attempts > 1）：install 路径中 mihomo 刚 bootstrap，providers/geo 初始化期间首次
/// 连接可能瞬时失败（controller 已 bind 但处理抖动）。短间隔重试自愈，避免用户看到"重载配置失败"。
/// localhost 每次新建连接（pool_max_idle_per_host(0)），重试无 stale 连接复用风险。
/// HTTP 错误码（如 400）不重试——是 config 内容问题，重试无意义。
/// **超时**：install 路径传 10s + 3 次重试；stop 路径传 3s 单发，controller 卡死时不阻塞用户关闭。
pub async fn reload_config(
    base: &str,
    secret: &str,
    config_path: &str,
    timeout: Duration,
    attempts: u32,
) -> Result<(), ReloadError> {
    let url = format!("{base}/configs");
    let body = serde_json::json!({ "path": config_path });
    let mut last_err: Option<reqwest::Error> = None;
    let mut uncertain = false;
    for attempt in 0..attempts {
        match CONTROLLER
            .put(&url)
            .timeout(timeout)
            .bearer_auth(secret)
            .json(&body)
            .send()
            .await
        {
            Ok(resp) if resp.status().is_success() => return Ok(()),
            Ok(resp) => {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(ReloadError {
                    message: format!("重载配置错误: {status} {text}"),
                    uncertain,
                });
            }
            Err(e) => {
                uncertain |= !e.is_connect();
                last_err = Some(e);
                if attempt + 1 < attempts {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                }
            }
        }
    }
    // 重试耗尽：保留 source + 分类，定位一次到位（连接失败 vs 超时）
    let e = last_err.unwrap();
    let mut msg = format!("重载配置失败: {e}");
    if let Some(src) = e.source() {
        msg += &format!("（{src}）");
    }
    if e.is_connect() {
        msg += " [连接失败]";
    } else if e.is_timeout() {
        msg += " [超时]";
    }
    Err(ReloadError {
        message: msg,
        uncertain,
    })
}

/// GET /version 验证 secret 是否匹配运行中的 mihomo（true=200 匹配，false=401 不匹配）。
/// 连接失败（进程未就绪/已退出）返回 Err——调用方据此决定不清理（无法判定可控性）。
pub async fn check_auth(base: &str, secret: &str) -> Result<bool, String> {
    let resp = CONTROLLER
        .get(format!("{base}/version"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| format!("controller 请求失败: {e}"))?;
    Ok(resp.status().is_success())
}

/// GET /rules → 分流规则列表（{ rules: [{ type, payload, proxy }] }）。
pub async fn get_rules(base: &str, secret: &str) -> Result<Value, String> {
    CONTROLLER
        .get(format!("{base}/rules"))
        .bearer_auth(secret)
        .send()
        .await
        .map_err(|e| format!("controller 请求失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("controller 响应错误: {e}"))?
        .json::<Value>()
        .await
        .map_err(|e| format!("解析 rules 失败: {e}"))
}

/// 轮询 GET /version 直到 controller 就绪或超时。
/// mihomo spawn 后需加载 geo/初始化，controller bind 有延迟；不等待会导致前端首查连接被拒。
///
/// **401 立即失败**：controller 返回 401 = 端口被另一个 mihomo 占着、secret 不匹配。轮询无意义
/// （secret 不会变），立即失败避免白等整个 timeout——第三方工具（Clash Verge 等）占了同端口
/// 或用户自定义端口撞车时，不匹配的实例会持续收到 401，旧实现傻等 12s 才超时。
pub async fn wait_ready(base: &str, secret: &str, timeout_ms: u64) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        match CONTROLLER
            .get(format!("{base}/version"))
            .bearer_auth(secret)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => return Ok(()),
            Ok(r) if r.status().as_u16() == 401 => {
                return Err("controller secret 不匹配（端口被另一个代理核心占用）".to_string());
            }
            _ => {}
        }
        if Instant::now() >= deadline {
            return Err(
                "mihomo controller 启动超时，请检查端口是否被占用或核心是否崩溃".to_string(),
            );
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}
