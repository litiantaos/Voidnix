import AppKit
import Launcher

/// 鼠标以 Cocoa 的全局坐标进入屏顶中间 200×6 的热区，区域命中在面板内换成左上原点。
struct SnapRegion {
  let screen: NSRect
  let panel: NSRect
  let multiple: Bool
  init(_ frame: NSRect, visible: NSRect, multiple: Bool) {
    screen = frame
    self.multiple = multiple
    let w: CGFloat = multiple ? 420 : 352
    panel = NSRect(x: frame.midX - w / 2, y: visible.maxY - 88, width: w, height: 80)
  }
  func triggers(_ p: NSPoint) -> Bool {
    abs(p.x - screen.midX) <= 100 && p.y >= screen.maxY - 6 && p.y <= screen.maxY
  }
  func inside(_ p: NSPoint) -> Bool { panel.insetBy(dx: -10, dy: -10).contains(p) }
  func approaching(_ p: NSPoint) -> Bool {
    abs(p.x - panel.midX) <= panel.width / 2 + 10 && p.y >= panel.minY - 10 && p.y <= screen.maxY
  }
  func local(_ p: NSPoint) -> NSPoint { NSPoint(x: p.x - panel.minX, y: panel.maxY - p.y) }
}

final class SnapBar: NSView {
  private static let hover = Style.wash(0.22, 0.2)
  override var isFlipped: Bool { true }
  let region: SnapRegion
  private(set) var zones = [(name: String, rect: NSRect)]()
  private(set) var hovered: String? { didSet { if oldValue != hovered { needsDisplay = true } } }
  private var entered = false
  private var shown = ProcessInfo.processInfo.systemUptime
  var choose: ((String) -> Void)?
  init(_ region: SnapRegion) {
    self.region = region
    super.init(frame: NSRect(origin: .zero, size: region.panel.size))
    func grid(_ col: Int, _ columns: Int, _ names: String...) {
      let rows = names.count / columns
      let w = 50 / CGFloat(columns) - 2
      let h = 50 / CGFloat(rows) - 2
      for (i, name) in names.enumerated() {
        let x = 17 + CGFloat(col) * 68 + CGFloat(i % columns) * (w + 2)
        let y = 16 + CGFloat(i / columns) * (h + 2)
        zones.append((name, NSRect(x: x, y: y, width: w, height: h)))
      }
    }
    grid(0, 2, "top-left", "top-right", "bottom-left", "bottom-right")
    grid(1, 1, "top", "bottom")
    grid(2, 2, "left", "right")
    grid(3, 1, "fullscreen")
    let side = 23 * CGFloat(0.78)
    zones.append(("center", NSRect(x: 245 - side / 2, y: 40 - side / 2, width: side, height: side)))
    grid(4, 1, "custom")
    if region.multiple { grid(5, 2, "prev-display", "next-display") }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func hit(_ point: NSPoint) -> String? {
    zones.last { $0.rect.contains(point) }?.name
  }
  /// 离开触发区后给指针两秒穿过菜单栏。进入面板后立即按实际命中收起。
  func follow(_ global: NSPoint, now: Double = ProcessInfo.processInfo.systemUptime) -> Bool {
    if region.inside(global) {
      entered = true
      hovered = hit(region.local(global))
      return true
    }
    return !entered && region.approaching(global) && now - shown < 2
  }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func mouseDown(with event: NSEvent) {
    if let name = hit(convert(event.locationInWindow, from: nil)) { choose?(name) }
  }
  override func draw(_ dirtyRect: NSRect) {
    func tile(_ rect: NSRect, outset: CGFloat = 0) -> NSBezierPath {
      let radius = min(rect.width, rect.height) * Style.windowRadius / bounds.height + outset
      return NSBezierPath(
        roundedRect: rect.insetBy(dx: -outset, dy: -outset), xRadius: radius, yRadius: radius)
    }
    for (name, r) in zones {
      let chosen = hovered == name
      let path = tile(r)
      if name == "fullscreen", let cut = zones.first(where: { $0.name == "center" }) {
        path.windingRule = .evenOdd
        path.append(tile(cut.rect, outset: 2))
      }
      (chosen ? Self.hover : Style.track).setFill()
      path.fill()
      guard name == "custom" || name.hasSuffix("-display") else { continue }
      let line = NSBezierPath()
      line.lineWidth = name == "custom" ? 1.5 : 1.2
      line.lineJoinStyle = .round
      line.lineCapStyle = .round
      if name == "custom" {
        for x: CGFloat in [-1, 1] {
          for y: CGFloat in [-1, 1] {
            line.move(to: NSPoint(x: r.midX + 8 * x, y: r.midY + 3 * y))
            line.appendArc(
              from: NSPoint(x: r.midX + 8 * x, y: r.midY + 8 * y),
              to: NSPoint(x: r.midX + 3 * x, y: r.midY + 8 * y), radius: 2)
            line.line(to: NSPoint(x: r.midX + 3 * x, y: r.midY + 8 * y))
          }
        }
      } else {
        let d: CGFloat = name == "prev-display" ? 1 : -1
        line.move(to: NSPoint(x: r.midX + 1.6 * d, y: r.midY - 4.8))
        line.line(to: NSPoint(x: r.midX - 3.2 * d, y: r.midY))
        line.line(to: NSPoint(x: r.midX + 1.6 * d, y: r.midY + 4.8))
      }
      Style.muted.setStroke()
      NSGraphicsContext.saveGraphicsState()
      NSGraphicsContext.current?.cgContext.setAlpha(chosen ? 1 : 0.6)
      line.stroke()
      NSGraphicsContext.restoreGraphicsState()
    }
  }
}
