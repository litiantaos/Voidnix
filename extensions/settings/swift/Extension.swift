import AppKit
import Bindings
import Launcher

private struct Preferences: Codable, Sendable {
  var theme = 0
  var english = false
  var menuVisible = true
  var onboarded = false
  var shortcuts: [String: String]?
}

@MainActor package final class Feature: NativeExtension {
  private let state: Document<Preferences>
  private weak var page: Settings?
  private(set) var desktop: Desktop!
  package var system: Desktop { desktop }
  package var menuVisible: Bool { state.value.menuVisible }
  package var shortcuts: [String: String] {
    get { state.value.shortcuts ?? [:] }
    set { state.value.shortcuts = newValue }
  }
  package var theme: Int { state.value.theme }
  package var english: Bool { state.value.english }
  package var onboarded: Bool { state.value.onboarded }
  package var change: (() -> Void)?
  package var startupCommands: [StartupCommand] = []
  fileprivate var cleaning: Task<Void, Never>?
  package var finishing: Bool { cleaning != nil }
  private var loginChange: Task<Void, Never>?
  package let updates = Updates()
  package init(directory: URL) async throws {
    state = try await Document(
      preferences: directory, filename: "preferences.json", initial: Preferences())
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.desktop = desktop
    panel.watch(state) { [weak self, weak panel] in
      guard let self else { return }
      panel?.keys.reload(shortcuts)
      refresh()
    }
    updates.changed = { [weak self, weak panel] in
      self?.page?.render()
      if let panel { self?.updates.badge(panel) }
      panel?.menuChanged?()
    }
  }
  package func finish() -> Task<Void, Never>? {
    let stopped = updates.stop()
    return Task { [cleaning, loginChange] in
      await loginChange?.value
      await cleaning?.value
      await stopped.value
    }
  }
  package var tool: Tool {
    Tool(
      id: "settings", order: 998, name: localized("设置", "Settings"),
      description: localized("快捷键、外观等偏好设置", "Shortcuts, appearance, and more"),
      icon: Screen.settingsIcon(), aliases: ["settings", "config", "快捷键", "设置", "配置"],
      page: { [self] panel, _ in
        let screen = Settings(panel, self)
        page = screen
        return screen
      })
  }
  package func setTheme(_ theme: Int) {
    guard (0...2).contains(theme), theme != state.value.theme else { return }
    state.value.theme = theme
    refresh()
  }
  package func setEnglish(_ enabled: Bool) {
    guard english != enabled else { return }
    state.value.english = enabled
    refresh()
  }
  func setVisible(_ enabled: Bool) {
    state.value.menuVisible = enabled
    refresh()
  }
  private func refresh() {
    change?()
    page?.render()
  }
  func toggleStartup(_ panel: Panel, _ enabled: Bool) {
    guard loginChange == nil else { return }
    loginChange = Task {
      defer {
        loginChange = nil
        page?.render()
      }
      do { try await panel.systemInteraction { try await desktop.startAtLogin(enabled) } } catch {
        panel.message(
          localized("开机自启失败", "Login item failed") + " · " + error.localizedDescription, error: true
        )
      }
    }
  }
  package func introduce(_ panel: Panel, finished: (() -> Void)? = nil) {
    let guide = Welcome(panel, desktop: desktop)
    panel.cover(guide, key: guide.handle) { [weak self] in
      self?.state.value.onboarded = true
      guide.finish()
      finished?()
    }
  }
}

@MainActor private final class Settings: Page {
  let list = SettingsView()
  var body: NSView { list }
  unowned let panel: Panel
  let feature: Feature
  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    render()
  }
  func input(_ query: String) { list.filter(query) }
  func key(_ event: NSEvent) -> Bool { list.key(event) }
  func render() {
    let general = localized("通用", "General")
    let about = localized("关于", "About")
    let advanced = localized("高级", "Advanced")
    let language = feature.english
    let theme = Button.select(
      panel, feature.theme,
      [(0, localized("自动", "Auto")), (1, localized("浅色", "Light")), (2, localized("深色", "Dark"))],
      change: feature.setTheme)
    let languages = Button.select(
      panel, language, [(false, "中文"), (true, "English")],
      change: feature.setEnglish)
    let auto = Button.toggle(feature.desktop.startsAtLogin) { [weak self] in
      guard let self else { return }
      feature.toggleStartup(panel, $0)
    }
    let bar = Button.toggle(feature.menuVisible, change: feature.setVisible)
    let update = feature.updates
    list.update([
      Item(
        localized("外观", "Appearance"), id: "appearance", group: general, icon: "contrast-2-line",
        control: theme),
      Item(
        localized("语言", "Language"), id: "language", group: general, icon: "translate-2",
        control: languages
      ),
      Item(
        localized("快捷键", "Shortcut"), id: "app-shortcut", group: general, icon: "keyboard-line",
        control: Button.shortcut(panel, "home") { [weak self] in self?.render() },
        metadata: panel.shortcutConflict("home")),
      Item(
        localized("开机自启", "Launch at Login"), id: "autostart", group: general,
        icon: "shut-down-line",
        control: auto),
      Item(
        localized("菜单栏图标", "Menu Bar Icon"), id: "menubar-icon", group: general,
        icon: "layout-top-line",
        control: bar),
      Item(
        localized("初始引导", "Welcome guide"), id: "show-welcome", group: general, icon: "guide-line"
      ) {
        [weak self] in
        guard let self else { return }
        feature.introduce(panel)
      },
      Item(update.title, update.subtitle, id: "check-update", group: about, icon: update.icon) {
        [weak panel] in
        if let panel { update.show(panel) }
      },
      Item(
        localized("官方网站", "Website"), "voidnix.app", id: "website", group: about,
        icon: "global-line"
      ) {
        [weak self] in self?.link("https://voidnix.app")
      },
      Item(
        localized("开源仓库", "Open Source Repo"), "github.com/litiantaos/Voidnix", id: "about",
        group: about,
        icon: "information-line"
      ) { [weak self] in self?.link("https://github.com/litiantaos/Voidnix") },
      Item(
        localized("清理系统残留", "Clean up leftovers"),
        localized(
          "移除 Voidnix 终端加载项及对应备份", "Remove Voidnix shell startup entries and their backups"),
        id: "clear-injections", group: advanced, icon: "eraser-line"
      ) { [weak self] in self?.clear() },
      Item(localized("退出应用", "Quit"), id: "quit-app", group: advanced, icon: "logout-box-line") {
        [weak self] in self?.quit()
      },
    ])
  }
  private func link(_ text: String) {
    guard let url = URL(string: text), feature.desktop.open(url) else {
      panel.message(localized("无法打开链接", "Cannot open link"), error: true)
      return
    }
  }
  private func quit() {
    panel.dialog(
      localized("退出应用", "Quit Voidnix"),
      localized("确定要退出 Voidnix 吗？", "Are you sure you want to quit Voidnix?"),
      confirmTitle: localized("退出", "Quit")
    ) { [weak self] _ in
      self?.feature.desktop.quit()
    }
  }
  private func clear() {
    guard !feature.finishing else { return }
    let title = localized("清理系统残留", "Clean up leftovers")
    let detail = localized(
      "将移除 ~/.zshrc 和 ~/.zprofile 中由 Voidnix 管理的加载命令及对应备份。其它配置将保留。",
      "Remove Voidnix startup commands and their backups from ~/.zshrc and ~/.zprofile. Other settings will be preserved."
    )
    let sandbox = feature.desktop.home != FileManager.default.homeDirectoryForCurrentUser
    let hint =
      sandbox ? localized("\n独立预览仅处理隔离目录中的副本。", "\nThe preview only changes its own copies.") : ""
    panel.dialog(title, detail + hint, size: .medium, confirmTitle: localized("清理", "Clean Up")) {
      [weak self] _ in
      guard let self else { return }
      feature.cleaning = Task { [panel, feature, generation = panel.generation] in
        defer { feature.cleaning = nil }
        do {
          let cleared = try await clearInjections(
            home: feature.desktop.home.path, commands: feature.startupCommands,
            english: feature.english)
          guard panel.generation == generation, panel.activePage === self, !panel.modal else {
            return
          }
          let message =
            cleared.isEmpty
            ? localized("未发现可清理的残留", "Nothing to clean up")
            : localized("已清理 \(cleared.count) 处残留", "Cleaned \(cleared.count) files")
          panel.dialog(title, message, confirmTitle: localized("好的", "OK"), showCancel: false) {
            _ in
          }
        } catch {
          guard panel.generation == generation, panel.activePage === self, !panel.modal else {
            return
          }
          panel.message(
            localized("清理失败", "Cleanup failed") + " · " + error.localizedDescription, error: true)
        }
      }
    }
  }
}
