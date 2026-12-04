//! AX 窗口原语（macOS，零业务语义）：AX 窗口 ↔ CGWindowID 映射、聚焦窗口定位、
//! raise / 取消最小化。window-manager 窗口切换器与 `focus::focus_window` 消费。
//!
//! 所有调用都是到目标 app 的 AX IPC，带 per-element 0.5s 超时；调用方在非主线程执行。
//! 注意：被台前调度收起 / 其它 Space 的 app 其 `AXWindows` 为空——枚举与标题不能依赖
//! AX（见 `skylight::WindowFacts`），本模块只负责当前可见 app 的窗口动作。

#![cfg(target_os = "macos")]

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;

type AXUIElementRef = *mut c_void;
type AXError = i32;
const AX_SUCCESS: AXError = 0;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    // 与 selection.rs / window-manager platform.rs 的既有声明逐字一致
    //（clashing_extern_declarations 对类型而非 ABI 敏感）
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: *mut c_void,
        value: *mut *mut c_void,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: *mut c_void,
        value: *mut c_void,
    ) -> AXError;
    fn AXUIElementPerformAction(element: AXUIElementRef, action: CFStringRef) -> AXError;
    /// per-element 超时（非进程级）：`selection::init_timeout` 只设了 system-wide 元素，
    /// 本模块创建的 app 元素须各自设置，否则无响应 app 会按系统默认（6s）阻塞调用方。
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
    /// 私有（HIServices）：AX 窗口元素对应的 CGWindowID。AltTab / yabai / Hammerspoon
    /// 同款——公开 API 无此映射，按位置/尺寸匹配不可靠。
    fn _AXUIElementGetWindow(element: AXUIElementRef, wid: *mut u32) -> AXError;
    fn CFRelease(cf: *mut c_void);
    fn CFRetain(cf: *mut c_void) -> *mut c_void;
}

/// 单次 AX IPC 阻塞上限（秒）：避免无响应 app 按系统默认（6s）拖慢聚焦序列。
const AX_TIMEOUT_SECS: f32 = 0.5;
/// `close_window` AX 失败后的 WindowServer 复核轮询间隔 / 次数：app 关窗是异步
/// 行为（含动画期），窗口在拆除中仍会短暂留在 WindowServer 列表，须复查收敛。
const CLOSE_POLL_MS: u64 = 150;
const CLOSE_POLL_ATTEMPTS: usize = 5;

/// AX 元素 RAII 句柄（Create / Copy 规则 +1 持有，Drop release）。
/// AXUIElementRef 为不可变句柄，跨线程使用安全。
pub struct AxElement(AXUIElementRef);
unsafe impl Send for AxElement {}

impl Drop for AxElement {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: self.0 由 Create/Copy 规则获得（调用方保证 +1 持有），release 配平
            unsafe { CFRelease(self.0) };
        }
    }
}

impl AxElement {
    fn from_create(raw: AXUIElementRef) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            Some(Self(raw))
        }
    }

    fn from_get(raw: AXUIElementRef) -> Option<Self> {
        if raw.is_null() {
            return None;
        }
        // SAFETY: Get 规则返回的元素需 retain 一次由句柄持有，Drop 时 release 配平
        unsafe { CFRetain(raw) };
        Some(Self(raw))
    }

    /// app 级元素（`AXUIElementCreateApplication`），带 per-element IPC 超时。
    pub fn application(pid: i32) -> Option<Self> {
        // SAFETY: AX C API，任意 pid 均可（不存在的 pid 返回的元素读取时报错），Create 规则
        let el = Self::from_create(unsafe { AXUIElementCreateApplication(pid) })?;
        // SAFETY: el.0 非空（from_create 保证）
        unsafe { AXUIElementSetMessagingTimeout(el.0, AX_TIMEOUT_SECS) };
        Some(el)
    }

    /// 读单个属性（Copy 规则 +1，所有权转交 CFType 由 Drop 释放）。
    pub fn attribute(&self, name: &str) -> Option<CFType> {
        let key = CFString::new(name);
        let mut value: *mut c_void = std::ptr::null_mut();
        // SAFETY: self.0 非空（构造保证）；key 合法 CFString；value 出参由 API 写入
        let err = unsafe {
            AXUIElementCopyAttributeValue(
                self.0,
                key.as_concrete_TypeRef() as *mut c_void,
                &mut value,
            )
        };
        if err != AX_SUCCESS || value.is_null() {
            return None;
        }
        // SAFETY: Copy 规则 +1 返回，wrap_under_create_rule 接管所有权
        Some(unsafe { CFType::wrap_under_create_rule(value) })
    }

    /// 读子元素数组（`AXWindows` / `AXChildren` 等），每项单独 retain。
    pub fn element_list(&self, name: &str) -> Vec<Self> {
        let Some(value) = self.attribute(name) else {
            return Vec::new();
        };
        // CFArray<CFType> 未实现 ConcreteCFType，按裸指针数组借出再逐项 retain
        // SAFETY: Get 规则借用 value 内的数组，作用域内不释放 value
        let array: CFArray<*const c_void> =
            unsafe { CFArray::wrap_under_get_rule(value.as_concrete_TypeRef() as CFArrayRef) };
        let mut out = Vec::with_capacity(array.len() as usize);
        for i in 0..array.len() {
            if let Some(item) = array.get(i) {
                out.push(Self::from_get(*item as AXUIElementRef));
            }
        }
        out.into_iter().flatten().collect()
    }

    /// 元素对应 CGWindowID（`_AXUIElementGetWindow`）。
    pub fn window_id(&self) -> Option<u32> {
        let mut wid: u32 = 0;
        // SAFETY: self.0 非空；wid 出参由 API 写入
        let err = unsafe { _AXUIElementGetWindow(self.0, &mut wid) };
        (err == AX_SUCCESS).then_some(wid)
    }

    fn set_attribute(&self, name: &str, value: &CFType) -> Result<(), AXError> {
        let key = CFString::new(name);
        // SAFETY: self.0 非空；key/value 合法 CF 对象
        let err = unsafe {
            AXUIElementSetAttributeValue(
                self.0,
                key.as_concrete_TypeRef() as *mut c_void,
                value.as_concrete_TypeRef() as *mut c_void,
            )
        };
        (err == AX_SUCCESS).then_some(()).ok_or(err)
    }

    fn perform_action(&self, name: &str) -> Result<(), AXError> {
        let key = CFString::new(name);
        // SAFETY: self.0 非空；key 合法
        let err = unsafe { AXUIElementPerformAction(self.0, key.as_concrete_TypeRef()) };
        (err == AX_SUCCESS).then_some(()).ok_or(err)
    }

    /// 取消最小化（已非最小化时为 no-op，app 直接忽略）。
    pub fn unminimize(&self) {
        let _ = self.set_attribute("AXMinimized", &CFBoolean::false_value().as_CFType());
    }

    /// 在 app 自身窗口栈内置顶（`kAXRaiseAction`）。
    pub fn raise(&self) {
        let _ = self.perform_action("AXRaise");
    }

    /// 通过标准关闭按钮关闭窗口（`AXCloseButton` + `AXPress`）。
    /// 不直接对窗口发 `AXClose`（非标准动作），也不注入 Cmd+W——两者都可能关错窗口。
    fn close(&self) -> Result<(), AXError> {
        let close = self.attribute("AXCloseButton").ok_or(-1)?;
        let raw = close.as_concrete_TypeRef() as AXUIElementRef;
        let button = Self::from_get(raw).ok_or(-1)?;
        button.perform_action("AXPress")
    }
}

/// 按 CGWindowID 定位 app 内的 AX 窗口元素（切换器聚焦用）。
pub fn window_element(pid: i32, wid: u32) -> Option<AxElement> {
    let app = AxElement::application(pid)?;
    app.element_list("AXWindows")
        .into_iter()
        .find(|w| w.window_id() == Some(wid))
}

/// 关闭指定窗口（AXCloseButton 的 AXPress）。**AX 失败 ≠ 窗口未关闭**：目标窗口
/// 正在拆除时 AXPress 常在动作送达后回报错误，窗口也可能已被其它途径关闭——失败后
/// 以 WindowServer 事实轮询复核，窗口消失即视为已关（调用方据此移除缩略图），
/// 仍存活（无关闭按钮 / app 拒绝）才报错。非主线程调用（含轮询等待）。
pub fn close_window(pid: i32, wid: u32) -> Result<(), String> {
    let ax_detail = match window_element(pid, wid) {
        Some(window) => match window.close() {
            Ok(()) => return Ok(()),
            Err(e) => format!("AXError {e}"),
        },
        None => "AX window not found".to_string(),
    };
    // 首个 tick 立即查（覆盖「已消失 / AX 盲区」），其后复查覆盖 AXPress 已送达
    // 但 app 异步关窗在途的窗口期
    for attempt in 0..CLOSE_POLL_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(CLOSE_POLL_MS));
        }
        if crate::platform::skylight::query_windows(&[wid]).is_empty() {
            return Ok(());
        }
    }
    Err(format!(
        "close window failed: {ax_detail} (window still present)"
    ))
}

/// app 当前聚焦窗口的 CGWindowID（`AXFocusedWindow`）。
pub fn focused_window_id(pid: i32) -> Option<u32> {
    let app = AxElement::application(pid)?;
    let focused = app.attribute("AXFocusedWindow")?;
    let raw = focused.as_concrete_TypeRef() as AXUIElementRef;
    AxElement::from_get(raw)?.window_id()
}

#[cfg(test)]
mod tests {
    use super::*;

    // 不存在的 pid：元素创建成功但读取报错，不 panic 且返回 None
    #[test]
    fn window_element_dead_pid_is_none() {
        assert!(window_element(i32::MAX, 1).is_none());
    }

    #[test]
    fn focused_window_id_dead_pid_is_none() {
        assert!(focused_window_id(i32::MAX).is_none());
    }

    #[test]
    fn close_window_treats_gone_window_as_closed() {
        // app 不存在且窗口不在 WindowServer：视为已关（调用方移除缩略图）。
        // 曾直接报错保留卡片——「窗口实际已关、缩略图残留」的回归记录。
        assert!(close_window(i32::MAX, u32::MAX).is_ok());
    }

    #[test]
    fn window_id_on_app_element_is_none() {
        // app 级元素不是窗口：_AXUIElementGetWindow 报错 → None
        let app = AxElement::application(std::process::id() as i32).unwrap();
        assert!(app.window_id().is_none());
    }
}
