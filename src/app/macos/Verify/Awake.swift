#if VERIFY
  import AppKit
  import Launcher
  import ExtAwake

  extension Verification {
    func verifyAwake() throws {
      let feature = work.installed.awake!
      let dir = tmp.appendingPathComponent("extensions/awake")
      let beat = dir.appendingPathComponent("awake.beat")
      let flag = dir.appendingPathComponent("awake.flag")
      let files = FileManager.default
      let section = work.menuSections.first { $0.order == 160 }!
      func perform(_ item: NSMenuItem) {
        precondition(item.target is MenuAction)
        precondition(NSApp.sendAction(item.action!, to: item.target, from: item))
        wait { !feature.finishing }
      }
      func press() {
        key(36)
        wait { !feature.finishing }
      }
      check(
        !work.settings.system.production && feature.isolated && !feature.watching, "预览不申请电源权限、不监控鼠标"
      )
      search("/awake")
      key(36)
      let list = panel.activePage?.body as! SettingsView
      check(
        list.selection == "awake" && !feature.enabled && section.build().isEmpty, "默认关闭，隐藏菜单和屏幕选项")
      try snapshot("awake")
      key(126)
      check(list.selection == "menubar", "关闭时只显示两项")
      key(126)
      try dir.privateDirectory()
      let other = dir.appendingPathComponent("untouched")
      try Data([17]).write(to: other)
      try files.createSymbolicLink(at: beat, withDestinationURL: other)
      press()
      check(
        !feature.enabled && !files.fileExists(atPath: flag.path)
          && (try? Data(contentsOf: other)) == Data([17]), "失败不启用也不触碰符号链接目标")
      try files.removeItem(at: beat)
      press()
      check(
        feature.enabled && feature.watching && files.fileExists(atPath: flag.path)
          && feature.isolated, "启用只在私有目录落标志")
      try snapshot("awake-on")
      key(125)
      press()
      check(feature.menuVisible && section.build().count == 3, "启用后菜单提供两组屏幕选项")
      key(125)
      press()
      check(panel.modal && list.selection == "screenOpen", "开盖策略的菜单")
      try snapshot("awake-open")
      key(125)
      press()
      check(feature.privacy && feature.isolated, "隐私屏仅属于当前会话")
      key(125)
      press()
      try snapshot("awake-close")
      key(126)
      press()
      check(!feature.dim && feature.privacy, "合盖改为睡眠保留开盖隐私屏")
      feature.hold(.leftMouseDown, .zero, 1)
      feature.hold(.leftMouseDragged, .zero, 2.999)
      check(feature.privacy && !feature.finishing, "不足两秒不退出")
      feature.hold(.leftMouseDragged, NSPoint(x: 4.01, y: 0), 3)
      check(feature.privacy && !feature.finishing, "移动超过四点不退出")
      feature.hold(.leftMouseUp, .zero, 3)
      feature.hold(.leftMouseDragged, .zero, 4)
      check(!feature.finishing, "释放鼠标取消长按")
      feature.hold(.leftMouseDown, .zero, 5)
      feature.hold(.leftMouseDragged, NSPoint(x: 0, y: 4), 7)
      wait { !feature.finishing }
      check(!feature.privacy && feature.enabled, "两秒及四点边界退出隐私屏，主开关不变")
      perform(section.build()[1].submenu!.items[1])
      check(
        feature.privacy && (section.build()[1].submenu?.items[1] as? MenuAction)?.checked == true,
        "菜单设置同步到面板")
      perform(section.build()[2].submenu!.items[1])
      check(
        feature.dim && (section.build()[2].submenu?.items[1] as? MenuAction)?.checked == true,
        "从菜单恢复零亮度")
      perform(section.build()[0])
      check(
        !feature.enabled && !feature.privacy && !feature.watching && section.build().count == 1,
        "解除时撤销隐私、心跳和两组子菜单")
      check(!files.fileExists(atPath: flag.path), "撤销时删除唤醒请求")
      let n = min(
        500, max(1, Int(ProcessInfo.processInfo.environment["VOIDNIX_AWAKE_ROUNDS"] ?? "") ?? 1))
      var timings = [Double]()
      for index in 1...n {
        autoreleasepool {
          let t = now()
          perform(section.build()[0])
          perform(section.build()[1].submenu!.items[1])
          precondition(feature.privacy && feature.isolated)
          perform(section.build()[0])
          precondition(!feature.watching && !feature.enabled)
          timings.append(now() - t)
        }
        if index % 25 == 0 {
          settle()
          print(String(format: "第 %d 轮关闭 %.2f MiB", index, memory()))
        }
      }
      report("菜单启用、隐私屏、关闭", timings)
      perform(section.build()[0])
      try files.removeItem(at: flag)
      for _ in 0..<5 {
        feature.heartbeat()
        wait { !feature.finishing }
      }
      check(!feature.enabled && !feature.watching, "连续五次心跳故障自动解除")
      perform(section.build()[0])
      perform(section.build()[1].submenu!.items[1])
      waitForFinish(feature.finish())
      wait { !feature.finishing }
      check(flushEdits(), "停止心跳后等待最后一次偏好保存")
      let config =
        try JSONSerialization.jsonObject(
          with: Data(contentsOf: dir.appendingPathComponent("config.json"))) as? [String: Any]
      check(!files.fileExists(atPath: flag.path) && !feature.watching, "退出前停止心跳并收回请求")
      check(
        config?["enabled"] as? Bool == true && config?["privacy"] == nil
          && config?["screenPolicy"] as? String == "dim", "只持久化主开关和屏幕偏好")
      print("保持唤醒通过", passed, "项")
    }
  }
#endif
