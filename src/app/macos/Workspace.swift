import AppKit
import Assembly
import Bindings
import ExtClipboard
import ExtSettings
import Launcher

/// 服务与扩展的显式依赖只在这里连接，验证时传入临时根目录和独立剪贴板。
@MainActor final class Workspace {
  let installed: Installed
  private let services: [any NativeExtension]
  private(set) var engine: Engine
  let panel: Panel
  private var catalog: [Tool]
  var tools: [Tool] { catalog.filter { !$0.hidden }.sorted { $0.order < $1.order } }
  var clipboard: ClipboardService { installed.clipboard }
  var files: FileIndex { installed.search.index }
  var clips: ClipboardStore { clipboard.db }
  var math: Bindings.Calculator { installed.calculator.history }
  var settings: ExtSettings.Feature { installed.settings }
  var onPreferences: (() -> Void)?
  let shortcuts: [Shortcut]
  private var stopped = false
  var menuSections: [MenuSection] { tools.compactMap(\.menu).sorted { $0.order < $1.order } }

  init(
    root: URL, board: NSPasteboard, live: Bool,
    retry: (String, Error) throws -> Bool
  ) async throws {
    let loader = ExtensionLoader(root: root.appendingPathComponent("extensions", isDirectory: true))
    let preferences = try await loader.require(ExtSettings.Feature.self, "settings")
    Language.english = preferences.english
    let installed = try await Installed(loader: loader, settings: preferences, retry: retry)
    try Task.checkCancellation()
    self.installed = installed
    if let command = installed.zshAutosuggestions?.startupCommand {
      installed.settings.startupCommands = [command]
    }
    installed.finderExt?.installed = { [index = installed.search.index] paths in
      index.applicationNames(paths: paths)
    }
    installed.agent?.models = installed.aiProviders
    installed.translate?.models = installed.aiProviders
    // 提供商读取失败不代表清空模型。暂停网关，避免改写用户的接管配置。
    if let source = installed.aiProviders {
      source.changed = { [weak gateway = installed.aiGateway] in gateway?.sync($0) }
      installed.aiGateway?.sync(source.providers)
    }
    services = installed.all.filter { installed.aiProviders != nil || $0.tool.id != "ai-gateway" }
    catalog = services.map(\.tool)
    engine = Self.makeEngine(installed, catalog)
    let desktop = Desktop(directory: root, live: live)
    panel = Panel(
      tools: catalog,
      onShow: { [weak search = installed.search, weak updates = installed.settings.updates] panel in
        guard desktop.live else { return }
        search?.refresh(panel)
        if desktop.production { updates?.poll() }
      }, provider: Self.provider(engine))
    panel.pasteboard = board
    shortcuts =
      [Shortcut("home", "Alt+Space")]
      + catalog.sorted { $0.order < $1.order }.compactMap(\.shortcut)
    precondition(Set(tools.map(\.order)).count == tools.count, "工具顺序重复")
    panel.onDismiss = { [weak self] in self?.engine.clearCache() }
    panel.keys.configure(
      shortcuts, panel: panel, values: installed.settings.shortcuts, automatic: desktop.production
    ) { [weak settings = installed.settings] in settings?.shortcuts = $0 }
    for service in services { service.connect(panel, desktop: desktop) }
    installed.systemStatus?.setMenuVisible(live && installed.settings.menuVisible)
    installed.settings.change = { [weak self] in
      guard let self else { return }
      if settings.english != Language.english {
        Language.english = settings.english
        catalog = services.map(\.tool)
        engine = Self.makeEngine(self.installed, catalog)
        panel.updateTools(catalog, provider: Self.provider(engine))
      }
      if !live { panel.appearance = NSAppearance(named: settings.theme == 2 ? .darkAqua : .aqua) }
      self.installed.systemStatus?.setMenuVisible(live && settings.menuVisible)
      onPreferences?()
    }
  }
  private static func makeEngine(_ installed: Installed, _ tools: [Tool]) -> Engine {
    Engine(
      files: installed.search.index, clips: installed.clipboard.db,
      math: installed.calculator.history, rates: installed.currency.rates, tools: tools.map(\.entry)
    )
  }
  private static func provider(_ engine: Engine) -> Provider {
    { input, ticket, english in engine.query(input: input, ticket: ticket, english: english) }
  }
  func finish() -> Task<Void, Never>? {
    guard !stopped else { return nil }
    stopped = true
    panel.keys.stop()
    panel.dismiss()
    let pending = services.reversed().compactMap { $0.finish() }
    return Task {
      for task in pending { await task.value }
    }
  }
}

extension Workspace {
  /// 主键和扩展键按注册顺序展示。首次引导完成后再显示，避免两个弹层互相覆盖。
  @discardableResult func begin() -> Bool {
    if !settings.onboarded {
      settings.introduce(panel) { [weak self] in self?.showConflicts() }
      return true
    }
    return showConflicts() || !settings.system.production
  }

  @discardableResult private func showConflicts() -> Bool {
    guard !stopped, !panel.keys.conflicts.isEmpty else { return false }
    let lines = shortcuts.filter { panel.keys.conflicts.contains($0.id) }.map { command in
      let caption =
        command.id == "home"
        ? localized("快捷键", "Shortcut")
        : tools.first { $0.shortcut?.id == command.id }?.name ?? command.id
      let label = panel.keys.parts(command.id).joined(separator: " ")
      return "- \(label.isEmpty ? command.id : label) — \(caption)"
    }
    let hint = localized(
      "以下快捷键可能已被其他应用占用（如 Raycast、输入法等），请在设置中改为其它组合：",
      "These shortcuts may be taken by other apps (Raycast, input methods, etc.). Rebind them in Settings:"
    )
    panel.dialog(
      localized("快捷键注册失败", "Shortcut registration failed"),
      hint + "\n\n" + lines.joined(separator: "\n"), size: .medium, markdown: true,
      confirmTitle: localized("打开设置", "Open Settings"), cancelTitle: localized("稍后", "Later")
    ) { [weak panel] _ in panel?.open("settings") }
    return true
  }
}
