import AppKit
import Bindings
import Launcher

@MainActor package final class Feature: NativeExtension {
  private let directory: URL
  private var system = false
  private weak var panel: Panel?
  weak var page: BrewPage?
  var target: PackageSummary?
  private(set) var catalog: BrewCatalog?
  private(set) var operation: BrewAction?
  private(set) var progress: BrewProgress?
  package var finishing: Bool { operation != nil }
  private var quit: CheckedContinuation<Bool, Never>?

  package init(directory: URL) throws { self.directory = directory }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    system = desktop.production
  }
  package var tool: Tool {
    Tool(
      id: "homebrew", order: 170, name: "Homebrew",
      description: localized("一键更新所有 brew 软件", "Update all your brew packages at once"),
      icon: "cup-fill",
      aliases: [
        "brew", "homebrew", "bu", "update", "upgrade", "cleanup", "uninstall", "services",
        "package", "包管理", "更新", "升级", "清理", "卸载", "服务",
      ],
      searchField: .prompt(localized("搜索软件包", "Search packages")),
      screens: [
        Screen(
          "detail", localized("包详情", "Package Details"))
      ],
      page: { [self] panel, _ in
        let view = BrewPage(panel, self)
        page = view
        view.load()
        return view
      })
  }

  func client() throws -> BrewClient {
    try BrewClient(directory: directory.path, system: system)
  }

  func loaded(_ value: BrewCatalog) {
    catalog = value
    if value.status.refreshing { start(.refresh) }
  }

  func leave() {
    page = nil
    if operation == nil { catalog = nil }
  }

  /// 在关闭其他工具前等待。取消退出只撤回等待，不中断 brew 的写操作。
  package func waitForWrite(
    after delay: Duration = .seconds(5), notify: @escaping @MainActor () -> Void
  ) async -> Bool {
    guard finishing else { return true }
    let reminder = Task {
      try await Task.sleep(for: delay)
      if !Task.isCancelled, quit != nil { notify() }
    }
    defer { reminder.cancel() }
    return await withCheckedContinuation { quit = $0 }
  }
  package func cancelQuit() {
    quit?.resume(returning: false)
    quit = nil
  }

  /// 任务由扩展持有，离页只销毁控件。退出应用会等正在写入的步骤结束。
  func start(_ action: BrewAction, _ name: String? = nil) {
    guard operation == nil else { return }
    do {
      let job = try client().begin(action: action, target: name)
      operation = action
      progress = nil
      page?.render()
      Task {
        while let next = await job.next() {
          if next.completed {
            complete(action, name ?? "", error: next.error)
            return
          }
          let previous = progress
          progress = next
          page?.changed(previous)
        }
        complete(action, name ?? "", error: localized("操作已中断", "Operation interrupted"))
      }
    } catch { panel?.message(error.localizedDescription, error: true) }
  }

  private func complete(_ action: BrewAction, _ name: String, error: String?) {
    progress = nil
    operation = nil
    quit?.resume(returning: true)
    quit = nil
    if let error {
      if action != .refresh { panel?.message(error, error: true) }
    } else {
      let text =
        switch action {
        case .refresh: ""
        case .update: localized("更新完成", "Update complete")
        case .uninstall: localized("已卸载 \(name)", "Uninstalled \(name)")
        case .start: localized("启动", "Start") + " " + name
        case .stop: localized("停止", "Stop") + " " + name
        case .restart: localized("重启", "Restart") + " " + name
        }
      if !text.isEmpty { panel?.message(text) }
    }
    guard let page else {
      catalog = nil
      return
    }
    if action == .uninstall && error == nil && page.detail && target?.name == name {
      target = nil
      panel?.showScreen(nil)
    } else {
      page.load()
    }
  }

  var label: String {
    guard let operation else { return localized("更新", "Update") }
    if let n = progress?.percent { return "\(n)%" }
    if operation == .refresh { return localized("刷新列表", "Refreshing") }
    switch progress?.step {
    case "update": return localized("刷新列表", "Refreshing")
    case "upgrade":
      if let items = progress?.items, !items.isEmpty, let catalog {
        let all = catalog.status.packages.filter { !$0.newVersion.isEmpty }
        if !all.isEmpty { return "\(all.count(where:{items[$0.name]?.done==true}))/\(all.count)" }
      }
      return localized("升级中", "Upgrading")
    case "cleanup": return localized("清理中", "Cleaning")
    case "autoremove": return localized("清理依赖", "Removing dependencies")
    case "uninstall": return localized("卸载中", "Uninstalling")
    case "services start": return localized("启动中", "Starting")
    case "services stop": return localized("停止中", "Stopping")
    case "services restart": return localized("重启中", "Restarting")
    default: return localized("处理中", "Processing")
    }
  }
}

#if VERIFY
  extension Feature {
    package var ready: Bool { page?.loading == false && !finishing }
    package var count: Int { catalog?.status.packages.count ?? 0 }
    package var name: String? { target?.name }
    package var activeLabel: String { label }
    package var hasInfo: Bool { page?.info != nil }
    package var progressCount: Int { progress?.items.count ?? 0 }
    package var controls: SettingsView? { page?.list }
  }
#endif
