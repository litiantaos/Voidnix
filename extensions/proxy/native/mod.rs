//! 代理扩展：命令入口 + 生命周期装配。
//! 核心状态机见 lifecycle；菜单栏见 menu；mihomo 进程/订阅/流见 core/tun/subscription/stream。

mod controller;
mod core;
mod lifecycle;
mod menu;
mod stream;
mod subconv;
mod subscription;
mod tun;

use crate::runtime::registry::Extension;
use serde::Serialize;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use self::core::RunParams;
use self::lifecycle::{
    controller_creds_opt, controller_endpoint, enable_active, ensure_monitor, invalidate_monitor,
    reload_running_config, root_mihomo_running, start_core, stop_core, MenuStateSnapshot,
    MenuSubscription, ProxyState,
};
use self::stream::{LogFrame, StreamRegistry, TrafficFrame};

/// 启用/停用代理（统一 TUN 模式：root mihomo 常驻 + 热重载 active/idle）。
/// 参数聚合前端 config 全部运行字段（端口/密钥/模式/激活订阅），Tauri 命令边界天然多参。
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn set_proxy_enabled(
    app: AppHandle,
    state: State<'_, ProxyState>,
    enabled: bool,
    mut mixed_port: u16,
    mut controller_port: u16,
    secret: String,
    mode: String,
    active_sub_id: String,
) -> Result<bool, String> {
    // 端口变体归一化（权威修正）：config.json 可能残留对端变体默认端口，
    // 在命令入口处静默修正，确保 mihomo 绑定到正确端口。
    core::correct_variant_ports(&mut mixed_port, &mut controller_port);
    if enabled {
        let params = RunParams {
            mixed_port,
            controller_port,
            secret,
            mode,
            active_sub_id,
            tun: true, // 统一 TUN 模式：active config 恒含 tun 段
        };
        start_core(&app, &state, params).await?;
        crate::runtime::menubar::refresh(&app);
        let _ = app.emit("proxy-enabled", true);
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            menu::refresh_proxy_menu(&app2).await;
        });
        Ok(true)
    } else {
        stop_core(&app, &state).await?;
        crate::runtime::menubar::refresh(&app);
        let _ = app.emit("proxy-enabled", false);
        Ok(false)
    }
}

#[tauri::command]
pub async fn is_proxy_enabled(state: State<'_, ProxyState>) -> Result<bool, String> {
    Ok(state.enabled.load(Ordering::Relaxed))
}

/// 菜单栏贡献段常显开关（前端 config watch 同步，见 config.ts menubarVisible）。
#[tauri::command]
pub async fn set_proxy_menubar_visible(
    app: AppHandle,
    state: State<'_, ProxyState>,
    visible: bool,
) -> Result<(), String> {
    state.menubar_visible.store(visible, Ordering::Relaxed);
    if visible {
        // 先立即重建（贡献段马上出现，用现有快照），再异步补拉节点快照后重建一次。
        // 隐藏期间 refresh_proxy_menu 跳过拉取，开启时必须补一次（否则节点子菜单为空/过期）。
        crate::runtime::menubar::refresh(&app);
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            menu::refresh_proxy_menu(&app).await;
        });
    } else {
        crate::runtime::menubar::refresh(&app);
    }
    Ok(())
}

/// 查询核心状态（已下载/版本号/下载中），供列表「核心」项展示。
#[tauri::command]
pub async fn proxy_core_status(app: AppHandle) -> Result<core::CoreStatus, String> {
    Ok(core::core_status(&app))
}

/// 强制触发核心下载（未下载时）；前端「核心」项下载按钮调用。
#[tauri::command]
pub async fn proxy_ensure_core(app: AppHandle) -> Result<bool, String> {
    core::ensure_bin(&app).await?;
    Ok(true)
}

/// 检查更新：拉 GitHub API latest 版本 → 比对本地版本。API 不可达时静默 has_update=false。
#[tauri::command]
pub async fn proxy_check_update(app: AppHandle) -> Result<core::UpdateInfo, String> {
    let info = core::check_update(&app).await;
    publish_core_update(&app, &info);
    Ok(info)
}

/// 把检查结果写入菜单栏状态（有更新即出现在代理段「更新内核（vX）」项）并刷新菜单。
/// 视图内检查与启动静默检查共用，保持 UI 与菜单同一真相源。
fn publish_core_update(app: &AppHandle, info: &core::UpdateInfo) {
    let state = app.state::<ProxyState>();
    let latest = if info.has_update && !info.latest.is_empty() {
        Some(info.latest.clone())
    } else {
        None
    };
    let changed = match state.core_update.lock() {
        Ok(mut guard) => {
            if *guard == latest {
                false
            } else {
                *guard = latest;
                true
            }
        }
        Err(_) => false,
    };
    if changed {
        crate::runtime::menubar::refresh(app);
    }
}

/// 清除菜单栏「更新内核」提示（核心已更新/已卸载）。
fn clear_core_update(app: &AppHandle) {
    let state = app.state::<ProxyState>();
    let changed = match state.core_update.lock() {
        Ok(mut guard) => guard.take().is_some(),
        Err(_) => false,
    };
    if changed {
        crate::runtime::menubar::refresh(app);
    }
}

/// 更新核心：卸载 LaunchDaemon → 删旧 binary → ensure_bin 重下最新 → 之前启用则恢复。
/// 卸载是可取消提权：入口先作废监测 + 停流（弹框窗口内监测 tick 会 reset_dead_state
/// 把状态打掉，取消后 mihomo 实际仍在跑而 UI 已全显示关）；取消时恢复监测原状返回。
#[tauri::command]
pub async fn proxy_update_core(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    let was_enabled = state.enabled.load(Ordering::Relaxed);
    let params = state.run_params.lock().map_err(|e| e.to_string())?.clone();
    state.release_gen.fetch_add(1, Ordering::Relaxed); // 作废 stop 释放重试（bootout 后 controller 必不可达）
    invalidate_monitor(&state);
    app.state::<StreamRegistry>().cancel_all();
    if state.tun_active.load(Ordering::Relaxed) {
        if let Err(e) = tun::uninstall_launchdaemon(&app).await {
            ensure_monitor(&app); // 取消提权：进程未动（enabled 未变，UI 如实显示），恢复看护
            return Err(e);
        }
        state.tun_active.store(false, Ordering::Relaxed);
    }
    state.enabled.store(false, Ordering::Relaxed);
    core::remove_core_files(&app)?;
    core::ensure_bin(&app).await?;
    clear_core_update(&app); // 已重下最新：菜单「更新内核」项随之撤下
    if was_enabled {
        if let Some(p) = params {
            start_core(&app, &state, p).await?; // 重新 install_launchdaemon（提权）
            crate::runtime::menubar::refresh(&app);
            let _ = app.emit("proxy-enabled", true);
            let app2 = app.clone();
            tauri::async_runtime::spawn(async move {
                menu::refresh_proxy_menu(&app2).await;
            });
            return Ok(());
        }
    }
    // 未恢复（原本 idle / 无参数）：emit false 同步前端 + 撤菜单（幂等，enabled 本已 false）
    let _ = app.emit("proxy-enabled", false);
    crate::runtime::menubar::refresh(&app);
    Ok(())
}

/// 硬重启内核（提权 kickstart -k：kill mihomo + launchd 立即拉起），核心假死/controller
/// 失联时的手动入口（与 proxy_reconnect 软重启相对）。之前 enabled 则热重载 active 恢复代理。
#[tauri::command]
pub async fn proxy_restart_core(
    app: AppHandle,
    state: State<'_, ProxyState>,
) -> Result<(), String> {
    lifecycle::restart_core(&app, &state).await
}

/// 停止内核并移除 LaunchDaemon 托管（提权 bootout + 删 plist）：进程退出、开机自启移除，
/// 核心文件与订阅配置保留（下次开代理重新安装，再提权一次）。与 proxy_uninstall（另删全部
/// 运行文件）相对；与「关闭代理」（热重载 idle、进程常驻）亦不同。
#[tauri::command]
pub async fn proxy_stop_core(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    if !tun::plist_installed(&app) {
        lifecycle::reset_stopped_state(&app); // 幂等兜底：清可能残留的内存态
        return Ok(());
    }
    // 停止意图先行：作废 stop_core 乐观释放重试（bootout 后 controller 必不可达，防陈旧
    // 重试误报）+ 作废监测（提权弹框可 >60s，窗口内监测 tick reset_dead_state 会把状态打掉；
    // 用户随后取消弹框时 mihomo 实际仍在跑 active config 而 UI 已全显示关）+ 停流。
    state.release_gen.fetch_add(1, Ordering::Relaxed);
    invalidate_monitor(&state);
    app.state::<StreamRegistry>().cancel_all();
    if let Err(e) = tun::uninstall_launchdaemon(&app).await {
        ensure_monitor(&app); // 取消提权：进程未动（enabled 未变，UI 如实显示开），恢复看护
        return Err(e);
    }
    *state.run_params.lock().map_err(|e| e.to_string())? = None;
    lifecycle::reset_stopped_state(&app);
    Ok(())
}

/// 完全卸载：停代理 → 卸载 LaunchDaemon（提权一次，bootout 停 root mihomo + 删 plist）→
/// 清理核心运行文件。前端「完全卸载」入口；订阅与端口配置保留（重装无需重配）。
#[tauri::command]
pub async fn proxy_uninstall(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    if state.enabled.load(Ordering::Relaxed) {
        stop_core(&app, &state).await?; // 热重载 idle 释放 TUN + 停监测/流（idle 诊断流随进程退出自灭）
    }
    // 作废 stop_core 乐观释放重试：bootout 后 controller 必不可达，防陈旧重试误报
    state.release_gen.fetch_add(1, Ordering::Relaxed);
    if tun::plist_installed(&app) {
        tun::uninstall_launchdaemon(&app).await?;
    }
    *state.run_params.lock().map_err(|e| e.to_string())? = None;
    // 复位基元统一收尾（含此前手写复位缺的 invalidate_monitor/cancel_all）
    lifecycle::reset_stopped_state(&app);
    core::remove_runtime_files(&app)?;
    clear_core_update(&app);
    Ok(())
}

/// 订阅拉取结果：proxies 数量 + 到期时间（unix 秒，None = 订阅方未提供）
/// + 通用格式转换跳过行数（0 = Clash YAML 或全部识别）。
#[derive(Serialize)]
pub struct SubUpdateResult {
    pub count: usize,
    pub expire: Option<i64>,
    pub skipped: usize,
}

/// 拉取订阅并持久化（subs/<id>.yaml），返回节点数与到期时间；核心运行中则热重载。
/// emit `proxy-subscription-updated`(id)：激活订阅被更新后节点列表整体替换，前端
/// （含自动更新等非用户触发路径）据此刷新列表与测速缓存。
#[tauri::command]
pub async fn proxy_update_subscription(
    app: AppHandle,
    state: State<'_, ProxyState>,
    id: String,
    url: String,
) -> Result<SubUpdateResult, String> {
    let fetched = subscription::fetch(&url).await?;
    subscription::save(&app, &id, &fetched.text)?;
    reload_running_config(&app, &state).await?;
    let _ = app.emit("proxy-subscription-updated", id);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        menu::refresh_proxy_menu(&app2).await;
    });
    Ok(SubUpdateResult {
        count: fetched.count,
        expire: fetched.expire,
        skipped: fetched.skipped,
    })
}

/// 删除订阅持久化文件；核心运行中则热重载。
/// `new_active_sub_id`：删除后新的激活订阅 id（删的若非激活则与当前一致），
/// 在热重载前写入 run_params，使 build_run_config 用新激活订阅重建 config。
#[tauri::command]
pub async fn proxy_remove_subscription(
    app: AppHandle,
    state: State<'_, ProxyState>,
    id: String,
    new_active_sub_id: String,
) -> Result<(), String> {
    // 记录切换前的激活订阅：仅当激活项真的变化时才通知前端重拉节点
    let previous_active = state
        .run_params
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.active_sub_id.clone()));
    subscription::remove(&app, &id)?;
    if let Ok(mut guard) = state.run_params.lock() {
        if let Some(p) = guard.as_mut() {
            p.active_sub_id = new_active_sub_id.clone();
        }
    }
    reload_running_config(&app, &state).await?;
    // 前端据此在热重载完成后重拉节点：config watch 的立即加载与 reload 并发，
    // GET 可能先于新配置生效返回旧节点（主视图激活时尤其明显）。删非激活订阅时
    // 节点集合未变，不通知（避免回主视图时空重拉一次）。
    if previous_active.as_deref() != Some(new_active_sub_id.as_str()) {
        let _ = app.emit("proxy-active-subscription-changed", new_active_sub_id);
    }
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        menu::refresh_proxy_menu(&app2).await;
    });
    Ok(())
}

/// 切换激活订阅：更新 run_params.active_sub_id + 热重载（核心运行中，含 idle 常驻）。
/// 仅激活订阅的节点参与合并，切换即重建 mihomo config（节点列表随之变更）。
#[tauri::command]
pub async fn proxy_set_active_subscription(
    app: AppHandle,
    state: State<'_, ProxyState>,
    id: String,
) -> Result<(), String> {
    if let Ok(mut guard) = state.run_params.lock() {
        if let Some(p) = guard.as_mut() {
            p.active_sub_id = id.clone();
        }
    }
    reload_running_config(&app, &state).await?;
    // 热重载完成后再通知前端重拉节点：config watch 的立即加载与 reload 并发，
    // GET 可能先于新配置生效返回旧订阅节点
    let _ = app.emit("proxy-active-subscription-changed", id);
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        menu::refresh_proxy_menu(&app2).await;
    });
    Ok(())
}

/// GET /proxies → 完整代理树。未开代理时返回空。
#[tauri::command]
pub async fn proxy_get_proxies(state: State<'_, ProxyState>) -> Result<Value, String> {
    let Some((port, secret)) = controller_creds_opt(&state) else {
        return Ok(serde_json::json!({ "proxies": {} }));
    };
    let base = format!("http://127.0.0.1:{port}");
    controller::get_proxies(&base, &secret).await
}

/// 同步菜单栏订阅快照（前端 config watch 调用）：订阅列表 + 激活 id 以 config 为单一
/// 真相源，避免 Rust 直读 config.json 撞前端 300ms 落盘防抖（切换订阅后菜单读到旧值）。
/// 订阅项由前端附 proxyCount，菜单据此过滤无节点的草稿订阅。
#[tauri::command]
pub fn proxy_sync_menu_state(
    app: AppHandle,
    state: State<'_, ProxyState>,
    subscriptions: Vec<MenuSubscription>,
    active_sub_id: String,
) {
    *crate::runtime::lock_or_recover(&state.menu_state) = Some(MenuStateSnapshot {
        subscriptions,
        active_sub_id,
    });
    crate::runtime::menubar::refresh(&app);
}

/// 节点传输层详情（协议/网络/插件等）：读订阅 YAML 逐节点提取，供节点行副标题。
/// 订阅未拉取/解析失败返回空 map（副标题是增强信息，不构成错误）。
/// 读文件 + 整份 YAML 解析放 spawn_blocking：大订阅解析可达数十 ms，不能占 async worker。
#[tauri::command]
pub async fn proxy_node_details(
    app: AppHandle,
    id: String,
) -> Result<subscription::NodeDetailMap, String> {
    tauri::async_runtime::spawn_blocking(move || subscription::node_details(&app, &id))
        .await
        .map_err(|e| e.to_string())
}

/// PUT /proxies/{group} → 在 selector 分组选择节点。
#[tauri::command]
pub async fn proxy_select_proxy(
    app: AppHandle,
    state: State<'_, ProxyState>,
    group: String,
    name: String,
) -> Result<(), String> {
    let (base, secret) = controller_endpoint(&state)?;
    controller::select_proxy(&base, &secret, &group, &name).await?;
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        menu::refresh_proxy_menu(&app2).await;
    });
    Ok(())
}

/// 流式测速单个结果（Channel 推送）：delay=0 表示测速失败/超时。
#[derive(Serialize)]
pub struct DelayResult {
    pub name: String,
    pub delay: u32,
}

/// 单组测速并发上限：与 mihomo 自身 healthcheck 的 `SetLimit(10)` 对齐。无上限时
/// N 节点订阅会瞬间发起 N 个出站握手——CPU/网络尖峰、端口压力，且相互争抢会让
/// 延迟整体偏高（测速失真）；死节点仍有 5s 超时，不会阻塞好节点。
const DELAY_TEST_CONCURRENCY: usize = 10;

/// 流式批量测速：并发对全组每个节点调 `/proxies/{name}/delay`，测完一个即经 Channel 推送，
/// 前端增量更新 delayMap。替代 mihomo 批量端点 `/group/{name}/delay`——后者需等全组（含 5s
/// 超时的死节点）结算才一次返回，好节点被拖累致整体等 5-8s；流式下好节点百毫秒级即显示。
/// 同时在飞的请求数受 `DELAY_TEST_CONCURRENCY` 限制（对齐 mihomo healthcheck 的并发度）。
#[tauri::command]
pub async fn proxy_test_group_delay_stream(
    state: State<'_, ProxyState>,
    group: String,
    on_event: Channel<DelayResult>,
) -> Result<(), String> {
    let (base, secret) = controller_endpoint(&state)?;
    // 取全组节点列表（一次 GET /proxies，响应结构 { proxies: { [group]: { all: [...] } } }）
    let proxies = controller::get_proxies(&base, &secret).await?;
    let nodes: Vec<String> = proxies
        .get("proxies")
        .and_then(|p| p.get(group.as_str()))
        .and_then(|g| g.get("all"))
        .and_then(|a| a.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    // 并发测速：每节点独立 spawn，测完即推送，死节点 5s 超时不阻塞好节点。
    // base/secret 是 String 需 Arc 共享不可克隆所有权；Channel 本身 impl Clone（内部已含 Arc）。
    // 信号量把同时在飞的请求压到 DELAY_TEST_CONCURRENCY：大订阅不再瞬间打出数百个出站握手。
    let base = Arc::new(base);
    let secret = Arc::new(secret);
    let permits = Arc::new(Semaphore::new(DELAY_TEST_CONCURRENCY));
    let mut set = JoinSet::new();
    for name in nodes {
        let permit = permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|e| format!("测速并发控制失败: {e}"))?;
        let (base, secret, on_event) = (base.clone(), secret.clone(), on_event.clone());
        set.spawn(async move {
            let _permit = permit;
            let delay = controller::test_delay(&base, &secret, &name)
                .await
                .unwrap_or(0);
            let _ = on_event.send(DelayResult { name, delay });
        });
    }
    while set.join_next().await.is_some() {}
    Ok(())
}

/// PATCH /configs → 切换规则模式。
#[tauri::command]
pub async fn proxy_set_mode(
    app: AppHandle,
    state: State<'_, ProxyState>,
    mode: String,
) -> Result<(), String> {
    let cur = state
        .run_params
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|p| p.mode.clone()))
        .unwrap_or_default();
    if cur == mode {
        return Ok(());
    }
    let (base, secret) = controller_endpoint(&state)?;
    controller::set_mode(&base, &secret, &mode).await?;
    if let Ok(mut guard) = state.run_params.lock() {
        if let Some(p) = guard.as_mut() {
            p.mode = mode.clone();
        }
    }
    let _ = app.emit("proxy-mode", mode);
    crate::runtime::menubar::refresh(&app);
    Ok(())
}

/// 免提权软重启（热重载 active config）。启用尾部与 start_core/restart_core 共用
/// enable_active（verify 窗口守卫 + 热重载 + 同步 TUN 验证 + run_params 落栈 + 监测）。
#[tauri::command]
pub async fn proxy_reconnect(app: AppHandle, state: State<'_, ProxyState>) -> Result<(), String> {
    let mut params = state
        .run_params
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or_else(|| "代理未开启".to_string())?;
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    if !root_mihomo_running(&app) {
        return Err("代理核心已退出，请关闭后重新开启".into());
    }
    if !controller::check_auth(&base, &params.secret)
        .await
        .unwrap_or(false)
    {
        return Err("代理核心无响应，请关闭后重新开启".into());
    }
    params.tun = true;
    enable_active(&app, &state, &params).await?;
    state.tun_active.store(true, Ordering::Relaxed);
    let _ = app.emit("proxy-enabled", true);
    Ok(())
}

/// GET /rules → 分流规则列表。
#[tauri::command]
pub async fn proxy_get_rules(state: State<'_, ProxyState>) -> Result<Value, String> {
    let Some((port, secret)) = controller_creds_opt(&state) else {
        return Ok(serde_json::json!({ "rules": [] }));
    };
    let base = format!("http://127.0.0.1:{port}");
    Ok(controller::get_rules(&base, &secret)
        .await
        .unwrap_or_else(|_| serde_json::json!({ "rules": [] })))
}

/// 开 /traffic WS 流。
#[tauri::command]
pub async fn proxy_traffic_stream(
    app: AppHandle,
    state: State<'_, ProxyState>,
    on_event: Channel<TrafficFrame>,
) -> Result<(), String> {
    let Some((port, secret)) = controller_creds_opt(&state) else {
        return Ok(());
    };
    let token = app
        .state::<StreamRegistry>()
        .register(stream::ID_TRAFFIC.into());
    tauri::async_runtime::spawn(async move {
        stream::traffic_loop(port, &secret, token, on_event).await;
    });
    Ok(())
}

/// 开 /connections WS 流。
#[tauri::command]
pub async fn proxy_connections_stream(
    app: AppHandle,
    state: State<'_, ProxyState>,
    on_event: Channel<Value>,
) -> Result<(), String> {
    let Some((port, secret)) = controller_creds_opt(&state) else {
        return Ok(());
    };
    let token = app
        .state::<StreamRegistry>()
        .register(stream::ID_CONNECTIONS.into());
    tauri::async_runtime::spawn(async move {
        stream::connections_loop(port, &secret, token, on_event).await;
    });
    Ok(())
}

/// 开 /logs WS 流。
#[tauri::command]
pub async fn proxy_logs_stream(
    app: AppHandle,
    state: State<'_, ProxyState>,
    level: String,
    on_event: Channel<LogFrame>,
) -> Result<(), String> {
    let Some((port, secret)) = controller_creds_opt(&state) else {
        return Ok(());
    };
    let token = app
        .state::<StreamRegistry>()
        .register(stream::ID_LOGS.into());
    tauri::async_runtime::spawn(async move {
        stream::logs_loop(port, &secret, &level, token, on_event).await;
    });
    Ok(())
}

/// 停止指定 WS 流。
#[tauri::command]
pub async fn proxy_stop_stream(state: State<'_, StreamRegistry>, id: String) -> Result<(), String> {
    state.cancel(&id);
    Ok(())
}

/// Proxy 扩展。
pub struct ProxyExtension;

#[async_trait::async_trait]
impl Extension for ProxyExtension {
    fn id(&self) -> &'static str {
        "proxy"
    }

    async fn setup(&self, app: &AppHandle) -> tauri::Result<()> {
        app.manage(ProxyState {
            enabled: AtomicBool::new(false),
            run_params: Mutex::new(None),
            tun_active: AtomicBool::new(false),
            node_menu: Mutex::new(None),
            menu_state: Mutex::new(None),
            monitor_gen: AtomicU64::new(0),
            monitor_spawned_gen: AtomicU64::new(u64::MAX), // 初始无 task：任意代都不等于「已 spawn」
            release_gen: AtomicU64::new(0),
            log_verify_window: AtomicBool::new(false),
            menubar_visible: AtomicBool::new(false),
            core_update: Mutex::new(None),
        });
        app.manage(StreamRegistry::default());
        menu::register();
        lifecycle::observe_tun_taken(app);
        // dev 变体无常驻语义：LaunchDaemon 随 app 退出清理（bootout + 删 plist，提权弹框
        // 可取消，取消则残留由下次开代理 reconnect 复用/退出再清）。prod 的常驻是设计意图
        // （app 退出不影响代理 + 开机自启），不清理。tauri dev 改码重载走 SIGKILL 不触发
        // Exit 钩子，开发迭代不受提权弹框打扰。
        // 变体判定用 identifier `.dev` 后缀而非 cfg!(debug_assertions)：`tauri build --debug`
        // 产物是 debug 断言开 + 正式版 identifier，按 cfg 判定会让它每次退出都按 dev 语义
        // 弹框删正式版 daemon，破坏 prod 常驻契约（sibling_identifier 同款后缀判定）。
        // block_on 外套 60s 超时：Exit 钩子在主线程同步执行，提权弹框无人值守时不得无限
        // 钉死退出——超时放行退出，daemon 残留由下次开代理 install 接管清理（与取消弹框
        // 同路径）。
        if app.config().identifier.ends_with(".dev") {
            crate::runtime::exit::register(Arc::new(|app: &AppHandle| {
                if tun::plist_installed(app) {
                    match tauri::async_runtime::block_on(tokio::time::timeout(
                        std::time::Duration::from_secs(60),
                        tun::uninstall_launchdaemon(app),
                    )) {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => {
                            log::debug!("[proxy] dev 退出清理 LaunchDaemon 未完成: {e}")
                        }
                        Err(_) => {
                            log::debug!("[proxy] dev 退出清理超时（60s），残留由下次开代理接管清理")
                        }
                    }
                }
            }));
        }
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            lifecycle::reconnect_root_mihomo(&app2).await;
            let _ = core::ensure_geo_files(&app2).await;
        });
        // 启动静默检查核心更新：更新入口藏在设置子视图，不主动提示等于没有。延后 3s
        // 避开启动网络高峰（对齐应用自身更新检查节奏）；未下载核心时无版本可比，跳过。
        let app3 = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if core::core_status(&app3).downloaded {
                publish_core_update(&app3, &core::check_update(&app3).await);
            }
        });
        Ok(())
    }
}
