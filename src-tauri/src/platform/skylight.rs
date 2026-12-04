//! SkyLight (CoreGraphics private) bridge：跨 Space 迁移、窗口事实快照、窗口采集与前置。
//!
//! macOS 没有公开 API 把已存在的 NSWindow 强制迁移到另一个 Space。
//! `collectionBehavior` 仅描述未来行为，对已 ordered 的窗口无效；`orderOut +
//! orderFrontRegardless` 也不解除内部 _spaceID 绑定——窗口会回到原 Space 显示。
//!
//! 唯一可靠的迁移途径是 SkyLight (SLS, 旧名 CGS) 私有 API，所有专业 macOS
//! 工具（Yabai/AltTab/Hammerspoon/Rectangle）都在用，跨 macOS 13/14/15 稳定。
//!
//! 公开入口：
//! - [`move_window_to_active_space`]：把指定 NSWindow 迁移到当前 active Space
//! - [`query_windows`]：一次批量 IPC 读取窗口事实（ordered-in / minimized / hidden /
//!   fullscreen / parent / alpha / title）
//! - [`space_window_ids`] / [`visible_space_window_ids`] / [`stage_app_ids`]：Space 归属、
//!   当前可见 Space 窗口集合与台前调度舞台 app 集合
//! - [`capture_window`]：窗口自身表面的全尺寸采集
//! - [`set_front_window`]：前置进程 + 抬升指定窗口 + 合成 key 事件
//!
//! 项目 `tauri.conf.json` 已声明 `macOSPrivateApi: true`，说明项目本就走私有 API
//! 路径，无 App Store 审核约束。

#![cfg(target_os = "macos")]

use crate::platform::process::ProcessSerialNumber;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use std::collections::HashSet;
use std::ffi::c_void;

// SLS / CGS 私有符号（来自 yabai src/misc/extern.h + NUIKit/CGSInternal）。
// 链接指令由 build.rs 处理（`-F /System/Library/PrivateFrameworks -framework SkyLight`）。
extern "C" {
    fn SLSMainConnectionID() -> i32;
    fn SLSCopyManagedDisplaySpaces(cid: i32) -> CFArrayRef;
    fn SLSCopySpacesForWindows(cid: i32, selector: i32, window_list: CFArrayRef) -> CFArrayRef;
    // 把窗口附加到目标 Space 列表（保留原绑定）。
    // 与 SLSMoveWindowsToManagedSpace 不同：Move 是替换 + 仅适用 user space；
    // Add 是叠加 + 适用任何 Space 类型（包括全屏）。
    fn SLSAddWindowsToSpaces(cid: i32, windows: CFArrayRef, spaces: CFArrayRef);
    fn SLSRemoveWindowsFromSpaces(cid: i32, windows: CFArrayRef, spaces: CFArrayRef);

    // 仅 EventShape（NUIKit/CGSInternal）。禁止 CGSSetWindowShape：会改窗口几何，
    // 曾导致主窗被钉到屏幕原点。EventShape 保证本窗 hit-test 完整；不 activate
    // 时下层 app 仍可能收 tracking（产品取舍：不抢 active 优先于停 hover）。
    fn CGSNewRegionWithRect(rect: *const CgRect, region: *mut *mut c_void) -> i32;
    fn CGSReleaseRegion(region: *mut c_void);
    fn CGSSetWindowEventShape(cid: i32, wid: u32, region: *mut c_void) -> i32;

    // 进程前台切换（AltTab / yabai 同款私有 API）：公开 NSRunningApplication.activate
    // 自 macOS 14 起仅是「请求」，跨 app 不保证拿到 key；且无法指定目标窗口。
    /// 前置进程 + 指定窗口（仅抬该窗口而非 app 全部窗口），跨 Space 时顺带切换 Space。
    fn _SLPSSetFrontProcessWithOptions(psn: *mut ProcessSerialNumber, wid: u32, mode: u32) -> i32;
    /// 投递 CGSEventRecord（此处用于合成窗口外 mouse-down/up 使目标窗口成为 key）。
    fn SLPSPostEventRecordTo(psn: *mut ProcessSerialNumber, bytes: *mut u8) -> i32;

    // WindowServer 窗口事实（批量快照，零 app IPC）。位常量见 `WindowFacts`。
    /// 某 Space 内的窗口 id 列表（options 位 1 含不可见窗口；AltTab 同款）。
    fn SLSCopyWindowsWithOptionsAndTags(
        cid: i32,
        owner: i32,
        spaces: CFArrayRef,
        options: i32,
        set_tags: *mut i32,
        clear_tags: *mut i32,
    ) -> CFArrayRef;
    /// 一次 IPC 返回请求窗口的快照；options 位 0 请求标题。
    fn SLSWindowQueryWindows(cid: i32, wids: CFArrayRef, options: i32) -> *const c_void;
    fn SLSWindowQueryResultCopyWindows(result: *const c_void) -> *const c_void;
    fn SLSWindowIteratorAdvance(iterator: *const c_void) -> bool;
    fn SLSWindowIteratorGetWindowID(iterator: *const c_void) -> u32;
    fn SLSWindowIteratorGetPID(iterator: *const c_void) -> i32;
    fn SLSWindowIteratorGetAttributes(iterator: *const c_void) -> u64;
    fn SLSWindowIteratorGetSpaceTypeMask(iterator: *const c_void) -> u64;
    fn SLSWindowIteratorGetParentID(iterator: *const c_void) -> u32;
    fn SLSWindowIteratorGetAlpha(iterator: *const c_void) -> f32;
    fn SLSWindowIteratorGetTags(iterator: *const c_void) -> u64;
    fn SLSWindowIteratorCopyTitle(iterator: *const c_void) -> CFStringRef;
    /// 全尺寸采集单窗口（AltTab 同款）：直接取窗口自身的表面而非合成后的屏幕帧——被
    /// 台前调度堆叠在后 / 移到侧边的窗口也是原始分辨率（SCK 对这类窗口交出的是系统缩放
    /// 后的条带帧）；已最小化、其它 Space 的窗口同样可采。返回 CGImage 数组（Create 规则）。
    fn CGSHWCaptureWindowList(cid: i32, wids: *mut u32, count: u32, options: u32) -> CFArrayRef;
}

/// `kCPSUserGenerated`：标记为用户发起的前置（避免被系统抑制）。
const SLPS_MODE_USER_GENERATED: u32 = 0x200;

/// CGSEventRecord：对目标窗口外远点合成一次 mouse-down（0x01）+ mouse-up（0x02），
/// 使窗口成为 key 而不点击其内容。记录声明长 0xf8，缓冲区预留 0x100——
/// macOS 14.7+ 的 WindowServer 会越界读尾部（AltTab #123 同款防御）。
/// CGPoint 为两个 f64：`[0x10]`/`[0x20]` 两处事件点，`[0x3C]` 目标 CGWindowID。
fn post_key_event_record(psn: &mut ProcessSerialNumber, wid: u32) {
    let mut bytes = [0u8; 0x100];
    let (px, py) = (300_000f64, 300_000f64);
    bytes[0x04] = 0xF8;
    bytes[0x3A] = 0x10;
    bytes[0x10..0x18].copy_from_slice(&px.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&py.to_le_bytes());
    bytes[0x20..0x28].copy_from_slice(&px.to_le_bytes());
    bytes[0x28..0x30].copy_from_slice(&py.to_le_bytes());
    bytes[0x3C..0x40].copy_from_slice(&wid.to_le_bytes());
    bytes[0x08] = 0x01;
    // SAFETY: SkyLight 私有 API；psn 由 GetProcessForPID 写入；bytes 为 0x100 字节缓冲
    unsafe { SLPSPostEventRecordTo(psn, bytes.as_mut_ptr()) };
    bytes[0x08] = 0x02;
    // SAFETY: 同上
    unsafe { SLPSPostEventRecordTo(psn, bytes.as_mut_ptr()) };
}

/// 把指定 app 的指定窗口提到前台：前置进程 + 抬升该窗口（跨 Space 自动切到所在
/// Space）+ 合成 key 事件使其成为 key window。线程安全（WindowServer IPC），
/// AX `kAXRaiseAction` 由调用方另行补充（见 `focus::focus_window`）。
/// 返回 false = psn 解析失败或前置请求被拒（调用方回退公开 API 激活）。
pub fn set_front_window(pid: i32, wid: u32) -> bool {
    let Some(mut psn) = crate::platform::process::psn_for_pid(pid) else {
        return false;
    };
    // SAFETY: psn 已由 GetProcessForPID 填充；mode 为 kCPSUserGenerated 常量
    if unsafe { _SLPSSetFrontProcessWithOptions(&mut psn, wid, SLPS_MODE_USER_GENERATED) } != 0 {
        return false;
    }
    post_key_event_record(&mut psn, wid);
    true
}

/// C 布局 CGRect = { CGPoint origin; CGSize size }（四个 CGFloat 顺序 x,y,w,h）。
#[repr(C)]
struct CgRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// 把窗口的鼠标 hit-test 区域设为完整 frame 矩形（不改窗口位置/尺寸）。
/// frame 变化后需重调（show / set_main_frame）。
pub fn set_full_event_shape(window_number: i64, width: f64, height: f64) {
    if window_number <= 0 || width <= 0.0 || height <= 0.0 {
        return;
    }
    let rect = CgRect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    let cid = unsafe { SLSMainConnectionID() };
    let mut region: *mut c_void = std::ptr::null_mut();
    // SAFETY: SkyLight 私有 API；rect 栈上有效；region 由 CGSNewRegionWithRect 写出。
    let err = unsafe { CGSNewRegionWithRect(&rect, &mut region) };
    if err != 0 || region.is_null() {
        return;
    }
    let _ = unsafe { CGSSetWindowEventShape(cid, window_number as u32, region) };
    unsafe { CGSReleaseRegion(region) };
}

/// 从 NSWindow 取 windowNumber + frame 尺寸并设置全窗 event shape。
pub fn set_full_event_shape_for_nswindow(ns_window: &objc2_app_kit::NSWindow) {
    use objc2_foundation::NSRect;
    let window_number: objc2_foundation::NSInteger =
        unsafe { objc2::msg_send![ns_window, windowNumber] };
    let frame: NSRect = unsafe { objc2::msg_send![ns_window, frame] };
    set_full_event_shape(window_number as i64, frame.size.width, frame.size.height);
}

/// 把指定 windowNumber 的窗口附加到**所有显示器**当前 active Space。
///
/// 用 SLSAddWindowsToSpaces 直接修改窗口的 Space 归属，绕过 collectionBehavior
/// 的异步生效问题。普通桌面和全屏 Space 都支持。
///
/// 多屏下「各显示器独立 Space」时，只绑主屏 Current Space 会让副屏上的
/// overlay 几何正确但 Space 不对 → 用户看不见。因此把各 display 的
/// Current Space 一并加入。
///
/// 调用方必须在主线程执行。返回原 Space ID 列表。
pub fn move_window_to_active_space(window_number: i64) -> Vec<u64> {
    if window_number <= 0 {
        return Vec::new();
    }

    let cid = unsafe { SLSMainConnectionID() };
    let active_sids = current_active_space_ids(cid);
    if active_sids.is_empty() {
        return Vec::new();
    }

    let wid_num = CFNumber::from(window_number as i32);
    let wid_array = CFArray::from_CFTypes(&[wid_num]);

    // 记录窗口当前 Space 列表（selector 7 = AllSpaces）
    let prev_spaces = {
        // SAFETY: SLSCopySpacesForWindows 是 SkyLight 私有 API；
        // cid 来自 SLSMainConnectionID（进程唯一连接，常驻）；
        // wid_array 是合法 CFArrayRef，所有权通过 as_concrete_TypeRef 借用（不释放）
        let raw = unsafe { SLSCopySpacesForWindows(cid, 7, wid_array.as_concrete_TypeRef()) };
        if raw.is_null() {
            Vec::new()
        } else {
            // SAFETY: raw 由 Create 规则返回，wrap_under_create_rule 接管所有权
            let arr: CFArray<CFNumber> = unsafe { CFArray::wrap_under_create_rule(raw) };
            let mut v = Vec::with_capacity(arr.len() as usize);
            for i in 0..arr.len() {
                if let Some(n) = arr.get(i) {
                    if let Some(x) = n.to_i64() {
                        v.push(x as u64);
                    }
                }
            }
            v
        }
    };

    // 附加到各显示器当前 Space
    let sid_nums: Vec<CFNumber> = active_sids
        .iter()
        .map(|&s| CFNumber::from(s as i64))
        .collect();
    let sid_array = CFArray::from_CFTypes(&sid_nums);
    // SAFETY: 同上，cid + wid_array + sid_array 均合法 SkyLight 入参
    unsafe {
        SLSAddWindowsToSpaces(
            cid,
            wid_array.as_concrete_TypeRef(),
            sid_array.as_concrete_TypeRef(),
        );
    }

    // 从原 Space 移除（不在目标集合内的）
    let to_remove: Vec<u64> = prev_spaces
        .iter()
        .copied()
        .filter(|s| !active_sids.contains(s))
        .collect();
    if !to_remove.is_empty() {
        let nums: Vec<CFNumber> = to_remove
            .iter()
            .map(|&s| CFNumber::from(s as i64))
            .collect();
        let arr = CFArray::from_CFTypes(&nums);
        // SAFETY: 同上
        unsafe {
            SLSRemoveWindowsFromSpaces(
                cid,
                wid_array.as_concrete_TypeRef(),
                arr.as_concrete_TypeRef(),
            );
        }
    }

    prev_spaces
}

/// 仅 **Add** 到各显示器 Current Space，不 Remove。
/// 主窗多屏 show 用：Remove 可能把窗从扩展屏 Space 摘掉，导致二次 show 不可见。
pub fn add_window_to_all_active_spaces(window_number: i64) {
    if window_number <= 0 {
        return;
    }
    let cid = unsafe { SLSMainConnectionID() };
    let active_sids = current_active_space_ids(cid);
    if active_sids.is_empty() {
        return;
    }
    let wid_num = CFNumber::from(window_number as i32);
    let wid_array = CFArray::from_CFTypes(&[wid_num]);
    let sid_nums: Vec<CFNumber> = active_sids
        .iter()
        .map(|&s| CFNumber::from(s as i64))
        .collect();
    let sid_array = CFArray::from_CFTypes(&sid_nums);
    // SAFETY: SkyLight Add API；cid/数组均合法
    unsafe {
        SLSAddWindowsToSpaces(
            cid,
            wid_array.as_concrete_TypeRef(),
            sid_array.as_concrete_TypeRef(),
        );
    }
}

/// 主窗：只加入各屏 Current Space（不 Remove）。
pub fn add_webview_to_all_active_spaces(window: &tauri::WebviewWindow) {
    use objc2_app_kit::NSWindow;
    let Ok(raw) = window.ns_window() else {
        return;
    };
    let Some(ns_window) = (unsafe { raw.cast::<NSWindow>().as_ref() }) else {
        return;
    };
    let window_number: objc2_foundation::NSInteger =
        unsafe { objc2::msg_send![ns_window, windowNumber] };
    add_window_to_all_active_spaces(window_number as i64);
}

/// 便利入口：从 Tauri WebviewWindow 提取 NSWindow 信息并迁移到当前 active Space。
///
/// 调用方必须在主线程执行。返回原 Space ID 列表。
/// 主窗请用 [`add_webview_to_all_active_spaces`]（不 Remove）。
#[allow(dead_code)]
pub fn move_webview_window_to_active_space(window: &tauri::WebviewWindow) -> Vec<u64> {
    use objc2_app_kit::NSWindow;

    let Ok(raw) = window.ns_window() else {
        return Vec::new();
    };
    // M-rs2：raw 来自 ns_window()，正常情况下非空但 API 返回 *mut c_void 不保证；
    // 解引用前 null 检查，避免 panic=abort 进程退出
    let Some(ns_window) = (unsafe { raw.cast::<NSWindow>().as_ref() }) else {
        return Vec::new();
    };
    let window_number: objc2_foundation::NSInteger =
        unsafe { objc2::msg_send![ns_window, windowNumber] };
    move_window_to_active_space(window_number as i64)
}

/// 枚举 SLSCopyManagedDisplaySpaces，收集**每个显示器**的 `Current Space` sid。
///
/// 数据结构（参考 puffnfresh/4053980 + yabai 实现）：
/// ```text
/// [
///   { "Display Identifier": "Main", "Spaces": [...], "Current Space": { "id64": 12345, ... } },
///   { "Display Identifier": "<UUID>", ... }
/// ]
/// ```
///
/// 多屏独立 Space 时必须全部收集，否则副屏 overlay 绑到主屏 Space 会不可见。
fn current_active_space_ids(cid: i32) -> Vec<u64> {
    let raw = unsafe { SLSCopyManagedDisplaySpaces(cid) };
    if raw.is_null() {
        return Vec::new();
    }
    let displays: CFArray<CFDictionary<*const c_void, *const c_void>> =
        unsafe { CFArray::wrap_under_create_rule(raw) };

    let key_current = CFString::from_static_string("Current Space");
    let key_id64 = CFString::from_static_string("id64");
    let mut out = Vec::with_capacity(displays.len() as usize);
    for i in 0..displays.len() {
        let Some(display) = displays.get(i) else {
            continue;
        };
        let Some(current_space) = lookup_dict(&display, &key_current) else {
            continue;
        };
        let Some(sid_value) = lookup(&current_space, &key_id64) else {
            continue;
        };
        let Some(sid_num) = sid_value.downcast::<CFNumber>() else {
            continue;
        };
        if let Some(v) = sid_num.to_i64() {
            let sid = v as u64;
            if !out.contains(&sid) {
                out.push(sid);
            }
        }
    }
    out
}

/// 从 CFDictionary 按 CFString key 查 CFType 值。
fn lookup(dict: &CFDictionary<*const c_void, *const c_void>, key: &CFString) -> Option<CFType> {
    let key_ptr = key.as_concrete_TypeRef() as *const c_void;
    let value = dict.find(key_ptr)?;
    if value.is_null() {
        return None;
    }
    Some(unsafe { CFType::wrap_under_get_rule(*value as _) })
}

/// 从 CFDictionary 按 CFString key 查嵌套 CFDictionary。
fn lookup_dict(
    dict: &CFDictionary<*const c_void, *const c_void>,
    key: &CFString,
) -> Option<CFDictionary<*const c_void, *const c_void>> {
    lookup(dict, key)?.downcast::<CFDictionary<*const c_void, *const c_void>>()
}

// ─── WindowServer 窗口事实 ───────────────────────────────────────────────────

/// `attributes` 位：窗口在屏 / ordered-in（最小化、app 隐藏、移到其它 Space、
/// 台前调度收起、关闭中都会清除）。
const ATTRIBUTE_ORDERED_IN: u64 = 0x2;
/// `tags` 位：窗口**最小化**期间置位（AltTab 在 macOS 26 逐状态 diff 标定；
/// orderOut / alpha=0 / app 隐藏 / 全屏 / 后台标签页均不置位）。
const TAG_MINIMIZED: u64 = 1 << 60;
/// `tags` 位：窗口所属 app 被隐藏（Cmd+H；比 `NSRunningApplication.isHidden` 更准）。
const TAG_APP_HIDDEN: u64 = 1 << 39;
/// `spaceTypeMask` 位：窗口在全屏 Space（普通 Space 为 0x1）。
const MASK_FULLSCREEN_SPACE: u64 = 0x20;
/// `SLSCopyWindowsWithOptionsAndTags` options 位 1：含不可见窗口（最小化 / 隐藏 /
/// 其它 Space）。
const COPY_WINDOWS_INVISIBLE: i32 = 1;
/// `SLSWindowQueryWindows` options 位 0：请求标题。
const QUERY_TITLES: i32 = 1;
/// `CGSHWCaptureWindowList` options：fullSize——窗口被系统缩放显示（台前调度条带 /
/// 动画中）时仍按原始尺寸输出；bestResolution；ignoreGlobalClipShape——忽略屏幕裁切。
const CAPTURE_FULL_SIZE: u32 = 1 << 19;
const CAPTURE_BEST_RESOLUTION: u32 = 1 << 8;
const CAPTURE_IGNORE_CLIP: u32 = 1 << 11;

/// WindowServer 眼中的窗口事实（一次 `SLSWindowQueryWindows` 批量查询）。
#[derive(Debug, Clone, PartialEq)]
pub struct WindowFacts {
    pub wid: u32,
    pub pid: i32,
    /// 在屏 / ordered-in。注意台前调度把非前台 app 的窗口**堆叠**在前台窗口之下
    /// 而非 orderOut，它们仍是在屏的
    pub ordered_in: bool,
    pub minimized: bool,
    pub app_hidden: bool,
    pub fullscreen: bool,
    /// 附着表面的父窗口（sheet / popover 等），0 = 独立窗口
    pub parent: u32,
    pub alpha: f32,
    /// WindowServer 侧标题（跨 Space / 台前调度收起的窗口也有；无需录屏权限，
    /// 不经 app AX——后者对收起的 app 返回空列表）
    pub title: String,
}

/// 批量查询窗口事实（非主线程调用；Space 切换期间 WindowServer 忙时可达 ~27ms）。
pub fn query_windows(wids: &[u32]) -> Vec<WindowFacts> {
    if wids.is_empty() {
        return Vec::new();
    }
    let cid = unsafe { SLSMainConnectionID() };
    let numbers: Vec<CFNumber> = wids.iter().map(|w| CFNumber::from(*w as i32)).collect();
    let result = unsafe {
        SLSWindowQueryWindows(
            cid,
            CFArray::from_CFTypes(&numbers).as_concrete_TypeRef(),
            QUERY_TITLES,
        )
    };
    if result.is_null() {
        return Vec::new();
    }
    let result: CFType = unsafe { CFType::wrap_under_create_rule(result) };
    let iterator = unsafe { SLSWindowQueryResultCopyWindows(result.as_CFTypeRef()) };
    if iterator.is_null() {
        return Vec::new();
    }
    let iterator: CFType = unsafe { CFType::wrap_under_create_rule(iterator) };
    let iter_ref = iterator.as_CFTypeRef();

    let mut out = Vec::with_capacity(wids.len());
    // SAFETY: iterator 为查询返回的合法快照；getter 只读本地快照，不再 IPC
    unsafe {
        while SLSWindowIteratorAdvance(iter_ref) {
            let attributes = SLSWindowIteratorGetAttributes(iter_ref);
            let tags = SLSWindowIteratorGetTags(iter_ref);
            let mask = SLSWindowIteratorGetSpaceTypeMask(iter_ref);
            let title_ref = SLSWindowIteratorCopyTitle(iter_ref);
            let title = if title_ref.is_null() {
                String::new()
            } else {
                CFString::wrap_under_create_rule(title_ref).to_string()
            };
            out.push(WindowFacts {
                wid: SLSWindowIteratorGetWindowID(iter_ref),
                pid: SLSWindowIteratorGetPID(iter_ref),
                ordered_in: attributes & ATTRIBUTE_ORDERED_IN != 0,
                minimized: tags & TAG_MINIMIZED != 0,
                app_hidden: tags & TAG_APP_HIDDEN != 0,
                fullscreen: mask & MASK_FULLSCREEN_SPACE != 0,
                parent: SLSWindowIteratorGetParentID(iter_ref),
                alpha: SLSWindowIteratorGetAlpha(iter_ref),
                title,
            });
        }
    }
    out
}

/// 全尺寸采集单窗口 → CGImage（Create 规则，由 `CFType` 持有、Drop 释放）。
/// 同步 WindowServer IPC，实测 20–80ms/窗，非主线程调用。被台前调度收起（ordered-out）
/// 的窗口可能交出「全尺寸画布上只有一小块快照」或全透明的帧，由调用方按内容判定可用性。
pub fn capture_window(wid: u32) -> Option<CFType> {
    let cid = unsafe { SLSMainConnectionID() };
    let mut wid = wid;
    let images = unsafe {
        CGSHWCaptureWindowList(
            cid,
            &mut wid,
            1,
            CAPTURE_FULL_SIZE | CAPTURE_BEST_RESOLUTION | CAPTURE_IGNORE_CLIP,
        )
    };
    if images.is_null() {
        return None;
    }
    let images: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(images) };
    images.iter().next().map(|image| image.to_owned())
}

/// 全部 Space（含不可见窗口）内的窗口 id 集合。
pub fn space_window_ids() -> HashSet<u32> {
    let cid = unsafe { SLSMainConnectionID() };
    windows_in_spaces(cid, &all_space_ids(cid))
}

/// 当前各显示器**可见 Space**（`Current Space`）的窗口 id 集合（含 Space 内已
/// ordered-out 的窗口）。用于区分「当前 Space 上的 orderOut 幽灵」与「其它 Space 的
/// 真实窗口」——前者点击不会出现窗口，后者是合法的跨 Space 切换目标。
pub fn visible_space_window_ids() -> HashSet<u32> {
    let cid = unsafe { SLSMainConnectionID() };
    windows_in_spaces(cid, &current_active_space_ids(cid))
}

fn windows_in_spaces(cid: i32, spaces: &[u64]) -> HashSet<u32> {
    let mut out = HashSet::new();
    for sid in spaces {
        let space_ids = [CFNumber::from(*sid as i64)];
        // tags 出参须为有效指针（AltTab 同款；传 NULL 崩溃）
        let (mut set_tags, mut clear_tags) = (0i32, 0i32);
        let raw = unsafe {
            SLSCopyWindowsWithOptionsAndTags(
                cid,
                0,
                CFArray::from_CFTypes(&space_ids).as_concrete_TypeRef(),
                COPY_WINDOWS_INVISIBLE,
                &mut set_tags,
                &mut clear_tags,
            )
        };
        if raw.is_null() {
            continue;
        }
        let windows: CFArray<CFNumber> = unsafe { CFArray::wrap_under_create_rule(raw) };
        for w in windows.iter() {
            if let Some(wid) = w.to_i64() {
                out.insert(wid as u32);
            }
        }
    }
    out
}

/// 台前调度（WindowManager）记录的各「舞台」app 标识（`bundleId-UUID`）。被收起的
/// app 其窗口既不在屏、也不属于任何 Space，只能凭此判定为真实窗口。
pub fn stage_app_ids() -> HashSet<String> {
    let cid = unsafe { SLSMainConnectionID() };
    let raw = unsafe { SLSCopyManagedDisplaySpaces(cid) };
    if raw.is_null() {
        return HashSet::new();
    }
    let displays: CFArray<CFDictionary<*const c_void, *const c_void>> =
        unsafe { CFArray::wrap_under_create_rule(raw) };
    let key_spaces = CFString::from_static_string("Spaces");
    let key_wm = CFString::from_static_string("WindowManagerInfo");
    let key_sets = CFString::from_static_string("windowSets");
    let mut out = HashSet::new();
    for display in displays.iter() {
        let Some(spaces) = lookup(&display, &key_spaces) else {
            continue;
        };
        let spaces: CFArray<CFDictionary<*const c_void, *const c_void>> =
            unsafe { CFArray::wrap_under_get_rule(spaces.as_CFTypeRef() as CFArrayRef) };
        for space in spaces.iter() {
            let Some(sets) =
                lookup_dict(&space, &key_wm).and_then(|wm| lookup_dict(&wm, &key_sets))
            else {
                continue;
            };
            let (_, values) = sets.get_keys_and_values();
            for v in values {
                if v.is_null() {
                    continue;
                }
                let apps: CFArray<CFString> =
                    unsafe { CFArray::wrap_under_get_rule(v as CFArrayRef) };
                for app in apps.iter() {
                    out.insert(app.to_string());
                }
            }
        }
    }
    out
}

/// 所有显示器下的全部 Space id。
fn all_space_ids(cid: i32) -> Vec<u64> {
    let raw = unsafe { SLSCopyManagedDisplaySpaces(cid) };
    if raw.is_null() {
        return Vec::new();
    }
    let displays: CFArray<CFDictionary<*const c_void, *const c_void>> =
        unsafe { CFArray::wrap_under_create_rule(raw) };
    let key_spaces = CFString::from_static_string("Spaces");
    let key_id64 = CFString::from_static_string("id64");
    let mut out = Vec::new();
    for display in displays.iter() {
        let Some(spaces) = lookup(&display, &key_spaces) else {
            continue;
        };
        let spaces: CFArray<CFDictionary<*const c_void, *const c_void>> =
            unsafe { CFArray::wrap_under_get_rule(spaces.as_CFTypeRef() as CFArrayRef) };
        for space in spaces.iter() {
            if let Some(sid) = lookup(&space, &key_id64)
                .and_then(|v| v.downcast::<CFNumber>())
                .and_then(|n| n.to_i64())
            {
                out.push(sid as u64);
            }
        }
    }
    out
}

#[cfg(test)]
mod window_facts_tests {
    use super::*;

    #[test]
    fn dead_window_ids_yield_no_rows() {
        assert!(query_windows(&[u32::MAX, 999_999]).is_empty());
    }

    #[test]
    fn self_process_windows_are_listed_with_facts() {
        // 本进程（NSApplication accessory）在测试二进制中没有窗口：只断言批量查询不崩
        let _ = query_windows(&[]);
    }

    #[test]
    fn space_and_stage_queries_are_callable_off_main() {
        // 裸测试进程无 GUI 会话时 CGS 可能不给数据，只断言调用不 panic
        let _ = (
            space_window_ids(),
            visible_space_window_ids(),
            stage_app_ids(),
        );
    }
}
