import AppKit
import Launcher

/// 原图直接交给 Core Animation。鼠标移动时只改四块遮罩、边界和放大镜。
@MainActor final class SelectionChrome {
  let root: Canvas
  private let background = CALayer()
  private let shades = (0..<4).map { _ in
    Surface(.zero, radius: 0, fill: .pair(NSColor(0, 0, 0, 0.55), NSColor(0, 0, 0, 0.65)))
  }
  private let horizontal = Surface(.zero, radius: 0, fill: Style.accent.withAlphaComponent(0.8))
  private let vertical = Surface(.zero, radius: 0, fill: Style.accent.withAlphaComponent(0.8))
  private let border = Surface(.zero, radius: 0, fill: .clear, edge: Style.accent)
  private let size = NSTextField.caption("", size: 12, alignment: .center)
  private let lens = Lens(frame: NSRect(x: 0, y: 0, width: 120, height: 144))
  private var hovered: NSRect?
  private let grips = (0..<8).map { _ in Surface(.zero, radius: 2, fill: .white, edge: Style.accent)
  }
  private let handles = (0..<10).map { ShapeHandle($0) }
  private let tips: Canvas
  private let stage = Canvas()
  private var marks = [MarkLayer]()
  private let source: CaptureFrame
  init(_ capture: CaptureFrame, restore: Bool) {
    tips = instructions(restore: restore)
    source = capture
    root = Canvas(frame: capture.bounds)
    root.wantsLayer = true
    background.frame = root.bounds
    background.contents = capture.image
    background.contentsGravity = .resize
    root.layer?.addSublayer(background)
    for view in shades + [horizontal, vertical, border] { root.addSubview(view) }
    root.cover(stage)
    size.drawsBackground = true
    size.backgroundColor = Style.surface
    size.wantsLayer = true
    size.layer?.cornerRadius = 4
    size.layer?.masksToBounds = true
    root.addSubview(size)
    for grip in grips { root.addSubview(grip) }
    for handle in handles { root.addSubview(handle) }
    lens.captureShadow()
    root.addSubview(lens)
    tips.frame.origin = NSPoint(
      x: root.bounds.midX - tips.frame.width / 2, y: root.bounds.height - 58)
    root.addSubview(tips)
  }
  func appear() {
    tips.isHidden = true
    tips.setPopupVisible(true)
  }
  func dispose() {
    background.contents = nil
    root.subviews = []
    marks = []
  }
  func render(_ shapes: [Mark], clip: NSRect?, changing: Int?, editing: Int?) {
    while marks.count > shapes.count { marks.removeLast().removeFromSuperview() }
    for (i, shape) in shapes.enumerated() {
      if i == marks.count {
        let mark = MarkLayer(shape, source: source)
        marks.append(mark)
        stage.addSubview(mark)
      } else if changing == nil || changing == i {
        marks[i].mark = shape
        marks[i].needsDisplay = true
      } else {
        continue
      }
      marks[i].isHidden = editing == i
      let frame = shape.extent.integral.intersection(clip ?? root.bounds)
      marks[i].frame = frame.isNull ? .zero : frame
    }
  }

  func track(_ pointer: NSPoint) {
    let box = source.windows.first { $0.contains(pointer) }
    if box != hovered {
      update(
        box: box, active: false, pointer: pointer, chosen: nil, tools: false, scrolling: false,
        grip: nil, resizing: false, avoiding: nil)
      return
    }
    // 在同一窗口内移动时，遮罩、尺寸标签和控件都不变。
    moveCrosshair(to: pointer)
    lens.move(pointer, source: source, avoiding: tips.frame)
  }
  private func moveCrosshair(to pointer: NSPoint) {
    horizontal.frame = NSRect(x: 0, y: pointer.y - 0.5, width: root.bounds.width, height: 1)
    vertical.frame = NSRect(x: pointer.x - 0.5, y: 0, width: 1, height: root.bounds.height)
  }
  func update(
    box: NSRect?, active: Bool, pointer: NSPoint, chosen: Mark?, tools: Bool, scrolling: Bool,
    grip: Int?, resizing: Bool, avoiding toolbar: NSRect?
  ) {
    hovered = box
    let r = root.bounds
    let hole = box ?? .zero
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    background.isHidden = scrolling
    stage.isHidden = scrolling
    shades[0].frame = NSRect(x: 0, y: 0, width: r.width, height: hole.minY)
    shades[1].frame = NSRect(x: 0, y: hole.maxY, width: r.width, height: r.height - hole.maxY)
    shades[2].frame = NSRect(x: 0, y: hole.minY, width: hole.minX, height: hole.height)
    shades[3].frame = NSRect(
      x: hole.maxX, y: hole.minY, width: r.width - hole.maxX, height: hole.height)
    border.isHidden = box == nil
    border.frame = hole.insetBy(dx: -0.5, dy: -0.5)
    tips.setPopupVisible(!active)
    horizontal.isHidden = active && (!resizing || grip == 3 || grip == 4)
    vertical.isHidden = active && (!resizing || grip == 1 || grip == 6)
    moveCrosshair(to: pointer)
    size.isHidden = box == nil || scrolling
    if let box {
      size.stringValue = "\(Int(box.width.rounded()))×\(Int(box.height.rounded()))"
      let w = min(
        125,
        ceil(size.stringValue.textWidth())
          + 12)
      let above = active && box.maxY + 52 > r.maxY && box.minY >= 52
      size.frame = NSRect(
        x: max(8, min(r.maxX - w - 8, box.minX)),
        y: box.minY >= 28 && !above ? box.minY - 28 : box.minY + 8,
        width: w, height: 20)
    }
    for (v, p) in zip(grips, hole.grips) {
      v.isHidden = !active || !tools || scrolling
      v.frame = NSRect(x: p.x - 4, y: p.y - 4, width: 8, height: 8)
    }
    let controls = chosen?.handles ?? []
    for (i, v) in handles.enumerated() {
      v.isHidden = i >= controls.count || !tools || scrolling
      if !v.isHidden {
        let p = controls[i]
        let r: CGFloat = i < 8 ? 5 : 6
        v.frame = NSRect(x: p.x - r, y: p.y - r, width: r * 2, height: r * 2)
      }
    }
    lens.isHidden = active && (grip == nil || !tools || scrolling)
    if !lens.isHidden {
      let anchor = !resizing ? grip.map { hole.grips[$0] } : nil
      lens.move(anchor ?? pointer, source: source, avoiding: active ? toolbar : tips.frame)
    }
  }
  var lensFrame: NSRect? {
    lens.isHidden ? nil : lens.frame
  }
}

private final class Lens: NSView {
  private var crop: CGImage?
  private var sample = NSRect.zero
  private var color = ""
  override var isFlipped: Bool { true }
  func move(_ p: NSPoint, source: CaptureFrame, avoiding panel: NSRect?) {
    let w = bounds.width
    let h = bounds.height
    let screen = source.bounds
    let x = p.x >= w + 20 ? p.x - w - 20 : p.x + 20
    let below = p.y + 20
    let above = p.y - h - 20
    var y = below + h <= screen.height ? below : above
    if let panel {
      let keepOut = panel.insetBy(dx: -8, dy: -8)
      if keepOut.intersects(NSRect(x: x, y: y, width: w, height: h)) {
        // 保持取样点不动，先翻到指针另一侧。临近屏边时紧贴工具栏外沿。
        y =
          [above, below, keepOut.minY - h, keepOut.maxY].first {
            $0 >= 0 && $0 + h <= screen.height && ($0 + h <= keepOut.minY || $0 >= keepOut.maxY)
          } ?? y
      }
    }
    setFrameOrigin(NSPoint(x: max(0, min(screen.width - w, x)), y: max(0, y)))
    let region = NSRect(x: p.x - 15, y: p.y - 15, width: 30, height: 30)
    let available = region.intersection(source.bounds)
    sample = NSRect(
      x: 4 * (available.minX - region.minX), y: 4 * (region.maxY - available.maxY),
      width: 4 * available.width, height: 4 * available.height)
    crop = source.image.cropping(to: source.pixels(available))
    color = source.color(p)
    needsDisplay = true
  }
  override func draw(_ dirtyRect: NSRect) {
    guard let c = NSGraphicsContext.current?.cgContext, let crop else { return }
    let path = NSBezierPath(roundedRect: bounds, xRadius: 10, yRadius: 10)
    path.addClip()
    Style.surface.setFill()
    bounds.fill()
    c.saveGState()
    c.interpolationQuality = .none
    c.translateBy(x: 0, y: 120)
    c.scaleBy(x: 1, y: -1)
    c.draw(crop, in: sample)
    c.restoreGState()
    Style.accent.withAlphaComponent(0.8).setFill()
    NSRect(x: 59.5, y: 0, width: 1, height: 120).fill()
    NSRect(x: 0, y: 59.5, width: 120, height: 1).fill()
    let hex = Int(color.dropFirst(), radix: 16) ?? 0
    NSRect(x: 21, y: 126, width: 12, height: 12).rounded(
      1, fill: NSColor(CGFloat(hex >> 16), CGFloat((hex >> 8) & 255), CGFloat(hex & 255)),
      edge: Style.divider)
    color.paint(in: NSRect(x: 41, y: 124, width: 75, height: 16), size: 12)
    NSColor.black.withAlphaComponent(0.36).setStroke()
    NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 9.5, yRadius: 9.5).stroke()
    NSColor.white.withAlphaComponent(0.55).setStroke()
    NSBezierPath(roundedRect: bounds.insetBy(dx: 1.5, dy: 1.5), xRadius: 8.5, yRadius: 8.5).stroke()
  }
}
