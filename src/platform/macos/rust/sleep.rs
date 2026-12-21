use std::process::{Command, Stdio};

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicU32, Ordering as AtomicOrdering};
use std::sync::OnceLock;

mod cg {
    //! CoreGraphics 显示列表共享 extern（has_external_display 与 builtin_display_id 共用，
    //! 消除重复声明）。
    pub type CGDirectDisplayID = u32;
    pub const K_CG_ERROR_SUCCESS: i32 = 0;

    extern "C" {
        pub fn CGGetOnlineDisplayList(
            max_displays: u32,
            online_displays: *mut CGDirectDisplayID,
            display_count: *mut u32,
        ) -> i32;
        pub fn CGGetActiveDisplayList(
            max_displays: u32,
            active_displays: *mut CGDirectDisplayID,
            display_count: *mut u32,
        ) -> i32;
        pub fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> u32;
    }
}

mod iokit {
    //! IOPMAssertion extern（显示空闲睡眠豁免）。与 IORegistry 一样是 C ABI 原语，
    //! 无需引入完整 objc2-io-kit 依赖。
    use core_foundation::string::CFStringRef;

    pub type IOReturn = i32;
    pub type IOPMAssertionID = u32;
    /// `kIOPMAssertionLevelOn`
    pub const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;

    extern "C" {
        pub fn IOPMAssertionCreateWithName(
            assertion_type: CFStringRef,
            assertion_level: u32,
            assertion_name: CFStringRef,
            assertion_id: *mut IOPMAssertionID,
        ) -> IOReturn;
        pub fn IOPMAssertionRelease(assertion_id: IOPMAssertionID) -> IOReturn;
    }
}

/// 合盖状态（IORegistry `IOPMrootDomain` 的 `AppleClamshellState`，无公开
/// API 的事实标准读法）。`None` = 读取失败或无盖机型（Mac mini/Studio）。
/// 该属性偶发返回失败，消费方须以闭锁防抖（None 不翻转既有判定）。
pub fn lid_is_closed() -> Option<bool> {
    type MachPort = u32;
    type IoObject = u32;
    type KernReturn = i32;
    const K_IO_MAIN_PORT_DEFAULT: MachPort = 0;
    extern "C" {
        fn IOServiceGetMatchingService(main_port: MachPort, matching: *mut c_void) -> IoObject;
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IORegistryEntryCreateCFProperty(
            entry: IoObject,
            key: CFStringRef,
            allocator: *const c_void,
            options: u32,
        ) -> *const c_void;
        fn IOObjectRelease(object: IoObject) -> KernReturn;
    }
    // SAFETY: IOKit C API 惯例调用——IOServiceMatching 返回的 matching dict
    // 由 IOServiceGetMatchingService 消耗无需释放；属性返回 Create 规则
    // CFBoolean，wrap 接管所有权（drop 自动 CFRelease）；entry 由
    // IOObjectRelease 释放
    unsafe {
        let name = c"IOPMrootDomain".as_ptr();
        let service = IOServiceGetMatchingService(K_IO_MAIN_PORT_DEFAULT, IOServiceMatching(name));
        if service == 0 {
            return None;
        }
        let key = CFString::new("AppleClamshellState");
        let prop = IORegistryEntryCreateCFProperty(
            service,
            key.as_concrete_TypeRef(),
            std::ptr::null(),
            0,
        );
        IOObjectRelease(service);
        if prop.is_null() {
            return None;
        }
        let closed = bool::from(CFBoolean::wrap_under_create_rule(prop.cast()));
        Some(closed)
    }
}

/// 是否接有外接显示器（CoreGraphics 活动显示列表中存在非内置屏）。
/// 合盖 + 外接 = clamshell 正常用法，外接屏应保持点亮。
pub fn has_external_display() -> bool {
    // SAFETY: CoreGraphics C API，缓冲区按容量传入并由调用方栈持有；
    // 超过 8 块屏的机器截断前 8 块判定（外接判定不受影响）
    unsafe {
        let mut ids = [0u32; 8];
        let mut count: u32 = 0;
        if cg::CGGetActiveDisplayList(8, ids.as_mut_ptr(), &mut count) != cg::K_CG_ERROR_SUCCESS {
            return false;
        }
        (0..count as usize).any(|i| cg::CGDisplayIsBuiltin(ids[i]) == 0)
    }
}

/// 内置面板的 display id：优先 online 列表（合盖后系统可能仍保持 online），
/// 退 active 列表，再退进程内缓存——合盖后两个 CG 列表都会摘掉内置屏
/// （Keepresso 实测），无缓存则合盖期 get/set 无目标。
fn builtin_display_id() -> Option<u32> {
    static LAST_BUILTIN: AtomicU32 = AtomicU32::new(0);
    // SAFETY: CG C API，栈缓冲；两个列表 API 签名一致由 fn 指针复用
    unsafe fn first_builtin(
        list: unsafe extern "C" fn(u32, *mut u32, *mut u32) -> i32,
    ) -> Option<u32> {
        let mut ids = [0u32; 8];
        let mut count: u32 = 0;
        if list(8, ids.as_mut_ptr(), &mut count) != cg::K_CG_ERROR_SUCCESS {
            return None;
        }
        (0..count as usize)
            .map(|i| ids[i])
            .find(|id| cg::CGDisplayIsBuiltin(*id) != 0)
    }
    let live = unsafe {
        first_builtin(cg::CGGetOnlineDisplayList)
            .or_else(|| first_builtin(cg::CGGetActiveDisplayList))
    };
    match live {
        Some(id) => {
            LAST_BUILTIN.store(id, AtomicOrdering::Relaxed);
            Some(id)
        }
        None => match LAST_BUILTIN.load(AtomicOrdering::Relaxed) {
            0 => None,
            cached => Some(cached),
        },
    }
}

/// DisplayServices 私有 framework 符号（dlopen 一次按需 dlsym）。
/// 该通道为 Keepresso 生产验证的同款实现（`KPBrightness.m`）。
/// 返回裸符号地址，判空调用方负责。
fn display_services_symbol(name: &std::ffi::CStr) -> *mut c_void {
    static HANDLE: OnceLock<usize> = OnceLock::new();
    extern "C" {
        fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    let handle = *HANDLE.get_or_init(|| {
        // SAFETY: dlopen 对已加载 framework 返回同句柄（引用计数），
        // RTLD_LAZY=1 延迟绑定；句柄以 usize 存入 OnceLock（裸指针非 Sync）
        unsafe {
            dlopen(
                c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices"
                    .as_ptr(),
                1,
            ) as usize
        }
    }) as *mut c_void;
    if handle.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: handle 来自 dlopen 成功返回
    unsafe { dlsym(handle, name.as_ptr()) }
}

/// 内置面板用户亮度（0..1），经 DisplayServices 私有 framework 读写。
/// 通道选择依据（均实测于本机新背光架构）：IORegistry 直写
/// `AppleARMBacklight.brightness`（无论 32/64 位 CFNumber）与
/// `CoreDisplay_Display_SetUserBrightness` 均只改报告值、不驱动实际背光；
/// DisplayServices 为 Keepresso 生产验证通道。读回值在新架构下同样是
/// 服务层报告，写入有效性以物理观察为准（tick 诊断日志带写入返回值）。
/// 符号缺失或无内置屏返回 None，消费方据此退化到显示睡眠策略。
pub fn builtin_brightness() -> Option<f32> {
    type GetFn = unsafe extern "C" fn(u32, *mut f32) -> i32;
    let sym = display_services_symbol(c"DisplayServicesGetBrightness");
    if sym.is_null() {
        return None;
    }
    // SAFETY: 符号非空，按 DisplayServicesGetBrightness 的真实签名转译
    let get: GetFn = unsafe { std::mem::transmute(sym) };
    let id = builtin_display_id()?;
    let mut level = 0f32;
    // SAFETY: get 为已解析符号，id 来自 CG 列表/缓存
    (unsafe { get(id, &mut level) } == 0).then_some(level)
}

/// 设置内置面板用户亮度（0..1，clamp）。返回写入是否被服务接受。
pub fn set_builtin_brightness(value: f32) -> bool {
    type SetFn = unsafe extern "C" fn(u32, f32) -> i32;
    let sym = display_services_symbol(c"DisplayServicesSetBrightness");
    if sym.is_null() {
        return false;
    }
    // SAFETY: 符号非空，按 DisplayServicesSetBrightness 的真实签名转译
    let set: SetFn = unsafe { std::mem::transmute(sym) };
    let Some(id) = builtin_display_id() else {
        return false;
    };
    // SAFETY: set 为已解析符号，float 按值传参
    unsafe { set(id, value.clamp(0.0, 1.0)) == 0 }
}

/// 立即熄灭所有显示器（`pmset displaysleepnow`，无需 root）。对已灭屏为
/// 幂等无操作，不关心退出结果，但必须同步等退出回收——std Child 被 drop
/// 不回收，父进程存活期间退出的子进程恒为僵尸（补熄循环曾每 5s 漏一个，
/// 整夜累积数千个耗尽用户进程配额）。异步上下文消费走 spawn_blocking。
pub fn sleep_displays_now() {
    let _ = Command::new("/usr/bin/pmset")
        .arg("displaysleepnow")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// 显示空闲睡眠豁免（IOPMAssertion `PreventUserIdleDisplaySleep`）。
///
/// `pmset disablesleep` 只挡系统睡眠；系统 `displaysleep` 定时器（本机 30min）
/// 与第三方远控（实测 UU）自身的 30 分钟 `UserIsActive` 超时仍会关掉显示子系统
/// ——屏幕捕获流随之冻结，远控端表现为「掉线 → 过一会儿重连又在线」。零亮度下
/// 背光已归零，显示系统保持活跃不增加可见功耗，但必须显式断言才能压住 idle
/// display sleep（`IOPMAssertionDeclareUserActivity` 会真的点亮屏幕，不适用）。
/// 进程退出即自动失效，无落盘恢复债务。
pub struct DisplaySleepHold {
    id: u32,
}

impl DisplaySleepHold {
    /// 获取断言；失败返回 None（消费方按无豁免降级，下个巡检周期重试）。
    pub fn acquire() -> Option<Self> {
        let assertion_type = CFString::new("PreventUserIdleDisplaySleep");
        let name = CFString::new("Voidnix awake dim");
        let mut id: iokit::IOPMAssertionID = 0;
        // SAFETY: 两个 CFString 生命周期覆盖调用；id 出参由系统写入
        let ret = unsafe {
            iokit::IOPMAssertionCreateWithName(
                assertion_type.as_concrete_TypeRef(),
                iokit::K_IOPM_ASSERTION_LEVEL_ON,
                name.as_concrete_TypeRef(),
                &mut id,
            )
        };
        if ret == 0 {
            Some(Self { id })
        } else {
            None
        }
    }
}

impl Drop for DisplaySleepHold {
    fn drop(&mut self) {
        // SAFETY: id 来自成功的 Create，只释放一次
        let _ = unsafe { iokit::IOPMAssertionRelease(self.id) };
    }
}

/// 进程活动持有（`NSProcessInfo beginActivity`）：持有期间豁免本进程的
/// App Nap / timer 合并——app 心跳依赖 2s 定时器，合盖无交互的隐藏 LSUIElement
/// 正是 App Nap 的完整触发画像（定时器被拖延 >GRACE 即丢持有）。选
/// `UserInitiatedAllowingIdleSleep`：不加冗余的闲置睡眠断言（睡眠杠杆由
/// daemon 的 disablesleep 独占），仅保本进程调度不被节流。
pub struct ActivityHold {
    handle:
        objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>>,
}

// SAFETY: 句柄是不透明 token，仅回传给 endActivity（Apple 文档允许跨线程），
// 不触发任何 Objective-C 消息传递
unsafe impl Send for ActivityHold {}

/// 开始进程活动持有。符号/运行时异常返回 None，消费方按无豁免降级
/// （心跳照常，仅失去 App Nap 保护）。
pub fn begin_activity_hold() -> Option<ActivityHold> {
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
    let info = NSProcessInfo::processInfo();
    let reason = NSString::from_str("voidnix-awake-heartbeat");
    let handle = info.beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &reason,
    );
    Some(ActivityHold { handle })
}

impl ActivityHold {
    /// 结束持有（drop 不自动结束，必须显式 endActivity）
    pub fn end(self) {
        use objc2_foundation::NSProcessInfo;
        // SAFETY: handle 来自 beginActivityWithOptions:reason: 的原样返回
        unsafe { NSProcessInfo::processInfo().endActivity(&self.handle) };
    }
}

/// 电池供电状态摘要（`pmset -g batt`）。护栏的只读输入。
pub struct BatteryStatus {
    pub percent: u32,
    /// 正在用电池供电（放电中；插电充电/充满均为 false）
    pub on_battery: bool,
}

/// 读取当前电池状态。`None` = 读取失败（无电池的台式机、pmset 异常），
/// 消费方据此保持现状不动作（读不到电量不误杀持有中的任务）。
pub fn read_battery_status() -> Option<BatteryStatus> {
    let output = Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_battery(&String::from_utf8_lossy(&output.stdout))
}

/// 解析 `pmset -g batt` 输出：
/// `Now drawing from 'Battery Power'` 行 = 放电中（插电时为 'AC Power'）；
/// 百分比取首个 `%` 前的连续数字（多电池取第一块，放电判定不受影响）。
fn parse_battery(text: &str) -> Option<BatteryStatus> {
    let on_battery = text
        .lines()
        .any(|l| l.contains("Now drawing from 'Battery Power'"));
    let percent_line = text.lines().find(|l| l.contains('%'))?;
    let idx = percent_line.find('%')?;
    let digits: String = percent_line[..idx]
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let percent = digits.parse().ok()?;
    Some(BatteryStatus {
        percent,
        on_battery,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_parse_covers_power_states() {
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t100%; charged; 0:00 remaining present: true\n";
        let b = parse_battery(ac).unwrap();
        assert_eq!((b.percent, b.on_battery), (100, false));

        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1)\t42%; discharging; 2:11 remaining present: true\n";
        let b = parse_battery(batt).unwrap();
        assert_eq!((b.percent, b.on_battery), (42, true));

        // 插电充电中：AC 供电源，百分比低也不算放电
        let charging = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1)\t5%; charging; 0:45 remaining present: true\n";
        let b = parse_battery(charging).unwrap();
        assert_eq!((b.percent, b.on_battery), (5, false));

        // 无百分比行（异常输出）→ None，消费方保持现状
        assert!(parse_battery("Now drawing from 'Battery Power'\n").is_none());
        assert!(parse_battery("").is_none());
    }
}
