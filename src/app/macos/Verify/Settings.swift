#if VERIFY
  import AppKit
  import Bindings
  import Launcher
  import ExtSettings
  import ExtZshAutosuggestions

  extension Verification {
    func verifySettings() throws {
      panel.verifyDropdown(check)
      let settings = work.settings
      let desktop = settings.system
      check(!desktop.live && desktop.home.path.hasPrefix(tmp.path + "/"), "系统服务位于私有临时目录")
      try desktop.home.privateDirectory()
      let rc = desktop.home.appendingPathComponent(".zshrc")
      let backup = rc.appendingPathExtension("voidnix-bak")
      let user = "export HELLO=1\n"
      try user.write(to: rc, atomically: true, encoding: .utf8)
      let terminal = work.installed.zshAutosuggestions!
      search("/zsh")
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !terminal.finishing }
      key(36)
      wait { !terminal.finishing }
      let original = try String(contentsOf: rc, encoding: .utf8)
      check(terminal.enabled && original.contains(terminal.startupCommand.body), "使用终端开关实际写入的加载项")
      key(53)
      wait { panel.ready }
      check(
        work.tools.contains { $0.id == "settings" && $0.order == 998 && $0.searchField == nil },
        "设置元数据及不可输入搜索栏")
      search("/settings")
      check(panel.titles.first == "设置", "可从工具列表打开设置")
      key(36)
      guard let list = panel.activePage?.body as? SettingsView else {
        check(false, "设置主视图")
        return
      }
      check(list.selection == "appearance", "外观默认选中")
      check(
        !panel.searchField.isEditable || !panel.searchField.isEnabled || panel.searchField.isHidden,
        "设置接管键盘")
      try snapshot("settings")
      let selectors = descendants(list).compactMap { $0 as? Button }.filter {
        $0.accessibilityRole() == .popUpButton
      }
      check(selectors.count >= 2, "外观和语言均可选择")
      let second = selectors[1]
      check(second.accessibilityPerformPress() && list.selection == "language", "打开语言菜单同步选中对应行")
      key(53)
      check(!panel.modal && list.selection == "language", "关闭菜单保留所在行")
      key(126)
      check(list.selection == "appearance", "键盘导航从菜单所在行继续")
      key(36)
      check(panel.modal, "外观下拉列表")
      try snapshot("settings-theme")
      key(126)
      key(36)
      check(settings.theme == 2 && panel.appearance?.name == .darkAqua, "向上环绕选择深色")
      try snapshot("settings-dark")
      key(36)
      key(125)
      key(36)
      check(settings.theme == 0 && !panel.modal, "恢复跟随系统")
      let index = work.files
      key(125)
      key(36)
      key(125)
      key(36)
      check(settings.english && Language.english && list.selection == "language", "中英文切换时焦点不丢")
      check(
        work.files === index
          && work.tools.contains { $0.id == "settings" && $0.name == "Settings" }, "更换入口名称复用文件索引")
      try snapshot("settings-en")
      key(36)
      key(126)
      key(36)
      check(!settings.english && !Language.english, "切回中文")
      key(125)
      key(36)
      check(panel.recordingShortcut && !panel.modal, "行内录制不弹窗")
      try snapshot("settings-record")
      key(53)
      check(!panel.recordingShortcut && list.selection == "app-shortcut", "取消录制后焦点归位")
      key(36)
      key(49, [.option, .control])
      check(
        panel.keys.label("home") == "⌃⌥Space" && !panel.recordingShortcut
          && !panel.keys.registered("home"), "录制主快捷键不触碰系统")
      key(36)
      key(49, .option)
      key(125)
      key(36)
      wait { desktop.startsAtLogin }
      check(list.selection == "autostart", "模拟登录项开启")
      key(36)
      wait { !desktop.startsAtLogin }
      check(!desktop.startsAtLogin, "模拟登录项关闭")
      key(125)
      key(36)
      check(!settings.menuVisible && list.selection == "menubar-icon", "菜单栏隐藏")
      key(36)
      check(settings.menuVisible, "菜单栏显示")
      key(125)
      let rounds = max(
        1, min(200, Int(ProcessInfo.processInfo.environment["VOIDNIX_PREF_ROUNDS"] ?? "1") ?? 1))
      var times = [Double]()
      for round in 1...rounds {
        try autoreleasepool {
          let t = now()
          key(36)
          check(panel.modal && list.isHidden, "引导接管整窗")
          if round == 1 { try snapshot("welcome") }
          key(124)
          check(panel.modal, "右键展开权限")
          if round == 1 {
            try snapshot("permissions")
            let buttons = descendants(view).compactMap { $0 as? Button }.filter {
              $0.label == "授权" && !$0.isHiddenOrHasHiddenAncestor && $0.isAccessibilityElement()
            }
            let labels = Set(buttons.compactMap { $0.accessibilityLabel() })
            check(
              [Privacy.accessibility, .files, .screen].allSatisfy {
                labels.contains("授权 " + $0.title)
              }, "三个权限按钮均能按名称识别")
          }
          key(123)
          check(panel.modal, "左键收起权限")
          key(36)
          key(36)
          check(
            settings.onboarded && !panel.modal && !list.isHidden
              && list.selection == "show-welcome", "连续回车回到原设置行")
          key(36)
          key(53)
          check(!panel.modal && !list.isHidden, "Esc 可在第一步退出")
          times.append(now() - t)
        }
        if round.isMultiple(of: 8) || round == rounds {
          settle(0.03)
          print(String(format: "第 %d 轮关闭引导 %.2f MiB，峰值 %.2f MiB", round, memory(), peakMemory()))
        }
      }
      if rounds > 1 { report("重建与双向切换引导", Array(times.dropFirst())) }
      let area = NSRect(x: -1920, y: 0, width: 1920, height: 1050)
      let target = NSRect(x: -960, y: 100, width: 700, height: 700)
      let placement = NSRect(
        origin: Panel.avoiding(target, in: area, size: Style.size), size: Style.size)
      check(area.contains(placement) && !target.intersects(placement), "负坐标屏幕上避让设置窗口")
      for kind in [Privacy.accessibility, .files, .screen] {
        let tip = kind.verifyTip(in: area, avoiding: target)
        check(area.contains(tip.frame) && !tip.frame.intersects(target), "权限提示避让系统设置")
        if #available(macOS 27.3, *) {
          check(
            tip.ignoresMouseEvents && !kind.settingsURL.absoluteString.contains("Privacy_AllFiles"),
            "新版权限引导不遮挡系统操作")
          let lines = tip.contentView!.subviews.compactMap { $0 as? NSTextField }
          check(
            lines.count == 2 && lines[0].stringValue.contains(kind.title)
              && lines[1].stringValue.contains(Bundle.main.bundleURL.lastPathComponent),
            "授权页与当前应用名称")
          if kind == .files {
            let steps = lines[1].stringValue
            check(
              steps.contains(localized("左侧", "sidebar")) && steps.contains(kind.title)
                && kind.settingsURL.absoluteString
                  == "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension",
              "系统设置保留子页时也能从侧边栏进入磁盘访问")
          }
          try snapshot("privacy-" + kind.rawValue, of: tip.contentView)
        }
      }
      key(125)
      key(36)
      check(panel.modal && settings.updates.busy, "先展示检查中状态")
      try snapshot("settings-checking")
      wait { !settings.updates.busy }
      check(settings.updates.availableVersion == nil && panel.modal, "低版本号不触发更新")
      try snapshot("settings-current")
      key(36)
      check(!panel.modal, "关闭检查结果")
      key(125)
      key(36)
      check(desktop.opened?.host == "voidnix.app", "官网指向正确")
      key(125)
      key(36)
      check(desktop.opened?.path == "/litiantaos/Voidnix", "仓库指向正确")
      key(125)
      key(36)
      check(panel.modal, "清理前需确认")
      try snapshot("settings-clean")
      key(53)
      check((try? String(contentsOf: rc, encoding: .utf8)) == original, "取消不改变副本")
      let profile = desktop.home.appendingPathComponent(".zprofile")
      let profileBackup = profile.appendingPathExtension("voidnix-bak")
      let edited = "# voidnix \(terminal.startupCommand.scope)\nexport KEEP=1"
      try edited.write(to: profile, atomically: true, encoding: .utf8)
      try user.write(to: profileBackup, atomically: true, encoding: .utf8)
      let notices = panel.noticeCount
      key(36)
      key(36)
      wait { !settings.finishing && panel.queuedNotices.isEmpty }
      let notice = panel.lastNotice?.subviews.compactMap { $0 as? NSTextField }.first?.stringValue
      check(
        !panel.modal && panel.noticeCount == notices + 1 && notice?.contains(".zprofile") == true
          && notice?.contains("缺失或已被修改") == true, "清理停止并提示异常文件和原因")
      try snapshot("settings-clean-failure", of: panel.lastNotice)
      for (url, expected) in [
        (rc, original), (profile, edited), (backup, user), (profileBackup, user),
      ] {
        check(
          (try? String(contentsOf: url, encoding: .utf8)) == expected, "保留 \(url.lastPathComponent)"
        )
      }
      try user.write(to: profile, atomically: true, encoding: .utf8)
      key(36)
      key(36)
      wait { panel.modal }
      check(
        [rc, profile].allSatisfy { (try? String(contentsOf: $0, encoding: .utf8)) == user },
        "修正异常后重新清理保留两处用户行")
      check(
        [backup, profileBackup].allSatisfy { !FileManager.default.fileExists(atPath: $0.path) },
        "清理成功后移除对应备份")
      key(36)
      key(125)
      check(list.selection == "quit-app", "11 个项目顺序")
      try snapshot("settings-end")
      settings.setEnglish(true)
      try snapshot("settings-end-en")
      settings.setEnglish(false)
      key(36)
      key(53)
      check(!desktop.terminated && !panel.modal, "取消退出")
      key(36)
      key(36)
      check(desktop.terminated, "确认退出仅通知隔离服务")
      key(53)
      wait { panel.ready }
      check(panel.currentTool == nil && panel.query == "/settings", "回到设置前的查询")
      settings.setTheme(2)
      waitForFinish(settings.finish())
      check(flushEdits(), "服务停止后保存最后一次主题变更")
      let again = try replayExtension(
        ExtSettings.Feature.self, at: tmp.appendingPathComponent("extensions/settings"))
      check(again.onboarded && again.theme == 2 && again.menuVisible, "重开保留主题与引导状态")
      waitForFinish(again.finish())
      try verifyPreferenceConflicts()
      print("设置验证通过", passed, "项")
    }

    private func verifyPreferenceConflicts() throws {
      let settings = work.settings
      let original = tmp.appendingPathComponent("extensions/settings/preferences.json")
      let dir = original.deletingLastPathComponent()
      let files = FileManager.default
      check(flushEdits(), "确认初始设置已写入")
      let names = try files.contentsOfDirectory(atPath: dir.path).sorted()
      let disk = Data(
        #"{"theme":0,"english":true,"external":true,"shortcuts":{"home":"Alt+N","notes":"Alt+Space"}}"#
          .utf8)
      let keys = panel.keys
      check(keys.enable("home", true) && keys.enable("notes", true), "模拟注册原快捷键")
      defer {
        keys.enable("home", false)
        keys.enable("notes", false)
      }
      panel.present("settings")
      defer { panel.dismiss() }
      try disk.write(to: original, options: .atomic)
      settings.setTheme(1)
      wait { panel.modal }
      try snapshot("preferences-conflict")
      key(53)
      check(!panel.modal && settings.theme == 1 && !settings.english, "取消保留内存偏好")
      check(!flushEdits() && (try? Data(contentsOf: original)) == disk, "退出重试保留外部偏好")
      settings.setTheme(0)
      wait { panel.modal }
      action("重新载入")
      wait { settings.english && settings.theme == 0 }
      check(
        Language.english && settings.menuVisible && panel.appearance?.name == .aqua,
        "重新载入应用原件和缺失字段默认值")
      check(
        keys.registered("home") && keys.registered("notes") && keys.conflicts.isEmpty
          && keys.label("home") == "⌥N" && keys.label("notes") == "⌥Space", "按原文件互换两个快捷键")
      check(flushEdits() && (try? Data(contentsOf: original)) == disk, "重新载入不回写偏好")
      try Data(#"{"theme":1,"english":false}"#.utf8).write(to: original, options: .atomic)
      settings.setTheme(2)
      wait { panel.modal }
      try snapshot("preferences-conflict-en-dark")
      action("Overwrite File")
      func storedTheme() -> Int? {
        guard let bytes = try? Data(contentsOf: original),
          let json = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any]
        else { return nil }
        return json["theme"] as? Int
      }
      wait { storedTheme() == 2 }
      let again = try replayExtension(ExtSettings.Feature.self, at: dir)
      check(flushEdits() && again.theme == 2 && again.english, "确认写回后重开读取当前设置")
      check(panel.open("calculator"), "切到其他工具")
      let notices = panel.noticeCount
      try disk.write(to: original, options: .atomic)
      settings.setEnglish(false)
      wait { panel.noticeCount > notices }
      check(!panel.modal && !flushEdits(), "后台偏好冲突不打断当前工具且保留退出保护")
      try Data("{".utf8).write(to: original, options: .atomic)
      check(
        !flushEdits(resolving: .reload) && !settings.english && !flushEdits(), "损坏的偏好不会取代未保存的修改")
      try disk.write(to: original, options: .atomic)
      check(flushEdits(resolving: .reload), "退出时选择重新载入")
      let after = try files.contentsOfDirectory(atPath: dir.path).sorted()
      check(
        flushEdits() && settings.english && settings.theme == 0 && names == after
          && (try? Data(contentsOf: original)) == disk, "退出确认仅重新载入原文件")

      let external = Data(#"{"theme":1,"english":false,"external":true}"#.utf8)
      try external.write(to: original, options: .atomic)
      panel.present("settings")
      wait { settings.theme == 1 && !Language.english }
      check(
        flushEdits() && !panel.modal && (try? Data(contentsOf: original)) == external,
        "再次进入设置时加载磁盘偏好，不回写默认值或丢失未知字段")
      let equal = Data(#"{ "external": true, "theme": 2, "english": false }"#.utf8)
      try equal.write(to: original, options: .atomic)
      let inode = try files.attributesOfItem(atPath: original.path)[.systemFileNumber] as? NSNumber
      settings.setTheme(2)
      let saved = flushEdits()
      let afterSave =
        try files.attributesOfItem(atPath: original.path)[.systemFileNumber] as? NSNumber
      check(
        saved && !panel.modal && inode != nil && inode == afterSave
          && (try? Data(contentsOf: original)) == equal,
        "相同偏好忽略键序和缺省字段，保留磁盘格式")
      try disk.write(to: original, options: .atomic)
      settings.setTheme(1)
      settings.setTheme(2)
      check(
        flushEdits() && settings.theme == 0 && settings.english
          && (try? Data(contentsOf: original)) == disk,
        "同一轮操作撤销本地修改时自动接收外部偏好")
    }
  }
#endif
