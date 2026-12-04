//! CGEvent 键盘注入统一接口。
//!
//! 统一替代原 post_key_to_pid / inject_copy / simulate_cmd_v 三套实现：
//! - `post_key` 是原语（虚拟键码 + 修饰键 + 可选目标 pid）；
//! - `post_combo` 是字符串糖（`"cmd+c"`、`"cmd+shift+."`），内部委托 post_key。

use std::time::Duration;

/// 修饰键（不含 Fn：macOS 上 Fn 是硬件键非修饰键）。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    Cmd,
    Shift,
    Opt,
    Ctrl,
}

impl Modifier {
    /// 对应 macOS CGEventFlags 位（值取自 `<CoreGraphics/CGEventTypes.h>` 的
    /// `kCGEventFlagMask*` 常量；这里直接硬编码数值避免依赖 core-graphics 版本对齐）。
    const fn flag(self) -> u64 {
        match self {
            Modifier::Cmd => 1 << 20,   // kCGEventFlagMaskCommand = 0x100000
            Modifier::Shift => 1 << 17, // kCGEventFlagMaskShift = 0x020000
            Modifier::Opt => 1 << 19,   // kCGEventFlagMaskAlternate = 0x080000
            Modifier::Ctrl => 1 << 18,  // kCGEventFlagMaskControl = 0x040000
        }
    }
}

/// CGEvent 键盘注入原语：发送单键 + 修饰键。
///
/// `pid = Some(p)` 注入到目标进程（Private 事件源 + `post_to_pid`）；
/// `pid = None` 全局注入（CombinedSessionState 事件源 + 事件 tap，影响当前焦点应用）。
pub fn post_key(key_code: u16, modifiers: &[Modifier], pid: Option<i32>) {
    use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

    let flags = modifiers
        .iter()
        .copied()
        .fold(0u64, |acc, m| acc | m.flag());
    let (state, to_pid) = match pid {
        Some(p) => (CGEventSourceStateID::Private, Some(p)),
        None => (CGEventSourceStateID::CombinedSessionState, None),
    };
    let Ok(src) = CGEventSource::new(state) else {
        return;
    };
    // 全局路径（事件 tap 调度）需更长间隔；目标 pid 路径较短。
    let interval = if to_pid.is_some() { 10 } else { 20 };
    let post = |ev: &CGEvent, pid: Option<i32>| match pid {
        Some(p) => ev.post_to_pid(p as libc::pid_t),
        None => ev.post(CGEventTapLocation::HID),
    };

    if let Ok(dn) = CGEvent::new_keyboard_event(src.clone(), key_code, true) {
        dn.set_flags(CGEventFlags::from_bits_retain(flags));
        post(&dn, to_pid);
        std::thread::sleep(Duration::from_millis(interval));
        if let Ok(up) = CGEvent::new_keyboard_event(src, key_code, false) {
            up.set_flags(CGEventFlags::from_bits_retain(flags));
            post(&up, to_pid);
        }
    }
}

/// 组合键字符串注入：解析 `"cmd+c"`、`"cmd+shift+."`、`"return"` 等并调 [`post_key`]。
///
/// `pid` 语义同 [`post_key`]。修饰键名大小写不敏感（cmd/shift/opt/ctrl，支持别名 command/alt/option/control）；
/// 键名为单字符（a-z / 0-9 / 常见标点）或命名键（return/enter/tab/space/esc/delete/up/down/left/right）。
/// 无法解析的 token 静默放弃（CGEvent 注入本就 best-effort）。
pub fn post_combo(combo: &str, pid: Option<i32>) {
    let tokens: Vec<&str> = combo.split('+').map(str::trim).collect();
    let Some((key_token, mod_tokens)) = tokens.split_last() else {
        return;
    };
    let mut modifiers = Vec::with_capacity(mod_tokens.len());
    for t in mod_tokens {
        let m = match t.to_ascii_lowercase().as_str() {
            "cmd" | "command" => Modifier::Cmd,
            "shift" => Modifier::Shift,
            "opt" | "option" | "alt" => Modifier::Opt,
            "ctrl" | "control" => Modifier::Ctrl,
            _ => return,
        };
        modifiers.push(m);
    }
    let Some(key_code) = parse_key_code(key_token) else {
        return;
    };
    post_key(key_code, &modifiers, pid);
}

/// 键名 → macOS 虚拟键码（QWERTY）。单字符与命名键的单一映射源。
fn parse_key_code(name: &str) -> Option<u16> {
    Some(match name.to_ascii_lowercase().as_str() {
        // 命名键
        "return" | "enter" => 0x24,
        "tab" => 0x30,
        "space" => 0x31,
        "esc" | "escape" => 0x35,
        "delete" | "backspace" => 0x33,
        "up" => 0x7E,
        "down" => 0x7D,
        "left" => 0x7B,
        "right" => 0x7C,
        // 标点
        "." => 0x2F,
        "," => 0x2B,
        "/" => 0x2C,
        ";" => 0x29,
        "'" => 0x27,
        "[" => 0x21,
        "]" => 0x1E,
        "\\" => 0x2A,
        "-" => 0x1B,
        "=" => 0x18,
        "`" => 0x32,
        // 字母（QWERTY 布局）
        "a" => 0x00,
        "s" => 0x01,
        "d" => 0x02,
        "f" => 0x03,
        "h" => 0x04,
        "g" => 0x05,
        "z" => 0x06,
        "x" => 0x07,
        "c" => 0x08,
        "v" => 0x09,
        "b" => 0x0B,
        "q" => 0x0C,
        "w" => 0x0D,
        "e" => 0x0E,
        "r" => 0x0F,
        "y" => 0x10,
        "t" => 0x11,
        "u" => 0x20,
        "i" => 0x22,
        "o" => 0x1F,
        "p" => 0x23,
        "l" => 0x25,
        "j" => 0x26,
        "k" => 0x28,
        "n" => 0x2D,
        "m" => 0x2E,
        // 数字（顶排）
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "5" => 0x17,
        "6" => 0x16,
        "7" => 0x1A,
        "8" => 0x1C,
        "9" => 0x19,
        "0" => 0x1D,
        _ => return None,
    })
}

// ── 全局修饰键监听（窗口切换器「松手确认」）─────────────────────────────
//
// 全局快捷键只上报按键 Pressed/Released，Option 修饰键单独松开不会形成快捷键
// 事件；Cmd+Tab 式交互需要 flagsChanged 监听。同时装 global + local：
// - global 覆盖面板失 key（事件发往其它 app）的情形；
// - local 覆盖 NonactivatingPanel 作为 key window 时事件发往本 app 的情形。
// 回调在 AppKit 事件线程调用，闭包自行决定是否切主线程。

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventModifierFlags};
use std::ptr::NonNull;
use std::sync::Arc;

type GlobalOptionBlock = RcBlock<dyn Fn(NonNull<NSEvent>)>;
type LocalOptionBlock = RcBlock<dyn Fn(NonNull<NSEvent>) -> *mut NSEvent>;

/// 成对持有的 Option 松开监听（monitor token + handler block 必须同生命周期，
/// 否则 block 被释放后事件回调悬垂）。
pub struct OptionReleaseMonitors {
    global: Option<Retained<AnyObject>>,
    local: Option<Retained<AnyObject>>,
    _blocks: (GlobalOptionBlock, LocalOptionBlock),
}

/// 当前是否按住 Option（NSEvent 修饰键状态）。
pub fn option_is_down() -> bool {
    NSEvent::modifierFlags_class().contains(NSEventModifierFlags::Option)
}

/// 事件的修饰键状态是否已不含 Option。flagsChanged 的 flags 是变化后的状态。
fn option_released(event: NonNull<NSEvent>) -> bool {
    // SAFETY: 回调期间 event 有效
    !unsafe { event.as_ref() }
        .modifierFlags()
        .contains(NSEventModifierFlags::Option)
}

/// 监听全局 / 本 app 的 Option 松开；返回成对监听器，须经
/// [`remove_option_release`] 注销。`callback` 在 Option 不再按住的 flagsChanged 时调用。
pub fn on_option_release<F>(callback: F) -> OptionReleaseMonitors
where
    F: Fn() + Send + Sync + 'static,
{
    let callback = Arc::new(callback);
    let global_cb = callback.clone();
    let global_block = RcBlock::new(move |event: NonNull<NSEvent>| {
        if option_released(event) {
            global_cb();
        }
    });
    let local_cb = callback;
    let local_block = RcBlock::new(move |event: NonNull<NSEvent>| {
        if option_released(event) {
            local_cb();
        }
        event.as_ptr()
    });
    let global = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(
        NSEventMask::FlagsChanged,
        &global_block,
    );
    // SAFETY: block 返回传入的合法 event 指针（原样放行）
    let local = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(
            NSEventMask::FlagsChanged,
            &local_block,
        )
    };
    OptionReleaseMonitors {
        global,
        local,
        _blocks: (global_block, local_block),
    }
}

/// 注销 [`on_option_release`] 返回的监听器。
pub fn remove_option_release(monitors: &OptionReleaseMonitors) {
    // SAFETY: token 来自对应 add...Monitor，只 remove 一次
    if let Some(monitor) = &monitors.global {
        unsafe { NSEvent::removeMonitor(monitor) };
    }
    if let Some(monitor) = &monitors.local {
        unsafe { NSEvent::removeMonitor(monitor) };
    }
}

// ── 文本输入行为（WKWebView 去 web 化）─────────────────────────────

/// 禁用 WKWebView 文本输入的系统级自动改写：智能引号 / 智能破折号 / 文本替换 /
/// 自动拼写改正。这些跟随系统「键盘 → 文本输入」全局偏好作用到 WebView 内的
/// input/textarea，会把命令、算式、密码中的 ASCII 标点改写成花式字符（字节级
/// 破坏输入，参考 stackoverflow.com/q/31455617）。app 域 defaults 优先于全局域，
/// 只影响本应用（持久化到本应用 plist，不动系统与其他 app）；须在首个 WKWebView
/// 创建前调用——WebContent 进程随 webview 启动时读取一次。与前端各输入控件显式
/// 声明的 `spellcheck/autocorrect` 属性构成双保险（属性管元素级，本函数管进程级）。
pub fn disable_automatic_text_rewrites() {
    use objc2_foundation::{NSString, NSUserDefaults};
    // NSUserDefaults 全 API 线程安全；键名均为系统常量字符串
    let defaults = NSUserDefaults::standardUserDefaults();
    for key in [
        "NSAutomaticQuoteSubstitutionEnabled",
        "NSAutomaticDashSubstitutionEnabled",
        "NSAutomaticTextReplacementEnabled",
        "NSAutomaticSpellingCorrectionEnabled",
    ] {
        defaults.setBool_forKey(false, &NSString::from_str(key));
    }
}
