import AppKit

private final class PermissionDrag: NSView, NSDraggingSource {
  private let app = Bundle.main.bundleURL
  private let icon = NSWorkspace.shared.icon(forFile: Bundle.main.bundlePath)
  private let square = NSRect(x: 12, y: 10, width: 40, height: 40)
  private var armed = false
  override var isFlipped: Bool { true }
  override func mouseDown(with event: NSEvent) {
    armed = square.contains(convert(event.locationInWindow, from: nil))
  }
  override func mouseDragged(with event: NSEvent) {
    guard armed else { return }
    armed = false
    let item = NSDraggingItem(pasteboardWriter: app as NSURL)
    item.setDraggingFrame(square, contents: icon)
    beginDraggingSession(with: [item], event: event, source: self)
  }
  func draggingSession(
    _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
  ) -> NSDragOperation { .copy }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(Style.cardRadius, fill: Style.surface, edge: Style.controlEdge)
    icon.draw(in: square)
    localized("将左侧图标拖入上方列表", "Drag the icon to the list above").paint(
      in: NSRect(x: 64, y: 11, width: bounds.width - 76, height: 18), size: 13, weight: .medium)
    localized("然后打开 Voidnix 右侧的开关", "Then enable Voidnix").paint(
      in: NSRect(x: 64, y: 31, width: bounds.width - 76, height: 18), size: 12,
      color: Style.secondary)
  }
}

private final class GrantTip: NSPanel {
  init(_ kind: Privacy, area: NSRect, bounds: NSRect) {
    let content: NSView
    if #available(macOS 27.3, *) {
      let width: CGFloat = Language.english ? 450 : 400
      let card = Canvas(frame: NSRect(x: 0, y: 0, width: width, height: 96))
      let title = NSTextField(
        labelWithString: localized("隐私与安全", "Privacy & Security") + "  ›  " + kind.title)
      title.font = .systemFont(ofSize: 13, weight: .semibold)
      title.textColor = Style.primary
      let hint = NSTextField(
        wrappingLabelWithString: kind.steps(for: Bundle.main.bundleURL.lastPathComponent))
      hint.font = .systemFont(ofSize: 13)
      hint.textColor = Style.secondary
      let h = ceil(
        hint.cell!.cellSize(forBounds: NSRect(x: 0, y: 0, width: width - 28, height: 500)).height)
      card.frame.size.height = h + 54
      card.addWindowBackground()
      card.place(title, 14, 12, width - 28, 20)
      card.place(hint, 14, 38, width - 28, h + 2)
      content = card
    } else {
      content = PermissionDrag(
        frame: NSRect(x: 0, y: 0, width: Language.english ? 340 : 280, height: 60))
    }
    super.init(
      contentRect: content.bounds, styleMask: [.borderless, .nonactivatingPanel],
      backing: .buffered, defer: true)
    isOpaque = false
    backgroundColor = .clear
    hasShadow = true
    hidesOnDeactivate = false
    isReleasedWhenClosed = false
    level = .floating
    if #available(macOS 27.3, *) { ignoresMouseEvents = true }
    contentView = content
    position(area: area, bounds: bounds)
  }
  func position(area: NSRect, bounds: NSRect) {
    let x = max(area.minX, min(area.maxX - frame.width, bounds.midX + 110 - frame.width / 2))
    let below = NSRect(
      x: x, y: bounds.minY - frame.height - 8, width: frame.width, height: frame.height)
    let above = below.offsetBy(dx: 0, dy: bounds.height + frame.height + 16)
    let point =
      [below, above].first(where: area.contains)?.origin
      ?? Panel.avoiding(bounds, in: area, size: frame.size)
    setFrameOrigin(point)
  }
}

#if VERIFY
  extension Privacy {
    @MainActor package func verifyTip(in area: NSRect, avoiding bounds: NSRect) -> NSPanel {
      GrantTip(self, area: area, bounds: bounds)
    }
  }
#endif

extension Panel {
  /// 只在主动授权时查询系统设置的窗口几何，无截图。引导随系统设置移动，遇到授权表单自动避让。
  package func authorize(_ kind: Privacy) async {
    #if VERIFY
      return
    #else
      let wasGranted = kind.granted
      await systemInteraction {
        if !wasGranted, await kind.automatic() { return }
        if Task.isCancelled { return }
        let oldFrame = frame
        let oldLevel = level
        var tip: GrantTip?
        defer {
          tip?.orderOut(nil)
          level = oldLevel
          setFrame(oldFrame, display: true)
          if isVisible { orderFrontRegardless() }
        }
        level = .normal
        guard NSWorkspace.shared.open(kind.settingsURL) else {
          message(localized("无法打开系统设置", "Cannot open System Settings"), error: true)
          return
        }
        var initial: SystemSettings?
        for _ in 0..<40 {
          if Task.isCancelled || !isVisible { return }
          if let info = SystemSettings.current() {
            initial = info
            break
          }
          try? await Task.sleep(for: .milliseconds(100))
        }
        guard let first = initial else { return }
        if let area = NSScreen.screens.first(where: {
          $0.frame.contains(NSPoint(x: first.frame.midX, y: first.frame.midY))
        })?.visibleFrame {
          setFrameOrigin(Self.avoiding(first.frame, in: area, size: frame.size))
          tip = GrantTip(kind, area: area, bounds: first.frame)
          tip?.orderFrontRegardless()
        }
        first.app.activate()
        var settingsFrame = first.frame
        var inactive = 0
        for _ in 0..<600 {
          try? await Task.sleep(for: .seconds(1))
          guard !Task.isCancelled, isVisible, let info = SystemSettings.current() else { return }
          // 选取应用、身份验证、选择范围和重新打开提示都可能各自弹出表单。
          // 一张表单消失不代表授权完成。
          let sheet = !info.windows.subtracting(first.windows).isEmpty
          if !info.app.isActive {
            tip?.orderOut(nil)
            inactive += 1
            if isKeyWindow || inactive >= (sheet ? 30 : 3) { return }
            continue
          }
          inactive = 0
          if sheet {
            tip?.orderOut(nil)
            continue
          }
          if kind.granted != wasGranted { return }
          if info.frame != settingsFrame,
            let area = NSScreen.screens.first(where: {
              $0.frame.contains(NSPoint(x: info.frame.midX, y: info.frame.midY))
            })?.visibleFrame
          {
            settingsFrame = info.frame
            setFrameOrigin(Self.avoiding(info.frame, in: area, size: frame.size))
            tip?.position(area: area, bounds: info.frame)
          }
          if let tip, !tip.isVisible { tip.orderFrontRegardless() }
        }
      }
    #endif
  }

  package static func avoiding(_ other: NSRect, in area: NSRect, size: NSSize) -> NSPoint {
    func clamp(_ p: CGFloat, _ low: CGFloat, _ high: CGFloat) -> CGFloat { max(low, min(high, p)) }
    let y = clamp(other.midY - size.height / 2, area.minY, area.maxY - size.height)
    let x = clamp(other.midX - size.width / 2, area.minX, area.maxX - size.width)
    let candidates = [
      NSPoint(x: other.maxX + 24, y: y), NSPoint(x: other.minX - 24 - size.width, y: y),
      NSPoint(x: area.minX, y: y), NSPoint(x: area.maxX - size.width, y: y),
      NSPoint(x: x, y: area.minY), NSPoint(x: x, y: area.maxY - size.height),
    ]
    func overlap(_ point: NSPoint) -> CGFloat {
      let rect = NSRect(origin: point, size: size).intersection(other)
      return rect.isNull ? 0 : rect.width * rect.height
    }
    return candidates.filter { area.contains(NSRect(origin: $0, size: size)) }.min {
      overlap($0) < overlap($1)
    } ?? area.origin
  }
}
