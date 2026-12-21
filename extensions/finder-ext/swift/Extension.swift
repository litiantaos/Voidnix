import AppKit
import Bindings
import Launcher

private struct Preferences: Codable, Sendable {
  var recentApps = [String]()
}

@MainActor package final class Feature: NativeExtension {
  package var installed: (@Sendable ([String]) -> [String: String])?
  private let preferences: Document<Preferences>
  private weak var page: FinderPage?
  private var shortcut = false
  private var live = false
  private let finder = "com.apple.finder"
  var last: FinderContext?
  var recent: [String] { preferences.value.recentApps }

  package init(directory: URL) throws {
    preferences = try Document(
      directory.appendingPathComponent("config.json"), initial: Preferences())
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    #if !VERIFY
      self.live = desktop.live
    #endif
    preferences.failure = { [weak panel] message in panel?.message(message, error: true) }
  }
  package var tool: Tool {
    Tool(
      id: "finder-ext", order: 130, name: localized("访达工具", "Finder Tools"),
      description: localized("访达里的常用快捷操作", "Handy shortcuts inside Finder"),
      icon: "folder-add-line",
      aliases: ["finder", "访达", "路径", "终端", "新建文件", "隐藏文件", "打开方式", "编辑器"],
      searchField: .standard, height: .fit,
      screens: [
        Screen(
          "openWith", localized("用 App 打开", "Open with App"))
      ],
      shortcut: Shortcut(
        "finder-ext", "Alt+F",
        invoke: { [weak self] panel in
          guard let self else { return }
          if panel.isVisible && panel.currentTool == "finder-ext" {
            panel.dismiss()
            return
          }
          if let page, panel.activePage === page {
            page.activate()
          } else {
            shortcut = true
          }
          panel.present("finder-ext")
        }),
      page: { [self] panel, resume in
        let view = FinderPage(panel: panel, feature: self, selection: resume ? last : nil)
        page = view
        if shortcut {
          shortcut = false
          view.activate()
        } else if !resume {
          last = nil
        }
        return view
      })
  }
  func remember(_ path: String) {
    preferences.value.recentApps = [path] + recent.filter { $0 != path }.prefix(2)
  }
  private var inFinder: Bool { NSWorkspace.shared.frontmostApplication?.bundleIdentifier == finder }
  /// 进入时读一次选区，真正执行前重读，并验证调用期间未切换应用。
  func selection() async throws -> FinderContext {
    #if VERIFY
      reads += 1
      if pause > 0 { try await Task.sleep(for: .milliseconds(pause)) }
      guard let sample else { throw FinderFailure.noContext }
      return sample
    #else
      guard live, inFinder else { throw FinderFailure.noContext }
      let current = try await finderSelection()
      guard inFinder else { throw FinderFailure.noContext }
      return current
    #endif
  }
  func apps(_ selection: FinderContext) async throws -> [(path: String, name: String)] {
    let recommended: [String]
    #if VERIFY
      recommended = suggestions
    #else
      if let first = selection.paths.first {
        recommended = try await finderApplications(path: first)
      } else {
        recommended = []
      }
    #endif
    var seen = Set<String>()
    let paths = (recent + recommended).filter { seen.insert($0).inserted }
    guard let names = installed?(paths) else { return [] }
    return paths.compactMap { path in names[path].map { (path, $0) } }
  }
  func perform(_ action: FinderCommand, panel: Panel) async throws {
    if case .toggle = action {
      try await toggle(panel)
      return
    }
    let current = try await selection()
    try Task.checkCancellation()
    switch action {
    case .copy:
      let paths = current.paths.isEmpty ? [current.target] : current.paths
      guard paths.first?.isEmpty == false else { throw FinderFailure.noSelection }
      panel.copy(paths.joined(separator: "\n"), notice: localized("已复制路径", "Path copied"))
    case .create(let name):
      let path = try await finderCreate(directory: current.target, name: name)
      #if VERIFY
        created = path
      #else
        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: path)])
      #endif
    case .open(let app):
      #if VERIFY
        if failOpen { throw FinderFailure.noSelection }
        opened = (app, current.paths)
      #else
        try await finderOpen(selection: current, app: app)
      #endif
      if let app { remember(app) }
    case .toggle: break
    }
  }
  private func toggle(_ panel: Panel) async throws {
    #if VERIFY
      toggles += 1
    #else
      guard live,
        let target = NSRunningApplication.runningApplications(withBundleIdentifier: finder).first
      else {
        throw FinderFailure.noContext
      }
      guard Privacy.accessibility.granted else {
        await panel.authorize(.accessibility)
        return
      }
      panel.dismiss()
      target.activate(options: [])
      for _ in 0..<8 where !target.isActive { try await Task.sleep(for: .milliseconds(40)) }
      try await Task.sleep(for: .milliseconds(80))
      guard target.isActive, !target.isTerminated else { throw FinderFailure.noContext }
      for down in [true, false] {
        let key = CGEvent(keyboardEventSource: nil, virtualKey: 47, keyDown: down)
        key?.flags = [.maskCommand, .maskShift]
        key?.postToPid(target.processIdentifier)
      }
    #endif
  }
  package func finish() { preferences.finish() }

  #if VERIFY
    package var sample: FinderContext?
    package var suggestions = [String]()
    package var failOpen = false
    package var opened: (String?, [String])?
    package var created: String?
    package var reads = 0
    package var toggles = 0
    package var pause = 0
    package var history: [String] { recent }
    package var idle: Bool { page?.idle != false }
    package var ids: [String] { page?.ids ?? [] }
    package func invoke(in panel: Panel) {
      if let page, panel.activePage === page {
        page.activate()
      } else {
        shortcut = true
        panel.open("finder-ext")
      }
    }
  #endif
}

enum FinderCommand {
  case copy
  case create(String)
  case open(String?)
  case toggle
}
enum FinderFailure: Error { case noContext, noSelection }
