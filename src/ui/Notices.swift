import AppKit

/// 只给正在展示的消息创建窗口。后续消息按到达顺序等待前一条完全退场。
@MainActor final class Notices {
  private struct Notice {
    let text: String
    let error: Bool
    let seconds: Double
    let screen: NSScreen
  }
  private let minimum: TimeInterval = 1
  private var waiting = [Notice]()
  private var current: NSPanel?
  private var timer: Timer?
  private var earliest = Date.distantPast
  #if VERIFY
    var latest: NSPanel? { current }
    private(set) var received = 0
    var queued: [String] { waiting.map(\.text) }
  #endif

  func display(_ text: String, error: Bool, seconds: Double, screen: NSScreen?) {
    guard !text.isEmpty, let screen = screen ?? NSScreen.main else { return }
    // 系统错误可能携带整份日志。入队前限制文本，显示时再按实际字宽收束行数。
    let notice = Notice(
      text: String(text.prefix(512)), error: error, seconds: seconds, screen: screen)
    #if VERIFY
      received += 1
    #endif
    guard current != nil else {
      present(notice)
      return
    }
    waiting.append(notice)
    if waiting.count == 1 { timer?.fireDate = earliest }
  }

  private func present(_ notice: Notice) {
    let display = notice.screen.cgDirectDisplayID
    let screen =
      NSScreen.screens.first { $0.cgDirectDisplayID == display } ?? NSScreen.main ?? notice.screen
    var area = screen.visibleFrame
    #if VERIFY
      area = ReplaySurface.position(area)
    #endif
    let row = Self.row(notice.text, error: notice.error)
    current = row
    let target = NSRect(
      x: area.midX - row.frame.width / 2,
      y: area.maxY - 40 - row.frame.height, width: row.frame.width, height: row.frame.height)
    row.animationBehavior = .none
    row.setFrameOrigin(target.origin)
    #if VERIFY
      if ReplaySurface.enabled { ReplaySurface.show(row) }
    #else
      row.orderFrontRegardless()
    #endif
    row.animatePanel(enter: true) { [weak self, seconds = notice.seconds] in self?.hold(seconds) }
  }

  private func hold(_ seconds: Double) {
    earliest = Date(timeIntervalSinceNow: minimum)
    let duration = waiting.isEmpty ? max(minimum, seconds) : minimum
    let timer = Timer(timeInterval: duration, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.dismiss() }
    }
    self.timer = timer
    RunLoop.main.add(timer, forMode: .common)
  }

  private func dismiss() {
    guard let row = current else { return }
    timer = nil
    row.animatePanel(enter: false) { [weak self] in
      row.orderOut(nil)
      guard let self else { return }
      self.current = nil
      if !self.waiting.isEmpty { self.present(self.waiting.removeFirst()) }
    }
  }
  private static func row(_ text: String, error: Bool) -> NSPanel {
    let icon: CGFloat = 16
    let width: CGFloat = 336
    let label = NSTextField(wrappingLabelWithString: text)
    label.font = Style.overlayTitle
    label.maximumNumberOfLines = 4
    label.cell?.truncatesLastVisibleLine = true
    let measured =
      label.cell?.cellSize(
        forBounds: NSRect(x: 0, y: 0, width: width, height: .greatestFiniteMagnitude))
      ?? label.intrinsicContentSize
    let w = min(width, max(1, ceil(measured.width)))
    let h = ceil(measured.height)
    let textX = Style.inset + icon + Style.spacing
    let bounds = NSRect(
      x: 0, y: 0, width: textX + w + Style.inset, height: max(36, h + 2 * Style.spacing))
    let row = NSPanel(
      contentRect: bounds, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
      defer: true)
    row.isReleasedWhenClosed = false
    row.level = .init(rawValue: NSWindow.Level.statusBar.rawValue + 2)
    row.collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
    row.hidesOnDeactivate = false
    row.isOpaque = false
    row.backgroundColor = .clear
    row.hasShadow = true
    row.ignoresMouseEvents = true
    let shell = Canvas(frame: bounds)
    shell.addWindowBackground()
    let image = NSImageView()
    image.image = NSImage(
      systemSymbolName: error ? "exclamationmark.triangle.fill" : "checkmark.circle.fill",
      accessibilityDescription: nil)
    image.symbolConfiguration = .init(pointSize: Style.iconSize, weight: .medium)
    image.imageScaling = .scaleProportionallyUpOrDown
    image.contentTintColor = error ? Style.danger : Style.accent
    shell.place(image, Style.inset, bounds.midY - icon / 2, icon, icon)
    shell.place(label, textX, bounds.midY - h / 2, w, h)
    row.contentView = shell
    return row
  }
}
