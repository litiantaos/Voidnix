use objc2_app_kit::{NSApplicationActivationOptions, NSWorkspace};

fn activate_app_by_pid(pid: i32) {
    if pid <= 0 {
        return;
    }
    let ws = NSWorkspace::sharedWorkspace();
    if let Some(target) = ws
        .runningApplications()
        .iter()
        .find(|a| a.processIdentifier() == pid)
    {
        #[allow(deprecated)]
        target.activateWithOptions(NSApplicationActivationOptions::ActivateIgnoringOtherApps);
    }
}

/// 把另一 app 的**指定窗口**切到前台（AltTab 同款序列）。公开 API 组合
/// （`NSRunningApplication.activate` + `kAXRaiseAction`）自 macOS 14 起不保证跨 app
/// 拿到 key，且无法指定目标窗口 / 跨 Space 切换，故：
///   1. 已最小化先经 AX 取消最小化（最小化窗口无法直接前置）
///   2. SkyLight `_SLPSSetFrontProcessWithOptions(psn, wid)` 前置进程 + 仅抬升该窗口
///      （跨 Space 自动切到所在 Space）+ 合成 key 事件使其成为 key window
///   3. AX `kAXRaiseAction` 在 app 自身窗口栈内置顶
///
/// 每步均为到目标进程 / WindowServer 的 IPC（AX 阻塞上限 = 全局 messaging timeout），
/// 应在非主线程调用。SLS 前置被拒时回退公开 API 激活整个 app。
pub fn focus_window(pid: i32, wid: u32) {
    if pid <= 0 || wid == 0 {
        return;
    }
    let element = crate::platform::ax::window_element(pid, wid);
    if let Some(el) = &element {
        el.unminimize();
    }
    let fronted = crate::platform::skylight::set_front_window(pid, wid);
    if let Some(el) = &element {
        el.raise();
    }
    if !fronted {
        activate_app_by_pid(pid);
    }
}
