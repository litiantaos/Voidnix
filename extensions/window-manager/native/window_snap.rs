// Window snap: mouse enters the screen top trigger zone → show the Vue layout panel
// → user clicks a zone → invoke set_frontmost_window_layout → apply layout → hide panel.
//
// Rust 只负责：
//   - NSEvent global/local monitor 捕获 mouseMoved
//   - 触发区检测 + 面板显示 / 鼠标离开面板后自动收起（指针轮询看护 + 宽限期）
//   - 通过 window.eval() 注入自定义尺寸与 hover 坐标
//
// 面板 UI 完全由 Vue 渲染（SnapPanel.vue），hover 和 click 由 CSS/DOM 处理。
// 布局面板与切换面板共用 `window-switcher` overlay 窗口，但显隐完全独立：
// 本模块只负责布局面板，切换面板由 window_switcher 的快捷键路径驱动。

#[cfg(target_os = "macos")]
mod inner {
    use crate::runtime::lock_or_recover;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use objc2::runtime::AnyObject;
    use objc2::ClassType;
    use objc2_app_kit::{NSEvent, NSWindow};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use tauri::{AppHandle, Manager, WebviewWindow};

    use crate::extensions::window_manager::platform::do_get_screens;
    use crate::extensions::window_manager::ScreenInfo;

    // ── 静态状态 ──────────────────────────────────────────────────────────

    /// 配对持有 monitor 对象 + 其 handler block（H5，同 click_monitor.rs）。
    /// 旧实现 `mem::forget(block)` 让 RcBlock 泄漏且 monitor 未 retain 导致悬垂指针；
    /// 改为配对存储 + 显式 retain，remove 时 drop RcBlock + release monitor。
    struct MonitorHandles {
        global_monitor: *mut AnyObject,
        #[allow(dead_code)]
        global_block: block2::RcBlock<dyn Fn(*mut AnyObject)>,
        local_monitor: *mut AnyObject,
        #[allow(dead_code)]
        local_block: block2::RcBlock<dyn Fn(*mut AnyObject) -> *mut AnyObject>,
    }
    unsafe impl Send for MonitorHandles {}
    unsafe impl Sync for MonitorHandles {}

    static ENABLED: AtomicBool = AtomicBool::new(false);
    /// 收起后面板不再立即重开，直到鼠标离开顶部触发区；否则停在顶部时轻微抖动会反复唤起。
    static TRIGGER_SUPPRESS: AtomicBool = AtomicBool::new(false);
    /// 鼠标是否已进入过面板：进入前给一段从触发区下移到面板的宽限期；
    /// 进入后一旦离开面板立即收起。
    static ENTERED: AtomicBool = AtomicBool::new(false);
    static APP: Mutex<Option<AppHandle>> = Mutex::new(None);
    static MONITOR: Mutex<Option<MonitorHandles>> = Mutex::new(None);

    struct SnapState {
        custom_width: f64,
        custom_height: f64,
        visible: bool,
    }

    static STATE: Mutex<SnapState> = Mutex::new(SnapState {
        custom_width: 1200.0,
        custom_height: 800.0,
        visible: false,
    });

    /// 面板呈现时刻：宽限期内允许鼠标从触发区下移到面板。
    static SHOWN_AT: Mutex<Option<Instant>> = Mutex::new(None);
    /// 看护轮次：每次呈现自增，旧轮次的迟到回调不得影响新面板。
    static WATCHDOG_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    // ── 常量 ──────────────────────────────────────────────────────────────

    const TRIGGER_ZONE_HEIGHT: f64 = 6.0;
    const PANEL_TOP_GAP: f64 = 8.0;
    /// 触发后必须在此时长内把鼠标移进面板，否则视为只是路过，自动收起——
    /// 否则鼠标停在菜单栏（触发区内）时面板会常驻并占着 key。
    /// 面板顶边在菜单栏下方（约 47px），500ms 内从屏幕顶缘移到面板对慢速手不够；
    /// 2s 给足「看到面板 → 下移进入」的余量，同时路过顶部的面板不会久留。
    const HOVER_ENTER_GRACE_MS: u64 = 2000;
    /// 面板可交互区外扩：鼠标贴着面板边缘 / 在面板下方 10px 内仍视为在面板上。
    const PANEL_HIT_MARGIN: f64 = 10.0;
    /// 面板呈现期间的指针看护间隔（轮询 hover / 移出检测）。
    const WATCHDOG_INTERVAL_MS: u64 = 60;

    /// 与 SnapPanel.vue 同步：p-3×2 + n×w-14 + (n-1)×gap-3；高 p-3×2 + h-14 = 80。
    /// n = 5（单屏）/ 6（多屏，末组 prev/next display）。
    fn group_count(screen_count: usize) -> usize {
        if screen_count > 1 {
            6
        } else {
            5
        }
    }

    fn panel_width_for(screen_count: usize) -> f64 {
        let n = group_count(screen_count) as f64;
        24.0 + n * 56.0 + (n - 1.0) * 12.0
    }

    fn panel_height() -> f64 {
        80.0
    }

    fn current_screen_count() -> usize {
        do_get_screens().len().max(1)
    }

    // ── 屏幕工具 ──────────────────────────────────────────────────────────

    fn screen_top_inset(screen: &ScreenInfo) -> f64 {
        let Some(mtm) = objc2_foundation::MainThreadMarker::new() else {
            return 0.0;
        };
        let screens = objc2_app_kit::NSScreen::screens(mtm);
        for s in screens.iter() {
            let frame = s.frame();
            if (frame.origin.x - screen.x).abs() < 1.0 && (frame.origin.y - screen.y).abs() < 1.0 {
                let visible = s.visibleFrame();
                let frame_top = frame.origin.y + frame.size.height;
                let visible_top = visible.origin.y + visible.size.height;
                return (frame_top - visible_top).max(0.0);
            }
        }
        0.0
    }

    fn find_screen_for_point(mx: f64, my: f64) -> Option<ScreenInfo> {
        let screens = do_get_screens();
        screens
            .iter()
            .find(|s| mx >= s.x && mx <= s.x + s.width && my >= s.y && my <= s.y + s.height)
            .cloned()
    }

    fn compute_panel_rect(screen: &ScreenInfo) -> NSRect {
        let w = panel_width_for(current_screen_count());
        let h = panel_height();
        let x = screen.x + (screen.width - w) / 2.0;
        let y = screen.y + screen.height - h - screen_top_inset(screen) - PANEL_TOP_GAP;
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    fn is_in_trigger_zone(mx: f64, my: f64, screen: &ScreenInfo) -> bool {
        let screen_top = screen.y + screen.height;
        let center_x = screen.x + screen.width / 2.0;
        my >= screen_top - TRIGGER_ZONE_HEIGHT && mx >= center_x - 100.0 && mx <= center_x + 100.0
    }

    fn is_in_panel_area(mx: f64, my: f64, screen: &ScreenInfo) -> bool {
        let rect = compute_panel_rect(screen);
        mx >= rect.origin.x - PANEL_HIT_MARGIN
            && mx <= rect.origin.x + rect.size.width + PANEL_HIT_MARGIN
            && my >= rect.origin.y - PANEL_HIT_MARGIN
            && my <= rect.origin.y + rect.size.height + PANEL_HIT_MARGIN
    }

    /// 面板接近通道：面板横向范围内、从面板下缘（含 10px）直到屏幕顶的竖直带。
    /// 触发后鼠标沿这条通道下移即可进入面板；离开通道视为放弃，立即收起。
    fn is_in_approach_area(mx: f64, my: f64, screen: &ScreenInfo) -> bool {
        let rect = compute_panel_rect(screen);
        mx >= rect.origin.x - PANEL_HIT_MARGIN
            && mx <= rect.origin.x + rect.size.width + PANEL_HIT_MARGIN
            && my >= rect.origin.y - PANEL_HIT_MARGIN
            && my <= screen.y + screen.height
    }

    /// 当前指针是否已在布局面板内（主线程）。
    ///
    /// 面板呈现可能晚于鼠标移动：用户先移到面板位置、面板后出现时不会再有
    /// mouseMoved 事件，单靠事件标记会把指针在面板内误判为「没进入」而超时收起。
    fn cursor_in_panel() -> bool {
        let (mx, my) = get_mouse_location();
        find_screen_for_point(mx, my).is_some_and(|s| is_in_panel_area(mx, my, &s))
    }

    /// 指针是否仍在顶部触发区（主线程）。
    fn cursor_in_trigger_zone() -> bool {
        let (mx, my) = get_mouse_location();
        find_screen_for_point(mx, my).is_some_and(|s| is_in_trigger_zone(mx, my, &s))
    }

    // ── 鼠标位置 ──────────────────────────────────────────────────────────

    fn get_mouse_location() -> (f64, f64) {
        // SAFETY: mouseLocation 是 NSEvent 类方法（无参数），返回当前全局鼠标坐标；
        // 在主线程调用（本函数由 main-thread monitor 回调链触发）
        unsafe {
            let loc: NSPoint = objc2::msg_send![NSEvent::class(), mouseLocation];
            (loc.x, loc.y)
        }
    }

    // ── 面板 show/hide ────────────────────────────────────────────────────

    /// 单窗口 overlay：布局面板和切换面板共用 `window-switcher` 这一 NSWindow/WebView。
    const OVERLAY_LABEL: &str = "window-switcher";
    fn get_snap_window(app: &AppHandle) -> Option<WebviewWindow> {
        app.get_webview_window(OVERLAY_LABEL)
    }

    /// 布局面板功能是否启用（顶部触发区监听开启）。
    pub fn is_enabled() -> bool {
        ENABLED.load(Ordering::SeqCst)
    }

    /// 布局面板当前是否可见。
    pub fn is_visible() -> bool {
        lock_or_recover(&STATE).visible
    }

    fn show_panel(app: &AppHandle) {
        // 切换面板打开期间不响应顶部悬停：两个面板互斥呈现，避免叠加与焦点互抢。
        if !ENABLED.load(Ordering::SeqCst)
            || crate::extensions::window_manager::window_switcher::is_switcher_visible()
        {
            return;
        }
        // 布局面板的窗口呈现 / 主窗避让 / 焦点记录统一由 overlay 宿主完成
        crate::extensions::window_manager::window_switcher::show_layout_panel(app);
    }

    /// 注入布局条数据并显示（由 overlay 宿主在同一窗口调用）。
    pub fn inject_show(app: &AppHandle) {
        // 布局面板开关关闭时，不把布局条注入同窗 overlay
        if !ENABLED.load(Ordering::SeqCst) {
            return;
        }
        {
            let mut state = lock_or_recover(&STATE);
            state.visible = true;
        }
        ENTERED.store(cursor_in_panel(), Ordering::SeqCst);
        TRIGGER_SUPPRESS.store(false, Ordering::SeqCst);
        *lock_or_recover(&SHOWN_AT) = Some(Instant::now());
        let state = lock_or_recover(&STATE);
        let cw = state.custom_width;
        let ch = state.custom_height;
        drop(state);
        let screen_count = current_screen_count();
        // 布局条在 overlay 内固定定位：距窗口顶部 = 菜单栏高度 + 间距，
        // 与 compute_panel_rect / is_in_panel_area 的同屏 inset 保持一致。
        let (mx, my) = get_mouse_location();
        let top = find_screen_for_point(mx, my)
            .map(|screen| screen_top_inset(&screen) + PANEL_TOP_GAP)
            .unwrap_or(PANEL_TOP_GAP);
        if let Some(window) = get_snap_window(app) {
            let _ = window.eval(format!(
                "window.__snapPanelData={{w:{},h:{},screens:{},top:{:.0}}};window.dispatchEvent(new CustomEvent('__snap_panel_show'));",
                cw as i32, ch as i32, screen_count, top
            ));
        }
        let gen = WATCHDOG_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        start_watchdog(app, gen);
    }

    /// 面板呈现期间的后台看护。
    ///
    /// 非激活的 NonactivatingPanel 上 `mouseMoved` 事件不可靠（实测面板呈现后
    /// NSEvent 全局 / 本地 monitor 均收不到），因此不能只靠鼠标事件判断「移出面板」。
    /// 这里按固定间隔在主线程轮询指针位置：
    ///   - 指针在面板内 → 标记已进入并转发 hover 坐标；
    ///   - 已进入后离开面板 / 触发后超过宽限仍未进入 → 收起面板。
    ///
    /// 面板隐藏即退出；每次呈现自增代次，旧轮次迟到回调直接丢弃。
    fn start_watchdog(app: &AppHandle, gen: u64) {
        let app = app.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(WATCHDOG_INTERVAL_MS));
            if WATCHDOG_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            let (tx, rx) = std::sync::mpsc::channel::<bool>();
            let app_for_main = app.clone();
            if app
                .run_on_main_thread(move || {
                    if WATCHDOG_GEN.load(Ordering::SeqCst) != gen || !is_visible() {
                        let _ = tx.send(false);
                        return;
                    }
                    let (mx, my) = get_mouse_location();
                    let screen = find_screen_for_point(mx, my);
                    let in_panel = screen.as_ref().is_some_and(|s| is_in_panel_area(mx, my, s));
                    if in_panel {
                        ENTERED.store(true, Ordering::SeqCst);
                        forward_mouse_to_snap_panel(mx, my);
                    } else {
                        let entered = ENTERED.load(Ordering::SeqCst);
                        // 未进入时只在「接近通道」（触发区 → 面板的竖直带）内等待；
                        // 已离开通道说明用户放弃，立即收起，避免长宽限让面板久留。
                        let in_approach = screen
                            .as_ref()
                            .is_some_and(|s| is_in_approach_area(mx, my, s));
                        let elapsed = lock_or_recover(&SHOWN_AT)
                            .map(|t| t.elapsed())
                            .unwrap_or_default();
                        if entered
                            || !in_approach
                            || elapsed >= Duration::from_millis(HOVER_ENTER_GRACE_MS)
                        {
                            hide_panel_now(&app_for_main);
                        }
                    }
                    let _ = tx.send(is_visible());
                })
                .is_err()
            {
                return;
            }
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(true) => continue,
                _ => return,
            }
        });
    }

    /// 离场前奏：让 Vue 先播自身收缩/淡出，再走 NSWindow alpha 淡出。
    pub fn inject_prehide(app: &AppHandle) {
        if let Some(window) = get_snap_window(app) {
            let _ = window.eval("window.dispatchEvent(new CustomEvent('__snap_panel_prehide'))");
        }
    }

    /// 立即清逻辑可见态（离场动画开始前），避免动画期间鼠标事件 / resignKey
    /// 重复触发收起。
    pub fn clear_visible() {
        WATCHDOG_GEN.fetch_add(1, Ordering::SeqCst);
        lock_or_recover(&STATE).visible = false;
        ENTERED.store(false, Ordering::SeqCst);
        // 只有「收起时指针仍在顶部触发区」（悬停路过 / 顶部失焦）才抑制重开；
        // 移出面板收起时指针已在别处，回顶应立即能再次唤出，不能等一次「离开触发区」。
        TRIGGER_SUPPRESS.store(cursor_in_trigger_zone(), Ordering::SeqCst);
        *lock_or_recover(&SHOWN_AT) = None;
    }

    /// 隐藏布局条（由 overlay 宿主在离场动画结束后调用）。
    pub fn inject_hide(app: &AppHandle) {
        clear_visible();
        if let Some(window) = get_snap_window(app) {
            let _ = window.eval("window.dispatchEvent(new CustomEvent('__snap_panel_hide'))");
        }
    }

    /// 主线程：请求收起布局面板（点布局 / 开关关闭 / 鼠标离开面板）。
    pub fn hide_panel_now(app: &AppHandle) {
        if !is_visible() {
            return;
        }
        clear_visible();
        crate::extensions::window_manager::window_switcher::hide_layout_panel(app, true);
    }

    // ── 鼠标事件 ──────────────────────────────────────────────────────────

    fn forward_mouse_to_snap_panel(mx: f64, my: f64) {
        let app_opt = lock_or_recover(&APP).clone();
        let Some(app) = app_opt else { return };
        let Some(window) = get_snap_window(&app) else {
            return;
        };
        let Ok(raw) = window.ns_window() else { return };
        let local_x;
        let local_y;
        // SAFETY: ns_window 经 as_ref().unwrap()（raw 来自 ns_window() Ok 分支，非空）；
        // frame 为 NSWindow 只读属性，返回栈上 NSRect（copy 语义）
        unsafe {
            let ns_window = raw.cast::<NSWindow>().as_ref().unwrap();
            let frame = ns_window.frame();
            local_x = mx - frame.origin.x;
            local_y = (frame.origin.y + frame.size.height) - my;
        }
        let _ = window.eval(format!(
            "window.__snapMouse={{x:{},y:{}}};window.dispatchEvent(new Event('__snap_mouse'));",
            local_x as i32, local_y as i32
        ));
    }

    fn on_mouse_moved() {
        if !ENABLED.load(Ordering::SeqCst) {
            return;
        }

        let (mx, my) = get_mouse_location();
        let screen = find_screen_for_point(mx, my);

        if is_visible() {
            let in_panel = screen.as_ref().is_some_and(|s| is_in_panel_area(mx, my, s));
            if in_panel {
                // 已进入面板：后续一旦离开立即收起
                ENTERED.store(true, Ordering::SeqCst);
                forward_mouse_to_snap_panel(mx, my);
                return;
            }
            // 进入前只在「接近通道」（触发区 → 面板的竖直带）内等待；超时收起由
            // 看护线程兜底（面板呈现后 mouseMoved 事件不可靠，事件路径仅作快速响应）
            let in_approach = screen
                .as_ref()
                .is_some_and(|s| is_in_approach_area(mx, my, s));
            let elapsed = lock_or_recover(&SHOWN_AT)
                .map(|t| t.elapsed())
                .unwrap_or_default();
            if ENTERED.load(Ordering::SeqCst)
                || !in_approach
                || elapsed >= Duration::from_millis(HOVER_ENTER_GRACE_MS)
            {
                if let Some(app) = lock_or_recover(&APP).clone() {
                    hide_panel_now(&app);
                }
            }
        } else if let Some(screen) = screen {
            let in_trigger = is_in_trigger_zone(mx, my, &screen);
            if !in_trigger {
                // 离开顶部后才解除关闭抑制，下一次回顶才会重新唤出
                TRIGGER_SUPPRESS.store(false, Ordering::SeqCst);
            } else if !TRIGGER_SUPPRESS.load(Ordering::SeqCst) {
                let app_opt = lock_or_recover(&APP).clone();
                if let Some(app) = app_opt {
                    show_panel(&app);
                }
            }
        }
    }

    // ── Monitor 生命周期 ─────────────────────────────────────────────────

    /// 仅更新 STATE 尺寸，不启停 monitor（参数推送型，由 set_snap_size 命令消费）。
    pub fn set_size(custom_width: f64, custom_height: f64) {
        let mut state = lock_or_recover(&STATE);
        state.custom_width = custom_width;
        state.custom_height = custom_height;
    }

    pub fn start(app: AppHandle) {
        // 尺寸由 set_size 预先推入 STATE，panel 渲染时直接读取
        {
            let guard = lock_or_recover(&MONITOR);
            if guard.is_some() {
                return;
            }
        }
        ENABLED.store(true, Ordering::SeqCst);
        TRIGGER_SUPPRESS.store(false, Ordering::SeqCst);
        *lock_or_recover(&APP) = Some(app);

        let moved_block: block2::RcBlock<dyn Fn(*mut AnyObject)> =
            block2::RcBlock::new(move |_event: *mut AnyObject| {
                on_mouse_moved();
            });

        let local_moved_block: block2::RcBlock<dyn Fn(*mut AnyObject) -> *mut AnyObject> =
            block2::RcBlock::new(move |event: *mut AnyObject| -> *mut AnyObject {
                on_mouse_moved();
                event
            });

        // SAFETY: mask = 1u64<<5（NSEventMaskMouseMoved）为标准位掩码；
        // block 经 RcBlock 持有，&*block 取引用符合 block2 调用约定；
        // addGlobalMonitor/addLocalMonitor 返回 autoreleased monitor 对象，
        // 显式 retain 一次（与 stop 的 release 配对），RcBlock 配对存储不 forget
        // （同 click_monitor.rs H5）。
        unsafe {
            let global_moved: *mut AnyObject = objc2::msg_send![
                NSEvent::class(),
                addGlobalMonitorForEventsMatchingMask: 1u64 << 5,
                handler: &*moved_block
            ];
            let local_moved: *mut AnyObject = objc2::msg_send![
                NSEvent::class(),
                addLocalMonitorForEventsMatchingMask: 1u64 << 5,
                handler: &*local_moved_block
            ];

            if !global_moved.is_null() && !local_moved.is_null() {
                let _: () = objc2::msg_send![global_moved, retain];
                let _: () = objc2::msg_send![local_moved, retain];
                let mut guard = lock_or_recover(&MONITOR);
                *guard = Some(MonitorHandles {
                    global_monitor: global_moved,
                    global_block: moved_block,
                    local_monitor: local_moved,
                    local_block: local_moved_block,
                });
            } else {
                if !global_moved.is_null() {
                    let _: () = objc2::msg_send![NSEvent::class(), removeMonitor: global_moved];
                }
                if !local_moved.is_null() {
                    let _: () = objc2::msg_send![NSEvent::class(), removeMonitor: local_moved];
                }
            }
        }
    }

    pub fn stop() {
        ENABLED.store(false, Ordering::SeqCst);

        let mut guard = lock_or_recover(&MONITOR);
        if let Some(mh) = guard.take() {
            // SAFETY: monitor 在 start 中 retain 过一次，此处 removeMonitor + release 配对。
            // mh drop 时 RcBlock drop 释放 Rust 侧引用（与 NSEvent 的 retain 平衡）。
            unsafe {
                let _: () = objc2::msg_send![NSEvent::class(), removeMonitor: mh.global_monitor];
                let _: () = objc2::msg_send![mh.global_monitor, release];
                let _: () = objc2::msg_send![NSEvent::class(), removeMonitor: mh.local_monitor];
                let _: () = objc2::msg_send![mh.local_monitor, release];
            }
        }

        let app_opt = lock_or_recover(&APP).take();
        if let Some(app) = &app_opt {
            // 仅当布局面板当前可见时才隐藏 + restore focus。
            // 用户在主窗口设置界面点开关关闭时 panel 并未显示，无条件 hide_panel_impl
            // 会触发 restore_captured() → deactivate self → 主窗口失焦隐藏（回归）。
            hide_panel_now(app);
        }

        lock_or_recover(&STATE).visible = false;
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // group_count：单屏 5 组，多屏（>=2）6 组
        #[test]
        fn group_count_single_screen() {
            assert_eq!(group_count(1), 5);
        }

        #[test]
        fn group_count_multi_screen() {
            assert_eq!(group_count(2), 6);
            assert_eq!(group_count(3), 6);
        }

        // panel_width_for：24 + n*56 + (n-1)*12
        #[test]
        fn panel_width_single_screen() {
            // 24 + 5*56 + 4*12 = 352
            assert_eq!(panel_width_for(1), 352.0);
        }

        #[test]
        fn panel_width_multi_screen() {
            // 24 + 6*56 + 5*12 = 420
            assert_eq!(panel_width_for(2), 420.0);
        }

        #[test]
        fn panel_height_constant() {
            assert_eq!(panel_height(), 80.0);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod inner {
    use tauri::AppHandle;
    pub fn set_size(_cw: f64, _ch: f64) {}
    pub fn start(_app: AppHandle) {}
    pub fn stop() {}
    pub fn is_enabled() -> bool {
        false
    }
    pub fn is_visible() -> bool {
        false
    }
    pub fn clear_visible() {}
    pub fn hide_panel_now(_app: &AppHandle) {}
    pub fn inject_show(_app: &AppHandle) {}
    pub fn inject_prehide(_app: &AppHandle) {}
    pub fn inject_hide(_app: &AppHandle) {}
}

pub fn set_snap_size(custom_width: f64, custom_height: f64) {
    inner::set_size(custom_width, custom_height);
}

pub fn start_drag_monitor(app: tauri::AppHandle) {
    inner::start(app);
}

pub fn stop_drag_monitor() {
    inner::stop();
}

/// 布局面板功能是否启用（顶部触发区监听开启）。
pub fn is_enabled() -> bool {
    inner::is_enabled()
}

/// 布局面板当前是否可见（切换面板触发时互斥判定）。
pub fn is_visible() -> bool {
    inner::is_visible()
}

/// 立即清逻辑可见态（离场动画开始前）。
pub fn clear_visible() {
    inner::clear_visible();
}

/// 收起布局面板（点布局 / 开关关闭 / 鼠标离开面板）。
pub fn hide_panel(app: &tauri::AppHandle) {
    inner::hide_panel_now(app);
}

pub fn inject_show(app: &tauri::AppHandle) {
    inner::inject_show(app);
}

pub fn inject_prehide(app: &tauri::AppHandle) {
    inner::inject_prehide(app);
}

pub fn inject_hide(app: &tauri::AppHandle) {
    inner::inject_hide(app);
}
