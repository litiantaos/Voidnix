//! macOS 辅助功能的所有权、属性访问与单元素超时。IPC 在工作线程调用。
#![cfg(target_os = "macos")]

use super::framework::{function, Framework};
use core_foundation::array::CFArray;
use core_foundation::base::{Boolean, CFType, CFTypeID, CFTypeRef, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::base::CGFloat;
use std::ffi::c_void;
use std::time::Duration;

type AXError = i32;
const AX_SUCCESS: AXError = 0;
const INVALID_ARGUMENT: AXError = -25201;
pub(super) const NO_VALUE: AXError = -25212;
pub(crate) const WINDOW_TIMEOUT: Duration = Duration::from_millis(500);
pub(crate) const ENHANCED_UI: &str = "AXEnhancedUserInterface";

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> Boolean;
    fn AXUIElementGetTypeID() -> CFTypeID;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, seconds: f32) -> AXError;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        key: CFStringRef,
        out: *mut CFTypeRef,
    ) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: CFTypeRef,
        key: CFStringRef,
        value: CFTypeRef,
    ) -> AXError;
    fn AXUIElementIsAttributeSettable(
        element: CFTypeRef,
        key: CFStringRef,
        out: *mut Boolean,
    ) -> AXError;
    fn AXUIElementPerformAction(element: CFTypeRef, action: CFStringRef) -> AXError;
    fn AXValueGetTypeID() -> CFTypeID;
    fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> Boolean;
}

pub(crate) fn trusted() -> bool {
    // SAFETY: 只查询当前进程的授权，不弹出权限请求。
    unsafe { AXIsProcessTrusted() != 0 }
}

/// 接管 Create / Copy 返回的一个引用，所有退出路径由 CFType 释放。
unsafe fn owned(raw: CFTypeRef) -> Option<CFType> {
    (!raw.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(raw) })
}

/// AXValue.h 的两个几何类型均由两个连续的 CGFloat 构成。
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Geometry {
    Position = 1,
    Size = 2,
}

impl Geometry {
    fn name(self) -> &'static str {
        match self {
            Self::Position => "AXPosition",
            Self::Size => "AXSize",
        }
    }

    fn encode(self, a: CGFloat, b: CGFloat) -> Option<CFType> {
        let values = [a, b];
        // SAFETY: AXValueCreate 在返回前复制 CGPoint 或 CGSize 的两个分量。
        unsafe { owned(AXValueCreate(self as u32, values.as_ptr().cast())) }
    }

    fn decode(self, value: &CFType) -> Option<(CGFloat, CGFloat)> {
        // SAFETY: 先确认是 AXValue，类型不匹配时 AXValueGetValue 返回 false。
        if value.type_of() != unsafe { AXValueGetTypeID() } {
            return None;
        }
        let mut pair: [CGFloat; 2] = [0.0; 2];
        let ok =
            unsafe { AXValueGetValue(value.as_CFTypeRef(), self as u32, pair.as_mut_ptr().cast()) };
        (ok != 0).then_some((pair[0], pair[1]))
    }
}

pub(crate) struct AxElement {
    value: CFType,
    timeout: Duration,
}

impl AxElement {
    fn new(value: CFType, timeout: Duration) -> Option<Self> {
        // SAFETY: 属性的实际类型由目标应用决定。超时只对本元素生效，子元素必须单独设置。
        if value.type_of() != unsafe { AXUIElementGetTypeID() } {
            return None;
        }
        unsafe { AXUIElementSetMessagingTimeout(value.as_CFTypeRef(), timeout.as_secs_f32()) };
        Some(Self { value, timeout })
    }

    pub(crate) fn application(pid: i32, timeout: Duration) -> Option<Self> {
        if pid <= 0 {
            return None;
        }
        // SAFETY: Create 规则。失效的 pid 会在首次读取时报错。
        Self::new(
            unsafe { owned(AXUIElementCreateApplication(pid)) }?,
            timeout,
        )
    }

    fn attribute(&self, name: &'static str) -> Result<CFType, AXError> {
        let key = CFString::from_static_string(name);
        let mut raw = std::ptr::null();
        // SAFETY: 元素与键在调用期间有效，成功时按 Copy 规则接管返回值。
        let err = unsafe {
            AXUIElementCopyAttributeValue(
                self.value.as_CFTypeRef(),
                key.as_concrete_TypeRef(),
                &mut raw,
            )
        };
        if err != AX_SUCCESS {
            return Err(err);
        }
        unsafe { owned(raw) }.ok_or(INVALID_ARGUMENT)
    }

    pub(crate) fn element(&self, name: &'static str) -> Result<Self, AXError> {
        Self::new(self.attribute(name)?, self.timeout).ok_or(INVALID_ARGUMENT)
    }

    /// 数组在迭代期间存活，按需保留取出的元素。区分空数组、缺失属性及无效成员。
    pub(crate) fn elements(
        &self,
        name: &'static str,
    ) -> Option<impl Iterator<Item = Option<Self>>> {
        let array = self.attribute(name).ok()?.downcast_into::<CFArray>()?;
        Some(Self::members(array, self.timeout))
    }

    fn members(array: CFArray, timeout: Duration) -> impl Iterator<Item = Option<Self>> {
        (0..array.len()).map(move |index| {
            let raw = *array.get(index)?;
            if raw.is_null() {
                return None;
            }
            // SAFETY: AX 数组持有 CF 对象，Get 规则借用的元素离开数组前独立 retain。
            Self::new(unsafe { CFType::wrap_under_get_rule(raw) }, timeout)
        })
    }

    pub(crate) fn string(&self, name: &'static str) -> Option<String> {
        Some(
            self.attribute(name)
                .ok()?
                .downcast_into::<CFString>()?
                .to_string(),
        )
    }

    pub(super) fn boolean(&self, name: &'static str) -> Option<bool> {
        self.attribute(name)
            .ok()?
            .downcast_into::<CFBoolean>()
            .map(bool::from)
    }

    pub(crate) fn enhanced_ui(&self) -> Option<bool> {
        let value = self.attribute(ENHANCED_UI).ok()?;
        value
            .downcast::<CFBoolean>()
            .map(bool::from)
            .or_else(|| value.downcast_into::<CFNumber>()?.to_i64().map(|n| n != 0))
    }

    fn set_attribute(&self, name: &'static str, value: &CFType) {
        let key = CFString::from_static_string(name);
        // SAFETY: 调用期间持有全部引用。目标应用可能不支持写入这些可选属性。
        unsafe {
            AXUIElementSetAttributeValue(
                self.value.as_CFTypeRef(),
                key.as_concrete_TypeRef(),
                value.as_CFTypeRef(),
            )
        };
    }

    pub(crate) fn set_bool(&self, name: &'static str, value: bool) {
        self.set_attribute(name, &CFBoolean::from(value).as_CFType());
    }

    pub(crate) fn geometry(&self, field: Geometry) -> Option<(CGFloat, CGFloat)> {
        field.decode(&self.attribute(field.name()).ok()?)
    }

    pub(crate) fn set_geometry(&self, field: Geometry, a: CGFloat, b: CGFloat) {
        if let Some(value) = field.encode(a, b) {
            self.set_attribute(field.name(), &value);
        }
    }

    pub(crate) fn settable(&self, field: Geometry) -> Option<bool> {
        let key = CFString::from_static_string(field.name());
        let mut settable = 0;
        // SAFETY: 有效的元素和属性名，出参是 CoreFoundation Boolean。
        let err = unsafe {
            AXUIElementIsAttributeSettable(
                self.value.as_CFTypeRef(),
                key.as_concrete_TypeRef(),
                &mut settable,
            )
        };
        (err == AX_SUCCESS).then_some(settable != 0)
    }

    fn window_id(&self) -> Option<u32> {
        // AX 窗口到 CGWindowID 的映射依赖 HIServices 私有接口。
        static SERVICES: Framework = Framework::new(
            c"/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices",
        );
        let get = function!(SERVICES, c"_AXUIElementGetWindow", (CFTypeRef, *mut u32) -> AXError)?;
        let mut wid = 0;
        // SAFETY: 元素已校验，出参为 CGWindowID。
        let err = unsafe { get(self.value.as_CFTypeRef(), &mut wid) };
        (err == AX_SUCCESS).then_some(wid)
    }

    fn perform_action(&self, name: &'static str) -> Result<(), AXError> {
        let key = CFString::from_static_string(name);
        // SAFETY: 元素和动作名在调用期间存活。
        let err = unsafe {
            AXUIElementPerformAction(self.value.as_CFTypeRef(), key.as_concrete_TypeRef())
        };
        (err == AX_SUCCESS).then_some(()).ok_or(err)
    }

    pub fn unminimize(&self) {
        self.set_bool("AXMinimized", false);
    }

    pub fn raise(&self) {
        let _ = self.perform_action("AXRaise");
    }

    fn close(&self) -> Result<(), AXError> {
        self.element("AXCloseButton")?.perform_action("AXPress")
    }
}

pub(crate) fn window_element(pid: i32, wid: u32) -> Option<AxElement> {
    AxElement::application(pid, WINDOW_TIMEOUT)?
        .elements("AXWindows")?
        .flatten()
        .find(|w| w.window_id() == Some(wid))
}

/// `close_window` AX 失败后的 WindowServer 复核轮询间隔 / 次数：app 关窗是异步
/// 行为（含动画期），窗口在拆除中仍会短暂留在 WindowServer 列表，须复查收敛。
const CLOSE_POLL_MS: u64 = 150;
const CLOSE_POLL_ATTEMPTS: usize = 5;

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
    let mut present = None;
    for attempt in 0..CLOSE_POLL_ATTEMPTS {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(CLOSE_POLL_MS));
        }
        // 无法查询不等于窗口消失。只有一次有效快照确认缺席时才移除卡片。
        present = super::skylight::query_windows(&[wid])
            .map(|rows| rows.contains_key(&wid))
            .or_else(|| super::window_list::contains_window(wid));
        if present == Some(false) {
            return Ok(());
        }
    }
    let state = if present.is_some() {
        "window still present"
    } else {
        "window status unavailable"
    };
    Err(format!("close window failed: {ax_detail} ({state})"))
}

pub fn focused_window_id(pid: i32) -> Option<u32> {
    AxElement::application(pid, WINDOW_TIMEOUT)?
        .element("AXFocusedWindow")
        .ok()?
        .window_id()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_round_trips_only_matching_types() {
        let position = Geometry::Position.encode(-1512.5, 82.25).unwrap();
        let size = Geometry::Size.encode(800.0, 600.5).unwrap();
        assert_eq!(Geometry::Position.decode(&position), Some((-1512.5, 82.25)));
        assert_eq!(Geometry::Size.decode(&size), Some((800.0, 600.5)));
        assert!(Geometry::Position.decode(&size).is_none());
        assert!(Geometry::Size.decode(&position).is_none());
        assert!(Geometry::Position
            .decode(&CFBoolean::from(true).as_CFType())
            .is_none());
    }

    #[test]
    fn borrowed_elements_outlive_the_array_and_reject_unrelated_types() {
        let timeout = Duration::from_millis(50);
        let app = AxElement::application(i32::MAX, timeout).unwrap();
        let array = CFArray::from_CFTypes(&[app.value, CFBoolean::from(false).as_CFType()]);
        let mut members = AxElement::members(array.into_untyped(), timeout);
        let first = members.next().unwrap().unwrap();
        assert!(members.next().unwrap().is_none());
        assert!(members.next().is_none());
        drop(members);
        assert_eq!(first.timeout, timeout);
        assert!(first.attribute("AXFocusedWindow").is_err());
        assert!(
            AxElement::members(CFArray::<CFType>::from_CFTypes(&[]).into_untyped(), timeout)
                .next()
                .is_none()
        );
    }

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
        let app = AxElement::application(std::process::id() as i32, WINDOW_TIMEOUT).unwrap();
        assert!(app.window_id().is_none());
    }
}
