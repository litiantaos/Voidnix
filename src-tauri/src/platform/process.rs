//! 进程原语（macOS，零业务语义）：pid → PSN，以及经 LaunchServices 打开路径 / URL
//! （`open` 派生统一入口，见 `open_command`）。
//! ProcessServices（HIServices，deprecated 但稳定，AltTab / yabai 同款）。
//!
//! 曾用 `GetProcessInformation.processType == 'XPC!'` 判 XPC 进程（SafariPlatformSupport.Helper
//! 这类扩展进程的 bundle id 与宿主同前缀，靠 bundle 猜不可靠），但该 API 对部分进程
//! （无 bundle 的守护进程等）在 `_CFGetFSRefFromURL` 内直接 SIGSEGV——release 启动即崩。
//! 已移除：XPC / 扩展进程全部是 `Prohibited` 或无 `NSRunningApplication`，进程准入已覆盖。

#![cfg(target_os = "macos")]

use std::process::Command;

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

/// 构造经 LaunchServices 打开路径 / URL 的 `open` 命令（绝对路径 + **清空环境**）。
///
/// 清空环境是必须的：`open` 会把自身环境原样合并进被启动应用的环境——实测
/// `env -i /usr/bin/open Foo.app` 时 LS 仍为应用补齐 HOME / PATH / SHELL / TMPDIR /
/// SSH_AUTH_SOCK 等 launchd 会话变量（与 Finder / Spotlight 启动完全一致），而
/// 调用方自带的变量会原样透传。Voidnix 常由 shell / agent 拉起（如 DeepSeek Harness
/// 的 shell 带 `ELECTRON_RUN_AS_NODE=1`），透传后 Electron 应用退化成 Node 进程：
/// 进程启动、无窗口、立即退出——ZCode / WorkBuddy「回车后无反应」的真正根因
/// （仅从 Spotlight / 启动台启动正常）。Rust 侧所有 `open` 派生都必须经此构造。
pub fn open_command() -> Command {
    let mut cmd = Command::new("/usr/bin/open");
    cmd.env_clear();
    cmd
}

/// 用 LaunchServices 打开路径 / URL，校验退出码；失败返回 `open` 的 code + stderr。
/// 同步等待子进程，须在阻塞上下文调用（命令层经 `spawn_blocking`）。
pub fn open_path(path: &str) -> Result<(), String> {
    let output = open_command()
        .arg(path)
        .output()
        .map_err(|e| format!("Failed to launch open: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stderr = stderr.trim();
    Err(if stderr.is_empty() {
        format!("open exited {code}")
    } else {
        format!("open exited {code}: {stderr}")
    })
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

    // 绝对路径：不依赖调用方 PATH（也防被改回 Command::new("open")——本文件在
    // check:open-commands 白名单内，裸 open 回归只能靠这条断言兜住）。
    #[test]
    fn open_command_uses_absolute_binary() {
        let cmd = open_command();
        assert_eq!(cmd.get_program(), std::ffi::OsStr::new("/usr/bin/open"));
    }
}
