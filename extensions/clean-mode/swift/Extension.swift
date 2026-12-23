import AppKit
import Launcher

/// 黑窗和事件源同属主线程。只在用户手动开启后创建，退出时一起释放。
@MainActor package final class Feature: NSObject, NativeExtension {
  private weak var panel: Panel?
  private weak var page: CleanPage?
  private var windows = [NSWindow]()
  private var tap: CFMachPort?
  private var source: CFRunLoopSource?
  private var cursor: NSCursor?
  private var timer: Timer?
  private var downAt: TimeInterval?
  private var live = false
  var active: Bool { !windows.isEmpty }

  package init(directory: URL) {}
  package var tool: Tool {
    Tool(
      id: "clean-mode", order: 150, name: localized("清洁模式", "Clean Mode"),
      description: localized("黑屏锁定键鼠，放心清洁", "Black screen and lock input for cleaning"),
      icon: "contrast-2-fill",
      aliases: ["clean", "清洁", "清洗", "亮度", "锁定", "lock", "黑屏", "屏幕清洁", "键盘清洁"],
      page: { [self] _, _ in
        let view = CleanPage(self)
        page = view
        return view
      })
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    #if !VERIFY
      self.live = desktop.live
    #endif
  }

  fileprivate func enable() {
    guard !active else { return }
    let frames: [NSRect]
    #if VERIFY
      frames = displays
    #else
      guard live else { return }
      frames = NSScreen.screens.map(\.frame)
    #endif
    guard !frames.isEmpty else { return }
    if live && !startInput() {
      panel?.message(Privacy.accessibility.prompt)
      return
    }
    for frame in frames {
      let window = NSWindow(
        contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
      window.setFrame(frame, display: false)
      window.level = .screenSaver
      window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      window.isReleasedWhenClosed = false
      window.backgroundColor = .black
      window.isOpaque = true
      window.hasShadow = false
      window.hidesOnDeactivate = false
      window.animationBehavior = .none
      let cover = Cover(frame: NSRect(origin: .zero, size: frame.size))
      cover.mode = self
      window.contentView = cover
      windows.append(window)
    }
    page?.refresh()
    guard live else { return }
    let clear = NSImage(size: NSSize(width: 1, height: 1), flipped: false) { _ in true }
    cursor = NSCursor(image: clear, hotSpot: .zero)
    cursor?.set()
    CGAssociateMouseAndMouseCursorPosition(0)
    for window in windows { window.orderFrontRegardless() }
    cursor?.set()
    // 显示器或登录会话发生变化时，不把旧屏幕坐标下的锁带入新环境。
    NotificationCenter.default.addObserver(
      self, selector: #selector(interrupted),
      name: NSApplication.didChangeScreenParametersNotification, object: nil)
    for name in [NSWorkspace.willSleepNotification, NSWorkspace.sessionDidResignActiveNotification]
    {
      NSWorkspace.shared.notificationCenter.addObserver(
        self, selector: #selector(interrupted), name: name, object: nil)
    }
    let timer = Timer(
      timeInterval: 0.1, target: self, selector: #selector(tick), userInfo: nil, repeats: true)
    timer.tolerance = 0.01
    RunLoop.main.add(timer, forMode: .common)
    self.timer = timer
  }

  private func startInput() -> Bool {
    // 事件回调挂在主运行循环；仅区分事件类型，不取按键内容。
    let callback: CGEventTapCallBack = { _, type, event, context in
      guard let context else { return Unmanaged.passUnretained(event) }
      let mode = Unmanaged<Feature>.fromOpaque(context).takeUnretainedValue()
      let forward = MainActor.assumeIsolated {
        return mode.receive(type, at: ProcessInfo.processInfo.systemUptime)
      }
      if type == .flagsChanged { event.flags = [] }
      return forward ? Unmanaged.passUnretained(event) : nil
    }
    guard
      let port = CGEvent.tapCreate(
        tap: .cgAnnotatedSessionEventTap, place: .headInsertEventTap,
        options: .defaultTap, eventsOfInterest: CGEventMask.max, callback: callback,
        userInfo: Unmanaged.passUnretained(self).toOpaque())
    else { return false }
    guard let source = CFMachPortCreateRunLoopSource(nil, port, 0) else {
      CFMachPortInvalidate(port)
      return false
    }
    self.tap = port
    self.source = source
    CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
    CGEvent.tapEnable(tap: port, enable: true)
    if !CGEvent.tapIsEnabled(tap: port) {
      stopInput()
      return false
    }
    return true
  }
  private func stopInput() {
    if let tap { CGEvent.tapEnable(tap: tap, enable: false) }
    if let source { CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes) }
    if let tap { CFMachPortInvalidate(tap) }
    tap = nil
    source = nil
  }
  /// 事件源和黑窗各自都能完成退出。同一次按下只记第一个时间点。
  @discardableResult fileprivate func receive(_ type: CGEventType, at time: TimeInterval) -> Bool {
    guard active else { return true }
    switch type {
    case .leftMouseDown: if downAt == nil { downAt = time }
    case .leftMouseUp: downAt = nil
    case .tapDisabledByTimeout:
      if let tap { CGEvent.tapEnable(tap: tap, enable: true) }
    case .tapDisabledByUserInput: disable()
    case .mouseMoved, .flagsChanged: break
    default: return false
    }
    return true
  }
  @objc private func tick() {
    checkHold(at: ProcessInfo.processInfo.systemUptime)
    guard active, let tap else { return }
    if !CGEvent.tapIsEnabled(tap: tap) {
      CGEvent.tapEnable(tap: tap, enable: true)
      if !CGEvent.tapIsEnabled(tap: tap) {
        disable()
        return
      }
    }
    let bounds = CGDisplayBounds(CGMainDisplayID())
    if !bounds.isEmpty { CGWarpMouseCursorPosition(CGPoint(x: bounds.midX, y: bounds.midY)) }
    cursor?.set()
  }
  private func checkHold(at time: TimeInterval) {
    if let downAt, time - downAt >= 2 { disable() }
  }
  @objc private func interrupted(_ note: Notification) { disable() }
  private func disable() {
    guard active else { return }
    downAt = nil
    timer?.invalidate()
    timer = nil
    for window in windows { window.orderOut(nil) }
    windows.removeAll()
    if live {
      NotificationCenter.default.removeObserver(self)
      NSWorkspace.shared.notificationCenter.removeObserver(self)
      stopInput()
      CGAssociateMouseAndMouseCursorPosition(1)
      NSCursor.arrow.set()
      cursor = nil
    }
    page?.refresh()
    panel?.dismiss()
  }
  package func finish() -> Task<Void, Never>? {
    disable()
    return nil
  }

  #if VERIFY
    package var displays = [NSRect]()
    package var covers: [NSWindow] { windows }
    package var localOnly: Bool { tap == nil && timer == nil && cursor == nil && !live }
    package func simulate(_ type: CGEventType, time: TimeInterval) -> Bool {
      receive(type, at: time)
    }
    package func advance(_ time: TimeInterval) { checkHold(at: time) }
  #endif
}

private final class Cover: NSView {
  weak var mode: Feature?
  override var isOpaque: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    NSColor.black.setFill()
    dirtyRect.fill()
    let title = NSAttributedString(
      string: localized("清洁模式", "Clean Mode"),
      attributes: [
        .font: Style.overlayTitle,
        .foregroundColor: NSColor.white.withAlphaComponent(0.35),
      ])
    let detail = NSAttributedString(
      string: localized("长按鼠标 / 触控板 2 秒退出", "Hold the mouse or trackpad for 2s to exit"),
      attributes: [
        .font: NSFont.systemFont(ofSize: 11),
        .foregroundColor: NSColor.white.withAlphaComponent(0.2),
      ])
    let symbol: CGFloat = 30
    let heading = title.size()
    let caption = detail.size()
    let height = caption.height + Style.gap + heading.height + Style.inset + symbol
    let y = bounds.midY - height / 2
    detail.draw(at: NSPoint(x: bounds.midX - caption.width / 2, y: y))
    title.draw(at: NSPoint(x: bounds.midX - heading.width / 2, y: y + caption.height + Style.gap))
    let icon = NSImage(systemSymbolName: "moon.zzz.fill", accessibilityDescription: nil)?
      .withSymbolConfiguration(.init(paletteColors: [.white]))
    icon?.draw(
      in: NSRect(
        x: bounds.midX - symbol / 2, y: y + height - symbol, width: symbol, height: symbol),
      from: .zero, operation: .sourceOver, fraction: 0.15)
  }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func mouseDown(with event: NSEvent) {
    mode?.receive(.leftMouseDown, at: event.timestamp)
  }
  override func mouseUp(with event: NSEvent) { mode?.receive(.leftMouseUp, at: event.timestamp) }
}

@MainActor private final class CleanPage: Page {
  private let list = SettingsView()
  private let mode: Feature
  var body: NSView { list }
  init(_ mode: Feature) {
    self.mode = mode
    refresh()
  }
  func refresh() {
    let action = Button.toggle(mode.active) { [weak mode] _ in mode?.enable() }
    list.update([
      Item(
        localized("清洁模式", "Clean Mode"),
        localized(
          "全屏黑屏、键鼠锁定，长按鼠标/触控板 2 秒退出",
          "Full-screen black, input locked. Long-press mouse/trackpad for 2s to exit."),
        group: localized("通用", "General"), control: action)
    ])
  }
  func key(_ event: NSEvent) -> Bool { list.key(event) }
}
