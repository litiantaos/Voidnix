import AppKit
import Launcher

@main @MainActor
final class App: NSObject, NSApplicationDelegate {
  private var lock: InstanceLock?
  private var workspace: Workspace!
  private var panel: Panel { workspace.panel }
  private var item: NSStatusItem!
  private var commands: [Shortcut] { workspace.shortcuts }
  private var menu: StatusMenu!
  private var upgrade: Upgrade?
  private var quitting = false
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    guard let workspace else { return .terminateNow }
    guard !quitting else { return .terminateLater }
    quitting = true
    Task {
      guard await flush(canCancel: true) else {
        if let upgrade {
          upgrade.cancel()
          self.upgrade = nil
          workspace.settings.updates.cancelInstall()
        }
        quitting = false
        sender.reply(toApplicationShouldTerminate: false)
        return
      }
      workspace.finish()
      while workspace.finishing { try? await Task.sleep(for: .milliseconds(40)) }
      // 录制和对话等服务收尾也可能产生最后一次配置变更。
      let saved = await flush(canCancel: false)
      if !saved { upgrade?.cancel() }
      if saved, let upgrade {
        do { try upgrade.relaunch() } catch {
          upgrade.cancel()
          NSAlert(error: error).runModal()
        }
      }
      sender.reply(toApplicationShouldTerminate: true)
    }
    return .terminateLater
  }
  private func flush(canCancel: Bool) async -> Bool {
    while true {
      do {
        try await PendingEdits.flush()
        return true
      } catch {
        let alert = NSAlert()
        alert.alertStyle = .critical
        alert.messageText = localized("有更改未保存", "Unsaved changes")
        alert.informativeText = error.localizedDescription
        alert.addButton(withTitle: localized("重试", "Retry"))
        let button = alert.addButton(
          withTitle: canCancel ? localized("取消退出", "Cancel Quit") : localized("仍然退出", "Quit Anyway")
        )
        button.hasDestructiveAction = !canCancel
        if alert.runModal() != .alertFirstButtonReturn { return false }
      }
    }
  }
  private var monitoring = false
  static func main() throws {
    #if VERIFY
      if CommandLine.arguments.count == 3 && CommandLine.arguments[1] == "test-instance" {
        let test = try InstanceLock(URL(fileURLWithPath: CommandLine.arguments[2]))
        exit(test == nil ? 73 : 0)
      }
    #endif
    let app = NSApplication.shared
    #if VERIFY
      app.setActivationPolicy(
        ReplaySurface.enabled
          || CommandLine.arguments.contains(where: { ["test-window", "test-notes"].contains($0) })
          || (CommandLine.arguments.contains("test-windows")
            && ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_SURFACE"] == "1")
          || (CommandLine.arguments.contains("test-screenshot")
            && ProcessInfo.processInfo.environment["VOIDNIX_SHOT_SURFACE"] == "1")
          ? .accessory : .prohibited)
      app.finishLaunching()
      try verify()
    #else
      app.setActivationPolicy(.accessory)
      let delegate = App()
      app.delegate = delegate
      withExtendedLifetime(delegate) { app.run() }
    #endif
  }
  /// 部署只读校验。首次启动持有实例锁后才能在空目录创建格式标记。
  static func checkData(_ root: URL, initialize: Bool = false) throws {
    func entry(_ url: URL) throws -> stat? {
      var info = stat()
      if lstat(url.path, &info) == 0 { return info }
      guard errno == ENOENT else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
      return nil
    }
    guard let rootInfo = try entry(root), rootInfo.st_mode & S_IFMT == S_IFDIR,
      rootInfo.st_uid == geteuid()
    else { throw LaunchError.dataFormat }
    let directory = try entry(root.appendingPathComponent("extensions"))
    guard try entry(root.appendingPathComponent("config")) == nil else {
      throw LaunchError.dataFormat
    }
    if let directory, directory.st_mode & S_IFMT != S_IFDIR { throw LaunchError.dataFormat }
    let marker = root.appendingPathComponent(".native-data")
    let expected = Data("1\n".utf8)
    if let info = try entry(marker) {
      guard info.st_mode & S_IFMT == S_IFREG, info.st_uid == geteuid(), info.st_nlink == 1,
        info.st_size == expected.count,
        try Data(contentsOf: marker) == expected
      else { throw LaunchError.dataFormat }
    } else {
      guard initialize, directory == nil else { throw LaunchError.dataFormat }
      try expected.write(to: marker, options: .withoutOverwriting)
    }
  }
  func applicationDidFinishLaunching(_ notification: Notification) {
    guard Bundle.main.bundleIdentifier == Desktop.identifier else {
      NSApp.terminate(nil)
      return
    }
    #if VOIDNIX_RELEASE
      guard Upgrade.signedHost() else {
        NSApp.terminate(nil)
        return
      }
    #endif
    let id = Desktop.identifier
    let root = URL.applicationSupportDirectory.appendingPathComponent(id, isDirectory: true)
    let name = Notification.Name(id + ".reopen")
    let center = DistributedNotificationCenter.default()
    do {
      guard let lock = try InstanceLock(root) else {
        center.postNotificationName(name, object: nil, userInfo: nil, deliverImmediately: true)
        NSApp.terminate(nil)
        return
      }
      self.lock = lock
      if Desktop.release {
        try Self.checkData(root, initialize: true)
      }
      workspace = try Workspace(root: root, board: .general, live: true)
      center.addObserver(self, selector: #selector(reopen), name: name, object: nil)
    } catch {
      if getenv("VOIDNIX_LAUNCH_ACK") == nil { NSAlert(error: error).runModal() }
      NSApp.terminate(nil)
      return
    }
    item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    let icon = NSImage(named: "bar_icon")
    icon?.size = NSSize(width: 18, height: 18)
    icon?.isTemplate = true
    item.button?.image = icon
    item.button?.imagePosition = .imageLeading
    item.button?.toolTip =
      workspace.settings.system.production
      ? "Voidnix" : localized("Voidnix · 独立预览", "Voidnix · Preview")
    menu = workspace.makeMenu { [weak self] in self?.previewControls() ?? [] }
    item.menu = menu.menu
    workspace.onPreferences = { [weak self] in self?.applyPreferences() }
    applyPreferences()
    if workspace.settings.system.production {
      monitoring = true
      workspace.clipboard.monitor(true)
      let updates = workspace.settings.updates
      updates.install = { [weak self] url, release in
        guard let self, !quitting else { throw CancellationError() }
        let stage = try await Upgrade.prepare(
          current: Bundle.main.bundleURL, release: release, package: url)
        guard !quitting else {
          stage.cancel()
          throw CancellationError()
        }
        upgrade = stage
        NSApp.terminate(nil)
      }
      let previous = panel.onShow
      panel.onShow = { [weak updates] in
        previous?()
        updates?.poll()
      }
      updates.start()
    }
    if workspace.begin() { panel.present() }
    Upgrade.ready()
  }
  @objc private func reopen(_ notice: Notification) {
    workspace?.panel.present(workspace?.panel.currentTool)
  }
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    workspace?.panel.present(workspace?.panel.currentTool)
    return true
  }
  func applicationWillTerminate(_ notification: Notification) { workspace?.finish() }
  private func applyPreferences() {
    let index = workspace.settings.theme
    item.isVisible = workspace.settings.menuVisible
    NSApp.appearance = index == 0 ? nil : NSAppearance(named: index == 1 ? .aqua : .darkAqua)
    menu.refresh()
  }

  /// 独立预览仅在按住 Option 点开菜单时提供本次进程的临时开关。
  private func previewControls() -> [NSMenuItem] {
    var rows: [NSMenuItem] = [
      MenuAction(
        localized("记录新复制的内容", "Record new clipboard items"), checked: monitoring,
        perform: { [weak self] in
          guard let self else { return }
          monitoring.toggle()
          workspace.clipboard.monitor(monitoring)
          menu.refresh()
        })
    ]
    for command in commands where command.enabled() {
      let name =
        command.id == "home"
        ? localized("主窗口", "Launcher")
        : workspace.tools.first { $0.shortcut?.id == command.id }?.name ?? command.id
      let key = panel.keys.label(command.id)
      guard !key.isEmpty else { continue }
      let enabled = panel.keys.registered(command.id)
      rows.append(
        MenuAction(
          name + "  " + key, checked: enabled,
          perform: { [weak self] in
            guard let self else { return }
            if !panel.keys.enable(command.id, !enabled) {
              panel.message(localized("快捷键已占用", "Shortcut in use"), error: true)
            }
            menu.refresh()
          }))
    }
    return rows
  }
}

private enum LaunchError: LocalizedError {
  case dataFormat
  var errorDescription: String? {
    Locale.preferredLanguages.first?.hasPrefix("zh") == true
      ? "数据目录格式不受支持。请检查目录或从备份恢复。"
      : "Unsupported data directory. Check its contents or restore a backup."
  }
}
