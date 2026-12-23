import AppKit
import Bindings
import Launcher

struct Options: Codable, Sendable {
  var layoutEnabled = false
  var switcherEnabled = false
  var customWidth = 1200
  var customHeight = 800
}

@MainActor package final class Feature: NativeExtension {
  static let shortcutID = "window-switcher"
  let document: Document<Options>
  let overlays = WindowPanels()
  weak var panel: Panel?
  private var live = false

  package init(directory: URL) async throws {
    document = try await Document(preferences: directory, initial: Options())
  }

  package var tool: Tool {
    Tool(
      id: "window-manager", order: 120, name: localized("窗口管理", "Window Manager"),
      description: localized("拖动窗口，自动分屏", "Drag a window to snap it"), icon: "layout-grid-line",
      aliases: [
        "window", "manager", "layout", "snap", "tile", "switcher", "switch", "alt-tab", "窗口", "布局",
        "管理", "分屏", "切换",
      ],
      shortcut: Shortcut(
        Self.shortcutID, "Alt+Tab",
        enabled: { [weak self] in self?.document.value.switcherEnabled == true }
      ) { [weak self] _ in self?.overlays.invoke() },
      page: { [self] panel, _ in WindowSettings(panel, self) })
  }

  package func connect(_ panel: Panel, desktop: Desktop) {
    panel.watch(document) { [weak self, weak panel] in
      guard let self else { return }
      update()
      if self.live { panel?.keys.enable(Self.shortcutID, document.value.switcherEnabled) }
      (panel?.activePage as? WindowSettings)?.render()
    }
    self.panel = panel
    self.live = desktop.production
    overlays.panel = panel
    update()
  }
  func update() {
    overlays.configure(document.value, live: live)
  }
  func toggleSwitcher(_ value: Bool) {
    document.value.switcherEnabled = value
    update()
    // 预览版只在用户亲自切换后才向系统申请键位。
    if live, panel?.keys.enable(Self.shortcutID, value) == false {
      panel?.message(
        localized("快捷键已被占用，请更换快捷键", "Shortcut is in use. Choose another."), error: true)
    }
  }
  package func finish() -> Task<Void, Never>? {
    overlays.stop()
    return nil
  }
}
