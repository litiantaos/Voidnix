#if VERIFY
  import AppKit
  import Launcher
  import ExtWindowManager

  extension Verification {
    func verifyWindows() throws {
      let feature = work.installed.windowManager!
      let rounds = Int(ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_ROUNDS"] ?? "1") ?? 1
      check(panel.open("window-manager"), "打开窗口管理")
      try snapshot("window-manager")
      check(!feature.checkingOptions.0 && !feature.checkingOptions.1, "面板缺省关闭")
      key(36)
      check(feature.checkingOptions.0, "回车打开布局条")
      key(125)
      let editors = fields()
      check(editors.count == 2, "自定义尺寸两个输入框")
      key(36)
      if let editor = editors[0].currentEditor() { editor.string = "12" }
      key(48)
      if let editor = editors[1].currentEditor() { editor.string = "9000" }
      key(36)
      settle()
      check(feature.checkingOptions.2 == 200 && feature.checkingOptions.3 == 4096, "Tab 切换宽高，提交时钳位")
      key(125)
      key(36)
      check(feature.checkingOptions.1 && feature.tool.shortcut?.enabled() == true, "切换面板开关与快捷键联动")
      try snapshot("wm-enabled")
      key(36)
      check(!feature.checkingOptions.1 && feature.tool.shortcut?.enabled() == false, "关闭切换快捷键")
      key(53)
      wait { panel.ready }
      try snapshot("wm-home")
      try autoreleasepool {
        try feature.verifyWindows(
          rounds: rounds, check: check, wait: wait, settle: settle,
          send: { w, k, flags in self.key(k, flags, in: w) },
          snapshot: { name, v in try self.snapshot(name, of: v) },
          metric: { n in try self.snapshot(n) })
      }
      settle(0.35)
      try snapshot("wm-closed")
      if ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_REST"] == "1" {
        var last: Double = 0
        for second in [1.0, 3.0, 8.0, 15.0, 30.0, 60.0] {
          settle(second - last)
          last = second
          try snapshot("wm-rest-\(Int(last))")
          fflush(nil)
        }
      }
      print("窗口管理验证通过 \(passed) 项")
    }
  }
#endif
