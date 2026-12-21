import AppKit
import Bindings
import Launcher

private struct Options: Codable, Sendable { var enabled = false }

@MainActor package final class Feature: NativeExtension {
  private let directory: URL
  private let state: Document<Options>
  private weak var page: Suggestions?
  private var home: URL!
  package private(set) var finishing = false
  package var enabled: Bool { state.value.enabled }

  package init(directory: URL) throws {
    self.directory = directory
    state = try Document(directory.appendingPathComponent("config.json"), initial: Options())
  }

  package var tool: Tool {
    Tool(
      id: "zsh-autosuggestions", order: 140, name: localized("终端自动建议", "Terminal Autosuggestions"),
      description: localized("打字时提示用过的命令", "Suggests commands as you type"),
      icon: "terminal-box-line",
      aliases: ["zsh", "autosuggestions", "终端", "命令", "补全", "预测", "shell", "历史"],
      page: { [self] panel, _ in
        let view = Suggestions(panel, self)
        page = view
        apply(nil, panel)
        return view
      })
  }

  package func connect(_ panel: Panel, desktop: Desktop) {
    home = desktop.home
    if desktop.live { apply(nil, panel) }
  }
  package func finish() { state.finish() }

  /// 开关只在部署完成后改变。进入页面时也核对一次，反映用户手改或在设置中清理的结果。
  fileprivate func apply(_ value: Bool?, _ panel: Panel) {
    guard !finishing else { return }
    finishing = true
    page?.render()
    Task {
      defer {
        finishing = false
        page?.render()
      }
      do {
        let active = try await terminalSuggestions(
          home: home.path, directory: directory.path, enabled: value)
        if active != enabled {
          state.value.enabled = active
          try await state.commit()
        }
        if let value {
          if home == FileManager.default.homeDirectoryForCurrentUser {
            panel.message(
              value
                ? localized("已开启，新建终端窗口后生效", "Enabled for new terminal windows")
                : localized("已关闭，新建终端窗口后生效", "Disabled for new terminal windows"))
          } else {
            panel.message(
              localized("仅更改预览版的终端配置", "Only changed the preview’s shell configuration"))
          }
        }
      } catch {
        if value != nil {
          panel.message(
            localized("操作失败", "Operation failed") + " · " + error.localizedDescription, error: true,
            seconds: 4)
        } else {
          NSLog("终端自动建议恢复失败 %@", error.localizedDescription)
        }
      }
    }
  }
}

@MainActor private final class Suggestions: Page {
  private unowned let panel: Panel
  private let feature: Feature
  private let list = SettingsView()
  var body: NSView { list }
  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    render()
  }
  func key(_ event: NSEvent) -> Bool { list.key(event) }
  func render() {
    let toggle = Button.toggle(feature.enabled) { [weak self] next in
      guard let self else { return }
      feature.apply(next, panel)
    }
    toggle.enabled = !feature.finishing
    list.update([
      Item(
        localized("开启终端自动建议", "Enable Terminal Autosuggestions"),
        localized(
          "Tab 换候选，→ 采纳，Ctrl+X 开关，Ctrl+C 清空",
          "Tab to cycle, → to accept, Ctrl+X toggle, Ctrl+C clear"),
        id: "enable", group: localized("通用", "General"), control: toggle)
    ])
  }
}
