import AppKit
import Bindings
import Launcher

@MainActor final class WindowPanels: NSObject {
  weak var panel: Panel?
  private var options = Options()
  private var live = false
  private(set) var window: WindowOverlay?
  private(set) var grid: SwitchGrid?
  private(set) var bar: SnapBar?
  private var motionMonitors = [Any]()
  private var eventMonitor: Any?
  private var activation = false
  private var suppressed = false
  private var watchdog: Timer?
  private var pending: Task<Void, Never>?
  private var closeTask: Task<Void, Never>?
  private var paint: Task<Void, Never>?
  private var prefetch: Task<Void, Never>?
  private var steps = 0
  private var released = false
  private var held: NSEvent.ModifierFlags = []
  private var pid: pid_t = 0
  lazy var ledger: any WindowLedgerProtocol = WindowLedger()
  let cache = FrameCache()
  var loading: Bool { pending != nil }
  var monitoring: Bool {
    activation || !motionMonitors.isEmpty || eventMonitor != nil || watchdog != nil
  }
  var closing: Bool { closeTask != nil }

  func configure(_ config: Options, live: Bool) {
    self.live = live
    options = config
    let track = live && config.layoutEnabled
    if !track {
      for monitor in motionMonitors { NSEvent.removeMonitor(monitor) }
      motionMonitors = []
      suppressed = false
    } else if motionMonitors.isEmpty {
      let global = NSEvent.addGlobalMonitorForEvents(matching: .mouseMoved) { [weak self] _ in
        self?.pointer()
      }
      let local = NSEvent.addLocalMonitorForEvents(matching: .mouseMoved) { [weak self] event in
        self?.pointer()
        return event
      }
      motionMonitors = [global, local].compactMap { $0 }
    }
    if !config.layoutEnabled && bar != nil { dismiss() }
    if !config.switcherEnabled {
      if pending != nil || grid != nil { dismiss() }
      prefetch?.cancel()
      prefetch = nil
      cache.clear()
    }
    if activation && (!live || !config.switcherEnabled) {
      NSWorkspace.shared.notificationCenter.removeObserver(self)
      activation = false
    }
  }
  func stop() {
    dismiss()
    configure(Options(), live: false)
  }
  private func pointer() {
    let p = NSEvent.mouseLocation
    if let bar {
      if !bar.follow(p) { dismiss() }
      return
    }
    guard grid == nil, !loading, options.layoutEnabled else { return }
    // 高频路径先在现有屏幕矩形里判断，只在进入热区时构造布局。
    guard
      let screen = NSScreen.screens.first(where: { s in
        let r = s.frame
        return p.y >= r.maxY - 6 && p.y <= r.maxY && abs(p.x - r.midX) <= 100
      })
    else {
      suppressed = false
      return
    }
    guard !suppressed else { return }
    let region = SnapRegion(
      screen.frame, visible: screen.visibleFrame, multiple: NSScreen.screens.count > 1)
    approach(region, p: p, front: NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0)
  }
  func approach(_ region: SnapRegion, p: NSPoint, front: pid_t) {
    if let bar {
      if !bar.follow(p) { dismiss() }
      return
    }
    guard options.layoutEnabled, grid == nil, !loading else { return }
    guard region.triggers(p) else {
      suppressed = false
      return
    }
    guard !suppressed else { return }
    pid = front
    let bar = SnapBar(region)
    bar.choose = { [weak self] in self?.apply($0) }
    self.bar = bar
    panel?.dismiss()
    let sheet = WindowOverlay(bar, rect: region.panel, snap: true)
    window = sheet
    sheet.show(live: live)
    if live {
      let timer = Timer(
        timeInterval: 0.06, target: self, selector: #selector(watch), userInfo: nil, repeats: true)
      watchdog = timer
      RunLoop.main.add(timer, forMode: .common)
    }
  }
  @objc private func watch() { if bar != nil { pointer() } }
  private func apply(_ zone: String) {
    let target = pid
    dismiss()
    guard live else { return }
    let plan = WindowLayout()
    let w = UInt32(clamping: options.customWidth)
    let h = UInt32(clamping: options.customHeight)
    Task { [weak panel] in
      do { try await plan.apply(pid: target, zone: zone, width: w, height: h) } catch {
        panel?.message(error.localizedDescription, error: true)
      }
    }
  }

  func invoke() {
    guard live, options.switcherEnabled else { return }
    guard let screen = NSScreen.atPointer else { return }
    // 第一次真正唤出时再观察使用序，未用过切换器的会话无后台窗口采集。
    if !activation {
      NSWorkspace.shared.notificationCenter.addObserver(
        self, selector: #selector(activated(_:)),
        name: NSWorkspace.didActivateApplicationNotification, object: nil)
      activation = true
    }
    let front = NSWorkspace.shared.frontmostApplication?.processIdentifier
    open(
      front: front, screen: screen.frame, hold: Self.modifier(NSEvent.modifierFlags),
      thumbnails: CGPreflightScreenCaptureAccess())
  }
  // 默认按住 Option。改绑后跟随实际按下的主修饰键，快速点按在枚举返回时直接提交。
  static func modifier(_ flags: NSEvent.ModifierFlags) -> NSEvent.ModifierFlags {
    for key in [NSEvent.ModifierFlags.option, .command, .control, .shift] where flags.contains(key)
    { return key }
    return .option
  }
  func open(front: pid_t?, screen: NSRect, hold: NSEvent.ModifierFlags, thumbnails: Bool) {
    guard options.switcherEnabled else { return }
    if let grid {
      grid.move(1)
      return
    }
    if loading {
      steps += 1
      return
    }
    if bar != nil { dismiss() }
    prefetch?.cancel()
    prefetch = nil
    steps = 0
    released = false
    held = hold
    let launcher = panel?.isVisible == true
    pending = Task { [weak self, ledger] in
      do {
        let list = try await ledger.list(front: front, launcher: launcher)
        guard let self, !Task.isCancelled else { return }
        pending = nil
        guard !list.rows.isEmpty else { return }
        present(list, screen: screen, thumbnails: thumbnails)
      } catch {
        guard !Task.isCancelled else { return }
        self?.pending = nil
        self?.panel?.message(error.localizedDescription, error: true)
      }
    }
  }
  private func present(_ list: WindowList, screen: NSRect, thumbnails: Bool) {
    if thumbnails { cache.retain(Set(list.rows.map(\.wid))) } else { cache.clear() }
    let grid = SwitchGrid(list, screen: screen, thumbnails: thumbnails, cache: cache, steps: steps)
    self.grid = grid
    grid.select = { [weak self] in self?.choose($0) }
    grid.close = { [weak self] in self?.close($0) }
    panel?.dismiss()
    if released || (live && !NSEvent.modifierFlags.contains(held)) {
      confirm()
      return
    }
    let sheet = WindowOverlay(grid.makeRoot(), rect: grid.panelRect, snap: false)
    window = sheet
    sheet.key = { [weak self] in self?.key($0) }
    sheet.modifiers = { [weak self] in self?.modifiers($0) }
    sheet.outside = { [weak self] in self?.dismiss() }
    sheet.moved = { [weak grid] p in
      guard let grid else { return }
      grid.hover(grid.convert(p, from: nil))
    }
    sheet.show(live: live)
    if live {
      eventMonitor = NSEvent.addGlobalMonitorForEvents(matching: [
        .flagsChanged, .leftMouseDown, .rightMouseDown, .otherMouseDown,
      ]) { [weak self] e in
        if e.type != .flagsChanged {
          self?.dismiss()
        } else {
          self?.modifiers(e.modifierFlags)
        }
      }
      if !NSEvent.modifierFlags.contains(held) {
        confirm()
        return
      }
    }
    if thumbnails { refresh(grid) }
  }
  func modifiers(_ flags: NSEvent.ModifierFlags) {
    guard !held.isEmpty, !flags.contains(held) else { return }
    released = true
    if grid != nil { confirm() }
  }
  private func key(_ event: NSEvent) {
    guard let grid else { return }
    switch event.keyCode {
    case 53: dismiss()
    case 36, 76: confirm()
    case 124, 48: grid.move(1)
    case 123: grid.move(-1)
    case 125: grid.move(1, vertical: true)
    case 126: grid.move(-1, vertical: true)
    case 13 where !event.modifierFlags.intersection([.control, .command]).isEmpty:
      if let row = grid.current { close(row) }
    default: break
    }
  }
  private func confirm() { if let row = grid?.current, !closing { choose(row) } }
  private func choose(_ row: RawWindow) {
    guard grid != nil, !closing else { return }
    dismiss()
    Task { [weak panel, ledger] in
      do { try await ledger.focus(pid: row.pid, wid: row.wid) } catch {
        panel?.message(error.localizedDescription, error: true)
      }
    }
  }
  private func close(_ row: RawWindow) {
    guard let grid, !closing else { return }
    closeTask = Task { [weak self, weak grid, ledger] in
      do {
        try await ledger.close(pid: row.pid, wid: row.wid)
        guard let self, let grid, !Task.isCancelled, self.grid === grid else { return }
        closeTask = nil
        grid.remove(row.wid)
        if grid.rows.isEmpty { dismiss() } else if released { confirm() }
      } catch {
        guard let self, !Task.isCancelled else { return }
        closeTask = nil
        panel?.message(error.localizedDescription, error: true)
        if released { dismiss() }
      }
    }
  }
  func dismiss() {
    watchdog?.invalidate()
    watchdog = nil
    if let eventMonitor {
      NSEvent.removeMonitor(eventMonitor)
      self.eventMonitor = nil
    }
    if bar != nil { suppressed = true }
    bar = nil
    held = []
    released = false
    pending?.cancel()
    pending = nil
    closeTask?.cancel()
    closeTask = nil
    paint?.cancel()
    paint = nil
    grid?.stop()
    grid = nil
    window?.finish()
    window = nil
  }

  // 窗口展开时按顺序逐张送达，首轮没采到的收起窗口沿用压缩缓存。每秒最多更新六张。
  private func refresh(_ grid: SwitchGrid) {
    let order = grid.rows.map(\.wid)
    paint = Task { [weak grid, ledger] in
      var valid = Set<UInt32>()
      for id in order {
        guard !Task.isCancelled else { return }
        if let image = try? await ledger.thumbnail(wid: id), !Task.isCancelled {
          grid?.update(image, id: id)
          valid.insert(id)
        }
      }
      var next = 0
      while !Task.isCancelled && !valid.isEmpty {
        do { try await Task.sleep(for: .seconds(1)) } catch { return }
        guard let shown = try? await ledger.targets(front: nil, cached: [], background: false)
        else { return }
        let ids = Set(shown).intersection(valid)
        var count = 0
        for _ in order.indices {
          guard !Task.isCancelled, count < 6 else { break }
          let id = order[next]
          next = (next + 1) % order.count
          guard ids.contains(id), grid?.rows.contains(where: { $0.wid == id }) == true else {
            continue
          }
          count += 1
          if let image = try? await ledger.thumbnail(wid: id), !Task.isCancelled {
            grid?.update(image, id: id)
          }
        }
      }
    }
  }

  @objc private func activated(_ note: Notification) {
    guard let app = note.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication,
      app.processIdentifier != getpid(), options.switcherEnabled
    else { return }
    let pid = app.processIdentifier
    Task { [ledger] in try? await ledger.activated(pid: pid) }
    prefetch?.cancel()
    guard !loading, grid == nil else { return }
    guard CGPreflightScreenCaptureAccess() else {
      cache.clear()
      return
    }
    prefetch = Task { [cache, ledger] in
      do { try await Task.sleep(for: .milliseconds(800)) } catch { return }
      guard
        var pending = try? await ledger.targets(
          front: pid, cached: cache.identifiers, background: true)
      else { return }
      for round in 0..<3 {
        if pending.isEmpty || Task.isCancelled { return }
        if round > 0 {
          do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
        }
        var failed = [UInt32]()
        for id in pending {
          guard !Task.isCancelled else { return }
          if let image = try? await ledger.thumbnail(wid: id), !Task.isCancelled {
            cache.insert(image, for: id)
          } else {
            failed.append(id)
          }
        }
        pending = failed
      }
    }
  }
}
