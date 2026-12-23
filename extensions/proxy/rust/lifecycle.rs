//! 代理核心生命周期：ProxyState + root mihomo 启停/热重载/健康监测/启动复用。
//! 菜单和页面均通过 mod.rs 进入同一串行操作。

use super::controller;
use super::core::{self, RunParams};
use super::host::{self, Host};
use super::subscription;
use super::tun;
use super::{ProxySelection, ProxySubscriptionEdit, ProxySubscriptionResult};
use crate::runtime::{
    lock_or_recover,
    storage::{commit, FileEdit},
};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// 代理运行状态：enabled（流量是否被代理）+ tun_active（root mihomo 进程是否在跑，常驻）
/// + run_params（最近一次 active 参数，供热重载/复用）+ 健康监测代际（见 monitor_gen 字段）。
pub struct ProxyState {
    pub enabled: AtomicBool,
    pub run_params: Mutex<Option<RunParams>>,
    pub tun_active: AtomicBool,
    /// 健康监测代际：stop/reset 自增使在跑 task 代际失配而退出。替代共享 bool 标志——
    /// bool 下旧 task 醒来读到新 task 置位的 true 会「复活」（stop 后 30s 内重开 → 双
    /// monitor 并存，重复探针/重复恢复 reload/重复 toast，且旧 task 退出还会清掉新标志）。
    pub monitor_gen: AtomicU64,
    /// 停止监测时立即中止正在等待的探针，不让休眠的任务保留应用状态。
    monitor: Mutex<Option<tokio::task::AbortHandle>>,
    /// TUN 释放重试代际：stop_core 的后台重试捕获注册时的代际，start_core 入口自增使
    /// 旧重试作废——在源头消灭「重试 PUT idle 落在重开的 PUT active 之后」的竞态窗口
    /// （enabled 标志在 start_core 末尾才置位，靠它拦截存在缝隙）。
    pub release_gen: AtomicU64,
    /// 日志验证窗口：start/restart 的「快照 offset → verify_tun_active」期间置位，健康
    /// 监测据此跳过日志截断——窗口内截断会使 read_log_tail 的 offset 失配（len <= since
    /// 返回空），TUN error 漏检 → 「UI 开着实际直通」的静默失效绕过检测。见 LogVerifyWindow。
    pub log_verify_window: AtomicBool,
}

impl Default for ProxyState {
    fn default() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            run_params: Mutex::new(None),
            tun_active: AtomicBool::new(false),
            monitor_gen: AtomicU64::new(0),
            monitor: Mutex::new(None),
            release_gen: AtomicU64::new(0),
            log_verify_window: AtomicBool::new(false),
        }
    }
}

/// netstat 路由表中是否已有 TUN auto-route 路由。
/// 两代风格均须识别：老版半路由 `0/1` + `128/1`；新版路由树分解 `1` + `2/7` + `4/6` +
/// `8/5` + `16/4` + `32/3` + `64/2` + `128.0/1`（覆盖 1.0.0.0–255.255.255.255，避开
/// 0.0.0.0/8）。两者均为代理工具 auto-route 专属目标，常规网络不会出现（`127` 回环、
/// `169.254` 链路本地等不在标记集）。只匹配 IPv4 行（IPv6 分解树与运营商原生 v6 路由
/// 难区分，保守不匹配）。
fn has_tun_routes(routes: &str) -> bool {
    const MARKERS: [&str; 10] = [
        "0/1", "128/1", "1", "2/7", "4/6", "8/5", "16/4", "32/3", "64/2", "128.0/1",
    ];
    routes.lines().any(|line| {
        let dest = line.split_whitespace().next().unwrap_or("");
        MARKERS.contains(&dest)
    })
}

/// 只检查路由冲突，不修改其他服务。netstat 不可用时由启动后的 TUN 检查确认。
fn check_tun_routes() -> Result<(), String> {
    if let Ok(out) = crate::platform::process::command("/usr/sbin/netstat")
        .arg("-rn")
        .output()
    {
        if out.status.success() && has_tun_routes(&String::from_utf8_lossy(&out.stdout)) {
            return Err("系统已有其他代理工具的 TUN 路由，请先关闭它".into());
        }
    }
    Ok(())
}

/// 回滚 idle config：先写磁盘（不经 API，确保 config.yaml 更新为 idle），再短超时热重载。
/// verify_tun_active 失败时调用——即使热重载失败（controller 卡住），磁盘已是 idle config，
/// mihomo 下次重启（launchd KeepAlive / 崩溃自愈）时自动加载 idle → 不再崩溃循环 → controller 恢复。
pub(crate) async fn rollback_to_idle(app: &Host, params: &RunParams) {
    let idle = params.clone().into_idle();
    if let Ok(path) = write_run_config(app, &idle) {
        let base = format!("http://127.0.0.1:{}", params.controller_port);
        let _ = controller::reload_config(
            &base,
            &params.secret,
            &path.to_string_lossy(),
            Duration::from_secs(3),
            1,
        )
        .await;
    }
}

fn config_path(app: &Host, params: &RunParams) -> Result<PathBuf, String> {
    if params.tun {
        core::active_config_path(app)
    } else {
        core::run_config_path(app)
    }
}

/// 写 config 到磁盘，返回路径。active→config-active.yaml（热重载专用），
/// idle→config.yaml（mihomo 启动配置，永不含 TUN 段——崩溃后 launchd 重启只加载 idle）。
fn write_run_config(app: &Host, params: &RunParams) -> Result<PathBuf, String> {
    let yaml = subscription::build_run_config(app, params)?;
    let path = config_path(app, params)?;
    crate::runtime::storage::atomic_write(&path, &yaml)?;
    Ok(path)
}

/// 写 config 到磁盘 + PUT /configs 热重载（active/idle 切换、订阅变更共用）。
/// active→config-active.yaml，idle→config.yaml（路径由 write_run_config 按 tun 字段路由）。
/// TUN 模式下 root mihomo 常驻，代理开关 = 热重载 active/idle config，免 spawn 免提权。
pub(crate) async fn reload_config_yaml(app: &Host, params: &RunParams) -> Result<(), String> {
    let path = write_run_config(app, params)?;
    reload_path(params, &path).await.map_err(|e| e.message)
}

async fn reload_path(params: &RunParams, path: &Path) -> Result<(), controller::ReloadError> {
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    controller::reload_config(
        &base,
        &params.secret,
        &path.to_string_lossy(),
        Duration::from_secs(10),
        3,
    )
    .await
}

/// 读 mihomo.log 当前字节大小。reload 前快照，供 verify_tun_active 区分新增行。
pub(crate) fn log_size(app: &Host) -> u64 {
    tun::log_path(app)
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|m| m.len())
        .unwrap_or(0)
}

/// mihomo.log 尾读窗口（字节）：TUN 诊断只需 reload 后新增的十几行；日志无轮转、可无限
/// 增长（info 级别每连接一行），全量 read_to_string 会随体积线性放大每次开关代理的内存尖峰。
const LOG_TAIL_WINDOW: u64 = 64 * 1024;

/// mihomo.log 体积上限：超限时截断为空——launchd 以 O_APPEND 持有 fd，截断后写入继续
/// 追加到新 EOF，无需重启进程。触发点：健康监测每轮巡检（运行期，mihomo 常驻数周，
/// 仅靠 stop 点覆盖不到）+ stop_core（低频、用户主动关代理）。
/// 前置条件：日志属主为当前用户——launchd 以 root 创建的 644 文件用户不可写，截断会
/// 静默失败（实测膨胀至 256MB）；install/restart 提权脚本内 chown 修复（见 tun.rs）。
const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// verify 窗口守卫：置位 log_verify_window，Drop 时自动复位（含 `?` 提前返回路径）。
/// enable_active（start/restart/reconnect 共用）的快照 offset → verify_tun_active 期间
/// 持有，防止健康监测并发截断日志致 offset 失配漏检 TUN error。单守卫经 enable_active
/// 收口后不存在嵌套窗口（单 AtomicBool 嵌套时先结束者会提前清标志）。
struct LogVerifyWindow<'a>(&'a AtomicBool);

impl<'a> LogVerifyWindow<'a> {
    fn arm(flag: &'a AtomicBool) -> Self {
        flag.store(true, Ordering::Relaxed);
        Self(flag)
    }
}

impl Drop for LogVerifyWindow<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// 启用尾部（start_core / restart_core / proxy_reconnect 共用）：verify 窗口守卫 → 写盘
/// 热重载 active → 同步 TUN 验证（失败回滚 idle）→ run_params 落栈 → enabled 置位 →
/// 启动健康监测。状态发布与失败复位由调用方收尾。
pub(crate) async fn enable_active(
    app: &Host,
    state: &ProxyState,
    params: &RunParams,
) -> Result<(), String> {
    let _verify_window = LogVerifyWindow::arm(&state.log_verify_window);
    let log_before = log_size(app); // reload 前快照，供 verify_tun_active 区分新增行
    reload_config_yaml(app, params).await?;
    // 同步 TUN 验证：PUT /configs 返回 204 不代表 TUN 创建成功（别的工具占路由时静默失败）。
    // 失败时即时回滚 idle config 清理 mihomo 状态——避免遗留 broken active config 致
    // controller 逐渐无响应、后续重开走 osascript 重装。
    if let Err(e) = verify_tun_active(app, log_before).await {
        rollback_to_idle(app, params).await;
        return Err(e);
    }
    *state.run_params.lock().map_err(|e| e.to_string())? = Some(params.clone());
    state.enabled.store(true, Ordering::Relaxed);
    ensure_monitor(app); // 启动健康监测（幂等：已在跑则跳过）
    Ok(())
}

/// 读 `since` 字节偏移之后的新增完整行；自 `since` 起超出窗口时退化为最后窗口内的完整行
/// （连接风暴下新增超 64KB 时只看最新一段，TUN error 必在尾部）。
/// 语义对齐旧 `tail_after`：丢弃 since 起的首个行段（快照时该行可能尚未写完）。
pub(crate) fn read_log_tail(path: &Path, since: u64) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return Vec::new();
    };
    if len == since {
        return Vec::new(); // 无新增
    }
    // len < since：快照后日志被截断（stop_core/监测轮巡的体积上限截断）——offset 失配。
    // 退化为从头读窗口内内容而非返回空：截断后的新增行正是 verify_tun_active 的待检对象，
    // 返回空会让 verify 空转通过（read_log_tail 无新增 = 无 error），漏检 TUN 静默失效。
    // len == since 严格区分：长度恰好相等是无新增，从头读会捡回快照前的陈旧行误报。
    let start = if len < since {
        0
    } else {
        since.max(len.saturating_sub(LOG_TAIL_WINDOW))
    };
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if f.read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    // 窗口起点可能落在多字节 UTF-8 序列中间，lossy 换替换符（残行随首行段一并丢弃）
    let buf = String::from_utf8_lossy(&bytes);
    let body = match buf.find('\n') {
        Some(i) => &buf[i + 1..],
        None => return Vec::new(), // since 之后无完整行
    };
    body.lines().map(str::to_string).collect()
}

/// mihomo.log 超限截断（健康监测每轮 + stop_core，见 `LOG_MAX_BYTES`）。
/// 截断失败（属主非本用户等）输出 debug 日志——不再静默，属主未修复的安装可据此发现。
fn truncate_log_if_large(log: &Path) {
    if std::fs::symlink_metadata(log)
        .map(|m| m.is_file() && m.len() > LOG_MAX_BYTES)
        .unwrap_or(false)
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Err(e) = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(log)
        {
            log::debug!("[proxy] mihomo.log 截断失败（属主异常？重启内核可修复）: {e}");
        }
    }
}

/// 热重载 active config（含 TUN）后验证 TUN 是否成功创建。
///
/// mihomo PUT /configs 返回成功不代表 TUN 创建成功——别的代理工具占着 TUN 设备/路由时，
/// mihomo 创建 TUN 静默失败（API 仍 204），流量实际未被接管。这是最危险的静默失效：
/// 用户以为代理开了但裸奔。idle config 无 TUN 段不会产生 TUN error 日志，故热重载后读
/// mihomo.log 尾部检测 TUN error 必为本次 active 创建失败。
///
/// `since` 为 reload 前日志字节偏移，只检测此后新增的行——避免进程未重启时陈旧 TUN error
/// 日志（上次失败尝试）残留在文件尾部导致误报。
///
/// **200ms buffer**：PUT /configs 同步完成 config 热重载（含 TUN 创建），返回时日志已写入
/// （实测 PUT active 37ms，返回即 `tun.enable=True` + 日志就绪）。200ms 是文件系统刷新保守
/// buffer，非等待 mihomo 处理。
pub(crate) async fn verify_tun_active(app: &Host, since: u64) -> Result<(), String> {
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let Some(path) = tun::log_path(app) else {
        return Ok(()); // 路径异常不阻塞（reload 已成功为前提）
    };
    let lines = read_log_tail(&path, since);
    for line in lines.iter().rev().take(15) {
        let l = line.to_lowercase();
        // 正常日志 "[TUN] Tun adapter listening at: utun4" 无 error 关键词不会误报。
        // route 错误（"route: file exists"）也需捕获——auto-route 路由冲突是 TUN 失败的主因。
        if (l.contains("tun") || l.contains("route"))
            && (l.contains("error") || l.contains("exist") || l.contains("fail"))
        {
            return Err("TUN 网卡或路由被其他代理工具占用，请先关闭它".into());
        }
    }
    Ok(())
}

/// 确保 root mihomo 在跑（launchd 托管）。优先级：
/// 1. controller 可达 + secret 匹配 → 复用常驻进程（幂等，免提权）
/// 2. plist 已装但 controller 不可达（开机后/崩溃重启中）→ 等 launchd 拉起（KeepAlive）
/// 3. plist 未装 → 首次 install_launchdaemon（osascript 提权一次），mihomo 启动跑 idle config
///
/// launchd 托管后 mihomo 永驻（RunAtLoad 开机自启 + KeepAlive 崩溃自愈），代理开关走热重载
/// active/idle config，日常零提权。app 重启后 reconnect 已复用置 tun_active，此处命中分支 1。
async fn ensure_root_mihomo(
    app: &Host,
    state: &ProxyState,
    params: &RunParams,
) -> Result<(), String> {
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    // 1. 复用：controller 可达 + secret 匹配（reconnect 成功 / 本 session 已开过）
    if controller::check_auth(&base, &params.secret)
        .await
        .unwrap_or(false)
    {
        state.tun_active.store(true, Ordering::Relaxed);
        return Ok(());
    }
    // 2. plist 已装但进程未就绪（刚开机/崩溃重启中）：等 launchd 拉起
    if tun::plist_installed(app)
        && controller::wait_ready(&base, &params.secret, 12000)
            .await
            .is_ok()
    {
        state.tun_active.store(true, Ordering::Relaxed);
        return Ok(());
    }
    // plist 未装或等待超时（损坏/加载失败）→ 首次安装或重装
    // 3. 首次安装（提权一次）
    tun::install_launchdaemon(app, params).await?;
    state.tun_active.store(true, Ordering::Relaxed);
    Ok(())
}

/// 启动代理（统一 TUN 模式）。已开启视为成功（幂等）。
pub(crate) async fn start_core(
    app: &Host,
    state: &ProxyState,
    params: RunParams,
) -> Result<(), String> {
    if state.enabled.load(Ordering::Relaxed) {
        return Ok(()); // 幂等：已开启
    }
    // 作废挂起的 TUN 释放重试（stop 的乐观后台路径）：重试按 release_gen 比对自弃，
    // 从源头消灭「重试 PUT idle 落在本轮 PUT active 之后」的竞态窗口（enabled 在
    // enable_active 末尾才置位，靠它拦截存在缝隙）。
    state.release_gen.fetch_add(1, Ordering::Relaxed);
    check_tun_routes()?;
    // 确保 root mihomo 在跑（launchd 托管：复用/等拉起/首次安装），安装后跑 idle config。
    // 统一热重载 active config 开启代理——install 后从 idle 切 active，复用时确认状态，免提权。
    ensure_root_mihomo(app, state, &params).await?;
    enable_active(app, state, &params).await
}

/// 停止代理（流量切直通）。乐观关闭——成功/后台重试均立即返回 Ok，UI 即时显示关闭。
///
/// controller 卡住时的容错策略（解决其他代理工具断开等网络风暴场景下关不掉的问题）：
/// 1. 先写 idle config.yaml 到磁盘（即使 API 卡住，mihomo 重启后自动加载 idle）
/// 2. 短超时（3s）单次尝试 API 热重载，成功则 TUN 即时释放
/// 3. 失败 + mihomo 已死 → 视为已关闭
/// 4. 失败 + mihomo 在跑 → 乐观返回 Ok，后台异步重试释放 TUN，全部失败才通知用户
pub(crate) async fn stop_core(app: &Host, state: &ProxyState) -> Result<(), String> {
    invalidate_monitor(state);
    app.streams.cancel_all();
    if state.tun_active.load(Ordering::Relaxed) {
        // 日志超限截断（低频点：用户主动关代理；mihomo 继续跑，O_APPEND 追加到新 EOF）
        if let Some(path) = tun::log_path(app) {
            truncate_log_if_large(&path);
        }
        let idle = state.run_params.lock().map_err(|e| e.to_string())?.clone();
        if let Some(p) = idle.map(RunParams::into_idle) {
            match write_run_config(app, &p) {
                Ok(path) => {
                    let base = format!("http://127.0.0.1:{}", p.controller_port);
                    let path_str = path.to_string_lossy().to_string();
                    // tun_active 语义 = root mihomo 进程是否在跑（非 TUN 设备是否占用），
                    // 成功/后台重试时进程仍常驻跑 idle config，故保持 true；仅进程退出才置 false。
                    match controller::reload_config(
                        &base,
                        &p.secret,
                        &path_str,
                        Duration::from_secs(3),
                        1,
                    )
                    .await
                    {
                        Ok(()) => {}
                        Err(_) if !root_mihomo_running(app) => {
                            // mihomo 已死：TUN 随进程退出释放。
                            state.tun_active.store(false, Ordering::Relaxed);
                        }
                        Err(_) => {
                            // controller 卡住但进程在跑：config.yaml 已写 idle，后台异步重试释放
                            // TUN，不阻塞用户关闭开关。active/idle 是独立文件，后台重试加载
                            // config.yaml（idle）与用户重开时写 config-active.yaml 不冲突。
                            let app2 = app.clone();
                            let secret = p.secret.clone();
                            // 捕获重试代际：start_core 入口自增后旧重试自弃（enabled 置位
                            // 前的缝隙期竞态由它消灭）
                            let retry_gen = state.release_gen.load(Ordering::Relaxed);
                            tokio::spawn(async move {
                                let st = &app2.state;
                                for delay in [3u64, 6, 10, 15] {
                                    tokio::time::sleep(Duration::from_secs(delay)).await;
                                    // 与订阅试载串行，避免在确认前重新加载旧的直连配置。
                                    let _guard = app2.gate.lock().await;
                                    // 用户已重新开代理（重开已开始或已完成）则停止释放尝试
                                    if st.release_gen.load(Ordering::Relaxed) != retry_gen
                                        || st.enabled.load(Ordering::Relaxed)
                                    {
                                        return;
                                    }
                                    if controller::reload_config(
                                        &base,
                                        &secret,
                                        &path_str,
                                        Duration::from_secs(3),
                                        1,
                                    )
                                    .await
                                    .is_ok()
                                    {
                                        return;
                                    }
                                }
                                host::status(
                                    &app2,
                                    Err("代理关闭超时，TUN 可能仍占用，建议重新开启后再关闭".into()),
                                );
                            });
                        }
                    }
                }
                Err(_) => {
                    // 写盘失败（极端情况：磁盘满/权限）。config.yaml 残留上次 idle（永不含 active），
                    // 但无法保证内容与当前订阅一致，保守返回错误让用户感知。
                    if root_mihomo_running(app) {
                        return Err("关闭代理失败：无法写入配置文件".to_string());
                    }
                    state.tun_active.store(false, Ordering::Relaxed);
                }
            }
        }
    }
    state.enabled.store(false, Ordering::Relaxed);
    Ok(())
}

// ── 健康监测 + 自动热重载恢复 ──

/// 重启前暂停监测与关闭重试。用户取消授权时保持旧状态和诊断流。
/// 核心始终从直通配置启动，原先开启代理时再恢复路由并重新建立监测。
pub(crate) async fn restart_core(app: &Host, state: &ProxyState) -> Result<(), String> {
    if !tun::plist_installed(app) {
        return Err("核心未安装，请先开启一次代理".into());
    }
    let was_enabled = state.enabled.load(Ordering::Relaxed);
    // 优先使用正在运行的配置。未接管过的常驻核心需先读取已确认的偏好。
    let params = state
        .run_params
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .or_else(|| RunParams::read(app).ok())
        .ok_or_else(|| "缺少运行参数，请先开启一次代理".to_string())?;
    if let Ok(mut g) = state.run_params.lock() {
        if g.is_none() {
            *g = Some(params.clone());
        }
    }
    // 作废挂起的 stop 释放重试
    state.release_gen.fetch_add(1, Ordering::Relaxed);
    // 长窗口防监测插手（取消路径下方恢复，成功路径 enable 重建）
    invalidate_monitor(state);
    // 确保磁盘启动配置 config.yaml（恒 idle）与当前 params 的 controller 端口/secret 一致，
    // 必须在 kickstart -k 之前落盘，避免新进程读到旧 config.yaml 致 wait_ready 401 或超时。
    let idle = params.clone().into_idle();
    let _ = write_run_config(app, &idle);
    // 可取消提权：取消即原状返回——进程未动，任何状态/事件均未变更
    if let Err(e) = tun::restart_launchdaemon(app).await {
        ensure_monitor(app); // 内核未动，恢复看护（enabled 未变）
        return Err(e);
    }
    // kickstart 已提交：WS 连接随进程死，清注册残留（成功后 emit true 驱动前端重开）
    app.streams.cancel_all();
    // kickstart 原子 kill+拉起，等 controller 就绪（KeepAlive 即时重启，秒级）
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    if let Err(e) = controller::wait_ready(&base, &params.secret, 15000).await {
        // 进程可能死活皆存（崩溃循环/拉起中）：tun_active 如实反映，勿谎报 false
        reset_state(app, root_mihomo_running(app));
        return Err(format!(
            "重启后核心无响应（{e}），请稍后重试或查看 mihomo.log"
        ));
    }
    state.tun_active.store(true, Ordering::Relaxed);
    if !was_enabled {
        return Ok(());
    }
    if let Err(e) = check_tun_routes() {
        reset_state(app, root_mihomo_running(app));
        return Err(e);
    }
    let mut active = params;
    active.tun = true;
    // enable_active 失败已回滚 idle；进程经 kickstart 常驻 → tun_active=true 如实
    if let Err(e) = enable_active(app, state, &active).await {
        reset_state(app, root_mihomo_running(app));
        return Err(e);
    }
    Ok(())
}

/// 使在跑的健康监测 task 失效（代际自增，task 醒来比对失配即退出）。
/// stop_core / reset_dead_state / restart_core（长窗口防插手）/ 停止类提权命令（弹框窗口
/// 防监测 reset 撕裂状态）调用；取消提权等「内核未动」的返回路径须 ensure_monitor 恢复。
pub(crate) fn invalidate_monitor(state: &ProxyState) {
    let mut slot = crate::runtime::lock_or_recover(&state.monitor);
    state.monitor_gen.fetch_add(1, Ordering::Relaxed);
    if let Some(handle) = slot.take() {
        handle.abort();
    }
}

/// 启动健康监测 task（幂等：当前代际已有 task 则跳过）。start_core 成功后调用。
pub(crate) fn ensure_monitor(app: &Host) {
    let state = &app.state;
    let mut slot = crate::runtime::lock_or_recover(&state.monitor);
    if slot.as_ref().is_some_and(|job| !job.is_finished()) {
        return;
    }
    let cur = state.monitor_gen.load(Ordering::Relaxed);
    let app2 = app.clone();
    *slot = Some(
        tokio::spawn(async move {
            health_monitor(&app2, cur).await;
        })
        .abort_handle(),
    );
}

/// 运行 config 的 tun.enable 是否已被关闭（enabled 前提下的状态脱节判定）。
/// 读失败/字段缺失返回 false（不动作），不误判。
pub(super) async fn tun_disabled(base: &str, secret: &str) -> bool {
    controller::get_configs(base, secret)
        .await
        .ok()
        .and_then(|v| {
            v.get("tun")
                .and_then(|t| t.get("enable"))
                .and_then(Value::as_bool)
        })
        == Some(false)
}

/// 健康监测主循环（每 30s 一轮）。代际失配即退出（stop/reset 作废，见 `invalidate_monitor`）。
///
/// 先确认 TUN 仍在运行，再检测控制器和出站节点。
async fn health_monitor(app: &Host, gen: u64) {
    let state = &app.state;
    let mut fail_streak = 0u32;
    let mut notified_error = false;
    while state.monitor_gen.load(Ordering::Relaxed) == gen {
        tokio::time::sleep(Duration::from_secs(30)).await;
        if state.monitor_gen.load(Ordering::Relaxed) != gen {
            break;
        }
        if !state.enabled.load(Ordering::Relaxed) {
            continue; // 未启用不监测
        }
        // 日志体积巡检（每 30s，metadata 调用开销可忽略）：mihomo 常驻数周，仅靠
        // stop_core 点截断覆盖不到运行期。verify 窗口内跳过（offset 失配漏检 TUN error，
        // 见 log_verify_window 字段注释）；截断依赖 install/restart 脚本已修复属主。
        if !state.log_verify_window.load(Ordering::Relaxed) {
            if let Some(path) = tun::log_path(app) {
                truncate_log_if_large(&path);
            }
        }
        let Some(p) = state.run_params.lock().ok().and_then(|g| g.clone()) else {
            continue;
        };
        let base = format!("http://127.0.0.1:{}", p.controller_port);

        // 核心重启后可能回到直连状态，此时控制器与测速仍可用。
        let disabled = tun_disabled(&base, &p.secret).await;
        if state.monitor_gen.load(Ordering::Relaxed) != gen {
            break;
        }
        if disabled {
            let Ok(_guard) = app.gate.try_lock() else {
                continue;
            };
            reset_dead_state(app, "代理已断开（TUN 未生效），请重新开启");
            break;
        }

        // 出站探针 + 异常恢复。
        let healthy = probe_health(&base, &p.secret).await;
        if state.monitor_gen.load(Ordering::Relaxed) != gen {
            break;
        }
        if healthy {
            if notified_error {
                host::status(app, Ok("代理已恢复"));
                notified_error = false;
            }
            fail_streak = 0;
            continue;
        }
        fail_streak += 1;
        if fail_streak < 2 {
            continue; // 容忍单次抖动，连续 2 轮异常才动作
        }
        fail_streak = 0;

        let ctrl_ok = controller::check_auth(&base, &p.secret)
            .await
            .unwrap_or(false);
        if state.monitor_gen.load(Ordering::Relaxed) != gen {
            break;
        }
        // 不让健康恢复和订阅更新同时重载，也不沿用探测期间可能已经变更的订阅。
        let Ok(_guard) = app.gate.try_lock() else {
            continue;
        };
        let alive = root_mihomo_running(app);
        if !alive || !ctrl_ok {
            reset_dead_state(app, "代理核心异常退出，请重新开启");
            break;
        }
        if state.monitor_gen.load(Ordering::Relaxed) != gen
            || !state.enabled.load(Ordering::Relaxed)
        {
            break;
        }
        if let Err(e) = reload_running_config(app, state).await {
            notified_error = true;
            host::status(app, Err(format!("代理出站异常，自动恢复失败：{e}")));
        }
    }
}

/// 健康探针：controller 可达（GET /version）+ 当前主节点出站可达（delay test）。
async fn probe_health(base: &str, secret: &str) -> bool {
    if !controller::check_auth(base, secret).await.unwrap_or(false) {
        return false;
    }
    let Ok(val) = controller::get_proxies(base, secret).await else {
        return false;
    };
    match parse_node_menu(&val) {
        Some(menu) => {
            let Some(node) = menu.now.as_deref() else {
                return true;
            };
            controller::test_delay(base, secret, node)
                .await
                .unwrap_or(0)
                > 0
        }
        None => true,
    }
}

/// 看护异常通过专用通知发布最新状态。用户操作统一在 perform 结束时发布。
pub(super) fn reset_dead_state(app: &Host, msg: &str) {
    reset_stopped_state(app);
    host::status(app, Err(msg.into()));
}

/// tun_alive 表示常驻核心是否仍存活。即使路由已关闭，直通进程也可能仍在运行。
pub(crate) fn reset_state(app: &Host, tun_alive: bool) {
    let state = &app.state;
    state.enabled.store(false, Ordering::Relaxed);
    state.tun_active.store(tun_alive, Ordering::Relaxed);
    invalidate_monitor(state);
    app.streams.cancel_all();
}

/// 内核已停止（bootout / 进程退出）的复位：进程确定不在跑。
pub(crate) fn reset_stopped_state(app: &Host) {
    reset_state(app, false);
}

/// 开启时沿用活动参数，常驻直连时只加载 idle 配置，停止后无需重载。
fn running_params(state: &ProxyState) -> Result<Option<RunParams>, String> {
    let enabled = state.enabled.load(Ordering::Relaxed);
    if !enabled && !state.tun_active.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let params = state.run_params.lock().map_err(|e| e.to_string())?.clone();
    if enabled && params.is_none() {
        return Err("core running but no run params".into());
    }
    Ok(if enabled {
        params
    } else {
        params.map(RunParams::into_idle)
    })
}

pub(crate) async fn reload_running_config(app: &Host, state: &ProxyState) -> Result<(), String> {
    if let Some(params) = running_params(state)? {
        reload_config_yaml(app, &params).await?;
    }
    Ok(())
}

/// 核心通过同目录私有临时文件试载。重载完成前，启动配置和订阅原件保持不变。
async fn reload_candidate(
    app: &Host,
    params: &RunParams,
    yaml: &str,
) -> Result<(), controller::ReloadError> {
    let local_error = |e: std::io::Error| controller::ReloadError {
        message: e.to_string(),
        uncertain: false,
    };
    let mut file = tempfile::Builder::new()
        .suffix(".yaml")
        .tempfile_in(&app.directory)
        .map_err(local_error)?;
    file.write_all(yaml.as_bytes()).map_err(local_error)?;
    reload_path(params, file.path()).await
}

pub(super) async fn update_subscription(
    app: &Host,
    id: &str,
    mut cache: FileEdit,
    text: String,
    edit: Option<(&dyn ProxySubscriptionEdit, &ProxySubscriptionResult)>,
) -> Result<(), String> {
    let save = edit.map(|(writer, result)| Save::Edit(writer, result));
    cache.after = Some(text);
    let Some(params) = running_params(&app.state)?.filter(|p| p.active_sub_id == id) else {
        return commit_subscription(&[cache], save.as_ref()).await;
    };
    cache.verify()?;
    apply_subscription(app, params, cache, save).await
}

pub(super) async fn choose_subscription(
    app: &Host,
    id: String,
    selection: &dyn ProxySelection,
) -> Result<(), String> {
    let cache = subscription::available(app, &id)?;
    let params = running_params(&app.state)?;
    let previous = params
        .as_ref()
        .and_then(|p| subscription::cache(app, &p.active_sub_id).ok());
    let reload = params.map(|p| (p, cache));
    switch(app, id, reload, previous.as_ref(), selection).await
}

pub(super) async fn remove_subscription(
    app: &Host,
    id: String,
    active: String,
    candidates: Vec<String>,
    draft: Option<String>,
    selection: &dyn ProxySelection,
) -> Result<Option<String>, String> {
    let params = running_params(&app.state)?;
    if params.as_ref().is_some_and(|p| p.active_sub_id != active)
        || (params.is_none() && app.state.tun_active.load(Ordering::Relaxed))
    {
        return Err("当前订阅已更改，请重试".into());
    }
    if (id != active && id.eq_ignore_ascii_case(&active))
        || candidates
            .iter()
            .chain(&draft)
            .any(|other| id.eq_ignore_ascii_case(other))
    {
        return Err("不能删除正在使用的订阅".into());
    }
    // 回退和清理只用同一次读取的旧缓存。无法安全读取时保留文件，单独提示。
    let cache = subscription::cache(app, &id);
    let (next, reload) = if id != active {
        (active, None)
    } else if candidates.is_empty() {
        if params.is_some() {
            return Err("没有可用的替代订阅，请停止核心后再删除".into());
        }
        (draft.ok_or("请保留至少一个订阅")?, None)
    } else {
        let (next, target) = candidates
            .into_iter()
            .find_map(|id| {
                subscription::available(app, &id)
                    .ok()
                    .map(|file| (id, file))
            })
            .ok_or("没有可用的替代订阅，请先更新订阅")?;
        (next, params.map(|p| (p, target)))
    };
    switch(app, next, reload, cache.as_ref().ok(), selection).await?;
    Ok(cache
        .and_then(|mut file| {
            file.after = None;
            commit(&[file])
        })
        .err())
}

enum Save<'a> {
    Selection {
        id: &'a str,
        writer: &'a dyn ProxySelection,
        previous: Option<&'a FileEdit>,
    },
    Edit(&'a dyn ProxySubscriptionEdit, &'a ProxySubscriptionResult),
}

// 偏好由 Swift 单写。未收到成功回执时，按相反顺序撤销本次文件修改。
async fn commit_subscription(files: &[FileEdit], save: Option<&Save<'_>>) -> Result<(), String> {
    commit(files)?;
    let error = match save {
        None => return Ok(()),
        Some(Save::Selection { id, writer, .. }) => writer.save_selection((*id).into()).await,
        Some(Save::Edit(writer, result)) => writer.save((*result).clone()).await,
    };
    let Some(mut error) = error else {
        return Ok(());
    };
    for (i, file) in files.iter().enumerate().rev() {
        if let Err(reason) = file.rollback() {
            let name = if i == 0 {
                "订阅缓存"
            } else {
                "运行配置文件"
            };
            error.push_str(&format!("，{name}恢复失败：{reason}"));
        }
    }
    Err(error)
}

async fn switch(
    app: &Host,
    id: String,
    reload: Option<(RunParams, FileEdit)>,
    previous: Option<&FileEdit>,
    writer: &dyn ProxySelection,
) -> Result<(), String> {
    if let Some((params, cache)) = reload {
        app.check()?;
        let change = Save::Selection {
            id: &id,
            writer,
            previous,
        };
        apply_subscription(app, params, cache, Some(change)).await?;
    } else if let Some(error) = writer.save_selection(id.clone()).await {
        return Err(error);
    }
    if let Some(params) = lock_or_recover(&app.state.run_params).as_mut() {
        params.active_sub_id = id;
    }
    Ok(())
}

/// 更新时提交缓存，切换时只核对目标缓存。两者共用试载、文件提交和核心恢复。
async fn apply_subscription(
    app: &Host,
    params: RunParams,
    cache: FileEdit,
    save: Option<Save<'_>>,
) -> Result<(), String> {
    let mut config = FileEdit::open(config_path(app, &params)?)?;
    let yaml = subscription::merge_yaml(cache.after.as_deref(), &params)?;
    let loaded = reload_candidate(app, &params, &yaml).await;
    config.after = Some(yaml);
    let changes = [cache, config];
    let result = match loaded {
        Ok(()) => {
            async {
                app.check()?;
                commit_subscription(&changes, save.as_ref()).await
            }
            .await
        }
        Err(e) if e.uncertain => Err(e.message),
        Err(e) => return Err(e.message),
    };
    let Err(error) = result else {
        return Ok(());
    };
    let [cache, config] = changes;
    // 回复丢失或提交失败时，使用操作前的订阅和当前模式恢复，不读取可能已被改动的文件。
    let previous = match save {
        Some(Save::Selection { previous, .. }) => previous.and_then(|file| file.before.as_ref()),
        _ => cache.before.as_ref(),
    };
    let previous = match previous {
        Some(old) if subscription::count_proxies(old).is_ok_and(|n| n > 0) => {
            subscription::merge_yaml(Some(old), &params)
        }
        _ => config.before.ok_or_else(|| "缺少上次运行配置".to_owned()),
    };
    let restored = match previous {
        Ok(yaml) => reload_candidate(app, &params, &yaml)
            .await
            .map_err(|e| e.message),
        Err(e) => Err(e),
    };
    match restored {
        Ok(()) => Err(error),
        Err(reason) => Err(format!("{error}，恢复失败，代理运行状态未确认：{reason}")),
    }
}

/// 取 mihomo controller endpoint（base URL + secret），代理未开启时报错。
pub(crate) fn controller_endpoint(state: &ProxyState) -> Result<(String, String), String> {
    let params = state
        .run_params
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "代理未开启".to_string())?;
    Ok((
        format!("http://127.0.0.1:{}", params.controller_port),
        params.secret,
    ))
}

/// 读 controller 端口 + secret。mihomo 未运行返回 None。
pub(crate) fn controller_creds_opt(state: &ProxyState) -> Option<(u16, String)> {
    state
        .run_params
        .lock()
        .ok()?
        .as_ref()
        .map(|p| (p.controller_port, p.secret.clone()))
}

/// 菜单栏节点快照：主 selector 分组的组名 / 节点名列表 / 当前选中节点。
/// 选择首个非 GLOBAL 的 Selector。
/// generation 与快照同代写入菜单项 id，点击时校验——菜单打开期间快照被后台刷新替换时，
/// 旧菜单项的索引不再能解析到「当时那一代」的节点名，宁可丢弃点击也不选错节点。
#[derive(Clone, Debug, Default)]
pub(crate) struct NodeMenuSnapshot {
    pub group: String,
    pub names: Vec<String>,
    pub now: Option<String>,
}

/// 解析 /proxies 响应取主分组快照（供菜单栏「切换节点」子菜单）。
pub(crate) fn parse_node_menu(val: &Value) -> Option<NodeMenuSnapshot> {
    selectors(val).next()
}

pub(super) fn selectors(val: &Value) -> impl Iterator<Item = NodeMenuSnapshot> + '_ {
    val["proxies"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, entry)| key.as_str() != "GLOBAL" && entry["type"] == "Selector")
        .map(|(key, entry)| NodeMenuSnapshot {
            group: key.clone(),
            names: entry["all"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
            now: entry["now"].as_str().map(str::to_owned),
        })
}

/// app 启动复用上次退出遗留的 root mihomo（常驻方案下进程在 app 退出后仍跑）。
/// 运行 config 仍 active（tun.enable=true）则恢复 enabled 并 emit 同步 UI/菜单；idle 则
/// 幂等复位直通。secret 不匹配/不可达不提权清理（避免启动弹窗），下次开代理 install 接管。
pub(crate) async fn reconnect_root_mihomo(app: &Host) {
    if !root_mihomo_running(app) {
        return;
    }
    resume_owned(app).await;
}

/// 调用方已确认是自己目录中的进程，仍须核对凭据和实时状态。
pub(super) async fn resume_owned(app: &Host) {
    let state = &app.state;
    // 一次读取构造完整 RunParams（含激活订阅 id），供 idle 热重载复用。
    let Ok(p) = RunParams::read(app) else {
        host::refresh(app);
        return;
    };
    let base = format!("http://127.0.0.1:{}", p.controller_port);
    match controller::check_auth(&base, &p.secret).await {
        Ok(false) => {
            // secret 不匹配（旧 osascript 残留/不可控实例）：不提权清理（避免 app 启动弹窗），
            // 下次开代理时 install_launchdaemon 会清理自己的旧 mihomo 并重新接管。
            log::debug!("[proxy] 残留 mihomo secret 不匹配，跳过复用（下次开代理时清理接管）");
        }
        Ok(true) => {
            // 运行 config 的 tun.enable 判定实际状态。active（app 退出前开着、launchd 保活
            // 至今）→ 恢复 enabled + emit 同步前端/菜单 + 重启监测：常驻设计意图是 app 退出
            // 不影响代理，重启 app 静默切直连等于无提示的流量裸奔。idle → 热重载 idle 幂等
            // 复位直通（config.yaml 语义不变）。
            let live = controller::get_configs(&base, &p.secret).await.ok();
            let Some(tun_on) = live
                .as_ref()
                .and_then(|v| v.get("tun"))
                .and_then(|t| t.get("enable"))
                .and_then(Value::as_bool)
            else {
                host::refresh(app);
                return;
            };
            if tun_on {
                let mut active = p;
                // mode 以运行 config 为准（权威），读取失败回退 config.json 持久值
                if let Some(mode) = live
                    .as_ref()
                    .and_then(|v| v.get("mode"))
                    .and_then(Value::as_str)
                {
                    active.mode = mode.to_string();
                }
                if let Ok(mut g) = state.run_params.lock() {
                    *g = Some(active);
                }
                state.enabled.store(true, Ordering::Relaxed);
                state.tun_active.store(true, Ordering::Relaxed);
                ensure_monitor(app);
            } else {
                let idle = p.into_idle();
                match reload_config_yaml(app, &idle).await {
                    Ok(()) => {
                        state.tun_active.store(true, Ordering::Relaxed);
                        if let Ok(mut g) = state.run_params.lock() {
                            *g = Some(idle);
                        }
                    }
                    Err(e) => log::debug!("[proxy] 复用残留 mihomo、热重载 idle 失败: {e}"),
                }
            }
        }
        Err(e) => log::debug!("[proxy] 残留 mihomo controller 不可达，跳过复用: {e}"),
    }
    host::refresh(app);
}

/// 按 mihomo binary 完整路径 ps 查指定数据目录是否有实例在跑。
/// 匹配 = 命令行以 binary 完整路径开头 + 边界（空格/行尾）——launchd 以绝对路径启动，
/// args 首段即 binary 路径。子串包含会把 `tail -f <dir>/mihomo.log` 等命令行误判为在跑。
fn mihomo_running(dir: &Path) -> bool {
    let Ok(out) = crate::platform::process::ps()
        .args(["-axo", "uid=,args="])
        .output()
    else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        line.trim_start()
            .split_once(' ')
            .is_some_and(|(uid, command)| {
                uid == "0" && tun::matches_process(command.trim_start(), dir)
            })
    })
}

/// 按 mihomo binary 完整路径 ps 查是否有 root 实例在跑。
pub(crate) fn root_mihomo_running(app: &Host) -> bool {
    host::directory(app)
        .map(|d| mihomo_running(&d))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_node_menu_extracts_main_selector_snapshot() {
        let val: Value = serde_json::from_str(
            r#"{"proxies":{
                "GLOBAL":{"type":"Selector","all":["DIRECT"],"now":"DIRECT"},
                "节点选择":{"type":"Selector","all":["DIRECT","HK-1","US-1"],"now":"HK-1"},
                "HK-1":{"type":"Shadowsocks","history":[]}
            }}"#,
        )
        .unwrap();
        let m = parse_node_menu(&val).unwrap();
        assert_eq!(m.group, "节点选择");
        assert_eq!(
            m.names,
            vec!["DIRECT".to_string(), "HK-1".into(), "US-1".into()]
        );
        assert_eq!(m.now.as_deref(), Some("HK-1"));
        // 无 selector（空订阅）→ None
        let empty: Value = serde_json::from_str(r#"{"proxies":{}}"#).unwrap();
        assert!(parse_node_menu(&empty).is_none());
        assert!(parse_node_menu(&serde_json::json!({})).is_none());
    }

    #[test]
    fn read_log_tail_reads_new_complete_lines_since_offset() {
        let dir = std::env::temp_dir().join(format!("voidnix-logtail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("mihomo.log");
        std::fs::write(&log, "old1\nold2\n").unwrap();
        let since = std::fs::metadata(&log).unwrap().len();

        // since 后无换行（行未写完）→ 无完整新增行
        std::fs::write(&log, "old1\nold2\npartial-no-newline").unwrap();
        assert!(read_log_tail(&log, since).is_empty());

        // 首个行段丢弃（快照时可能未写完），取其后完整行——与旧 tail_after 语义一致
        std::fs::write(&log, "old1\nold2\npartial-no-newline\n[TUN] error\nlater\n").unwrap();
        assert_eq!(
            read_log_tail(&log, since),
            vec!["[TUN] error".to_string(), "later".to_string()]
        );

        // 扩大文件后重新快照，使截断后内容必然短于快照 offset（进入截断分支）
        std::fs::write(&log, "old1\nold2\npad-line-a\npad-line-b\n").unwrap();
        let since_trunc = std::fs::metadata(&log).unwrap().len();
        // 文件被截断/轮转（len < since）→ 从头读窗口内新增行（首行段照常丢弃），不返回空
        std::fs::write(&log, "truncated\n[TUN] error\n").unwrap();
        assert_eq!(
            read_log_tail(&log, since_trunc),
            vec!["[TUN] error".to_string()]
        );
        // len == since（无新增字节）→ 严格空，防捡回快照前陈旧行误报
        let eq = std::fs::metadata(&log).unwrap().len();
        assert!(read_log_tail(&log, eq).is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_log_tail_degrades_to_window_when_oversized() {
        let dir = std::env::temp_dir().join(format!("voidnix-logtail2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("mihomo.log");
        let mut content = String::new();
        let filler = "x".repeat(96);
        for i in 0..3000 {
            content.push_str(&format!("{i:05} {filler}\n")); // ~102B/行，共 ~300KB
        }
        std::fs::write(&log, &content).unwrap();
        // since=0 且体积远超 64KB 窗口 → 只取尾部窗口内的完整行（首段丢弃），末行完整保留
        let lines = read_log_tail(&log, 0);
        let last = content.lines().next_back().unwrap().to_string();
        assert_eq!(lines.last().unwrap(), &last);
        assert!(!lines.is_empty() && lines.len() < 1000);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_verify_window_guards_armed_and_cleared_on_drop() {
        let flag = AtomicBool::new(false);
        {
            let _g = LogVerifyWindow::arm(&flag);
            assert!(flag.load(Ordering::Relaxed), "置位期间监测须跳过截断");
        }
        assert!(
            !flag.load(Ordering::Relaxed),
            "Drop（含 ? 提前返回）后必须复位，否则截断永久失效"
        );
    }

    #[test]
    fn has_tun_routes_detects_both_generations() {
        // 老版半路由（0.0.0.0/1 + 128.0.0.0/1）
        assert!(has_tun_routes("0/1  10.255.255.1  UGSc  utun4\n"));
        assert!(has_tun_routes("128/1  10.255.255.1  UGSc  utun4\n"));
        // 新版路由树分解（1 + 2/7 + … + 128.0/1，避开 0.0.0.0/8）
        let modern = "default  192.168.31.1  UGScg  en0\n\
                      1  198.18.0.1  UGSc  utun4\n\
                      2/7  198.18.0.1  UGSc  utun4\n\
                      4/6  198.18.0.1  UGSc  utun4\n\
                      8/5  198.18.0.1  UGSc  utun4\n\
                      16/4  198.18.0.1  UGSc  utun4\n\
                      32/3  198.18.0.1  UGSc  utun4\n\
                      64/2  198.18.0.1  UGSc  utun4\n\
                      128.0/1  198.18.0.1  UGSc  utun4\n";
        assert!(has_tun_routes(modern));
        // 普通路由不匹配（default / 回环 127 / 链路本地 169.254 / 子网 / IPv6 分解树）
        assert!(!has_tun_routes(
            "default  192.168.1.1  UGSc  en0\n115.28/16  link#4  UCS  en0\n\
             127  127.0.0.1  UCS  lo0\n169.254  link#14  UCS  en0\n\
             100::/8  fdfe:dcba:9876::1  UGSc  utun4\n"
        ));
        // 空表
        assert!(!has_tun_routes(""));
    }
}
