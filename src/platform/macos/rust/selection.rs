//! 读取指定进程的聚焦角色，判断是否适合粘贴文本。
use std::ffi::{c_void, CStr, CString};

type AXUIElementRef = *mut c_void;
type AXError = i32;
const AX_ERROR_SUCCESS: AXError = 0;
/// 属性无值（Chromium / Electron 的 AX 树休眠时 `AXFocusedUIElement` 即此码）。
/// 唤醒重试只认这一种失败；超时 / 无响应等重试无解。
const AX_ERROR_NO_VALUE: AXError = -25212;
const AX_ERROR_ILLEGAL_ARGUMENT: AXError = -25201;
const CF_STRING_ENCODING_UTF8: u32 = 0x08000100;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(element: AXUIElementRef, timeout_in_seconds: f32) -> AXError;
    fn AXUIElementSetAttributeValue(
        element: AXUIElementRef,
        attribute: *mut c_void,
        value: *mut c_void,
    ) -> AXError;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: *mut c_void,
        value: *mut *mut c_void,
    ) -> AXError;
    fn AXIsProcessTrustedWithOptions(options: *mut c_void) -> bool;
    fn CFGetTypeID(cf: *mut c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *mut c_void) -> u8;
    fn CFRelease(cf: *mut c_void);
    fn CFStringGetLength(theString: *mut c_void) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        theString: *mut c_void,
        buffer: *mut u8,
        bufferSize: isize,
        encoding: u32,
    ) -> bool;
    fn CFStringCreateWithCString(
        alloc: *mut c_void,
        c_str: *const i8,
        encoding: u32,
    ) -> *mut c_void;
    fn CFArrayGetCount(array: *mut c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *mut c_void, index: isize) -> *const c_void;
    fn CFArrayGetTypeID() -> usize;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFBooleanTrue: *mut c_void;
}

fn cf_str(s: &str) -> *mut c_void {
    let Ok(c) = CString::new(s) else {
        return std::ptr::null_mut();
    };
    unsafe { CFStringCreateWithCString(std::ptr::null_mut(), c.as_ptr(), CF_STRING_ENCODING_UTF8) }
}

fn cf_to_string(cf: *mut c_void) -> Option<String> {
    if cf.is_null() {
        return None;
    }
    unsafe {
        let len = CFStringGetLength(cf);
        let max = CFStringGetMaximumSizeForEncoding(len, CF_STRING_ENCODING_UTF8) + 1;
        let mut buf = vec![0u8; max as usize];
        if CFStringGetCString(cf, buf.as_mut_ptr(), max, CF_STRING_ENCODING_UTF8) {
            CStr::from_ptr(buf.as_ptr() as *const i8)
                .to_str()
                .ok()
                .map(|s| s.to_string())
        } else {
            None
        }
    }
}

unsafe fn copy_attr(element: AXUIElementRef, attr: &str) -> Option<*mut c_void> {
    unsafe { copy_attr_with_error(element, attr) }.1
}

/// 同 `copy_attr`，但保留 AX 错误码——调用方需要区分「属性无值」（可唤醒
/// 重试）与「超时 / 无响应」（重试无解）时使用。返回的 CF 值由调用方释放。
unsafe fn copy_attr_with_error(
    element: AXUIElementRef,
    attr: &str,
) -> (AXError, Option<*mut c_void>) {
    let key = cf_str(attr);
    if key.is_null() {
        return (AX_ERROR_ILLEGAL_ARGUMENT, None);
    }
    let mut val: *mut c_void = std::ptr::null_mut();
    let err = unsafe { AXUIElementCopyAttributeValue(element, key, &mut val) };
    unsafe { CFRelease(key) };
    if err == AX_ERROR_SUCCESS && !val.is_null() {
        (AX_ERROR_SUCCESS, Some(val))
    } else {
        (err, None)
    }
}

/// 文本输入区角色集合：标准 AppKit 可编辑控件角色。终端 / IDE 编辑器
/// （Terminal、VS Code 等）的正文聚焦元素同为 AXTextArea。
const TEXT_INPUT_ROLES: &[&str] = &[
    "AXTextField",
    "AXSecureTextField",
    "AXSearchField",
    "AXComboBox",
    "AXTextArea",
];

/// 明确非输入区的角色集合（聚焦在这些元素上时 Cmd+V 落空）：Finder/边栏列表
/// （AXOutline/AXList）、表格（AXTable/AXRow/AXCell）、按钮、静态文本、图片、
/// 网页正文（AXWebArea）。
const NON_TEXT_ROLES: &[&str] = &[
    "AXOutline",
    "AXList",
    "AXTable",
    "AXRow",
    "AXCell",
    "AXButton",
    "AXStaticText",
    "AXImage",
    "AXWebArea",
];

/// 角色三态分类（纯函数，pub(super) 供本文件单测）：Some(true) 输入区 /
/// Some(false) 明确非输入区 / None 未知。未知不猜——自绘引擎（Zed 等
/// GPUI/Qt 应用）AX 树只到 AXWindow/AXGroup 容器层（实测 Zed 窗口内无任何
/// 文本元素，AXManualAccessibility 也唤不起），与本机真实非输入区（桌面图标
/// 组的 AXGroup）在 AX 层不可区分；未知的最终取向由消费方按业务代价定
/// （clipboard 粘贴取「粘贴」兜底：自绘编辑器优先自动粘贴）。
pub(super) fn classify_role(role: &str) -> Option<bool> {
    if TEXT_INPUT_ROLES.contains(&role) {
        return Some(true);
    }
    if NON_TEXT_ROLES.contains(&role) {
        return Some(false);
    }
    None
}

/// 查询指定 app 聚焦元素是否为文本输入区（可接收键盘文本输入）。
/// Some(true/false) = 判定成功（输入区 / 明确非输入区，后者含未知容器中
/// 空容器或子元素全为图标列表类的形态）；None = 无法判定（pid 无效 / 无 AX
/// 权限 / app 根元素创建失败 / 目标无聚焦元素 / 角色未知），调用方按自身
/// 默认行为处理。
pub fn focused_element_editable(pid: i32) -> Option<bool> {
    if pid <= 0 {
        return None;
    }
    if !unsafe { AXIsProcessTrustedWithOptions(std::ptr::null_mut()) } {
        return None;
    }
    // SAFETY: AXUIElementCreateApplication 按 pid 建立目标 app 根元素
    let app = unsafe { AXUIElementCreateApplication(pid) };
    if app.is_null() {
        return None;
    }
    // 目标 app 无响应时快速失败（同步命令路径调用，勿长时间阻塞主线程）
    unsafe { AXUIElementSetMessagingTimeout(app, 0.05) };
    // SAFETY: classify_focused_editable 仅要求 app 为有效 app 级元素
    let (err, mut editable) = unsafe { classify_focused_editable(app) };
    // Chromium / Electron 的 AX 树默认不构建（无辅助技术接入时休眠），
    // AXFocusedUIElement 返回 kAXErrorNoValue（-25212），表现为「拿不到聚焦
    // 元素」——Chrome 输入框时好时坏即此因。**只有这一种失败**值得唤醒后
    // 重试：超时 / 无响应（kAXErrorCannotComplete 等）重试无解，角色未知
    // （自绘引擎容器层）同样无解，都不做无谓等待、也不对无关 App 设置 AX
    // 开关。树构建是异步的，故短暂等待（40ms，同步命令路径；只对 AX 树
    // 休眠的 App 生效，唤醒后不再重复，可接受）。
    if err == AX_ERROR_NO_VALUE {
        unsafe { wake_accessibility(app) };
        std::thread::sleep(std::time::Duration::from_millis(40));
        editable = unsafe { classify_focused_editable(app) }.1;
    }
    // SAFETY: app 由本函数创建，释放所有权
    unsafe { CFRelease(app) };
    editable
}

/// 显式唤醒目标 app 的 AX 树：AXEnhancedUserInterface 是 AppKit 侧开关
/// （VoiceOver 使用，Chromium 响应），AXManualAccessibility 是 Electron /
/// Chromium 自动化专用开关。普通 AppKit 应用对未知属性返回 unsupported，
/// 不生效。
///
/// **不复位**：唤醒成功后 Chromium / Electron 会常驻启用无障碍树（有 CPU /
/// 内存开销，直到该 App 退出）；复位会让每次粘贴重付唤醒等待。只在
/// kAXErrorNoValue（树休眠）时调用，唤醒生效后该 App 不再走这条路径。
///
/// # Safety
/// `app` 须为有效 AXUIElementRef（目标 app 根元素）。
unsafe fn wake_accessibility(app: AXUIElementRef) {
    for attr in ["AXEnhancedUserInterface", "AXManualAccessibility"] {
        let key = cf_str(attr);
        if key.is_null() {
            continue;
        }
        unsafe { AXUIElementSetAttributeValue(app, key, kCFBooleanTrue) };
        unsafe { CFRelease(key) };
    }
}

/// 返回 `(AXError, 判定结果)`。`AX_ERROR_SUCCESS` 表示拿到了聚焦元素；否则
/// 错误码用于区分「无值」（Chromium AX 树休眠，可唤醒重试）与超时 / 无响应
/// （重试无意义）。「拿到元素但角色未知」同样是 SUCCESS + None——重试无解。
///
/// # Safety
/// `app` 须为有效 AXUIElementRef（目标 app 根元素）。
unsafe fn classify_focused_editable(app: AXUIElementRef) -> (AXError, Option<bool>) {
    let (err, focused) = unsafe { copy_attr_with_error(app, "AXFocusedUIElement") };
    let Some(focused) = focused else {
        return (err, None);
    };
    // SAFETY: focused 为有效元素句柄
    let result = unsafe { classify_element(focused) };
    unsafe { CFRelease(focused) };
    (AX_ERROR_SUCCESS, result)
}

/// # Safety
/// `element` 须为有效 AXUIElementRef。
unsafe fn classify_element(element: AXUIElementRef) -> Option<bool> {
    // SAFETY: element_role 内释放自建 CF 值
    let role = unsafe { element_role(element) };
    // 输入区角色快路径：跳过后续属性查询
    if role.as_deref().and_then(classify_role) == Some(true) {
        return Some(true);
    }
    // AXEditable 自报可编辑：自绘编辑器角色不规范时的兜底通道
    // SAFETY: focused_attr_editable 内释放自建 CF 值
    if unsafe { focused_attr_editable(element) } {
        return Some(true);
    }
    if let Some(known) = role.as_deref().and_then(classify_role) {
        return Some(known);
    }
    // 未知角色（AXWindow/AXGroup 等容器层）：探测直接子元素——真实界面容器
    // （桌面图标组、网页内容宿主）暴露图标/列表类子元素，判为非输入区；
    // 自绘引擎（Zed 等）的容器子元素是标题栏按钮组等控件，不构成证据 →
    // 维持 None（调用方按粘贴处理）。
    // SAFETY: classify_children 仅要求 element 为有效元素句柄
    unsafe { classify_children(element) }
}

/// 子元素角色里「图标 / 列表 / 网页内容」类——真实桌面与内容宿主的表现形态。
/// `AXButton` 等控件**不算**非输入区证据：自绘引擎（Zed）的 AX 聚焦会落在
/// 标题栏按钮组（实测 AXGroup + 3× AXButton），误判会让编辑器内的粘贴退化成
/// 复制；而 `AXTextField` 等输入控件出现在容器子级说明聚焦不在控件上，语义
/// 不确定，同样不判。
const ICON_LIKE_ROLES: &[&str] = &[
    "AXImage",
    "AXCell",
    "AXRow",
    "AXList",
    "AXOutline",
    "AXTable",
    "AXWebArea",
];

/// 未知容器的子元素探测：空容器（Finder 桌面实测形态）或探测范围内直接子元素
/// 全为图标/列表/网页内容类 → 非输入区；否则维持 None（调用方按粘贴处理，
/// 自绘编辑器优先）。最多探查前 8 个直接子元素（大列表/大 DOM 控制 AX 往返次数）。
///
/// # Safety
/// `element` 须为有效 AXUIElementRef。
unsafe fn classify_children(element: AXUIElementRef) -> Option<bool> {
    const CHILD_PROBE_LIMIT: isize = 8;
    let children = unsafe { copy_attr(element, "AXChildren") }?;
    if unsafe { CFGetTypeID(children) } != unsafe { CFArrayGetTypeID() } {
        unsafe { CFRelease(children) };
        return None;
    }
    let count = unsafe { CFArrayGetCount(children) };
    // SAFETY: 索引在 [0, count) 内，返回借用指针（不持有所有权）
    let mut verdict = if count == 0 { Some(false) } else { None };
    let mut all_icon_like = count > 0;
    for i in 0..count.min(CHILD_PROBE_LIMIT) {
        let child = unsafe { CFArrayGetValueAtIndex(children, i) } as AXUIElementRef;
        if child.is_null() {
            all_icon_like = false;
            break;
        }
        match unsafe { element_role(child) } {
            Some(role) if ICON_LIKE_ROLES.contains(&role.as_str()) => {}
            _ => {
                all_icon_like = false;
                break;
            }
        }
    }
    if all_icon_like {
        verdict = Some(false);
    }
    unsafe { CFRelease(children) };
    verdict
}

/// # Safety
/// `element` 须为有效 AXUIElementRef。
unsafe fn element_role(element: AXUIElementRef) -> Option<String> {
    copy_attr(element, "AXRole").and_then(|role| {
        // SAFETY: role 为 copy_attr 返回的拥有所有权 CF 值
        let s = cf_to_string(role);
        CFRelease(role);
        s
    })
}

/// # Safety
/// `element` 须为有效 AXUIElementRef。
unsafe fn focused_attr_editable(element: AXUIElementRef) -> bool {
    copy_attr(element, "AXEditable")
        .map(|v| {
            // SAFETY: v 为 copy_attr 返回的拥有所有权 CF 值
            let val = CFGetTypeID(v) == CFBooleanGetTypeID() && CFBooleanGetValue(v) != 0;
            CFRelease(v);
            val
        })
        .unwrap_or(false)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::classify_role;

    #[test]
    fn text_input_roles_classified_editable() {
        // 标准可编辑控件 + 终端 / IDE 正文（AXTextArea）
        for role in [
            "AXTextField",
            "AXSecureTextField",
            "AXSearchField",
            "AXComboBox",
            "AXTextArea",
        ] {
            assert_eq!(classify_role(role), Some(true), "{role} 应为输入区");
        }
    }

    #[test]
    fn definite_non_text_roles_classified_not_input() {
        // Finder/边栏列表、表格、按钮、静态文本、图片、网页正文
        for role in [
            "AXOutline",
            "AXList",
            "AXTable",
            "AXRow",
            "AXCell",
            "AXButton",
            "AXStaticText",
            "AXImage",
            "AXWebArea",
        ] {
            assert_eq!(classify_role(role), Some(false), "{role} 应为非输入区");
        }
    }

    #[test]
    fn container_and_unknown_roles_stay_undetermined() {
        // 自绘引擎（Zed 等 GPUI/Qt 应用）AX 树只到容器层：误判非输入区会让
        // 编辑器内粘贴回退成复制，未知角色必须维持 None（调用方默认粘贴）
        for role in [
            "AXWindow",
            "AXGroup",
            "AXScrollArea",
            "AXSplitGroup",
            "AXUnknownRole",
            "",
        ] {
            assert_eq!(classify_role(role), None, "{role} 应为未知");
        }
    }
}
