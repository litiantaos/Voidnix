import AppKit
import Bindings
import Launcher

private struct Preferences: Codable, Sendable {
  var enabled = false
  var menubarToggleVisible = false
  var screenPolicy = "dim"
}

@MainActor package final class Feature: NativeExtension {
  private let state: Document<Preferences>
  private let directory: URL
  private var service: AwakeService!
  private weak var panel: Panel?
  private weak var page: WakePage?
  private let gesture = HoldToReveal()
  private var timer: Timer?
  private var system = false
  private var closing = false
  private var operation: Task<Void, Never>?
  private var action: WakeAction?
  private var pending: WakeAction?
  package var finishing: Bool { action != nil }
  package private(set) var enabled = false
  package private(set) var privacy = false
  package var dim: Bool { state.value.screenPolicy == "dim" }
  package var menuVisible: Bool { state.value.menubarToggleVisible }

  package init(directory: URL) async throws {
    self.directory = directory
    state = try await Document(preferences: directory, initial: Preferences())
  }

  package var tool: Tool {
    let name = localized("保持系统唤醒", "Keep Awake")
    return Tool(
      id: "awake", order: 160, name: name,
      description: localized(
        "保持系统唤醒，并分别控制开盖/合盖时的屏幕状态",
        "Keep the system awake and control the screen for the open or closed lid"),
      icon: "macbook-line",
      aliases: [
        "awake", "sleep", "caffeine", "disablesleep", "合盖", "睡眠", "不睡眠", "熄屏", "保持唤醒", "隐私屏", "零亮度",
        "屏幕", "开盖", "开盖零亮度", "合盖零亮度", "privacy",
      ],
      menu: MenuSection(name, order: 160) { [weak self] in self?.menu() ?? [] },
      page: { [self] panel, _ in
        let view = WakePage(panel, self)
        page = view
        return view
      })
  }

  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    system = desktop.production
    service = AwakeService(directory: directory.path, system: system)
    panel.watch(state) { [weak self] in
      self?.page?.render()
      self?.panel?.menuChanged?()
    }
    gesture.reveal = { [weak self] in self?.request(.reveal) }
    if desktop.live { request(.recover) }
  }

  package func finish() -> Task<Void, Never>? {
    closing = true
    stopWatching()
    if action != nil || enabled { request(.stop) }
    guard finishing else { return nil }
    return Task {
      // 进行中的操作可能在结束时接续一次 stop。
      while let operation { await operation.value }
    }
  }

  fileprivate func showMenu(_ value: Bool) {
    state.value.menubarToggleVisible = value
    panel?.menuChanged?()
    page?.render()
  }

  fileprivate func policy(_ dim: Bool) {
    state.value.screenPolicy = dim ? "dim" : "sleep"
    panel?.menuChanged?()
    page?.render()
    request(.pulse)
  }

  /// 页面、菜单和隐私屏退出走同一条串行路径。退出时收回资源，保留用户的启动偏好。
  fileprivate func request(_ intent: WakeAction) {
    guard !closing || intent == .stop else { return }
    guard action == nil else {
      if intent != .pulse && intent != action { pending = intent }
      return
    }
    action = intent
    operation = Task {
      defer {
        operation = nil
        action = nil
        if let next = pending {
          pending = nil
          request(next)
        }
      }
      do {
        if intent == .start, let panel {
          try await panel.systemInteraction { try await apply(intent) }
        } else {
          try await apply(intent)
        }
        if intent == .recover && state.value.enabled && pending == nil && !closing {
          pending = .start
        }
      } catch {
        if intent == .start && state.value.enabled && !closing { state.value.enabled = false }
        guard !closing else { return }
        panel?.message(
          localized("操作失败", "Operation failed") + " · " + error.localizedDescription, error: true,
          seconds: 4)
        page?.render()
      }
    }
  }

  private func apply(_ intent: WakeAction) async throws {
    let status = try await service.apply(action: intent, dim: dim)
    let changed = enabled != status.enabled || privacy != status.privacy
    enabled = status.enabled
    privacy = status.privacy
    guard !closing else { return }
    if intent != .recover && state.value.enabled != enabled { state.value.enabled = enabled }
    if enabled {
      if timer == nil {
        let timer = Timer(timeInterval: 2, repeats: true) { [weak self] _ in
          MainActor.assumeIsolated { self?.request(.pulse) }
        }
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
      }
      if privacy && system {
        if !gesture.start() {
          pending = .reveal
          panel?.message(
            localized("无法监听退出手势，已停止隐私屏", "Exit gesture unavailable. Turning privacy off."),
            error: true,
            seconds: 4)
        }
      } else {
        gesture.stop()
      }
    } else {
      stopWatching()
    }
    if let issue = status.issue {
      panel?.message(issue, error: true, seconds: 4)
    } else if !system && intent == .start {
      panel?.message(localized("预览版仅演示，未修改系统电源设置", "Preview only. Power settings are unchanged."))
    }
    if changed {
      page?.render()
      panel?.menuChanged?()
    }
  }

  private func stopWatching() {
    timer?.invalidate()
    timer = nil
    gesture.stop()
  }

  fileprivate var master: String {
    localized("开启唤醒", "Enable Keep Awake")
  }
  fileprivate var openTitle: String { localized("开盖时屏幕", "Screen When Lid Open") }
  fileprivate var closedTitle: String { localized("合盖时屏幕", "Screen When Lid Closed") }
  fileprivate var openOptions: [(Bool, String)] {
    [
      (false, localized("跟随系统", "Follow System")),
      (true, localized("零亮度（隐私/远控）", "Zero Brightness (Privacy/Remote)")),
    ]
  }
  fileprivate var closedOptions: [(Bool, String)] {
    [(false, localized("睡眠", "Sleep")), (true, localized("零亮度（远控）", "Zero Brightness (Remote)"))]
  }

  private func menu() -> [NSMenuItem] {
    guard menuVisible else { return [] }
    var items: [NSMenuItem] = [
      MenuAction(
        master, checked: enabled,
        perform: { [weak self] in
          guard let self else { return }
          request(enabled ? .stop : .start)
        })
    ]
    guard enabled else { return items }
    func submenu(
      _ title: String, _ value: Bool, _ options: [(Bool, String)],
      _ change: @escaping @MainActor (Bool) -> Void
    ) {
      let text = options[value ? 1 : 0].1
      let parent = NSMenuItem(
        title: title + localized("：", ": ") + text, action: nil, keyEquivalent: "")
      let children = NSMenu()
      for (key, label) in options {
        children.addItem(MenuAction(label, checked: key == value, perform: { change(key) }))
      }
      parent.submenu = children
      items.append(parent)
    }
    submenu(openTitle, privacy, openOptions) { [weak self] in self?.request($0 ? .hide : .reveal) }
    submenu(closedTitle, dim, closedOptions) { [weak self] in self?.policy($0) }
    return items
  }
  #if VERIFY
    package var isolated: Bool { !system && !gesture.monitoring }
    package var watching: Bool { timer != nil }
    package func hold(_ type: NSEvent.EventType, _ point: NSPoint, _ time: TimeInterval) {
      gesture.handle(type, point, time)
    }
    package func heartbeat() { request(.pulse) }
  #endif
}

@MainActor private final class WakePage: Page {
  private let feature: Feature
  private unowned let panel: Panel
  private let list = SettingsView()
  var body: NSView { list }
  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    render()
  }
  func key(_ event: NSEvent) -> Bool { list.key(event) }
  func render() {
    let f = feature
    let general = localized("通用", "General")
    let screen = localized("屏幕", "Screen")
    var items = [
      Item(
        f.master, id: "awake", group: general,
        control: Button.toggle(f.enabled) { f.request($0 ? .start : .stop) }),
      Item(
        localized("在菜单栏中显示", "Show in menu bar"), id: "menubar", group: general,
        control: Button.toggle(f.menuVisible, change: f.showMenu)),
    ]
    if f.enabled {
      items.append(
        Item(
          f.openTitle, id: "screenOpen", group: screen,
          control: Button.select(panel, f.privacy, f.openOptions) {
            f.request($0 ? .hide : .reveal)
          }))
      items.append(
        Item(
          f.closedTitle, id: "screenClosed", group: screen,
          control: Button.select(panel, f.dim, f.closedOptions, change: f.policy)))
    }
    list.update(items)
  }
}
