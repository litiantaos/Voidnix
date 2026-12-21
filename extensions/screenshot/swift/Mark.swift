import Accelerate
import AppKit
import Launcher

enum Brush: Int, CaseIterable { case rectangle, line, arrow, text, blur }

struct Pen {
  static let colors: [NSColor] = [
    NSColor(255, 59, 48), NSColor(255, 149, 0), NSColor(255, 204, 0),
    NSColor(52, 199, 89), NSColor(0, 122, 255), NSColor(88, 86, 214), NSColor(175, 82, 222), .white,
    .black,
  ]
  var color = 0
  var width: CGFloat = 3
  var font: CGFloat = 24
  var blur: CGFloat = 15
  var filled = false
  var textOnly = false
  var ink: NSColor { Self.colors[color] }
  var textColor: NSColor { filled ? ([1, 2, 3, 7].contains(color) ? .black : .white) : ink }
}

extension NSPoint {
  func limited(to r: NSRect) -> NSPoint {
    NSPoint(x: min(max(x, r.minX), r.maxX), y: min(max(y, r.minY), r.maxY))
  }
  func constrained(from origin: NSPoint, line: Bool) -> NSPoint {
    let dx = x - origin.x
    let dy = y - origin.y
    let ratio = abs(dy) / (dx == 0 ? 1 : abs(dx))
    if line && ratio < 0.414 { return NSPoint(x: x, y: origin.y) }
    if line && ratio > 2.414 { return NSPoint(x: origin.x, y: y) }
    let side = min(abs(dx), abs(dy))
    return origin.offset(dx < 0 ? -side : side, dy < 0 ? -side : side)
  }
  func rotated(_ angle: CGFloat, around p: NSPoint) -> NSPoint {
    let c = cos(angle)
    let s = sin(angle)
    let dx = x - p.x
    let dy = y - p.y
    return NSPoint(x: p.x + dx * c - dy * s, y: p.y + dx * s + dy * c)
  }
  func offset(_ dx: CGFloat, _ dy: CGFloat) -> NSPoint { NSPoint(x: x + dx, y: y + dy) }
}
extension NSRect {
  init(_ a: NSPoint, _ b: NSPoint) {
    self.init(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(a.x - b.x), height: abs(a.y - b.y))
  }
  var centerPoint: NSPoint { NSPoint(x: midX, y: midY) }
  var grips: [NSPoint] {
    [
      NSPoint(x: minX, y: minY), NSPoint(x: midX, y: minY), NSPoint(x: maxX, y: minY),
      NSPoint(x: minX, y: midY), NSPoint(x: maxX, y: midY),
      NSPoint(x: minX, y: maxY), NSPoint(x: midX, y: maxY), NSPoint(x: maxX, y: maxY),
    ]
  }
  func resized(_ handle: Int, to p: NSPoint, minimum: CGFloat = 0) -> NSRect {
    var a = origin
    var b = NSPoint(x: maxX, y: maxY)
    if [0, 3, 5].contains(handle) { a.x = minimum == 0 ? p.x : min(p.x, b.x - minimum) }
    if [2, 4, 7].contains(handle) { b.x = minimum == 0 ? p.x : max(p.x, a.x + minimum) }
    if [0, 1, 2].contains(handle) { a.y = minimum == 0 ? p.y : min(p.y, b.y - minimum) }
    if [5, 6, 7].contains(handle) { b.y = minimum == 0 ? p.y : max(p.y, a.y + minimum) }
    return NSRect(a, b)
  }
  func clampedOrigin(in r: NSRect, dx: CGFloat, dy: CGFloat) -> NSRect {
    NSRect(
      x: max(r.minX, min(r.maxX - width, minX + dx)),
      y: max(r.minY, min(r.maxY - height, minY + dy)), width: width, height: height)
  }
}

@MainActor struct Mark {
  let tool: Brush
  var a, b: NSPoint
  var pen: Pen
  var rotation: CGFloat = 0
  var radius: CGFloat = 0
  var text: TextBlock?
  var box: NSRect { NSRect(a, b) }
  var handles: [NSPoint] {
    switch tool {
    case .rectangle:
      return
        (box.grips + [
          NSPoint(x: box.midX - 10, y: box.minY - 18), NSPoint(x: box.midX + 10, y: box.minY - 18),
        ]).map { $0.rotated(rotation, around: box.centerPoint) }
    case .blur: return box.grips
    case .text: return [NSPoint(x: box.maxX + pen.pad + 4, y: box.midY)]
    case .line, .arrow: return [a, b]
    }
  }
  var extent: NSRect {
    if tool == .text { return box.insetBy(dx: -pen.pad - 2, dy: -2) }
    let margin = tool == .arrow ? max(16, pen.width * 5) : max(pen.width, 4)
    let rotated =
      rotation == 0
      ? box
      : box.grips.reduce(NSRect.null) { r, p in
        r.union(
          NSRect(
            origin: p.rotated(rotation, around: box.centerPoint), size: NSSize(width: 1, height: 1))
        )
      }
    return rotated.insetBy(dx: -margin, dy: -margin)
  }
  func contains(_ point: NSPoint) -> Bool {
    let p = point.rotated(-rotation, around: box.centerPoint)
    let tolerance: CGFloat = 8
    switch tool {
    case .line, .arrow:
      let dx = b.x - a.x
      let dy = b.y - a.y
      let length = dx * dx + dy * dy
      let t = length > 0 ? max(0, min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / length)) : 0
      return hypot(p.x - a.x - t * dx, p.y - a.y - t * dy) < tolerance
    case .rectangle:
      return box.insetBy(dx: -tolerance, dy: -tolerance).contains(p)
        && (min(abs(p.x - box.minX), abs(p.x - box.maxX), abs(p.y - box.minY), abs(p.y - box.maxY))
          < tolerance)
    case .text: return box.insetBy(dx: -tolerance - pen.pad, dy: -tolerance).contains(p)
    case .blur: return box.contains(p)
    }
  }
  func moved(_ dx: CGFloat, _ dy: CGFloat) -> Mark {
    var next = self
    next.a = a.offset(dx, dy)
    next.b = b.offset(dx, dy)
    return next
  }
  func adjusted(_ i: Int, to point: NSPoint, from origin: NSPoint, shift: Bool) -> Mark {
    var next = self
    let dx = point.x - origin.x
    let dy = point.y - origin.y
    switch tool {
    case .line, .arrow:
      let end = (i == 0 ? a : b).offset(dx, dy)
      let target = shift ? end.constrained(from: i == 0 ? b : a, line: true) : end
      if i == 0 { next.a = target } else { next.b = target }
    case .text: break
    case .rectangle, .blur:
      let center = box.centerPoint
      let offset = NSPoint(x: dx, y: dy).rotated(-rotation, around: .zero)
      if i == 9 {
        let value =
          rotation + atan2(point.y - center.y, point.x - center.x)
          - atan2(origin.y - center.y, origin.x - center.x)
        let step = CGFloat.pi / 12
        next.rotation = shift ? (value / step).rounded() * step : value
      } else if i == 8 {
        let delta = (offset.y - offset.x) / sqrt(2)
        next.radius = max(0, min(min(box.width, box.height) / 2, (radius + delta).rounded()))
      } else {
        let r = box.resized(i, to: box.grips[i].offset(offset.x, offset.y), minimum: 4)
        let c = r.centerPoint.rotated(rotation, around: center)
        next.a = c.offset(-r.width / 2, -r.height / 2)
        next.b = c.offset(r.width / 2, r.height / 2)
      }
    }
    return next
  }
  func draw(in source: CaptureFrame) {
    guard let context = NSGraphicsContext.current?.cgContext else { return }
    context.saveGState()
    defer { context.restoreGState() }
    pen.ink.set()
    context.setLineCap(.round)
    context.setLineWidth(pen.width)
    switch tool {
    case .rectangle:
      let r = max(0, min(radius, box.width / 2, box.height / 2))
      context.translateBy(x: box.midX, y: box.midY)
      context.rotate(by: rotation)
      context.translateBy(x: -box.midX, y: -box.midY)
      context.addPath(CGPath(roundedRect: box, cornerWidth: r, cornerHeight: r, transform: nil))
      context.strokePath()
    case .line, .arrow:
      let angle = atan2(b.y - a.y, b.x - a.x)
      let length = max(12, pen.width * 4)
      let p = b.offset(-length * cos(angle - 0.42), -length * sin(angle - 0.42))
      let q = b.offset(-length * cos(angle + 0.42), -length * sin(angle + 0.42))
      context.move(to: a)
      context.addLine(to: tool == .line ? b : NSRect(p, q).centerPoint)
      context.strokePath()
      if tool == .arrow {
        context.addLines(between: [b, p, q])
        context.closePath()
        context.fillPath()
      }
    case .text:
      if pen.filled { box.insetBy(dx: -pen.pad, dy: 0).rounded(pen.corner, fill: pen.ink) }
      text?.draw(at: a)
    case .blur:
      let bounds = box.intersection(source.bounds)
      guard bounds.width > 1, bounds.height > 1,
        let image = source.image.cropping(to: source.pixels(bounds))
      else { return }
      if pen.textOnly {
        guard let lines = source.textLines?.filter({ $0.intersects(bounds) }), !lines.isEmpty else {
          return
        }
        context.clip(to: lines)
      }
      let radius = UInt32(min(100, max(1, (pen.blur * source.scale).rounded())))
      let blurred = blur(image, radius: radius)
      context.translateBy(x: bounds.minX, y: bounds.maxY)
      context.scaleBy(x: 1, y: -1)
      let rect = CGRect(origin: .zero, size: bounds.size)
      if let blurred {
        context.draw(blurred, in: rect)
      } else {
        context.setFillColor(NSColor.gray.cgColor)
        context.fill(rect)
      }
    }
  }
}

/// 与原有三遍方框模糊相同的边界延拓，只给实际选中的像素分配临时缓冲。
private func blur(_ image: CGImage, radius: UInt32) -> CGImage? {
  let w = image.width
  let h = image.height
  guard let a = bitmap(w, h), let b = bitmap(w, h) else { return nil }
  a.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
  var from = vImage_Buffer(data: a.data, height: UInt(h), width: UInt(w), rowBytes: a.bytesPerRow)
  var to = vImage_Buffer(data: b.data, height: UInt(h), width: UInt(w), rowBytes: b.bytesPerRow)
  let kernel = radius * 2 + 1
  for _ in 0..<3 {
    guard
      vImageBoxConvolve_ARGB8888(
        &from, &to, nil, 0, 0, kernel, kernel, nil, vImage_Flags(kvImageEdgeExtend))
        == kvImageNoError
    else { return nil }
    swap(&from, &to)
  }
  return withExtendedLifetime(a) { b.makeImage() }
}

final class MarkLayer: NSView {
  let source: CaptureFrame
  var mark: Mark
  init(_ mark: Mark, source: CaptureFrame) {
    self.mark = mark
    self.source = source
    super.init(frame: mark.extent.integral)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override var isFlipped: Bool { true }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func draw(_ rect: NSRect) {
    guard let c = NSGraphicsContext.current?.cgContext else { return }
    c.translateBy(x: -frame.minX, y: -frame.minY)
    mark.draw(in: source)
  }
}
