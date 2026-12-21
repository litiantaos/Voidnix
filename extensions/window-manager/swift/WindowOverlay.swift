import AppKit
import Launcher

/// 两个入口共用同一种非激活浮窗。窗口只覆盖卡片区域，不为透明桌面分配全屏位图。
final class WindowOverlay: NSPanel {
  private let snap: Bool
  var outside: (() -> Void)?
  var key: ((NSEvent) -> Void)?
  var moved: ((NSPoint) -> Void)?
  var modifiers: ((NSEvent.ModifierFlags) -> Void)?
  private var shown = 0.0
  private var ending = false
  override var canBecomeKey: Bool { !snap }

  init(_ root: NSView, rect: NSRect, snap: Bool) {
    self.snap = snap
    super.init(
      contentRect: rect, styleMask: [.nonactivatingPanel, .borderless], backing: .buffered,
      defer: true)
    self.isReleasedWhenClosed = false
    becomesKeyOnlyIfNeeded = snap
    isOpaque = false
    backgroundColor = .clear
    hidesOnDeactivate = false
    hasShadow = true
    isMovable = false
    level = NSWindow.Level(rawValue: NSWindow.Level.statusBar.rawValue + 1)
    collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
    animationBehavior = .none
    acceptsMouseMovedEvents = true
    let shell = Canvas(frame: root.bounds)
    shell.addWindowBackground()
    shell.cover(root)
    contentView = shell
    setFrame(rect, display: false)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
    frameRect
  }
  override func sendEvent(_ e: NSEvent) {
    guard !ending else { return }
    switch e.type {
    case .flagsChanged:
      modifiers?(e.modifierFlags)
      return
    case .keyDown:
      key?(e)
      return
    case .mouseMoved: moved?(e.locationInWindow)
    default: break
    }
    super.sendEvent(e)
  }
  override func resignKey() {
    super.resignKey()
    guard !ending, !snap else { return }
    // 主窗退场时焦点可能短暂移交。明确点到外部的事件仍由全局监听立即处理。
    let remaining = max(0, shown + 0.5 - ProcessInfo.processInfo.systemUptime)
    DispatchQueue.main.asyncAfter(deadline: .now() + remaining) { [weak self] in
      guard let self, !ending, !isKeyWindow else { return }
      outside?()
    }
  }
  func show(live: Bool) {
    shown = ProcessInfo.processInfo.systemUptime
    guard live else { return }
    orderFrontRegardless()
    animatePanel(enter: true, fromTop: snap)
    if !snap { makeKey() }
  }
  func finish() {
    guard !ending else { return }
    ending = true
    ignoresMouseEvents = true
    if isKeyWindow { resignKey() }
    animatePanel(enter: false, fromTop: snap) { [self] in
      orderOut(nil)
      contentView = nil
      close()
    }
  }
}
