//! macOS 进程原语。外部工具用 `command`，经 LaunchServices 打开路径或 URL 用 `open_command`。
//! ProcessServices（HIServices，deprecated 但稳定，AltTab / yabai 同款）。
//!
//! 曾用 `GetProcessInformation.processType == 'XPC!'` 判 XPC 进程（SafariPlatformSupport.Helper
//! 这类扩展进程的 bundle id 与宿主同前缀，靠 bundle 猜不可靠），但该 API 对部分进程
//! （无 bundle 的守护进程等）在 `_CFGetFSRefFromURL` 内直接 SIGSEGV——release 启动即崩。
//! 已移除：XPC / 扩展进程全部是 `Prohibited` 或无 `NSRunningApplication`，进程准入已覆盖。

#![cfg(target_os = "macos")]

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SYSTEM_PATH: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

/// 只查调用方提供的绝对目录，不让空路径或相对路径指向工作目录。
pub fn find_executable(name: &str, dirs: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    dirs.filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| is_executable(path))
}

pub fn is_executable(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// 只读取点名的变量，不枚举或改写宿主环境。
pub fn inherited(names: &'static [&'static str]) -> impl Iterator<Item = (&'static str, OsString)> {
    names
        .iter()
        .filter_map(|&key| std::env::var_os(key).map(|value| (key, value)))
}

fn tool_variables() -> impl Iterator<Item = (&'static str, OsString)> {
    inherited(&[
        "HOME",
        "USER",
        "LOGNAME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
        "LC_MESSAGES",
        "__CF_USER_TEXT_ENCODING",
    ])
    .chain([("PATH", SYSTEM_PATH.into())])
}

/// Swift 的 Process 只接受字符串环境。Rust 命令直接使用原始系统值。
#[uniffi::export]
pub fn tool_environment() -> std::collections::HashMap<String, String> {
    tool_variables()
        .filter_map(|(name, value)| Some((name.into(), value.into_string().ok()?)))
        .collect()
}

/// 程序路径由调用方预先确定。子命令只从系统目录查找，工具特有选项由调用方补充。
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.env_clear().envs(tool_variables());
    cmd
}

pub fn ps() -> Command {
    command("/bin/ps")
}

pub fn osascript() -> Command {
    command("/usr/bin/osascript")
}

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

#[cfg(test)]
mod tests {
    use super::*;

    // 不存在的 pid 返回 procNotFound（测试二进制是未注册 Process Manager 的裸 CLI
    // 进程，无法以自身为成功样本）
    #[test]
    fn unknown_pid_has_no_psn() {
        assert!(psn_for_pid(i32::MAX).is_none());
    }

    // 使用绝对路径，避免受调用环境的 PATH 影响。
    #[test]
    fn open_command_uses_absolute_binary() {
        let cmd = open_command();
        assert_eq!(cmd.get_program(), std::ffi::OsStr::new("/usr/bin/open"));
    }
}
