use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc, LazyLock, Mutex,
};

use crate::runtime::lock_or_recover;

/// 显示主窗口。
///
/// 编排：可见性状态 → 捕获原前台 PID → Space 迁移 + 前置 → makeKey →
/// click_monitor → 延迟刷新事件捕获。NonactivatingPanel + LSUIElement 组合下
/// 显示不抢 NSApp active，原前台应用的菜单栏 / 聚焦视图 / Dock 高亮全程不变。
///
/// 取舍：不 `activate_app`——抢 active 会让原 app resign（聚焦视图消失、
/// 界面态突变），打断感强于「面板下偶发 hover 穿透」。hide 时
/// `restore_captured` 交还 first responder。滚动穿透靠 present 内先恢复
/// `ignoresMouseEvents` 再露脸 + show 后延迟刷新 event capture 双重兜底。
pub fn show_main(app: &tauri::AppHandle) {
    use tauri::Manager;
    crate::runtime::shortcut::set_window_visible(true);

    #[cfg(target_os = "macos")]
    crate::platform::focus::capture_frontmost();

    if let Some(window) = app.get_webview_window("main") {
        #[cfg(target_os = "macos")]
        {
            // 1) Space Add  2) present（定位+capture_mouse+alpha=1+orderFront+event shape） 3) 再 Add
            // present_on_cursor_screen 已完整覆盖 level/capture_mouse/alpha/orderFront/event shape，
            // 无需再调 bring_to_front（历史遗留冗余，每次 show 多 3 次 SkyLight mach_msg IPC）。
            // 禁止在 present 之后调 Tauri show()——会按内部缓存位置把窗打回主屏
            crate::platform::skylight::add_webview_to_all_active_spaces(&window);
            crate::platform::window::present_on_cursor_screen(&window);
            crate::platform::skylight::add_webview_to_all_active_spaces(&window);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = window.show();
    }
    make_main_window_key(app);
    crate::platform::click_monitor::add(app);
    crate::platform::frontmost_watcher::add(app);

    // 延迟刷新事件捕获：菜单栏菜单关闭后窗口服务器 hit-test 表可能滞后，
    // 导致滚动事件穿透到下层应用窗口。延迟 150ms 后重设 event shape 强制刷新。
    #[cfg(target_os = "macos")]
    {
        let delayed = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            let main_app = delayed.clone();
            let _ = delayed.run_on_main_thread(move || {
                use tauri::Manager;
                if let Some(win) = main_app.get_webview_window("main") {
                    crate::platform::window::refresh_event_capture_if_visible(&win);
                }
            });
        });
    }
}

/// 显示主窗口（前端主动调用）。
///
/// 所有快捷键呼唤（含 main）统一由前端先切视图再调本命令 show：扩展快捷键切到目标
/// 扩展视图；main 从隐藏唤起先重置回搜索主界面（`window-home`）。确保窗口渲染第一帧
/// 就是目标视图（避免先合成上次的扩展视图再切换的闪现）。
#[tauri::command]
pub fn show_window(app: tauri::AppHandle) {
    // show_main 操作 NSWindow（cocoa API 必须 main thread），与 hide_window 同路径
    let _ = app.clone().run_on_main_thread(move || {
        show_main(&app);
    });
}

/// 唤醒冻结的 WKWebView 渲染时钟（前端渲染脉搏检测到冻结时调用，
/// 见 `src/utils/render-pulse.ts`）。仅窗口可见时执行——alpha 复位 1.0
/// 会把隐藏窗踢成可见，可见性以 `shortcut::WINDOW_VISIBLE` 权威状态复核。
#[tauri::command]
pub fn kick_webview_render(app: tauri::AppHandle) {
    let _ = app.clone().run_on_main_thread(move || {
        use tauri::Manager;
        if crate::runtime::shortcut::is_window_visible() {
            if let Some(win) = app.get_webview_window("main") {
                crate::platform::window::kick_webview_render(&win);
            }
        }
    });
}

/// 隐藏主窗口。
///
/// 编排：可见性状态 → 平台 hide（resignKey + alpha=0 + ignoresMouse，**不** orderOut）→
/// click_monitor 移除 → restore_captured（deactivate + activate 原前台 app，归还 first responder）。
pub fn hide_main(app: &tauri::AppHandle) {
    use tauri::{Emitter, Manager};

    let was_visible = crate::runtime::shortcut::is_window_visible();
    crate::runtime::shortcut::set_window_visible(false);

    #[cfg(target_os = "macos")]
    if let Some(window) = app.get_webview_window("main") {
        crate::platform::window::cancel_pending_present();
        crate::platform::window::hide_native(&window);
    }
    #[cfg(not(target_os = "macos"))]
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    crate::platform::click_monitor::remove();
    crate::platform::frontmost_watcher::remove();

    // panel 偷走 system key 后,原 app 虽仍是 frontmost,但 first responder
    // 已丢失。restore_captured 先 deactivate 触发系统重新评估 key window,
    // 再 activate 原 app 完整恢复 first responder(光标回到原输入框)。
    #[cfg(target_os = "macos")]
    crate::platform::focus::restore_captured();

    if was_visible {
        // 权威「已隐藏」广播：覆盖不经 hide_window 命令的直调路径（video 剪辑交接 /
        // 剪贴板粘贴 / 截图 / clean-mode / finder-ext）。前端据此收口瞬态浮层
        // （useFloating 监听 window-hidden）；window-hiding 仍保持前端隐藏前的
        // 同步编排语义（compositing 释放 / 搜索作废 / 剪贴板归位），两者不合并。
        let _ = app.emit("window-hidden", ());
    }
}

/// 将主窗口设为 key window。
pub fn make_main_window_key(app: &tauri::AppHandle) {
    use tauri::Manager;
    #[cfg(target_os = "macos")]
    if let Some(window) = app.get_webview_window("main") {
        crate::platform::window::make_key_window(&window);
    }
}

/// 主窗口框架级配置（panel 转换 + content 圆角）。
/// 在 lib.rs setup 内 bootstrap 之后调用一次。
#[cfg(target_os = "macos")]
pub fn configure_main_window(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    crate::platform::window::apply_main_window_style(&window);
}

#[cfg(not(target_os = "macos"))]
pub fn configure_main_window(_app: &tauri::AppHandle) {}

/// 返回当前用户的 home 目录路径。
#[tauri::command]
pub fn get_home_dir() -> String {
    dirs::home_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| String::from("/tmp"))
}

/// 一次 IPC 设置主窗口目标 frame，系统 animator 接管动画（NSAnimationContext）。
#[tauri::command]
pub fn set_main_frame(
    app: tauri::AppHandle,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    use tauri::Manager;
    let win = app
        .get_webview_window("main")
        .ok_or("main window not found")?;
    #[cfg(target_os = "macos")]
    {
        crate::platform::window::animate_frame(&win, x, y, width, height);
        // animator 扩高（顶边固定向下生长）后，窗口服务器 hit-test 表可能停留在
        // 动画前矩形——新增的底部区域点击穿透到下层应用，激活对方触发 blur 藏窗。
        // 动画（0.26s）完成后重刷 event capture，使 hit-test 对齐最终 frame。
        let delayed = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let main_app = delayed.clone();
            let _ = delayed.run_on_main_thread(move || {
                use tauri::Manager;
                if let Some(win) = main_app.get_webview_window("main") {
                    crate::platform::window::refresh_event_capture_if_visible(&win);
                }
            });
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = win.set_position(tauri::LogicalPosition::new(x, y));
        let _ = win.set_size(tauri::LogicalSize::new(width, height));
    }
    Ok(())
}

/// 返回主窗口高度天花板（placement/光标屏 visibleFrame × 0.9），与 set_main_frame
/// 的 Rust clamp 同源。内容封顶型扩展视图（如 screenshot OCR 输入框）据此推导内容上限，
/// 保证内容恒不超窗（窗口级零滚动）。
#[tauri::command]
pub fn get_window_max_height() -> Option<f64> {
    #[cfg(target_os = "macos")]
    return crate::platform::window::main_window_height_ceiling();
    #[cfg(not(target_os = "macos"))]
    None
}

/// 主窗口业务可见性（show_main/hide_main 维护的权威状态）。alpha=0 隐藏时 NSWindow
/// isVisible 仍可能为 true，勿用 Tauri is_visible 判定。前端高度管理在 focus 事件序列
/// 被 show 过程瞬时 blur 打乱时据此复核自愈（windowVisible 假阴性会令后续全部
/// adjust 被拦截，切换扩展后高度/位置停留旧值）。
#[tauri::command]
pub fn is_main_window_visible() -> bool {
    crate::runtime::shortcut::is_window_visible()
}

/// 主窗当前 frame 与 placement/光标屏 visibleFrame（均 Cocoa 逻辑坐标，y 向上、
/// origin 为底边）。前端高度管理（useExtensionHeight）的位置单一真相源：与
/// set_main_frame / animate_frame 同坐标系，避免 Tauri outerPosition（tao 转成
/// top-left 语义）与 NSWindow setFrame（Cocoa）的错位。maxHeight 为 auto 高度
/// 天花板（visibleFrame × 0.9，与 animate_frame clamp 同源）。
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MainFrameInfo {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// visibleFrame 底边 y（数值小的一方，扣菜单栏/Dock）
    pub vis_bottom_y: f64,
    /// visibleFrame 顶边 y（数值大的一方）
    pub vis_top_y: f64,
    pub max_height: f64,
}

#[tauri::command]
pub fn get_main_frame(app: tauri::AppHandle) -> Option<MainFrameInfo> {
    use tauri::Manager;
    let win = app.get_webview_window("main")?;
    #[cfg(target_os = "macos")]
    {
        // sync command 在主线程执行，NSWindow 读取安全
        let (frame, vis) = crate::platform::window::main_frame_and_vis(&win)?;
        Some(MainFrameInfo {
            x: frame.origin.x,
            y: frame.origin.y,
            width: frame.size.width,
            height: frame.size.height,
            vis_bottom_y: vis.origin.y,
            vis_top_y: vis.origin.y + vis.size.height,
            max_height: crate::platform::window::height_ceiling(vis),
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = win;
        None
    }
}

/// 打开目录选择器（NSOpenPanel，sheet 挂主窗）。
/// 返回用户选择的目录路径，取消则返回空字符串。
#[tauri::command]
pub async fn pick_directory(app: tauri::AppHandle) -> Result<String, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
    let app_clone = app.clone();
    app.run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        crate::platform::window::pick_paths_modal(
            &app_clone,
            crate::platform::window::PickOptions::directory(),
            move |paths| {
                let _ = tx.send(paths);
            },
        );
        #[cfg(not(target_os = "macos"))]
        let _ = tx.send(Vec::new());
    })
    .map_err(|e| e.to_string())?;

    // sheet completion（主线程）→ mpsc → blocking 线程转 async；用户操作时长不可控，
    // 不得短超时截断（超时会丢选择且 sheet 仍开着）
    let paths = tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())??;
    Ok(paths.into_iter().next().unwrap_or_default())
}

/// 打开文件选择器（NSOpenPanel，sheet 挂主窗）。
/// `can_choose_directories`：同时允许选择目录（混合多选；如压缩选源）。
/// `allowed_extensions`：扩展名列表（无点号；空 = 不限制；仅作用于文件）。
/// 取消返回空数组。
#[tauri::command]
pub async fn pick_files(
    app: tauri::AppHandle,
    allows_multiple: bool,
    can_choose_directories: bool,
    allowed_extensions: Vec<String>,
) -> Result<Vec<String>, String> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<String>>();
    let app_clone = app.clone();
    app.run_on_main_thread(move || {
        #[cfg(target_os = "macos")]
        crate::platform::window::pick_paths_modal(
            &app_clone,
            crate::platform::window::PickOptions::files(
                allows_multiple,
                can_choose_directories,
                allowed_extensions,
            ),
            move |paths| {
                let _ = tx.send(paths);
            },
        );
        #[cfg(not(target_os = "macos"))]
        let _ = tx.send(Vec::new());
    })
    .map_err(|e| e.to_string())?;

    tauri::async_runtime::spawn_blocking(move || rx.recv().map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

/// 设置所有窗口外观（appearance）：`auto` 跟随系统 / `light` / `dark`。
/// 主题切换时由前端 theme.ts 调用，对 main 及所有已存在的窗口统一应用。
#[tauri::command]
pub fn set_window_appearance(app: tauri::AppHandle, mode: String) {
    use tauri::{Emitter, Manager};
    let mode_for_emit = mode.clone();
    // run_on_main_thread 借用 self 但闭包 move 了 app_for_windows，
    // 故在 clone 上调用 + 再 clone 传入闭包（AppHandle clone 开销低）。
    let app_for_windows = app.clone();
    let _ = app_for_windows.clone().run_on_main_thread(move || {
        for (_label, window) in app_for_windows.webview_windows() {
            #[cfg(target_os = "macos")]
            crate::platform::window::apply_window_appearance(&window, &mode);
            #[cfg(not(target_os = "macos"))]
            let _ = (&window, &mode);
        }
    });
    // 广播主题变更：invisible 子窗口（screenshot/window-switcher）的 setAppearance 不会触发
    // WKWebView matchMedia change 事件，pin 窗口根本没有 setAppearance。
    // 统一靠事件通知所有子窗口前端更新 DOM data-theme。
    let _ = app.emit("appearance-changed", &mode_for_emit);
}

/// 返回缓存的 appearance mode（auto/light/dark）。子窗口前端读取以对齐 main 的强制主题，
/// 替代不可靠的 matchMedia（子窗口未设 setAppearance，prefers-color-scheme 跟随系统）。
#[tauri::command]
pub fn get_cached_appearance() -> Option<String> {
    crate::platform::window::cached_appearance()
}

/// 退出应用（设置页「退出」等）。
#[tauri::command]
pub fn quit_app(app_handle: tauri::AppHandle) {
    log::info!("Quitting app...");
    app_handle.exit(0);
}

/// WebContent 内存阈值（字节）：350M ≈ 日常水位（~80M）的 4 倍。
/// 超此值说明 tile backing 大量累积（密集扩展视图遍历），reload 是唯一回收手段。
const WC_RELOAD_THRESHOLD: u64 = 350 * 1024 * 1024;

// ── WebContent 重载守卫（扩展贡献）──────────────────────────────────────────
// 镜像 menubar.rs 注册范式（LazyLock<Mutex<Vec>> + free function）。
// 扩展 setup 内注册守卫：返回 true = webview 正承载不可中断的流式工作
// （如 agent run 的 Channel 事件流，navigate 即断），重载延迟到守卫解除。

type ReloadGuard = Arc<dyn Fn() -> bool + Send + Sync>;

static RELOAD_GUARDS: LazyLock<Mutex<Vec<ReloadGuard>>> = LazyLock::new(|| Mutex::new(Vec::new()));

/// 注册重载守卫（扩展 setup 内调用）。
pub fn register_reload_guard(guard: ReloadGuard) {
    lock_or_recover(&RELOAD_GUARDS).push(guard);
}

/// 是否有守卫否决重载。锁内仅克隆句柄、锁外调用（防守卫回调内重入注册死锁）。
fn reload_deferred() -> bool {
    let guards: Vec<ReloadGuard> = lock_or_recover(&RELOAD_GUARDS).clone();
    guards.iter().any(|g| g())
}

/// 重载检查线程代次：每次 hide 自增。守卫等待期可长达整个 agent run，
/// 期间多次 hide/show 循环会叠加多个等待线程——代次过期（有更新的 hide 接管）即退出，
/// 最新线程独占重载职责，避免多线程连环 navigate。
static RELOAD_GEN: AtomicU64 = AtomicU64::new(0);

/// 本 app WebContent 的 physical footprint（字节），多 webview（主窗 + pin /
/// video clip 等运行期窗口）取最重者，与重载阈值对比语义一致。
///
/// 精确口径：主线程经 `_webProcessIdentifier` SPI 收集全部 webview 的 WebContent
/// pid——WebContent 归属的唯一精确途径（外部进程级归属 rpid/环境变量/文件映射均
/// 被 SIP 封锁，启动时间启发式会把其它 app 的 WebContent 吃进来，Safari 多标签
/// 等重量级存在会误触发 hide 后重载）。SPI 不可用（空集合）或主线程调度超时时
/// 保守回退启动时间扫描口径（[`webcontent_footprint_scan`]：误差方向单一，只会
/// 误触发、不会漏检自己的超标）。
pub fn webcontent_footprint(app: &tauri::AppHandle) -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel::<Vec<i32>>();
        let collector = app.clone();
        let dispatched = app.clone().run_on_main_thread(move || {
            use tauri::Manager;
            let pids: Vec<i32> = collector
                .webview_windows()
                .values()
                .filter_map(crate::platform::mem::webview_webcontent_pid)
                .collect();
            let _ = tx.send(pids);
        });
        if dispatched.is_ok() {
            if let Ok(pids) = rx.recv_timeout(std::time::Duration::from_secs(1)) {
                if !pids.is_empty() {
                    if let Some(m) = pids
                        .iter()
                        .filter_map(|&p| crate::platform::mem::footprint_by_pid(p))
                        .max()
                    {
                        if cfg!(debug_assertions) {
                            eprintln!(
                                "[mem] webcontent fp={:.0}MB (exact, {} pids)",
                                m as f64 / 1_048_576.0,
                                pids.len()
                            );
                        }
                        return Some(m);
                    }
                    // pid 已知但 rusage 全读失败（进程刚退出）→ 扫描兜底
                }
            }
        }
        let fp = crate::platform::mem::webcontent_footprint_scan();
        if let Some(f) = fp {
            if cfg!(debug_assertions) {
                eprintln!(
                    "[mem] webcontent fp={:.0}MB (scan fallback)",
                    f as f64 / 1_048_576.0
                );
            }
        }
        fp
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        None
    }
}

/// 窗口隐藏后异步检查 WebContent footprint，超阈值时 navigate blank → 原 URL。
///
/// WKWebView 的 `reload()` / `location.reload()` 不释放 tile backing（IOSurface），
/// 必须先 navigate 到空白页销毁旧 layer tree，再 navigate 回原 URL 重建。
/// 等同 Safari 内存压力下的 tab 重建。用 detached OS thread（不占 tokio worker）。
/// 500ms 等 hide_main 设 alpha=0 完成，再读 footprint。
///
/// 超阈值后进入确认循环：3s 复测——agent 流式等场景的易失性合成面（volatile
/// IOSurface 峰值）数秒内自行回收，不应触发进程重建；守卫否决期间（agent run
/// 进行中）持续等待至 run 结束；窗口重新可见则放弃（重载会打断用户）。
/// navigate 前再守卫一次可见性，覆盖 hide → show → 重载的竞态。
pub fn maybe_reload_webview(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    {
        use tauri::Manager;
        let app = app.clone();
        let gen = RELOAD_GEN.fetch_add(1, Ordering::AcqRel);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let Some(fp) = webcontent_footprint(&app) else {
                return;
            };
            if fp <= WC_RELOAD_THRESHOLD {
                return;
            }
            loop {
                std::thread::sleep(std::time::Duration::from_secs(3));
                if RELOAD_GEN.load(Ordering::Acquire) != gen {
                    return;
                }
                if crate::runtime::shortcut::is_window_visible() {
                    log::info!(
                        "[mem] WebContent {:.0} MB > {} MB 但窗口已重新可见，跳过 reload",
                        fp as f64 / 1_048_576.0,
                        WC_RELOAD_THRESHOLD / 1_048_576
                    );
                    return;
                }
                if reload_deferred() {
                    continue;
                }
                let Some(fp2) = webcontent_footprint(&app) else {
                    return;
                };
                if fp2 <= WC_RELOAD_THRESHOLD {
                    log::info!(
                        "[mem] WebContent {:.0} MB 峰值已自行回收至 {:.0} MB，跳过 reload",
                        fp as f64 / 1_048_576.0,
                        fp2 as f64 / 1_048_576.0
                    );
                    return;
                }
                log::info!(
                    "[mem] WebContent {:.0} MB > {} MB → reload webview",
                    fp2 as f64 / 1_048_576.0,
                    WC_RELOAD_THRESHOLD / 1_048_576
                );
                if let Some(win) = app.get_webview_window("main") {
                    if crate::runtime::shortcut::is_window_visible() {
                        return;
                    }
                    if let Ok(url) = win.url() {
                        // blank 销毁旧 layer tree（释放 tile backing），再导回原 URL 重建
                        let _ = win.navigate(tauri::Url::parse("about:blank").unwrap());
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        let _ = win.navigate(url);
                    }
                }
                return;
            }
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
    }
}
