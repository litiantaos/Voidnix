import AppKit
import Bindings
import Launcher

private struct Options: Codable, Sendable { var menubarVisible = true }

@MainActor package final class Feature: NativeExtension {
  private let options: Document<Options>
  weak var panel: Panel?
  private var menuTask: Task<Void, Never>?
  private var summary: MenuSample?
  private static let menuInterval = Duration.seconds(5)
  private static let temperatureEvery = 6
  private var showsMenu = false
  private weak var page: Dashboard?
  package var visible: Bool { options.value.menubarVisible }
  package init(directory: URL) async throws {
    options = try await Document(preferences: directory, initial: Options())
  }
  package var tool: Tool {
    Tool(
      id: "system-status", order: 135, name: localized("系统状态", "System Status"),
      description: localized("实时查看电脑运行状态", "See how your Mac is doing"), icon: "pulse-line",
      aliases: [
        "system", "status", "cpu", "memory", "ram", "disk", "battery", "network", "系统", "状态", "性能",
        "硬件", "内存", "电池", "网络", "磁盘", "监控",
      ],
      height: .fit,
      screens: [.settings(height: .fit)],
      menu: MenuSection(localized("系统状态", "System Status"), order: 30) { [weak self] in
        guard let self, visible, let summary else { return [] }
        return [
          MenuAction(summary.menuLabel, update: { [weak self] in self?.summary?.menuLabel ?? "" }) {
            [weak panel] in
            panel?.present("system-status")
          }
        ]
      },
      page: { [self] panel, _ in
        let page = Dashboard(panel, self)
        self.page = page
        return page
      })
  }

  package func connect(_ panel: Panel, desktop: Desktop) {
    panel.watch(options) { [weak self] in
      guard let self else { return }
      setMenuVisible(showsMenu)
      if self.panel?.isSettings == true { page?.configure(Screen.settingsID) }
    }
    self.panel = panel
  }
  package func finish() -> Task<Void, Never>? {
    page?.deactivate()
    setMenuVisible(false)
    return nil
  }
  func change(_ value: Bool) {
    options.value.menubarVisible = value
    setMenuVisible(showsMenu)
  }

  /// 隐藏任一开关即取消整个任务。重建时只分配轻量计量器，不读磁盘或进程。
  package func setMenuVisible(_ value: Bool) {
    showsMenu = value
    guard showsMenu && visible else {
      menuTask?.cancel()
      menuTask = nil
      summary = nil
      return
    }
    guard menuTask == nil else { return }
    menuTask = Task { [weak self] in
      do {
        let meter = try await openStatusMeter()
        var temp: Float?
        var tick = 0
        repeat {
          try Task.checkCancellation()
          let sample = try await meter.menuSample(sampleTemp: tick == 0, previous: temp)
          try Task.checkCancellation()
          self?.summary = sample
          temp = sample.temperature
          tick = (tick + 1) % Self.temperatureEvery
          try await Task.sleep(for: Self.menuInterval, tolerance: .milliseconds(250))
        } while self != nil
      } catch {
        if !Task.isCancelled {
          self?.menuTask = nil
          NSLog("状态采集失败 %@", error.localizedDescription)
        }
      }
    }
  }

  #if VERIFY
    package var sample: (SystemStaticInfo, SystemSnapshot)?
    package var sampling: Bool { page?.sampling ?? false }
    package var showingMenu: Bool { menuTask != nil }
    package var rendered: Int { page?.rendered ?? 0 }
    package func displaySample() { if let sample { page?.update(sample.0, sample.1) } }
    package var fields: [NSRect] { page?.grid.fields.map(\.frame) ?? [] }
    package func press(_ point: NSPoint) { page?.grid.activate(point) }
  #endif
}

@MainActor private final class Dashboard: Page {
  private unowned let panel: Panel
  private let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  private let scroll = NSScrollView()
  private let list = SettingsView()
  let grid = StatusGrid(frame: NSRect(origin: .zero, size: Style.size))
  private var task: Task<Void, Never>?
  private var settings = false
  private(set) var rendered = 0
  var sampling: Bool { task != nil }
  var body: NSView { root }
  lazy var accessory: NSView = panel.settingsButton()
  var preferredHeight: CGFloat { settings ? list.preferredHeight : grid.frame.height }

  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.scrollerStyle = .overlay
    scroll.autohidesScrollers = true
    scroll.documentView = grid
    grid.copy = { [weak panel] value, message in
      if panel?.copy(value) == true { panel?.message(message, seconds: 0.8) }
    }
    configure(nil)
  }
  func configure(_ screen: String?) {
    deactivate()
    settings = screen == Screen.settingsID
    for view in root.subviews { view.removeFromSuperview() }
    if settings {
      root.cover(list)
      showSettings()
    } else {
      root.cover(scroll)
    }
  }
  private func showSettings() {
    list.update([
      Item(
        localized("在菜单栏中显示", "Show in menu bar"), id: "menubarVisible",
        group: localized("通用", "General"),
        control: Button.toggle(feature.visible) { [weak self] next in
          self?.feature.change(next)
          self?.showSettings()
        })
    ])
  }
  func key(_ event: NSEvent) -> Bool { settings && list.key(event) }
  func deactivate() {
    task?.cancel()
    task = nil
  }
  func input(_ query: String) {
    guard !settings, task == nil else { return }
    #if VERIFY
      if let (info, snapshot) = feature.sample {
        update(info, snapshot)
        return
      }
    #endif
    task = Task { [weak self] in
      do {
        let probe = try await openSystemProbe()
        try Task.checkCancellation()
        // 与硬件信息并行等 CPU 的差量测量窗口，首次读取 GPU 时不额外延迟。
        async let info = probe.details()
        try await Task.sleep(for: .milliseconds(210))
        let hardware = try await info
        repeat {
          try Task.checkCancellation()
          let next = ContinuousClock.now.advanced(by: .seconds(2))
          let snapshot = try await probe.snapshot()
          try Task.checkCancellation()
          self?.update(hardware, snapshot)
          try await Task.sleep(until: next, clock: .continuous)
        } while self != nil
      } catch {
        if !Task.isCancelled {
          self?.failure(error)
        }
      }
    }
  }
  func update(_ hardware: SystemStaticInfo, _ latest: SystemSnapshot) {
    guard !settings else { return }
    if scroll.superview == nil {
      root.subviews = []
      root.cover(scroll)
    }
    rendered += 1
    let height = grid.frame.height
    grid.update(hardware, latest)
    if grid.frame.height != height { panel.resizeForContent() }
  }
  private func failure(_ error: Error) {
    task = nil
    root.subviews = []
    root.cover(
      setupState(
        localized("读取系统信息失败", "Failed to read system info") + " · " + error.localizedDescription,
        detail: localized("请检查系统权限或重启应用", "Please check system permissions or restart the app")))
  }
}
