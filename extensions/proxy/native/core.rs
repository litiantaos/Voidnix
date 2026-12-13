use crate::runtime::storage::ext_data_dir;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::LazyLock;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

/// mihomo（Clash.Meta）核心版本与 darwin asset sha256（.gz，来自 release digest）。
/// 运行时按需下载，不编译期嵌入（避免二进制膨胀 + 可热更新）。
/// 常量仅作 GitHub API 不可达时的 fallback；正常路径走 fetch_latest_asset 拿最新版本。
const MIHOMO_VERSION: &str = "v1.19.34";
const SHA256_ARM64: &str = "1a7a20eca63fbbaec90137717465bfde488d0db2a3a79b8fadebf9b2545b6e4c";
const SHA256_AMD64: &str = "089b033be801ff365b6558851115238b443b237433aa0841bc3fa41ad75a3927";
const RELEASE_BASE: &str = "https://github.com/MetaCubeX/mihomo/releases/download";
/// 国内镜像前缀（GitHub 直连慢/不稳），镜像仅代理转发，sha256 校验保证内容一致。
pub(crate) const MIRROR_PREFIX: &str = "https://gh-proxy.com/";
/// Geo 数据库 release 基址（geoip.metadb / geosite.dat / geoip.dat）。
pub(crate) const GEO_RELEASE_BASE: &str =
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest";
/// GitHub API latest release 端点（不经镜像：gh-proxy 仅代理 release 下载，不转发 API）。
const LATEST_API: &str = "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest";

/// 核心下载进行中标记（全局，ensure_bin 期间置 true，供 status 查询）。
static DOWNLOADING: AtomicBool = AtomicBool::new(false);

/// 下载串行化锁（配合 ensure_bin double-check，防并发下载损坏 .gz）。
static DOWNLOAD_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

/// 当前核心下载的取消令牌（下载进行中有效，cancel_download 触发中断）。
static DOWNLOAD_CANCEL: LazyLock<std::sync::Mutex<Option<CancellationToken>>> =
    LazyLock::new(|| std::sync::Mutex::new(None));

/// 取消当前正在进行的核心下载（幂等，无下载进行中时为空操作）。
pub fn cancel_download() {
    if let Ok(guard) = DOWNLOAD_CANCEL.lock() {
        if let Some(token) = guard.as_ref() {
            token.cancel();
        }
    }
}

/// mihomo -v 版本号提取正则（LazyLock 避免每次 core_version 回退重编译）。
static VERSION_RE: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"v\d+\.\d+\.\d+").expect("invalid version regex"));

/// 核心状态（供前端列表「核心」项展示版本号/下载状态）。
/// camelCase：前端按 camelCase 读取（daemonInstalled），serde 默认 snake_case 会静默失配。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoreStatus {
    pub downloaded: bool,
    pub version: String,
    pub downloading: bool,
    /// LaunchDaemon 是否已安装（首次启用 TUN 的确认判据）。
    pub daemon_installed: bool,
}

/// mihomo release asset：版本号 + 直连/镜像双 URL + sha256（纯 hex）。
/// 由 fetch_latest_asset 从 GitHub API 解析，或 fallback_asset 用常量拼装。
pub(crate) struct CoreAsset {
    pub version: String,
    pub direct_url: String,
    pub mirror_url: String,
    pub sha256: String,
}

/// 更新检查结果：current 为空（未下载/版本未知）时强制 has_update=false。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub has_update: bool,
    pub current: String,
    pub latest: String,
}

/// 启动 mihomo 所需的运行参数（前端 config 传入，启动时缓存以支持热重启）。
#[derive(Clone)]
pub struct RunParams {
    pub mixed_port: u16,
    pub controller_port: u16,
    pub secret: String,
    pub mode: String,
    /// 当前激活订阅 id：build_run_config 仅合并 `subs/<id>.yaml`。空 = 无激活订阅。
    /// 经显式命令传入（非读 config.json）规避前端持久化 300ms 防抖窗口内的竞态。
    pub active_sub_id: String,
    /// 是否含 tun 段：active config（用户开启）= true，idle config（关闭直通）= false。
    /// 统一 TUN 模式后不再暴露为用户开关，仅作 active/idle 内部标记。
    pub tun: bool,
}

/// 变体默认端口 (mixed, controller)：dev 7891/9091，prod 7890/9090。
pub(crate) fn variant_ports(is_dev: bool) -> (u16, u16) {
    if is_dev {
        (7891, 9091)
    } else {
        (7890, 9090)
    }
}

/// 把「对端变体默认端口」修正为 `is_dev` 变体的默认端口；用户自定义端口不动。
/// 本端归一化（`correct_variant_ports`）与对端凭证读取（sibling 让渡）共用。
pub(crate) fn correct_ports_toward(mixed_port: &mut u16, controller_port: &mut u16, is_dev: bool) {
    let (this_m, this_c) = variant_ports(is_dev);
    let (other_m, other_c) = variant_ports(!is_dev);
    if *mixed_port == other_m {
        *mixed_port = this_m;
    }
    if *controller_port == other_c {
        *controller_port = this_c;
    }
}

/// dev/prod 端口变体归一化（命令入口 + config.json 直读处的权威修正，本端视角）。
///
/// config.json 可能残留对端变体默认端口（历史污染 / 手动复制 / backfill 竞态），
/// 导致 mihomo 绑定错误端口与其他实例冲突。`cfg!(debug_assertions)` 与 Tauri
/// bundle identifier 一致（debug 构建自动追加 `.dev`），是 dev/prod 变体判定的
/// 权威源——前端 `import.meta.env.DEV` 与 Rust `cfg!` 在 Tauri 工作流中始终配对
/// （`tauri dev` = debug+Vite dev，`tauri build` = release+Vite build）。
///
/// 仅修正「对端默认端口」→「本端默认端口」；用户自定义端口不动。
pub(crate) fn correct_variant_ports(mixed_port: &mut u16, controller_port: &mut u16) {
    correct_ports_toward(mixed_port, controller_port, cfg!(debug_assertions));
}

/// mihomo binary 写盘路径（app_data_dir/extensions/proxy/mihomo）。
fn bin_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(ext_data_dir(app, "proxy")?.join("mihomo"))
}

/// mihomo 运行配置路径（app_data_dir/extensions/proxy/config.yaml）。
pub(crate) fn run_config_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(ext_data_dir(app, "proxy")?.join("config.yaml"))
}

/// active config 独立文件（含 TUN 段）。mihomo 启动只读 config.yaml（idle），
/// active 仅经 PUT /configs 热重载加载——避免 active config 残留 config.yaml 致
/// mihomo 崩溃后 launchd 重启循环加载 active 再崩溃（TUN 冲突/创建失败时）。
pub(crate) fn active_config_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(ext_data_dir(app, "proxy")?.join("config-active.yaml"))
}

/// 确保 mihomo binary 就绪：已存在则直接复用，否则下载。
///
/// 不做版本强校验——避免「binary 已在但因 version 文件缺失/不匹配而强制重下」导致的网络卡死。
/// 升级 mihomo：用户手动删除 mihomo 文件触发重下（或后续加「更新核心」入口）。
/// 并发守卫：多调用方（双击下载/开代理 spawn）同时触发时串行化，仅一个真正下载，其余
/// double-check 复用——防多流并发写同一 .gz 致 sha256 校验失败、binary 无法产出。
pub async fn ensure_bin(app: &AppHandle) -> Result<PathBuf, String> {
    let bin = bin_path(app)?;
    if bin.exists() {
        return Ok(bin);
    }
    let _guard = DOWNLOAD_LOCK.lock().await;
    if bin.exists() {
        return Ok(bin); // double-check：抢锁期间已被前一个下载者写好
    }
    download_core_async(app, false).await?;
    Ok(bin)
}

/// 下载最新版核心到临时文件并原子替换现有 binary（不断代理、失败不破坏旧核心）。
/// `prefer_direct`：代理开启时直连 GitHub 优先（镜像兜底），关闭时镜像优先（直连兜底）。
pub async fn update_bin(app: &AppHandle, prefer_direct: bool) -> Result<PathBuf, String> {
    let bin = bin_path(app)?;
    let _guard = DOWNLOAD_LOCK.lock().await;
    download_core_async(app, prefer_direct).await?;
    Ok(bin)
}

/// 确保 Geo 数据库文件就绪（geoip.metadb + geosite.dat）。
///
/// mihomo 加载含 GEOIP/GEOSITE 规则的 config 时需这些文件。缺失时 mihomo 同步下载
/// （直连 GitHub 在国内不可达 → EOF → config 加载失败/控制器不启动 → 开代理超时）。
/// 通过 gh-proxy 镜像预下载，已存在则跳过。下载失败不阻塞（mihomo 可用 geox-url 自行重试）。
pub async fn ensure_geo_files(app: &AppHandle) -> Result<(), String> {
    let dir = ext_data_dir(app, "proxy")?;
    for name in ["geoip.metadb", "geosite.dat"] {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let url = format!("{MIRROR_PREFIX}{GEO_RELEASE_BASE}/{name}");
        if let Err(e) = download_file(&url, &path).await {
            eprintln!("[proxy] geo 数据库 {name} 预下载失败（mihomo 将经 geox-url 自行重试）: {e}");
        }
    }
    Ok(())
}

/// 通用文件下载（stream_client 无整体超时，适合大文件）。
async fn download_file(url: &str, dest: &Path) -> Result<(), String> {
    let resp = crate::http::stream_client()
        .get(url)
        .send()
        .await
        .map_err(|e| format!("下载请求失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("下载响应错误: {e}"))?;
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("下载读取失败: {e}"))?;
    if bytes.is_empty() {
        return Err("下载内容为空".into());
    }
    std::fs::write(dest, &bytes).map_err(|e| e.to_string())
}

/// 查询核心状态：下载中 / 已下载（含版本号）/ 未下载。
/// 版本优先读 mihomo.version 缓存，缺失则跑 `mihomo -v` 解析并回写缓存。
pub fn core_status(app: &AppHandle) -> CoreStatus {
    let daemon_installed = super::tun::plist_installed(app);
    let downloading = DOWNLOADING.load(Ordering::Relaxed);
    let bin = match bin_path(app) {
        Ok(b) if b.exists() => b,
        _ => {
            return CoreStatus {
                downloaded: false,
                version: String::new(),
                downloading,
                daemon_installed,
            };
        }
    };
    let version = core_version(app, &bin).unwrap_or_default();
    CoreStatus {
        downloaded: true,
        version,
        downloading,
        daemon_installed,
    }
}

fn core_version(app: &AppHandle, bin: &Path) -> Option<String> {
    let dir = ext_data_dir(app, "proxy").ok()?;
    let vf = dir.join("mihomo.version");
    if let Ok(v) = std::fs::read_to_string(&vf) {
        let v = v.trim();
        if !v.is_empty() {
            return Some(v.to_string());
        }
    }
    // fallback：跑 mihomo -v，正则提取版本号
    let out = Command::new(bin).arg("-v").output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let m = VERSION_RE.find(&s)?;
    let v = m.as_str().to_string();
    let _ = std::fs::write(&vf, &v); // 缓存，避免重复跑 mihomo -v
    Some(v)
}

/// mihomo asset 架构名（arm64 / amd64）。
fn mihomo_arch_slug() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    }
}

/// 从 GitHub API 拉取 latest release，匹配当前架构 asset 元数据。
/// 一次调用同时拿到 version（tag_name）+ download URL + sha256（asset.digest）。
/// 失败由调用方决定是否回退常量。gh-proxy 不转发 API，此处直连 api.github.com。
pub(crate) async fn fetch_latest_asset() -> Result<CoreAsset, String> {
    let arch = mihomo_arch_slug();
    let resp = crate::http::fresh_stream_client()
        .get(LATEST_API)
        .header("User-Agent", "Voidnix")
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .map_err(|e| format!("拉取最新版本失败: {e}"))?
        .error_for_status()
        .map_err(|e| format!("拉取最新版本响应错误: {e}"))?;
    let v: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("解析 release JSON 失败: {e}"))?;
    let version = v
        .get("tag_name")
        .and_then(|t| t.as_str())
        .ok_or("release 缺 tag_name")?
        .to_string();
    // 精确串等匹配，排除 go120/go122/go124 等变体 asset
    let expected = format!("mihomo-darwin-{arch}-{version}.gz");
    let asset = v
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(expected.as_str()))
        })
        .ok_or_else(|| format!("release 未找到 {expected}"))?;
    let dl = asset
        .get("browser_download_url")
        .and_then(|u| u.as_str())
        .ok_or("asset 缺 browser_download_url")?;
    let digest = asset
        .get("digest")
        .and_then(|d| d.as_str())
        .ok_or("asset 缺 digest")?;
    let sha256 = digest.strip_prefix("sha256:").unwrap_or(digest).to_string();
    Ok(CoreAsset {
        version,
        direct_url: dl.to_string(),
        mirror_url: format!("{MIRROR_PREFIX}{dl}"),
        sha256,
    })
}

/// GitHub API 不可达时的 fallback：用常量版本 + sha256 拼 URL（与原硬编码逻辑等价）。
fn fallback_asset() -> CoreAsset {
    let arch = mihomo_arch_slug();
    let sha = if arch == "arm64" {
        SHA256_ARM64
    } else {
        SHA256_AMD64
    };
    let direct_url =
        format!("{RELEASE_BASE}/{MIHOMO_VERSION}/mihomo-darwin-{arch}-{MIHOMO_VERSION}.gz");
    CoreAsset {
        version: MIHOMO_VERSION.to_string(),
        mirror_url: format!("{MIRROR_PREFIX}{direct_url}"),
        direct_url,
        sha256: sha.to_string(),
    }
}

/// 检查更新：拉 latest 版本号 → 比对本地版本。API 不可达时静默降级（has_update=false）。
pub async fn check_update(app: &AppHandle) -> UpdateInfo {
    let latest = match fetch_latest_asset().await {
        Ok(a) => a.version,
        Err(e) => {
            eprintln!("[proxy] 检查更新失败: {e}");
            return UpdateInfo {
                has_update: false,
                current: String::new(),
                latest: String::new(),
            };
        }
    };
    let current = core_status(app).version;
    UpdateInfo {
        has_update: !current.is_empty() && current != latest,
        current,
        latest,
    }
}

/// 下载 mihomo：经 runtime::binary_fetch 流式拉取到临时文件 → sha256 → gunzip → chmod →
/// 原子 rename 覆盖目标 binary，成功后写 version 缓存 + emit ready。
/// 失败仅清理临时文件，不破坏现有 binary；进度事件 payload = FetchProgress。
async fn download_core_async(app: &AppHandle, prefer_direct: bool) -> Result<(), String> {
    let cancel = CancellationToken::new();
    if let Ok(mut guard) = DOWNLOAD_CANCEL.lock() {
        *guard = Some(cancel.clone());
    }
    DOWNLOADING.store(true, Ordering::Relaxed);

    let result = async {
        let asset = tokio::select! {
            _ = cancel.cancelled() => return Err(crate::runtime::binary_fetch::CANCELLED_ERR.into()),
            r = fetch_latest_asset() => r.unwrap_or_else(|e| {
                eprintln!("[proxy] 拉取最新版本失败，回退常量版本: {e}");
                fallback_asset()
            }),
        };
        let dir = ext_data_dir(app, "proxy")?;
        let gz = dir.join("mihomo.new.gz");
        let staging = dir.join("mihomo.new");
        let bin = dir.join("mihomo");
        let urls = if prefer_direct {
            vec![asset.direct_url, asset.mirror_url]
        } else {
            vec![asset.mirror_url, asset.direct_url]
        };

        crate::runtime::binary_fetch::fetch(
            app,
            crate::runtime::binary_fetch::BinaryFetch {
                urls,
                gz_path: &gz,
                bin_path: &staging,
                expected_sha256: &asset.sha256,
                progress_event: "proxy-core-progress",
                progress_base: 0,
                cancel: Some(&cancel),
            },
        )
        .await?;

        // 原子覆盖目标 binary（POSIX 允许覆盖正在运行的二进制，旧进程继续映射旧 inode）
        if let Err(e) = std::fs::rename(&staging, &bin) {
            let _ = std::fs::remove_file(&staging);
            return Err(format!("替换核心文件失败: {e}"));
        }

        // version 缓存 + ready 信号（binary_fetch 只管下载/校验/解压/chmod）
        std::fs::write(bin.parent().unwrap().join("mihomo.version"), &asset.version)
            .map_err(|e| e.to_string())?;
        let _ = app.emit("proxy-core-ready", ());
        Ok(())
    }
    .await;

    if let Ok(mut guard) = DOWNLOAD_CANCEL.lock() {
        *guard = None;
    }
    DOWNLOADING.store(false, Ordering::Relaxed);
    result
}

/// 完全卸载清理：删除全部核心运行文件（binary/版本/geo/日志/启动配置/临时 plist/cache）。
/// cache.db：mihomo 选择器与 fake-ip 映射缓存（root 进程创建，含解析域名历史），不随卸载
/// 残留。保留 config.json 与 subs/（用户数据：订阅与端口偏好，重装无需重配）。
pub(crate) fn remove_runtime_files(app: &AppHandle) -> Result<(), String> {
    let dir = ext_data_dir(app, "proxy")?;
    for name in [
        "mihomo",
        "mihomo.new",
        "mihomo.new.gz",
        "mihomo.version",
        "geoip.metadb",
        "geosite.dat",
        "mihomo.log",
        "mihomo-daemon.plist",
        "config.yaml",
        "config-active.yaml",
        "cache.db",
    ] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correct_variant_ports_fixes_mismatched_defaults() {
        // 模拟对端变体默认端口（当前变体由 cfg!(debug_assertions) 决定）
        let (this_m, this_c, other_m, other_c) = if cfg!(debug_assertions) {
            (7891u16, 9091u16, 7890u16, 9090u16)
        } else {
            (7890u16, 9090u16, 7891u16, 9091u16)
        };

        // 对端默认端口 → 修正为本端默认
        let (mut m, mut c) = (other_m, other_c);
        correct_variant_ports(&mut m, &mut c);
        assert_eq!((m, c), (this_m, this_c));

        // 本端默认端口 → 不动
        let (mut m, mut c) = (this_m, this_c);
        correct_variant_ports(&mut m, &mut c);
        assert_eq!((m, c), (this_m, this_c));

        // 用户自定义端口 → 不动
        let (mut m, mut c) = (7892u16, 9092u16);
        correct_variant_ports(&mut m, &mut c);
        assert_eq!((m, c), (7892, 9092));
    }

    #[test]
    fn correct_ports_toward_supports_sibling_view() {
        // 对端视角：is_dev 与本端相反，把本端默认修正为对端默认
        let (mut m, mut c) = variant_ports(cfg!(debug_assertions)); // 本端默认 = 对端的「污染值」
        correct_ports_toward(&mut m, &mut c, !cfg!(debug_assertions));
        assert_eq!((m, c), variant_ports(!cfg!(debug_assertions)));

        // 目标变体自身默认 → 不动；自定义 → 不动
        let (mut m, mut c) = variant_ports(false);
        correct_ports_toward(&mut m, &mut c, false);
        assert_eq!((m, c), variant_ports(false));
        let (mut m, mut c) = (7893u16, 9093u16);
        correct_ports_toward(&mut m, &mut c, true);
        assert_eq!((m, c), (7893, 9093));
    }
}
