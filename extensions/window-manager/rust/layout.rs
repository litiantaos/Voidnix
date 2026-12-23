use super::geometry::{ScreenInfo, HEIGHT_BOUNDS, WIDTH_BOUNDS};
use crate::platform::ax::{
    self, AxElement,
    Geometry::{Position, Size},
    ENHANCED_UI, WINDOW_TIMEOUT,
};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2_app_kit::NSScreen;
use objc2_foundation::MainThreadMarker;
use std::ffi::c_void;

/// macOS 会按当前屏钳制尺寸。先缩放、移动后再缩放，防止旧尺寸把窗口挤回原屏。
fn set_ax_frame(window: &AxElement, x: f64, y: f64, width: f64, height: f64) {
    window.set_geometry(Size, width, height);
    window.set_geometry(Position, x, y);
    window.set_geometry(Size, width, height);
}

/// Chromium 的增强界面会触发布局动画。只暂停原先已开启的属性，所有返回路径都恢复。
struct EnhancedUiGuard<'a>(&'a AxElement);

impl<'a> EnhancedUiGuard<'a> {
    fn pause(app: &'a AxElement) -> Option<Self> {
        if !app.enhanced_ui()? {
            return None;
        }
        let guard = Self(app);
        app.set_bool(ENHANCED_UI, false);
        Some(guard)
    }
}

impl Drop for EnhancedUiGuard<'_> {
    fn drop(&mut self) {
        self.0.set_bool(ENHANCED_UI, true);
    }
}

/// 将目标矩形夹进屏的 layout 区（防跨屏钳制后残留越界）。
fn clamp_to_layout(px: f64, py: f64, pw: f64, ph: f64, s: &ScreenInfo) -> (f64, f64, f64, f64) {
    let max_w = s.layout_width.max(0.0);
    let max_h = s.layout_height.max(0.0);
    let w = pw.clamp(0.0, max_w);
    let h = ph.clamp(0.0, max_h);
    let mut x = px;
    let mut y = py;
    if x + w > s.layout_x + max_w {
        x = s.layout_x + max_w - w;
    }
    if y + h > s.layout_y + max_h {
        y = s.layout_y + max_h - h;
    }
    if x < s.layout_x {
        x = s.layout_x;
    }
    if y < s.layout_y {
        y = s.layout_y;
    }
    (x, y, w, h)
}

/// 自定义尺寸夹进 layout；layout 小于 BOUNDS floor 时 floor 降为 layout 边长，避免 `clamp` min>max panic。
fn clamp_custom_in_layout(
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    cw: f64,
    ch: f64,
) -> (f64, f64, f64, f64) {
    let max_w = WIDTH_BOUNDS.1.min(w).max(0.0);
    let max_h = HEIGHT_BOUNDS.1.min(h).max(0.0);
    let min_w = WIDTH_BOUNDS.0.min(max_w);
    let min_h = HEIGHT_BOUNDS.0.min(max_h);
    let clamped_w = cw.clamp(min_w, max_w);
    let clamped_h = ch.clamp(min_h, max_h);
    (
        x + (w - clamped_w) / 2.0,
        y + (h - clamped_h) / 2.0,
        clamped_w,
        clamped_h,
    )
}

/// 在目标屏的 AX visible 区内计算布局矩形（AX 坐标）。
pub fn compute_target(layout: &str, s: &ScreenInfo, cw: f64, ch: f64) -> (f64, f64, f64, f64) {
    let x = s.layout_x;
    let y = s.layout_y;
    let w = s.layout_width;
    let h = s.layout_height;
    let hw = w / 2.0;
    let hh = h / 2.0;

    match layout {
        "top-left" => (x, y, hw, hh),
        "top" => (x, y, w, hh),
        "top-right" => (x + hw, y, hw, hh),
        "left" => (x, y, hw, h),
        "fullscreen" => (x, y, w, h),
        "right" => (x + hw, y, hw, h),
        "bottom-left" => (x, y + hh, hw, hh),
        "bottom" => (x, y + hh, w, hh),
        "bottom-right" => (x + hw, y + hh, hw, hh),
        "custom" | "center" => clamp_custom_in_layout(x, y, w, h, cw, ch),
        _ => clamp_custom_in_layout(x, y, w, h, cw, ch),
    }
}

/// AX 点是否落在屏的全帧内（含菜单栏/Dock 带，便于窗口归属判定）。
fn ax_point_in_frame(px: f64, py: f64, s: &ScreenInfo) -> bool {
    px >= s.ax_frame_x
        && px < s.ax_frame_x + s.ax_frame_width
        && py >= s.ax_frame_y
        && py < s.ax_frame_y + s.ax_frame_height
}

/// 按 AX 点选屏；重叠时优先面积更小者（嵌套/对齐边更稳），再退主屏。
fn screen_for_ax_point(screens: &[ScreenInfo], px: f64, py: f64) -> ScreenInfo {
    let mut best: Option<&ScreenInfo> = None;
    let mut best_area = f64::MAX;
    for s in screens {
        if ax_point_in_frame(px, py, s) {
            let area = s.ax_frame_width * s.ax_frame_height;
            if area < best_area {
                best_area = area;
                best = Some(s);
            }
        }
    }
    best.cloned()
        .or_else(|| screens.iter().find(|s| s.is_main).cloned())
        .unwrap_or_else(ScreenInfo::fallback)
}

/// 窗口中心点（AX）选屏；无位置则主屏。
fn screen_for_window(
    screens: &[ScreenInfo],
    pos: Option<(f64, f64)>,
    size: Option<(f64, f64)>,
) -> ScreenInfo {
    match (pos, size) {
        (Some((x, y)), Some((w, h))) => screen_for_ax_point(screens, x + w / 2.0, y + h / 2.0),
        (Some((x, y)), None) => screen_for_ax_point(screens, x, y),
        _ => screens
            .iter()
            .find(|s| s.is_main)
            .cloned()
            .unwrap_or_else(ScreenInfo::fallback),
    }
}

/// 跨屏：相对位置比例映射到目标屏 visible 区，尺寸按比例缩放并夹紧。
fn map_window_to_screen(
    win_x: f64,
    win_y: f64,
    win_w: f64,
    win_h: f64,
    from: &ScreenInfo,
    to: &ScreenInfo,
) -> (f64, f64, f64, f64) {
    let fw = from.layout_width.max(1.0);
    let fh = from.layout_height.max(1.0);
    let rel_x = (win_x - from.layout_x) / fw;
    let rel_y = (win_y - from.layout_y) / fh;
    let rel_w = (win_w / fw).clamp(0.05, 1.0);
    let rel_h = (win_h / fh).clamp(0.05, 1.0);

    let tw = to.layout_width;
    let th = to.layout_height;
    let mut nw = (rel_w * tw).clamp(WIDTH_BOUNDS.0.min(tw), tw);
    let mut nh = (rel_h * th).clamp(HEIGHT_BOUNDS.0.min(th), th);
    let mut nx = to.layout_x + rel_x * tw;
    let mut ny = to.layout_y + rel_y * th;

    // 夹进目标 visible 区
    if nx + nw > to.layout_x + tw {
        nx = to.layout_x + tw - nw;
    }
    if ny + nh > to.layout_y + th {
        ny = to.layout_y + th - nh;
    }
    if nx < to.layout_x {
        nx = to.layout_x;
    }
    if ny < to.layout_y {
        ny = to.layout_y;
    }
    if nw > tw {
        nw = tw;
    }
    if nh > th {
        nh = th;
    }
    (nx, ny, nw, nh)
}

/// `next-display` / `prev-display`：按 NSScreen 枚举序环移。
fn adjacent_screen<'a>(
    screens: &'a [ScreenInfo],
    current: &ScreenInfo,
    next: bool,
) -> Option<&'a ScreenInfo> {
    if screens.len() < 2 {
        return None;
    }
    let idx = screens.iter().position(|s| {
        (s.ax_frame_x - current.ax_frame_x).abs() < 1.0
            && (s.ax_frame_y - current.ax_frame_y).abs() < 1.0
            && (s.ax_frame_width - current.ax_frame_width).abs() < 1.0
    })?;
    let n = screens.len();
    let target = if next {
        (idx + 1) % n
    } else {
        (idx + n - 1) % n
    };
    Some(&screens[target])
}

pub fn do_get_screens() -> Vec<ScreenInfo> {
    let mtm = match MainThreadMarker::new() {
        Some(m) => m,
        None => return vec![ScreenInfo::fallback()],
    };

    let screens = NSScreen::screens(mtm);
    if screens.is_empty() {
        return vec![ScreenInfo::fallback()];
    }

    // Primary = 菜单栏坐标系原点屏（frame 近 (0,0)），勿用 mainScreen（随焦点变）。
    let primary_frame = screens
        .iter()
        .map(|s| s.frame())
        .min_by(|a, b| {
            let da = a.origin.x.hypot(a.origin.y);
            let db = b.origin.x.hypot(b.origin.y);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or_default();
    let primary_max_y = primary_frame.origin.y + primary_frame.size.height;

    // 采集 frame/visible，判定底 Dock 唯一宿主（inset 最大；并列 primary 优先）
    struct RawScreen {
        frame_x: f64,
        frame_y: f64,
        frame_w: f64,
        frame_h: f64,
        vis_x: f64,
        vis_y: f64,
        vis_w: f64,
        vis_h: f64,
        bottom_inset: f64,
        is_primary: bool,
    }

    let raw: Vec<RawScreen> = screens
        .iter()
        .map(|screen| {
            let frame = screen.frame();
            let visible = screen.visibleFrame();
            let is_primary = (frame.origin.x - primary_frame.origin.x).abs() < 1.0
                && (frame.origin.y - primary_frame.origin.y).abs() < 1.0
                && (frame.size.width - primary_frame.size.width).abs() < 1.0
                && (frame.size.height - primary_frame.size.height).abs() < 1.0;
            RawScreen {
                frame_x: frame.origin.x,
                frame_y: frame.origin.y,
                frame_w: frame.size.width,
                frame_h: frame.size.height,
                vis_x: visible.origin.x,
                vis_y: visible.origin.y,
                vis_w: visible.size.width,
                vis_h: visible.size.height,
                bottom_inset: (visible.origin.y - frame.origin.y).max(0.0),
                is_primary,
            }
        })
        .collect();

    let dock_owner = raw
        .iter()
        .enumerate()
        .filter(|(_, s)| s.bottom_inset > 1.0)
        .max_by(|(_, a), (_, b)| {
            a.bottom_inset
                .partial_cmp(&b.bottom_inset)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.is_primary.cmp(&b.is_primary))
        })
        .map(|(i, _)| i);

    let mut result = Vec::with_capacity(raw.len());
    for (i, s) in raw.iter().enumerate() {
        let owns_bottom_dock = dock_owner == Some(i);
        let (cx, cy, cw, ch) = ScreenInfo::layout_cocoa_rect(
            (s.frame_x, s.frame_y, s.frame_w, s.frame_h),
            (s.vis_x, s.vis_y, s.vis_w, s.vis_h),
            owns_bottom_dock,
        );

        let (ax_fx, ax_fy, ax_fw, ax_fh) =
            ScreenInfo::cocoa_rect_to_ax(s.frame_x, s.frame_y, s.frame_w, s.frame_h, primary_max_y);
        let (lx, ly, lw, lh) = ScreenInfo::cocoa_rect_to_ax(cx, cy, cw, ch, primary_max_y);

        result.push(ScreenInfo {
            x: s.frame_x,
            y: s.frame_y,
            width: s.frame_w,
            height: s.frame_h,
            // is_main：焦点 mainScreen 语义改为 primary（坐标系锚点屏），布局选屏不依赖它
            is_main: s.is_primary,
            layout_x: lx,
            layout_y: ly,
            layout_width: lw,
            layout_height: lh,
            ax_frame_x: ax_fx,
            ax_frame_y: ax_fy,
            ax_frame_width: ax_fw,
            ax_frame_height: ax_fh,
        });
    }

    if result.is_empty() {
        result.push(ScreenInfo::fallback());
    }

    result
}

pub fn find_topmost_window_pid() -> Option<i32> {
    use crate::platform::window_list::dict_lookup;
    let array = crate::platform::window_list::copy_on_screen_windows()?;

    let self_pid = std::process::id() as i64;
    let key_layer = CFString::from_static_string("kCGWindowLayer");
    let key_pid = CFString::from_static_string("kCGWindowOwnerPID");
    let key_alpha = CFString::from_static_string("kCGWindowAlpha");
    let key_bounds = CFString::from_static_string("kCGWindowBounds");
    let key_w = CFString::from_static_string("Width");
    let key_h = CFString::from_static_string("Height");

    for i in 0..array.len() {
        let Some(dict) = array.get(i) else { continue };

        let layer = dict_lookup(&dict, &key_layer)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_i64())
            .unwrap_or(-1);
        if layer != 0 {
            continue;
        }

        let pid = dict_lookup(&dict, &key_pid)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_i64())
            .unwrap_or(0);
        if pid == self_pid || pid == 0 {
            continue;
        }

        let alpha = dict_lookup(&dict, &key_alpha)
            .and_then(|v| v.downcast::<CFNumber>())
            .and_then(|n| n.to_f64())
            .unwrap_or(1.0);
        if alpha < 0.05 {
            continue;
        }

        if let Some(bd) = dict_lookup(&dict, &key_bounds)
            .and_then(|v| v.downcast::<CFDictionary<*const c_void, *const c_void>>())
        {
            let w = dict_lookup(&bd, &key_w)
                .and_then(|v| v.downcast::<CFNumber>())
                .and_then(|n| n.to_f64())
                .unwrap_or(0.0);
            let h = dict_lookup(&bd, &key_h)
                .and_then(|v| v.downcast::<CFNumber>())
                .and_then(|n| n.to_f64())
                .unwrap_or(0.0);
            if w < 40.0 || h < 40.0 {
                continue;
            }
        } else {
            continue;
        }

        return Some(pid as i32);
    }

    None
}

fn try_get_window_for_pid(pid: i32) -> Option<(AxElement, AxElement)> {
    let app = AxElement::application(pid, WINDOW_TIMEOUT)?;
    let window = app
        .element("AXMainWindow")
        .ok()
        .or_else(|| app.element("AXFocusedWindow").ok())
        .or_else(|| app.elements("AXWindows")?.next().flatten())?;
    Some((app, window))
}

fn get_process_name(pid: i32) -> Option<String> {
    let output = crate::platform::process::ps()
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if raw.is_empty() {
        return None;
    }
    Some(raw.rsplit('/').next().unwrap_or(&raw).to_string())
}

fn applescript_set_window_bounds(
    app_name: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    // 与 set_ax_frame 同序：size → position → size，避免下半区跨屏钳制
    let script = format!(
        "tell application \"System Events\"\n\
         tell process \"{}\"\n\
         set size of window 1 to {{{}, {}}}\n\
         set position of window 1 to {{{}, {}}}\n\
         set size of window 1 to {{{}, {}}}\n\
         end tell\n\
         end tell",
        app_name.replace('\\', "\\\\").replace('"', "\\\""),
        w as i32,
        h as i32,
        x as i32,
        y as i32,
        w as i32,
        h as i32,
    );
    let output = crate::platform::process::osascript()
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|e| format!("osascript 执行失败: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!("无法调整窗口: {}", stderr.trim()))
    }
}

pub(super) fn apply_layout(
    layout: &str,
    custom_width: f64,
    custom_height: f64,
    prev_pid: Option<i32>,
    screens: &[ScreenInfo],
) -> Result<(), String> {
    let cg_pid = find_topmost_window_pid();
    let primary_pid = prev_pid
        .filter(|&pid| pid > 0)
        .or(cg_pid)
        .ok_or("无法确定目标窗口")?;

    if ax::trusted() {
        let target = try_get_window_for_pid(primary_pid)
            .or_else(|| try_get_window_for_pid(cg_pid.filter(|&pid| pid != primary_pid)?));
        if let Some((app, window)) = target {
            apply_ax_layout(&app, &window, layout, custom_width, custom_height, screens);
            return Ok(());
        }
    }

    let app_name = get_process_name(primary_pid)
        .or_else(|| cg_pid.and_then(get_process_name))
        .ok_or("无法获取前台窗口")?;

    applescript_apply_layout(&app_name, layout, custom_width, custom_height, screens)
}

/// 解析 AppleScript `{a, b}` / `a, b` 输出。
fn parse_applescript_pair(raw: &str) -> Option<(f64, f64)> {
    let dims: Vec<f64> = raw
        .trim()
        .trim_start_matches('{')
        .trim_end_matches('}')
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if dims.len() >= 2 {
        Some((dims[0], dims[1]))
    } else {
        None
    }
}

/// (position, size) 均为 AX 坐标。
#[allow(clippy::type_complexity)]
fn applescript_get_window_geom(app_name: &str) -> Result<((f64, f64), (f64, f64)), String> {
    let escaped = app_name.replace('\\', "\\\\").replace('"', "\\\"");
    let script = format!(
        "tell application \"System Events\" to tell process \"{}\"\n\
         set p to position of window 1\n\
         set s to size of window 1\n\
         return (item 1 of p as text) & \",\" & (item 2 of p as text) & \";\" & \
                (item 1 of s as text) & \",\" & (item 2 of s as text)\n\
         end tell",
        escaped,
    );
    let output = crate::platform::process::osascript()
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|e| format!("osascript 执行失败: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("无法获取窗口几何: {}", stderr.trim()));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut parts = text.trim().split(';');
    let pos = parts
        .next()
        .and_then(parse_applescript_pair)
        .ok_or_else(|| "无法解析窗口位置".to_string())?;
    let size = parts
        .next()
        .and_then(parse_applescript_pair)
        .ok_or_else(|| "无法解析窗口尺寸".to_string())?;
    Ok((pos, size))
}

fn applescript_apply_layout(
    app_name: &str,
    layout: &str,
    custom_width: f64,
    custom_height: f64,
    screens: &[ScreenInfo],
) -> Result<(), String> {
    let (pos, size) = applescript_get_window_geom(app_name)?;
    let screen = screen_for_window(screens, Some(pos), Some(size));

    if layout == "next-display" || layout == "prev-display" {
        let Some(target) = adjacent_screen(screens, &screen, layout == "next-display") else {
            return Ok(());
        };
        let (px, py, pw, ph) = map_window_to_screen(pos.0, pos.1, size.0, size.1, &screen, target);
        let (px, py, pw, ph) = clamp_to_layout(px, py, pw, ph, target);
        return applescript_set_window_bounds(app_name, px, py, pw, ph);
    }

    if layout == "center" {
        // 居中保持原尺寸；勿 clamp（大窗相对 layout 负偏移是正确居中）
        let (cw, ch) = size;
        let px = screen.layout_x + (screen.layout_width - cw) / 2.0;
        let py = screen.layout_y + (screen.layout_height - ch) / 2.0;
        return applescript_set_window_bounds(app_name, px, py, cw, ch);
    }

    let (px, py, pw, ph) = compute_target(layout, &screen, custom_width, custom_height);
    let (px, py, pw, ph) = clamp_to_layout(px, py, pw, ph, &screen);
    applescript_set_window_bounds(app_name, px, py, pw, ph)
}

fn apply_ax_layout(
    app: &AxElement,
    window: &AxElement,
    layout: &str,
    custom_width: f64,
    custom_height: f64,
    screens: &[ScreenInfo],
) {
    // 原生全屏时绿色按钮变成退出全屏，跳过会被系统吞掉或改变退出位置的操作。
    if window
        .element("AXFullScreenButton")
        .ok()
        .and_then(|button| button.string("AXSubrole"))
        .as_deref()
        == Some("AXZoomButton")
    {
        return;
    }

    let _guard = EnhancedUiGuard::pause(app);
    let current_pos = window.geometry(Position);
    let current_size = window.geometry(Size);
    let screen = screen_for_window(screens, current_pos, current_size);
    // 尺寸写入能力查询失败时仍尝试缩放，明确固定尺寸时只移动。
    let resizable = window.settable(Size).unwrap_or(true);

    if layout == "next-display" || layout == "prev-display" {
        let Some(target) = adjacent_screen(screens, &screen, layout == "next-display") else {
            return;
        };
        let (wx, wy) = current_pos.unwrap_or((screen.layout_x, screen.layout_y));
        let (ww, wh) =
            current_size.unwrap_or((screen.layout_width * 0.5, screen.layout_height * 0.5));
        if resizable {
            let (px, py, pw, ph) = map_window_to_screen(wx, wy, ww, wh, &screen, target);
            let (px, py, pw, ph) = clamp_to_layout(px, py, pw, ph, target);
            set_ax_frame(window, px, py, pw, ph);
        } else {
            // 固定尺寸：只按比例迁移位置，尺寸不动
            let fw = screen.layout_width.max(1.0);
            let fh = screen.layout_height.max(1.0);
            let rel_x = (wx - screen.layout_x) / fw;
            let rel_y = (wy - screen.layout_y) / fh;
            let px = target.layout_x + rel_x * target.layout_width;
            let py = target.layout_y + rel_y * target.layout_height;
            window.set_geometry(Position, px, py);
        }
        return;
    }

    if layout == "center" {
        // 居中只改位置、保持原尺寸；勿 clamp（大窗相对 layout 负偏移是正确居中）
        let (cw, ch) = current_size.unwrap_or((1200.0, 800.0));
        let px = screen.layout_x + (screen.layout_width - cw) / 2.0;
        let py = screen.layout_y + (screen.layout_height - ch) / 2.0;
        window.set_geometry(Position, px, py);
        return;
    }

    let (px, py, pw, ph) = compute_target(layout, &screen, custom_width, custom_height);
    let (px, py, pw, ph) = clamp_to_layout(px, py, pw, ph, &screen);
    if resizable {
        set_ax_frame(window, px, py, pw, ph);
    } else {
        // 固定尺寸：定位到区域左上角，尺寸不动。用真实尺寸重新 clamp 防越屏
        //（clamp_to_layout 上方用的是区域尺寸，固定窗口可能比区域大）
        let (cw, ch) = current_size.unwrap_or((pw, ph));
        let (fx, fy, _, _) = clamp_to_layout(px, py, cw, ch, &screen);
        window.set_geometry(Position, fx, fy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 构造屏：layout 区与全帧重合（布局算法只消费 layout_* 字段）。
    fn mk_screen(lx: f64, ly: f64, lw: f64, lh: f64) -> ScreenInfo {
        ScreenInfo {
            x: lx,
            y: ly,
            width: lw,
            height: lh,
            is_main: lx.abs() < 1.0 && ly.abs() < 1.0,
            layout_x: lx,
            layout_y: ly,
            layout_width: lw,
            layout_height: lh,
            ax_frame_x: lx,
            ax_frame_y: ly,
            ax_frame_width: lw,
            ax_frame_height: lh,
        }
    }

    /// 构造屏：仅 ax_frame_* 精确（选屏算法只消费 ax_frame_* 字段）。
    fn mk_ax_screen(fx: f64, fy: f64, fw: f64, fh: f64, main: bool) -> ScreenInfo {
        ScreenInfo {
            x: fx,
            y: fy,
            width: fw,
            height: fh,
            is_main: main,
            layout_x: fx,
            layout_y: fy,
            layout_width: fw,
            layout_height: fh,
            ax_frame_x: fx,
            ax_frame_y: fy,
            ax_frame_width: fw,
            ax_frame_height: fh,
        }
    }

    // —— compute_target：11 种布局在 1440×900 屏 ——

    #[test]
    fn compute_target_quadrants() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            compute_target("top-left", &s, 0.0, 0.0),
            (0.0, 0.0, 720.0, 450.0)
        );
        assert_eq!(
            compute_target("top-right", &s, 0.0, 0.0),
            (720.0, 0.0, 720.0, 450.0)
        );
        assert_eq!(
            compute_target("bottom-left", &s, 0.0, 0.0),
            (0.0, 450.0, 720.0, 450.0)
        );
        assert_eq!(
            compute_target("bottom-right", &s, 0.0, 0.0),
            (720.0, 450.0, 720.0, 450.0)
        );
    }

    #[test]
    fn compute_target_halves() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            compute_target("top", &s, 0.0, 0.0),
            (0.0, 0.0, 1440.0, 450.0)
        );
        assert_eq!(
            compute_target("bottom", &s, 0.0, 0.0),
            (0.0, 450.0, 1440.0, 450.0)
        );
        assert_eq!(
            compute_target("left", &s, 0.0, 0.0),
            (0.0, 0.0, 720.0, 900.0)
        );
        assert_eq!(
            compute_target("right", &s, 0.0, 0.0),
            (720.0, 0.0, 720.0, 900.0)
        );
    }

    #[test]
    fn compute_target_fullscreen() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            compute_target("fullscreen", &s, 0.0, 0.0),
            (0.0, 0.0, 1440.0, 900.0)
        );
    }

    #[test]
    fn compute_target_custom_centers_and_clamps() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        // 居中：x=(1440-1200)/2=120, y=(900-800)/2=50
        assert_eq!(
            compute_target("custom", &s, 1200.0, 800.0),
            (120.0, 50.0, 1200.0, 800.0)
        );
        // 超大：钳到 layout 边界
        assert_eq!(
            compute_target("custom", &s, 5000.0, 5000.0),
            (0.0, 0.0, 1440.0, 900.0)
        );
        // 过小：钳到 floor 200，再居中
        assert_eq!(
            compute_target("custom", &s, 50.0, 50.0),
            (620.0, 350.0, 200.0, 200.0)
        );
        // center 走同一分支
        assert_eq!(
            compute_target("center", &s, 1200.0, 800.0),
            (120.0, 50.0, 1200.0, 800.0)
        );
    }

    #[test]
    fn compute_target_unknown_falls_back_to_custom() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            compute_target("nonsense", &s, 1200.0, 800.0),
            (120.0, 50.0, 1200.0, 800.0)
        );
    }

    #[test]
    fn compute_target_offset_screen_origin() {
        // 副屏 layout 起点非原点
        let s = mk_screen(1440.0, 0.0, 1920.0, 1080.0);
        assert_eq!(
            compute_target("top-left", &s, 0.0, 0.0),
            (1440.0, 0.0, 960.0, 540.0)
        );
        assert_eq!(
            compute_target("fullscreen", &s, 0.0, 0.0),
            (1440.0, 0.0, 1920.0, 1080.0)
        );
    }

    // —— clamp_to_layout：越界钳制 ——

    #[test]
    fn clamp_pulls_back_right_bottom_overflow() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            clamp_to_layout(1500.0, 1000.0, 200.0, 200.0, &s),
            (1240.0, 700.0, 200.0, 200.0)
        );
    }

    #[test]
    fn clamp_pulls_forward_left_top_underflow() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            clamp_to_layout(-50.0, -50.0, 200.0, 200.0, &s),
            (0.0, 0.0, 200.0, 200.0)
        );
    }

    #[test]
    fn clamp_unchanged_when_inside() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            clamp_to_layout(100.0, 100.0, 200.0, 200.0, &s),
            (100.0, 100.0, 200.0, 200.0)
        );
    }

    #[test]
    fn clamp_caps_oversize_to_layout() {
        let s = mk_screen(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(
            clamp_to_layout(0.0, 0.0, 9999.0, 200.0, &s),
            (0.0, 0.0, 1440.0, 200.0)
        );
    }

    // —— clamp_custom_in_layout ——

    #[test]
    fn clamp_custom_centers_in_region() {
        assert_eq!(
            clamp_custom_in_layout(0.0, 0.0, 1440.0, 900.0, 1200.0, 800.0),
            (120.0, 50.0, 1200.0, 800.0)
        );
    }

    #[test]
    fn clamp_custom_caps_to_region_min() {
        // cap 4096 但 layout 更小，以 layout 为准
        assert_eq!(
            clamp_custom_in_layout(0.0, 0.0, 1440.0, 900.0, 5000.0, 5000.0),
            (0.0, 0.0, 1440.0, 900.0)
        );
    }

    #[test]
    fn clamp_custom_floors_at_200() {
        assert_eq!(
            clamp_custom_in_layout(0.0, 0.0, 1440.0, 900.0, 50.0, 50.0),
            (620.0, 350.0, 200.0, 200.0)
        );
    }

    // —— map_window_to_screen：跨屏比例映射 ——

    #[test]
    fn map_scales_proportionally() {
        let from = mk_screen(0.0, 0.0, 1440.0, 900.0);
        let to = mk_screen(1440.0, 0.0, 1920.0, 900.0);
        // 左上四分 → 副屏等比
        assert_eq!(
            map_window_to_screen(0.0, 0.0, 720.0, 450.0, &from, &to),
            (1440.0, 0.0, 960.0, 450.0)
        );
    }

    #[test]
    fn map_fullscreen_window_fills_target() {
        let from = mk_screen(0.0, 0.0, 1440.0, 900.0);
        let to = mk_screen(1440.0, 0.0, 1920.0, 900.0);
        assert_eq!(
            map_window_to_screen(0.0, 0.0, 1440.0, 900.0, &from, &to),
            (1440.0, 0.0, 1920.0, 900.0)
        );
    }

    #[test]
    fn map_result_stays_within_target_bounds() {
        let from = mk_screen(0.0, 0.0, 1440.0, 900.0);
        let to = mk_screen(1440.0, 0.0, 1920.0, 900.0);
        let (nx, ny, nw, nh) = map_window_to_screen(100.0, 100.0, 800.0, 600.0, &from, &to);
        assert!(nx >= to.layout_x - 0.5);
        assert!(ny >= to.layout_y - 0.5);
        assert!(nx + nw <= to.layout_x + to.layout_width + 0.5);
        assert!(ny + nh <= to.layout_y + to.layout_height + 0.5);
    }

    // —— adjacent_screen：环移 ——

    #[test]
    fn adjacent_next_and_prev_wrap_around() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(1440.0, 0.0, 1920.0, 1080.0, false),
            mk_ax_screen(3360.0, 0.0, 1280.0, 800.0, false),
        ];
        let cur = &screens[0];
        // next: 0 → 1
        let next = adjacent_screen(&screens, cur, true).unwrap();
        assert!((next.ax_frame_x - 1440.0).abs() < 1.0);
        // prev: 0 → 末尾 2
        let prev = adjacent_screen(&screens, cur, false).unwrap();
        assert!((prev.ax_frame_x - 3360.0).abs() < 1.0);
    }

    #[test]
    fn adjacent_single_screen_returns_none() {
        let screens = [mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true)];
        assert!(adjacent_screen(&screens, &screens[0], true).is_none());
        assert!(adjacent_screen(&screens, &screens[0], false).is_none());
    }

    // —— screen_for_ax_point / screen_for_window ——

    #[test]
    fn screen_for_point_selects_containing() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(1440.0, 0.0, 1920.0, 1080.0, false),
        ];
        assert!(!screen_for_ax_point(&screens, 2000.0, 500.0).is_main);
        assert!(screen_for_ax_point(&screens, 500.0, 500.0).is_main);
    }

    #[test]
    fn screen_for_point_falls_back_to_main_on_miss() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(1440.0, 0.0, 1920.0, 1080.0, false),
        ];
        assert!(screen_for_ax_point(&screens, -500.0, -500.0).is_main);
    }

    #[test]
    fn screen_for_point_prefers_smaller_on_overlap() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(0.0, 0.0, 800.0, 600.0, false),
        ];
        let s = screen_for_ax_point(&screens, 400.0, 300.0);
        assert!((s.ax_frame_width - 800.0).abs() < 1.0);
    }

    #[test]
    fn screen_for_window_uses_center_point() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(1440.0, 0.0, 1920.0, 1080.0, false),
        ];
        // 中心 (2100, 600) 落副屏
        let s = screen_for_window(&screens, Some((2000.0, 500.0)), Some((200.0, 200.0)));
        assert!(!s.is_main);
    }

    #[test]
    fn screen_for_window_defaults_main_without_geom() {
        let screens = [
            mk_ax_screen(0.0, 0.0, 1440.0, 900.0, true),
            mk_ax_screen(1440.0, 0.0, 1920.0, 1080.0, false),
        ];
        assert!(screen_for_window(&screens, None, None).is_main);
    }
}
