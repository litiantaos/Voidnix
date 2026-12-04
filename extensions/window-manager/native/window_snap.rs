// Window snap: mouse enters screen top trigger zone → slide Vue snap panel in
// → user clicks zone → invoke set_frontmost_window_layout → apply layout → slide panel out
//
// Rust 只负责：
//   - NSEvent global/local monitor 捕获 mouseMoved
//   - 触发区检测 + 面板窗口滑入/滑出（frame 位移 + ignoresMouseEvents 切换）
//   - 通过 window.eval() 注入自定义尺寸
//
// 面板 UI 完全由 Vue 渲染（SnapPanel.vue），hover 和 click 由 CSS/DOM 处理。

#[cfg(target_os = "macos")]
mod inner {
    use crate::runtime::lock_or_recover;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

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
    /// 面板显示后，鼠标先离开顶部触发区再回到顶部即关闭；避免唤出瞬间自关。
    static TOP_CLOSE_ARMED: AtomicBool = AtomicBool::new(false);
    /// 顶部关闭后抑制再次唤出，直到鼠标离开触发区；否则同一次回顶会“关了又开”。
    static TOP_CLOSE_SUPPRESS: AtomicBool = AtomicBool::new(false);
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

    // ── 常量 ──────────────────────────────────────────────────────────────

    const TRIGGER_ZONE_HEIGHT: f64 = 6.0;
    const PANEL_TOP_GAP: f64 = 8.0;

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
        mx >= rect.origin.x
            && mx <= rect.origin.x + rect.size.width
            && my >= rect.origin.y - 60.0
            && my <= rect.origin.y + rect.size.height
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

    /// 单窗口 overlay：布局条和切换器共用 `window-switcher` 这一 NSWindow/WebView。
    const OVERLAY_LABEL: &str = "window-switcher";
    fn get_snap_window(app: &AppHandle) -> Option<WebviewWindow> {
        app.get_webview_window(OVERLAY_LABEL)
    }

    /// 兼容旧调用：单窗后不需要再抬独立 snap 窗口。
    pub fn switcher_shown(_app: &AppHandle) {}

    /// 兼容旧调用：单窗后布局条与切换器同显隐，无宽限。
    pub fn switcher_closed() {}

    fn show_panel(app: &AppHandle, _screen: &ScreenInfo) {
        // 记录原前台应用 PID：布局命令据此定位要操作的窗口。
        crate::platform::focus::capture_frontmost();
        lock_or_recover(&STATE).visible = true;
        TOP_CLOSE_ARMED.store(false, Ordering::SeqCst);
        // 单窗口：布局条与切换器同窗；由切换器 show 统一注入 snap + switcher 数据
        crate::extensions::window_manager::window_switcher::show_for_snap(app);
    }

    /// 注入布局条数据并显示（由切换器 show_impl 在同一窗口调用）。
    pub fn inject_show(app: &AppHandle) {
        // 布局面板开关关闭时，不把布局条注入同窗 overlay
        if !ENABLED.load(Ordering::SeqCst) {
            return;
        }
        lock_or_recover(&STATE).visible = true;
        TOP_CLOSE_ARMED.store(false, Ordering::SeqCst);
        let state = lock_or_recover(&STATE);
        let cw = state.custom_width;
        let ch = state.custom_height;
        drop(state);
        let screen_count = current_screen_count();
        // 布局条在 overlay 内固定定位：距窗口顶部 = 菜单栏高度 + 间距，
        // 与 compute_panel_rect/is_in_panel_area 的同屏 inset 保持一致。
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
    }

    /// 离场前奏：让 Vue 先播自身收缩/淡出，再走 NSWindow alpha 淡出。
    pub fn inject_prehide(app: &AppHandle) {
        if let Some(window) = get_snap_window(app) {
            let _ = window.eval("window.dispatchEvent(new CustomEvent('__snap_panel_prehide'))");
        }
    }

    /// 隐藏布局条（由切换器 hide_impl 在同一窗口调用）。
    pub fn inject_hide(app: &AppHandle) {
        lock_or_recover(&STATE).visible = false;
        if let Some(window) = get_snap_window(app) {
            let _ = window.eval("window.dispatchEvent(new CustomEvent('__snap_panel_hide'))");
        }
    }

    fn hide_panel_impl(app: &AppHandle) {
        lock_or_recover(&STATE).visible = false;
        // 单窗口 A：布局条与切换器一起出现/消失
        crate::extensions::window_manager::window_switcher::hide_for_snap(app);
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

        let visible = lock_or_recover(&STATE).visible;

        if visible {
            let in_trigger = screen
                .as_ref()
                .is_some_and(|s| is_in_trigger_zone(mx, my, s));
            if in_trigger {
                // 唤出后鼠标先离开顶部（armed），再次回到顶部 = 关闭整个 overlay
                if TOP_CLOSE_ARMED.load(Ordering::SeqCst) {
                    TOP_CLOSE_SUPPRESS.store(true, Ordering::SeqCst);
                    if let Some(app) = lock_or_recover(&APP).clone() {
                        hide_panel_impl(&app);
                    }
                }
            } else {
                TOP_CLOSE_ARMED.store(true, Ordering::SeqCst);
                let in_area = screen.as_ref().is_some_and(|s| is_in_panel_area(mx, my, s));
                // 单窗口 A：布局条与切换器同显隐，鼠标离开布局条不收起 overlay
                if in_area {
                    forward_mouse_to_snap_panel(mx, my);
                }
            }
        } else if let Some(screen) = screen {
            let in_trigger = is_in_trigger_zone(mx, my, &screen);
            if !in_trigger {
                // 离开顶部后才解除关闭抑制，下一次回顶才会重新唤出
                TOP_CLOSE_SUPPRESS.store(false, Ordering::SeqCst);
            } else if !TOP_CLOSE_SUPPRESS.load(Ordering::SeqCst) {
                let app_opt = lock_or_recover(&APP).clone();
                if let Some(app) = app_opt {
                    show_panel(&app, &screen);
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
            // 仅当 overlay 当前可见时才隐藏 + restore focus。
            // 用户在主窗口设置界面点开关关闭时 panel 并未显示，无条件 hide_panel_impl
            // 会触发 restore_captured() → deactivate self → 主窗口失焦隐藏（回归）。
            hide_panel(app);
        }

        lock_or_recover(&STATE).visible = false;
    }

    pub fn hide_panel(app: &AppHandle) {
        if lock_or_recover(&STATE).visible {
            hide_panel_impl(app);
        }
    }

    /// 面板逻辑可见（show 后至 hide 发起前）；供 hide 动画结束时条件 restore。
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
    pub fn is_running() -> bool {
        false
    }
    pub fn hide_panel(_app: &AppHandle) {}
    pub fn switcher_shown(_app: &AppHandle) {}
    pub fn switcher_closed() {}
    pub fn inject_show(_app: &AppHandle) {}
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

pub fn hide_panel(app: &tauri::AppHandle) {
    inner::hide_panel(app);
}

pub fn inject_show(app: &tauri::AppHandle) {
    inner::inject_show(app);
}

pub fn inject_prehide(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    inner::inject_prehide(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

pub fn inject_hide(app: &tauri::AppHandle) {
    inner::inject_hide(app);
}

/// 联动切换器已呈现：抬升 snap 面板并取消隐藏计时。
pub fn on_switcher_shown(app: &tauri::AppHandle) {
    inner::switcher_shown(app);
}

/// 联动切换器已关闭：给 snap 面板留出回顶部点布局的宽限期。
pub fn on_switcher_closed() {
    inner::switcher_closed();
}
