//! 进程原语（macOS，零业务语义）：pid → PSN。
//! ProcessServices（HIServices，deprecated 但稳定，AltTab / yabai 同款）。
//!
//! 曾用 `GetProcessInformation.processType == 'XPC!'` 判 XPC 进程（SafariPlatformSupport.Helper
//! 这类扩展进程的 bundle id 与宿主同前缀，靠 bundle 猜不可靠），但该 API 对部分进程
//! （无 bundle 的守护进程等）在 `_CFGetFSRefFromURL` 内直接 SIGSEGV——release 启动即崩。
//! 已移除：XPC / 扩展进程全部是 `Prohibited` 或无 `NSRunningApplication`，进程准入已覆盖。

#![cfg(target_os = "macos")]

/// `ProcessSerialNumber`（C 布局 {high, low}，与 HIServices/Processes.h 一致）。
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessSerialNumber {
    pub high: u32,
    pub low: u32,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    /// pid → PSN（进程不存在返回非 0）。
    pub fn GetProcessForPID(pid: i32, psn: *mut ProcessSerialNumber) -> i32;
}

/// pid → PSN。
pub fn psn_for_pid(pid: i32) -> Option<ProcessSerialNumber> {
    let mut psn = ProcessSerialNumber { high: 0, low: 0 };
    // SAFETY: ProcessServices 公开（deprecated）API，psn 为合法出参
    (unsafe { GetProcessForPID(pid, &mut psn) } == 0).then_some(psn)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 不存在的 pid 返回 procNotFound（测试二进制是未注册 Process Manager 的裸 CLI
    // 进程，无法以自身为成功样本）
    #[test]
    fn unknown_pid_has_no_psn() {
        assert!(psn_for_pid(i32::MAX).is_none());
    }
}
