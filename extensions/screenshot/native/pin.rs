use super::crop::crop_with_annotation;
use super::ffi::{
    decode_image_data, png_bytes_to_cgimage, voidnix_screenshot_install_background_layer,
    voidnix_screenshot_set_background, voidnix_screenshot_set_background_centered, CGImageRelease,
};

use std::collections::HashMap;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

// 关闭按钮 28 + 上下/左右各 8 边距 = 44
const PIN_MIN_SIZE: f64 = 44.0;

// pin 窗口关闭时需要恢复焦点的目标 PID
// 由 screenshot exit_impl（截图钉图）/ pin_image_data（剪贴板等外部图片钉图）写入，pin 创建时读取
pub(super) static PIN_PREV_PID: AtomicI32 = AtomicI32::new(0);

/// pin 窗口临时文件 guard 注册表：label → TempHandle。
/// 窗口创建成功后插入，WindowEvent::Destroyed 时移除（Drop 自动删文件）。
static PIN_TEMPS: std::sync::LazyLock<Mutex<HashMap<String, crate::runtime::storage::TempHandle>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// pin 窗口原始 content 尺寸（创建时记录），滚轮缩放的绝对基准。
/// 不读当前 frame 迭代相乘（NSWindow 可能规整 frame / min 单维钳位破坏比例，误差逐帧锁入基准累积漂移），
/// 改用 orig×scale 一次算出，比例恒等于原图。销毁时同步移除。
static PIN_ORIG_SIZE: std::sync::LazyLock<Mutex<HashMap<String, (f64, f64)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

/// sticky center 缩放锚点：缩放序列内沿用首帧窗口中心，不每帧从 frame 重读——
/// setFrame 后系统规整 origin（亚像素/约束纠正）的误差会逐帧锁入基准、向固定方向累积漂移。
#[derive(Clone, Copy)]
struct PinZoomState {
    center: (f64, f64), // 窗口中心，Quartz 屏幕坐标
    last: std::time::Instant,
}
static PIN_ZOOM: std::sync::LazyLock<Mutex<HashMap<String, PinZoomState>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
/// 缩放序列间隔阈值：距上次缩放超过此值视为新序列，重读 frame 中心
const ZOOM_GAP: std::time::Duration = std::time::Duration::from_millis(250);

#[tauri::command]
pub async fn pin_image(
    app: tauri::AppHandle,
    sel_x: f64,
    sel_y: f64,
    sel_w: f64,
    sel_h: f64,
    scale: f64,
    annotation_png: String,
) -> Result<(), String> {
    let ann = if annotation_png.is_empty() {
        None
    } else {
        Some(decode_image_data(&annotation_png)?)
    };

    #[cfg(target_os = "macos")]
    {
        // 钉图与 exit 并发（前端 fire-and-forget pin + 立刻 doCancel）；入口即快照 origin，
        // 避免 exit 清 CAPTURE_SURFACE 后位置落到 (0,0)。
        let (ox, oy) = super::session::capture_origin();
        // 对齐到整数点（消除亚像素）：前端 sel 来自 webview 亚像素鼠标坐标，
        // 直接传入会让 crop `as isize` 截断丢像素、NSWindow 对亚像素尺寸规整，
        // 二者叠加导致 image 像素 ≠ contentView backing 物理像素，kCAGravityResize
        // 随之纵向拉伸，表现为钉图"略放大 + 内容下移"。整数点下三者严格 1:1。
        let sel_x = sel_x.round();
        let sel_y = sel_y.round();
        let sel_w = sel_w.round();
        let sel_h = sel_h.round();
        let png = crop_with_annotation(sel_x, sel_y, sel_w, sel_h, scale, ann.as_deref())?;

        // 截图小于窗口最小尺寸时，窗口保持最小尺寸，原图居中显示；否则窗口贴合截图尺寸。
        // sel 为屏内本地坐标；pin 窗口 position 用 Quartz 全局左上（+ 捕获屏 origin）。
        let centered = sel_w < PIN_MIN_SIZE || sel_h < PIN_MIN_SIZE;
        let win_w = sel_w.max(PIN_MIN_SIZE);
        let win_h = sel_h.max(PIN_MIN_SIZE);
        let win_x = ox + sel_x - (win_w - sel_w) / 2.0;
        let win_y = oy + sel_y - (win_h - sel_h) / 2.0;

        let pin = prepare_pin_image(&png, "png")?;
        create_pin_on_main(&app, pin, win_w, win_h, win_x, win_y, centered)?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, ann);
        return Err("仅支持 macOS".to_string());
    }

    Ok(())
}

/// 钉任意图片数据（剪贴板图片记录等外部来源）：按光标所在屏的 backing scale
/// 把像素换算成点尺寸（窗口点尺寸 × scale 恰为图片像素，CALayer 1:1 不重采样），
/// 光标居中定位并 clamp 进可见区；主窗先隐藏归还焦点，再由 pin 窗口接管
/// （关闭时 `restore_pin_focus` 归还唤醒前的前台应用）。
#[tauri::command]
pub async fn pin_image_data(app: tauri::AppHandle, image_data: String) -> Result<(), String> {
    let bytes = decode_image_data(&image_data)?;
    if bytes.is_empty() {
        return Err("图片数据为空".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        // 1. 光标屏几何（主线程：NSScreen / NSEvent 非线程安全；纯查询不动窗口）
        let (tx, rx) = std::sync::mpsc::channel::<Option<CursorScreen>>();
        app.run_on_main_thread(move || {
            let _ = tx.send(cursor_screen());
        })
        .map_err(|e| e.to_string())?;
        let screen = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "无法获取屏幕信息".to_string())?;

        // 2. 解码 + 临时文件（不占主线程）
        let pin = prepare_pin_image(&bytes, data_url_ext(&image_data))?;
        let (px_w, px_h) = cg_pixel_size(pin.cg_addr);
        let (win_w, win_h, win_x, win_y, centered) =
            fit_pin_rect(px_w as f64, px_h as f64, &screen)
                .ok_or_else(|| "图片尺寸无效".to_string())?;

        // 3. 主线程：焦点交接 → 隐藏主窗 → 建 pin 窗
        let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
        let app_clone = app.clone();
        app.run_on_main_thread(move || {
            // 先取「唤起主窗前的原前台应用」（hide_main 会消费该记录）：非激活唤起下
            // current_frontmost 仍是它，记录缺失时回退现值
            let prev = crate::platform::focus::take_captured_pid();
            let prev = if prev > 0 {
                prev
            } else {
                crate::platform::focus::current_frontmost_pid().unwrap_or(0)
            };
            PIN_PREV_PID.store(prev, Ordering::SeqCst);
            crate::runtime::window::hide_main(&app_clone);
            let _ = tx.send(create_pin_window(
                &app_clone, pin, win_w, win_h, win_x, win_y, centered,
            ));
        })
        .map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())??;

        // 主窗已在隐藏态：同步做 WebContent 内存阈值检查（对齐 hide_window 命令路径）
        crate::runtime::window::maybe_reload_webview(&app);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, bytes);
        return Err("仅支持 macOS".to_string());
    }

    Ok(())
}

/// 已解码待建窗的钉图资源（任意线程准备，主线程结算所有权）。
#[cfg(target_os = "macos")]
struct PreparedPin {
    label: String,
    /// CGImage 裸指针（png_bytes_to_cgimage 的 +1 引用），未结算前由本结构 Drop 释放
    cg_addr: usize,
    temp: Option<crate::runtime::storage::TempHandle>,
}

#[cfg(target_os = "macos")]
impl Drop for PreparedPin {
    fn drop(&mut self) {
        if self.cg_addr != 0 {
            // SAFETY: cg_addr 是尚未转交 pin 窗口的 +1 引用，Drop 唯一持有
            unsafe { CGImageRelease(self.cg_addr as *mut std::ffi::c_void) };
        }
    }
}

/// 解码图片 + 落临时文件（任意线程；ImageIO 解码与 fs 写均不占主线程）。
///
/// 临时文件只作窗口生命周期锚点（`PIN_TEMPS` → 窗口 Destroyed 时 Drop 删除）：
/// 图像内容走 CALayer `contents`，前端不读这个文件。
#[cfg(target_os = "macos")]
fn prepare_pin_image(bytes: &[u8], ext: &str) -> Result<PreparedPin, String> {
    let cg = png_bytes_to_cgimage(bytes);
    if cg.is_null() {
        return Err("图片解码失败".to_string());
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let path = std::env::temp_dir().join(format!("voidnix_pin_{}.{}", ts, ext));
    if let Err(e) = std::fs::write(&path, bytes) {
        // SAFETY: cg 为 png_bytes_to_cgimage 的 +1 引用，此处尚未转交任何持有者
        unsafe { CGImageRelease(cg) };
        return Err(e.to_string());
    }
    Ok(PreparedPin {
        label: format!("pin-{}", ts),
        cg_addr: cg as usize,
        // TempHandle：窗口创建失败时 Drop 清理；成功后转入 PIN_TEMPS，窗口 destroy 时清理
        temp: Some(crate::runtime::storage::TempHandle::new(path)),
    })
}

/// 把建窗投递到主线程并等结果（10s 超时兜底）。调用方不得已在主线程（run_on_main_thread
/// 内再投递会阻塞主线程等待自身）。
#[cfg(target_os = "macos")]
fn create_pin_on_main(
    app: &tauri::AppHandle,
    pin: PreparedPin,
    width: f64,
    height: f64,
    pos_x: f64,
    pos_y: f64,
    centered: bool,
) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let app_clone = app.clone();
    app.run_on_main_thread(move || {
        let _ = tx.send(create_pin_window(
            &app_clone, pin, width, height, pos_x, pos_y, centered,
        ));
    })
    .map_err(|e| e.to_string())?;
    rx.recv_timeout(std::time::Duration::from_secs(10))
        .map_err(|e| e.to_string())?
}

/// 主线程建窗收尾（`pin_image` / `pin_image_data` 共用）：结算 CGImage 与临时文件所有权。
#[cfg(target_os = "macos")]
fn create_pin_window(
    app: &tauri::AppHandle,
    mut pin: PreparedPin,
    width: f64,
    height: f64,
    pos_x: f64,
    pos_y: f64,
    centered: bool,
) -> Result<(), String> {
    // 所有权从 PreparedPin 接到 guard（失败路径由 guard Drop 释放）
    let mut cg = CgImageGuard(std::mem::take(&mut pin.cg_addr) as *mut std::ffi::c_void);
    let spec = PinWebviewSpec {
        label: &pin.label,
        width,
        height,
        pos_x,
        pos_y,
        centered,
    };
    create_pin_webview(app, &spec, &mut cg)?;
    // 窗口创建成功，转移 handle 到注册表（WindowEvent::Destroyed 时移除 → Drop 删文件）
    let temp = pin.temp.take();
    if let (Ok(mut map), Some(temp)) = (PIN_TEMPS.lock(), temp) {
        map.insert(pin.label.clone(), temp);
    }
    Ok(())
}

/// CGImage 所有权守卫：建窗链路任一早退都释放 +1 引用，交给 CALayer 后显式 release。
#[cfg(target_os = "macos")]
struct CgImageGuard(*mut std::ffi::c_void);

#[cfg(target_os = "macos")]
impl CgImageGuard {
    fn release(&mut self) {
        if !self.0.is_null() {
            // SAFETY: 非空校验；guard 独占该 +1 引用
            unsafe { CGImageRelease(self.0) };
            self.0 = std::ptr::null_mut();
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for CgImageGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// CGImage 像素尺寸（宽, 高）；只读查询线程安全。
#[cfg(target_os = "macos")]
fn cg_pixel_size(cg_addr: usize) -> (usize, usize) {
    extern "C" {
        fn CGImageGetWidth(image: *mut std::ffi::c_void) -> usize;
        fn CGImageGetHeight(image: *mut std::ffi::c_void) -> usize;
    }
    // SAFETY: cg_addr 由 png_bytes_to_cgimage 返回的非空 CGImage，read-only 查询
    unsafe {
        (
            CGImageGetWidth(cg_addr as *mut std::ffi::c_void),
            CGImageGetHeight(cg_addr as *mut std::ffi::c_void),
        )
    }
}

/// 数据 URL 的图片扩展名（临时文件命名用；无法识别时按 png）。
#[cfg(target_os = "macos")]
fn data_url_ext(data_url: &str) -> &'static str {
    let mime = data_url
        .strip_prefix("data:")
        .and_then(|rest| rest.split([';', ',']).next())
        .unwrap_or("");
    match mime {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/heic" | "image/heif" => "heic",
        _ => "png",
    }
}

/// 光标所在屏（主线程采样）：可见区（Quartz 左上坐标系，点）+ backing scale + 光标坐标。
#[cfg(target_os = "macos")]
struct CursorScreen {
    min_x: f64,
    min_y: f64,
    visible_w: f64,
    visible_h: f64,
    scale: f64,
    mouse_x: f64,
    mouse_y: f64,
}

/// 光标所在屏的可见区域（扣菜单栏 / Dock）与 backing scale。
/// 主线程调用：NSScreen / NSEvent 均主线程限定。
#[cfg(target_os = "macos")]
fn cursor_screen() -> Option<CursorScreen> {
    use objc2_app_kit::{NSEvent, NSScreen};

    let mtm = objc2_foundation::MainThreadMarker::new()?;
    let screens = NSScreen::screens(mtm);
    // 主屏（Cocoa 原点屏）高度：Cocoa 左下 → Quartz 左上的 y 翻转基准
    let primary_h = screens.iter().next()?.frame().size.height;
    let mouse = NSEvent::mouseLocation();
    for screen in screens.iter() {
        let frame = screen.frame();
        if mouse.x < frame.origin.x
            || mouse.x >= frame.origin.x + frame.size.width
            || mouse.y < frame.origin.y
            || mouse.y >= frame.origin.y + frame.size.height
        {
            continue;
        }
        let visible = screen.visibleFrame();
        // 屏顶在 Quartz 中的 y = 主屏高 - 屏 Cocoa 顶边；再叠加可见区相对屏顶的内缩（菜单栏）
        let screen_top = primary_h - (frame.origin.y + frame.size.height);
        let inset_top =
            (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
        // SAFETY: 输出参数为栈上 f64，FFI 仅写入（CGEvent 全局坐标即 Quartz 左上）
        let (mouse_x, mouse_y) = unsafe {
            let (mut x, mut y) = (0.0f64, 0.0f64);
            super::ffi::voidnix_screenshot_get_mouse_location(&mut x, &mut y, 0.0);
            (x, y)
        };
        return Some(CursorScreen {
            min_x: visible.origin.x,
            min_y: screen_top + inset_top,
            visible_w: visible.size.width,
            visible_h: visible.size.height,
            scale: screen.backingScaleFactor(),
            mouse_x,
            mouse_y,
        });
    }
    None
}

/// 图片像素 + 光标屏几何 → 钉图窗口点矩形（宽, 高, x, y, 是否居中）。
///
/// 点尺寸 = 像素 ÷ backing scale（窗口点数 × scale 恰为图片像素，CALayer 1:1 不重采样）；
/// 超可见区 90% 等比缩小（与主窗高度天花板同口径，滚轮可再放大）；小于最小窗口尺寸时
/// 窗口保底、图片居中；光标居中后 clamp 进可见区（上界先与下界取 max，可见区异常窄时不 panic）。
/// 纯函数：几何换算与 AppKit 采样分离，便于单测。
#[cfg(target_os = "macos")]
fn fit_pin_rect(px_w: f64, px_h: f64, screen: &CursorScreen) -> Option<(f64, f64, f64, f64, bool)> {
    let valid = px_w.is_finite()
        && px_h.is_finite()
        && px_w >= 1.0
        && px_h >= 1.0
        && screen.scale.is_finite()
        && screen.scale > 0.0;
    if !valid {
        return None;
    }
    let mut w = px_w / screen.scale;
    let mut h = px_h / screen.scale;
    let fit = (screen.visible_w * 0.9 / w)
        .min(screen.visible_h * 0.9 / h)
        .min(1.0);
    w *= fit;
    h *= fit;
    let centered = w < PIN_MIN_SIZE || h < PIN_MIN_SIZE;
    let win_w = w.max(PIN_MIN_SIZE);
    let win_h = h.max(PIN_MIN_SIZE);
    let max_x = (screen.min_x + screen.visible_w - win_w).max(screen.min_x);
    let max_y = (screen.min_y + screen.visible_h - win_h).max(screen.min_y);
    let win_x = (screen.mouse_x - win_w / 2.0).clamp(screen.min_x, max_x);
    let win_y = (screen.mouse_y - win_h / 2.0).clamp(screen.min_y, max_y);
    Some((win_w, win_h, win_x, win_y, centered))
}

#[cfg(target_os = "macos")]
struct PinWebviewSpec<'a> {
    label: &'a str,
    width: f64,
    height: f64,
    pos_x: f64,
    pos_y: f64,
    centered: bool,
}

#[cfg(target_os = "macos")]
fn create_pin_webview(
    app: &tauri::AppHandle,
    spec: &PinWebviewSpec,
    cg: &mut CgImageGuard,
) -> Result<(), String> {
    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    let url = WebviewUrl::App("pin.html".into());

    let builder = WebviewWindowBuilder::new(app, spec.label, url)
        .title("")
        .inner_size(spec.width, spec.height)
        .position(spec.pos_x, spec.pos_y)
        .min_inner_size(PIN_MIN_SIZE, PIN_MIN_SIZE)
        .resizable(false)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .focused(true)
        .visible(true)
        .accept_first_mouse(true);

    let window = builder.build().map_err(|e| e.to_string())?;

    // 记录原始 content 尺寸，供滚轮缩放作绝对基准（见 scale_pin_window）
    if let Ok(mut m) = PIN_ORIG_SIZE.lock() {
        m.insert(spec.label.to_string(), (spec.width, spec.height));
    }

    // 窗口销毁时移除 PIN_TEMPS / PIN_ORIG_SIZE 条目（前者 Drop TempHandle → 删临时 PNG）
    let label_for_destroy = spec.label.to_string();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Ok(mut map) = PIN_TEMPS.lock() {
                map.remove(&label_for_destroy);
            }
            if let Ok(mut m) = PIN_ORIG_SIZE.lock() {
                m.remove(&label_for_destroy);
            }
            if let Ok(mut z) = PIN_ZOOM.lock() {
                z.remove(&label_for_destroy);
            }
        }
    });

    // 不调 apply_cached_appearance：NSWindow.setAppearance 在刚 build 出的 WKWebView 上
    // 会触发 prefers-color-scheme 重算死锁主线程（无论窗口 visible 与否）。
    // pin 窗口主题由前端 theme.ts 读 get_cached_appearance 命令拿 main 缓存的强制值，
    // 直接设 DOM data-theme，不依赖原生 setAppearance，主题完全正确且不死锁。

    if let Ok(raw) = window.ns_window().map(|p| p.cast::<NSWindow>()) {
        // SAFETY: ns 经 as_ref Some 分支非空校验；setHidesOnDeactivate:/setLevel:/
        // setCollectionBehavior/setContentSize/contentView/layer/setCornerRadius:/
        // setMasksToBounds:/makeKeyAndOrderFront: 均为 NSWindow/CALayer 标准选择子；
        // cg_image null 检查后传给 FFI（install_background_layer/set_background 自管所有权）
        unsafe {
            if let Some(ns) = raw.as_ref() {
                let _: () = objc2::msg_send![ns, setHidesOnDeactivate: false];
                ns.setLevel(objc2_app_kit::NSStatusWindowLevel);
                let behavior = NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary;
                ns.setCollectionBehavior(behavior);
                // 居中模式下窗口尺寸 ≠ 图片尺寸，无需锁尺寸
                if !spec.centered {
                    // 强制 setContentSize 锁回 spec 尺寸（整数点），保证 contentView backing
                    // 像素 == image 像素，kCAGravityResize 不拉伸。
                    // 不用 setContentAspectRatio——它在每次 setFrame 后的 layout pass 会纠正
                    // 尺寸连带改 origin，致滚轮缩放中心逐帧漂移；比例由 orig×scale 自行保证。
                    ns.setContentSize(objc2_foundation::NSSize::new(spec.width, spec.height));
                }
                if let Some(content_view) = ns.contentView() {
                    let _: () = objc2::msg_send![&content_view, setWantsLayer: true];
                    let layer: *mut objc2::runtime::AnyObject =
                        objc2::msg_send![&content_view, layer];
                    if !layer.is_null() {
                        // 对齐 radius-panel（10）
                        let _: () = objc2::msg_send![layer, setCornerRadius: 10.0_f64];
                        let _: () = objc2::msg_send![layer, setMasksToBounds: true];
                    }
                }

                let ns_window_void = raw.cast::<NSWindow>() as *mut std::ffi::c_void;
                // CALayer 会 retain contents；交给它之后释放我们持有的 +1 引用
                if !cg.0.is_null() {
                    voidnix_screenshot_install_background_layer(ns_window_void);
                    if spec.centered {
                        voidnix_screenshot_set_background_centered(ns_window_void, cg.0);
                    } else {
                        voidnix_screenshot_set_background(ns_window_void, cg.0);
                    }
                    cg.release();
                }

                let _: () = objc2::msg_send![
                    ns,
                    makeKeyAndOrderFront: std::ptr::null::<objc2::runtime::AnyObject>()
                ];
            }
        }
    }

    crate::platform::focus::activate_app();

    Ok(())
}

/// 恢复 pin 窗口关闭前的焦点应用。
#[tauri::command]
pub async fn restore_pin_focus(window: tauri::WebviewWindow) {
    let pid = PIN_PREV_PID.load(Ordering::SeqCst);
    if pid > 0 {
        // 先隐藏窗口，确保其不再是 key window
        let _ = window.hide();
        // 再 deactivate 触发系统重新评估 key window，恢复到原应用
        crate::platform::focus::deactivate_app();
        crate::platform::focus::activate_app_by_pid(pid);
        PIN_PREV_PID.store(0, Ordering::SeqCst);
    }
}

#[tauri::command]
pub async fn set_pin_window_opacity(
    window: tauri::WebviewWindow,
    opacity: f64,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWindow;
        use tauri::Manager;
        let app_handle = window.app_handle().clone();
        let opacity_val = opacity.clamp(0.1, 1.0);
        app_handle
            .run_on_main_thread(move || {
                if let Ok(raw) = window.ns_window().map(|p| p.cast::<NSWindow>()) {
                    // SAFETY: ns 经 as_ref Some 分支非空校验；setAlphaValue 为 NSWindow 标准方法
                    unsafe {
                        if let Some(ns) = raw.as_ref() {
                            ns.setAlphaValue(opacity_val);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, opacity);
    }
    Ok(())
}

/// 滚轮缩放：原始尺寸 × 绝对 scale 算目标尺寸，以窗口中心为锚 setFrame:display:（display:false，
/// 图像由 native CALayer 直接渲染，frame 改即重采样，避免 display:true 连续缩放阻塞主线程）。
///
/// sticky center：缩放序列内（连续滚轮）沿用首帧锚定的中心点，不每帧从 frame() 重读——setFrame
/// 后系统规整 origin（亚像素/约束纠正）的误差会逐帧锁入基准、向固定方向（Quartz origin 减小 =
/// 左下）累积漂移。距上次缩放超 ZOOM_GAP 视为新序列（用户停顿后再滚），从 frame 重读中心。
/// 比例由 orig×scale 保证（不读 frame 迭代相乘）；不设 setContentAspectRatio（其 layout pass
/// 连带改 origin 同致漂移）。
#[tauri::command]
pub async fn scale_pin_window(window: tauri::WebviewWindow, scale: f64) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWindow;
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        use std::time::Instant;
        use tauri::Manager;
        let label = window.label().to_string();
        // 取创建时记录的原始尺寸；缺则跳过（理论上不发生）
        let (orig_w, orig_h) = match PIN_ORIG_SIZE.lock() {
            Ok(m) => match m.get(&label).copied() {
                Some(v) => v,
                None => return Ok(()),
            },
            Err(_) => return Ok(()),
        };
        let app_handle = window.app_handle().clone();
        let scale = scale.clamp(0.01, 100.0);
        app_handle
            .run_on_main_thread(move || {
                if let Ok(raw) = window.ns_window().map(|p| p.cast::<NSWindow>()) {
                    // SAFETY: ns 经 as_ref Some 分支非空校验；frame/setFrame:display: 为 NSWindow 标准选择子
                    unsafe {
                        if let Some(ns) = raw.as_ref() {
                            // 读当前 frame 中心（Quartz 坐标系内自洽）
                            let now = Instant::now();
                            let frame = ns.frame();
                            let frame_cx = frame.origin.x + frame.size.width / 2.0;
                            let frame_cy = frame.origin.y + frame.size.height / 2.0;
                            // sticky center：序列内（距上次缩放 ≤ ZOOM_GAP）沿用首帧锚点，不每帧
                            // 重读 frame 中心——setFrame 后系统规整 origin 的误差会累积漂移
                            let (cx, cy) = match PIN_ZOOM.lock() {
                                Ok(mut m) => {
                                    let prev = m.get(&label).copied();
                                    let is_new = match prev {
                                        Some(s) => now.duration_since(s.last) > ZOOM_GAP,
                                        None => true,
                                    };
                                    let c = if is_new {
                                        (frame_cx, frame_cy)
                                    } else {
                                        prev.unwrap().center
                                    };
                                    m.insert(
                                        label.clone(),
                                        PinZoomState {
                                            center: c,
                                            last: now,
                                        },
                                    );
                                    c
                                }
                                Err(_) => (frame_cx, frame_cy),
                            };
                            let mut new_w = orig_w * scale;
                            let mut new_h = orig_h * scale;
                            // 等比下限：任一维 < min 时整体放大到 min，保持比例（不单维钳位）
                            let min_dim = new_w.min(new_h);
                            if min_dim < PIN_MIN_SIZE {
                                let k = PIN_MIN_SIZE / min_dim;
                                new_w *= k;
                                new_h *= k;
                            }
                            let new_rect = NSRect::new(
                                NSPoint::new(cx - new_w / 2.0, cy - new_h / 2.0),
                                NSSize::new(new_w, new_h),
                            );
                            ns.setFrame_display(new_rect, false);
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, scale);
    }
    Ok(())
}

/// 查全局鼠标位置（屏幕坐标，左上原点，CSS 像素）。
/// pin 窗口失焦时 WKWebView 不派发 mouseenter/leave，前端 rAF 轮询此值
/// 自行计算 hover 状态。
#[tauri::command]
pub fn pin_global_mouse() -> (f64, f64) {
    #[cfg(target_os = "macos")]
    {
        let mut x = 0.0f64;
        let mut y = 0.0f64;
        // SAFETY: voidnix_screenshot_get_mouse_location 写入 &mut f64（栈变量），
        // screen_height=0.0 表示由 FFI 内部解析屏幕高度；纯输出参数无所有权
        unsafe {
            super::ffi::voidnix_screenshot_get_mouse_location(&mut x, &mut y, 0.0);
        }
        (x, y)
    }
    #[cfg(not(target_os = "macos"))]
    {
        (0.0, 0.0)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// 主屏可见区：1800×1100pt（顶部 25pt 菜单栏），光标在正中。
    fn screen() -> CursorScreen {
        CursorScreen {
            min_x: 0.0,
            min_y: 25.0,
            visible_w: 1800.0,
            visible_h: 1100.0,
            scale: 2.0,
            mouse_x: 900.0,
            mouse_y: 600.0,
        }
    }

    #[test]
    fn pin_rect_maps_pixels_to_points_and_centers_on_cursor() {
        let (w, h, x, y, centered) = fit_pin_rect(600.0, 400.0, &screen()).unwrap();
        assert_eq!((w, h), (300.0, 200.0));
        assert_eq!((x, y), (750.0, 500.0));
        assert!(!centered);
    }

    #[test]
    fn pin_rect_uses_min_window_size_for_tiny_image() {
        let (w, h, _, _, centered) = fit_pin_rect(64.0, 64.0, &screen()).unwrap();
        assert_eq!((w, h), (PIN_MIN_SIZE, PIN_MIN_SIZE));
        assert!(centered);
    }

    #[test]
    fn pin_rect_shrinks_oversized_image_into_visible_area_keeping_ratio() {
        let s = screen();
        let (w, h, x, y, _) = fit_pin_rect(4000.0, 2000.0, &s).unwrap();
        assert!(w <= s.visible_w * 0.9 + 1e-9);
        assert!(h <= s.visible_h * 0.9 + 1e-9);
        assert!((w / h - 2.0).abs() < 1e-9);
        assert!(x >= s.min_x && x + w <= s.min_x + s.visible_w + 1e-9);
        assert!(y >= s.min_y && y + h <= s.min_y + s.visible_h + 1e-9);
    }

    #[test]
    fn pin_rect_clamps_to_visible_area_edges() {
        let mut s = screen();
        s.mouse_x = 10.0;
        s.mouse_y = 30.0;
        let (_, _, x, y, _) = fit_pin_rect(600.0, 400.0, &s).unwrap();
        assert_eq!((x, y), (s.min_x, s.min_y));
    }

    #[test]
    fn pin_rect_rejects_invalid_input() {
        assert!(fit_pin_rect(0.0, 400.0, &screen()).is_none());
        let mut s = screen();
        s.scale = 0.0;
        assert!(fit_pin_rect(600.0, 400.0, &s).is_none());
    }
}
