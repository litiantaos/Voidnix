#if VERIFY
  import AppKit
  import Bindings
  import ExtSettings
  import Launcher

  /// 从真实更新器启动。独立标识、私有数据和专用剪贴板，不注册系统监听。
  @MainActor func verifyRelaunch() throws {
    let folder = Bundle.main.bundleURL.deletingLastPathComponent()
    guard Bundle.main.bundleIdentifier == Upgrade.identifier,
      folder.deletingLastPathComponent().lastPathComponent.hasPrefix("native-update-trial-"),
      let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString")
        as? String
    else { throw CocoaError(.fileReadNoPermission) }

    let root = folder.appendingPathComponent("state", isDirectory: true)
    guard let lock = try InstanceLock(root) else { throw CocoaError(.fileLocking) }
    defer { withExtendedLifetime(lock) {} }
    try App.checkData(root, initialize: true)
    let board = NSPasteboard.withUniqueName()
    defer { board.releaseGlobally() }
    let workspace = try Workspace(root: root, board: board, live: false)
    defer { workspace.finish() }
    let panel = workspace.panel
    panel.present()
    panel.replaceQuery("2+3*4")
    let until = Date(timeIntervalSinceNow: 4)
    while !panel.ready, until.timeIntervalSinceNow > 0 {
      RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
    }
    guard workspace.installed.all.count == 26, panel.ready, panel.selectedTitle == "= 14"
    else { throw CocoaError(.executableLoad) }
    Upgrade.ready()
    // 等更新器完成启动后的存活检查再退出。
    RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.5))
    try Data(version.utf8).write(
      to: folder.appendingPathComponent("started"), options: .withoutOverwriting)
  }

  extension Verification {
    func verifyPackage() throws {
      guard ProcessInfo.processInfo.environment["VOIDNIX_TEST_UPDATE_PUB"] != nil else {
        throw CocoaError(.fileReadNoPermission)
      }
      let folder = try tmp.appendingPathComponent("staged").privateDirectory()
      var result: Bool?
      Task {
        do {
          guard let release = try await checkNativeRelease(current: "0.0.0") else {
            throw CocoaError(.fileReadCorruptFile)
          }
          let job = release.download(directory: folder.path)
          while let step = await job.next() {
            if step.state == .running { continue }
            guard let file = step.outputs.first, step.state == .completed else {
              throw CocoaError(.fileReadCorruptFile)
            }
            try await release.unpack(package: file, directory: folder.path)
            let expected = output.appendingPathComponent("Voidnix.app")
            let actual = folder.appendingPathComponent("Voidnix.app")
            guard FileManager.default.contentsEqual(atPath: expected.path, andPath: actual.path)
            else { throw CocoaError(.fileReadCorruptFile) }
            result = true
            return
          }
        } catch { print(error.localizedDescription) }
        result = false
      }
      let end = now() + 120000
      while result == nil && now() < end {
        RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.005))
      }
      check(result == true, "分发清单、流式验签、安装前复验和全部应用文件读回一致")
    }
    func verifyUpdate() throws {
      let env = ProcessInfo.processInfo.environment
      guard let test = env["VOIDNIX_UPDATE_CASE"], let path = env["VOIDNIX_TRIAL_APP"],
        env["VOIDNIX_TEST_UPDATE_PUB"] != nil
      else { throw CocoaError(.fileNoSuchFile) }
      let current = URL(fileURLWithPath: path, isDirectory: true)
      let updates = work.settings.updates
      let long = test.hasPrefix("long")
      Language.english = test == "long-en"
      var plan: Upgrade?
      updates.install = { file, release in
        if test == "late" { try Data("changed".utf8).write(to: file) }
        plan = try await Upgrade.prepare(current: current, release: release, package: file)
      }
      updates.show(panel)
      check(panel.modal && updates.busy && updates.dialogHeight == 146, "打开检查浮层")
      key(36)
      check(!panel.modal, "检查中确认只关闭浮层")
      wait { !updates.busy }
      updates.poll()
      check(!updates.busy, "再次唤起遵守六小时冷却")
      if ["oversized", "origin", "offline"].contains(test) {
        check(updates.lastError != nil && panel.trailingAction == nil, "错误清单不提供更新入口")
        updates.show(panel)
        wait { !updates.busy }
        try snapshot("update-" + test)
        key(53)
        return
      }
      guard let version = updates.availableVersion else {
        check(false, "读取更新版本 " + (updates.lastError ?? ""))
        return
      }
      check(panel.trailingAction != nil && !panel.modal, "后台完成检查后显示角标")
      let menu = work.makeMenu()
      menu.menuNeedsUpdate(menu.menu)
      check(menu.menu.item(at: 1)?.title == localized("更新到版本 ", "Update to ") + version, "菜单显示目标版本")
      check(panel.open("notes"), "在记事本中验证附加控件布局")
      try snapshot("update-badge")
      panel.trailingAction?.click?()
      check(panel.modal, "点击更新角标")
      if long {
        let fields = descendants(view).compactMap { $0 as? NSTextField }.filter {
          $0.stringValue == "v" + version
        }
        check(
          fields.count == 1
            && fields.allSatisfy { $0.bounds.width >= $0.attributedStringValue.size().width + 4 },
          "长版本号不截断")
        try snapshot("update-" + test)
        key(53)
        return
      }
      try snapshot("update-available")
      check(updates.dialogHeight == 185, "更新摘要四行以内自然换行，卡片高 185")
      key(36)
      check(updates.busy, "首次确认开始下载")
      key(53)
      wait { !updates.busy }
      check(!panel.modal && plan == nil, "关闭浮层后继续下载但不安装")
      updates.show(panel)
      if test == "tampered" {
        check(!updates.downloaded && updates.lastError != nil, "下载签名不匹配无法进入安装")
        try snapshot("update-rejected")
      } else {
        check(updates.downloaded && updates.lastError == nil, "下载通过签名校验后等待确认")
        try snapshot("update-downloaded")
        check(updates.dialogHeight == 223, "显示完整体积和百分比，卡片高 223")
        key(36)
        wait { plan != nil || !updates.busy }
        if ["normal", "crash", "pending", "replace"].contains(test) {
          guard let plan else {
            check(false, "签名与版本通过 " + (updates.lastError ?? ""))
            return
          }
          check(true, "再次确认后才解包并核对应用身份")
          if test == "replace" {
            try Data("changed".utf8).write(
              to: plan.next.appendingPathComponent("Contents/Info.plist"))
          }
          try plan.relaunch()
        } else {
          check(plan == nil && updates.lastError != nil, "拒绝安装 " + test)
          try snapshot("update-" + test)
        }
      }
      print("更新验证通过 \(passed) 项")
    }
  }
#endif
