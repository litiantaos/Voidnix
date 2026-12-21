import AppKit
import Launcher

/// 键帽在同一块坐标平面。两条轴的投影也决定贴字、厚度和引出线。
extension CGPoint {
  fileprivate static func + (p: Self, q: Self) -> Self { .init(x: p.x + q.x, y: p.y + q.y) }
  fileprivate static func - (p: Self, q: Self) -> Self { .init(x: p.x - q.x, y: p.y - q.y) }
  fileprivate static func * (p: Self, k: CGFloat) -> Self { .init(x: p.x * k, y: p.y * k) }
  fileprivate var unit: Self { self * (1 / max(0.00001, hypot(x, y))) }
}
private struct Corner {
  let start, end, point: CGPoint
  init(_ previous: CGPoint, _ p: CGPoint, _ next: CGPoint) {
    start = p + (previous - p).unit * 8
    end = p + (next - p).unit * 8
    point = p
  }
  var a: CGPoint { (start + point) * 0.5 }
  var b: CGPoint { (end + point) * 0.5 }
  var middle: CGPoint { (a + b) * 0.5 }
}
struct KeyPlate {
  enum Tone { case normal, main, modifier, ghost }
  enum Anchor { case far, left, right }
  let symbol: String, col: CGFloat, row: CGFloat
  let tone: Tone
  let caption: String, anchor: Anchor
  let dx: CGFloat, dy: CGFloat, span: CGFloat, delay: CGFloat
  var width: CGFloat { tone == .main ? 137.5 : 31.5 }
  init(
    _ key: String, _ col: CGFloat, _ row: CGFloat, _ caption: String, _ dx: CGFloat, _ dy: CGFloat,
    _ span: CGFloat, _ delay: CGFloat, _ anchor: Anchor = .far, _ tone: Tone = .normal
  ) {
    self.symbol = key
    self.col = col
    self.row = row
    self.tone = tone
    self.caption = caption
    self.anchor = anchor
    self.dx = dx
    self.dy = dy
    self.span = span
    self.delay = delay
  }
  @MainActor static func layout(_ panel: Panel) -> [Self] {
    func label(_ id: String) -> String { panel.keys.label(id) }
    let mods = CharacterSet(charactersIn: "⌥⌘⇧⌃")
    func key(_ id: String) -> String { label(id).trimmingCharacters(in: mods) }
    let home = label("home")
    let keys = Array(home.prefix(while: { "⌥⌘⇧⌃".contains($0) }).prefix(2))
    var layout: [Self] = [
      .init(key("translate"), 4, -1, localized("翻译", "Translate"), 16, 16, 40, 0.59, .right),
      .init(key("agent"), 0, 0, "Agent", -12, -28, -40, 0.47),
      .init(key("screenshot"), 1, 0, localized("截屏", "Shot"), -12, -28, -28, 0.53),
      .init(key("finder-ext"), 3, 0, localized("访达工具", "Finder Tools"), -12, -28, -48, 0.65),
      .init(key("clipboard"), 2, 1, localized("剪贴板", "Clipboard"), -22, -22, -40, 0.71, .left),
      .init(key("notes"), 4, 1, localized("记事本", "Notes"), 12, -28, 44, 0.77),
      .init(
        "/", 6, 1,
        localized("输入 / 浏览全部工具\n直接输入即可搜索", "Type / to browse all tools\nJust type to search"),
        12, -44, 60,
        0.68),
    ]
    layout.removeAll { $0.symbol.isEmpty }
    guard !home.isEmpty else { return layout }
    for i in 0..<2 {
      let active = i < keys.count
      layout.append(
        .init(
          active ? String(keys[i]) : i == 0 ? "⌥" : "⌘", CGFloat(i), 2,
          active && i == 0 ? localized("修饰键", "Modifier") : "", -22, -22, -40, 0.42,
          .far, active ? .modifier : .ghost))
    }
    layout.append(
      .init(
        String(home.dropFirst(keys.count)), 3.4324, 2, localized("唤起窗口", "Summon"), 16, 16, 60,
        0.56,
        .right, .main))
    return layout
  }
}

struct Projection {
  private let u, v, rowStep, origin: CGPoint
  private let f, depth, scale: CGFloat
  private let half: CGFloat = 17.53
  init(_ f: CGFloat) {
    self.f = f
    let ux = hypot(1, 0.5995 / 2)
    let vy = hypot(1, 2.7569 / 2)
    u = CGPoint(x: 1 + (ux - 1) * f, y: 0.5995 / 2 * (1 - f))
    v = CGPoint(x: f - 1, y: 2.7569 / 2 + (vy - 2.7569 / 2) * f)
    rowStep = CGPoint(x: v.x + 10 / 64 * f, y: v.y)
    origin = CGPoint(x: 230 - 119 * f, y: 119 + 21 * f)
    depth = 8 * (1 - f)
    scale = vy / ux + (vy - vy / ux) * f
  }
  func position(_ x: CGFloat, _ y: CGFloat) -> CGPoint {
    origin + u * (x * 74) + rowStep * (y * 64)
  }

  @MainActor func render(_ plates: [KeyPlate], in ctx: CGContext, elapsed: CGFloat, dark: Bool) {
    ctx.saveGState()
    ctx.translateBy(x: 72 * f, y: 23 * f)
    ctx.scaleBy(x: 1 - 0.2 * f, y: 1 - 0.2 * f)
    grid(plates, in: ctx)
    for (i, key) in plates.enumerated() {
      let t = min(1, max(0, (elapsed - 0.2 - CGFloat(i) * 0.08) / 0.3))
      guard t > 0 else { continue }
      ctx.saveGState()
      // cubic-bezier(.34,1.56,.64,1) 的时间轴近似线性。
      let progress = 1 - pow(1 - t, 2) * (1 - 2.68 * t)
      ctx.translateBy(x: 0, y: 12 * (1 - progress))
      ctx.setAlpha(min(1, progress))
      plate(key, in: ctx, dark: dark)
      ctx.restoreGState()
    }
    for key in plates where !key.caption.isEmpty && elapsed > key.delay {
      ctx.saveGState()
      ctx.setAlpha(1 - pow(max(0, 1 - (elapsed - key.delay) / 0.3), 3))
      label(key, in: ctx)
      ctx.restoreGState()
    }
    ctx.restoreGState()
  }
  private func grid(_ keys: [KeyPlate], in ctx: CGContext) {
    var cuts = [Int: [ClosedRange<CGFloat>]]()
    for k in keys {
      for s: CGFloat in [-1, 1] {
        let index = Int(((k.row - s * half / 64) * 1000).rounded())
        let x = k.width / 74 * u.x
        cuts[index, default: []].append((k.col - x)...(k.col + x))
      }
    }
    ctx.saveGState()
    ctx.translateBy(x: 0, y: depth)
    ctx.setLineDash(phase: 0, lengths: [6, 8])
    ctx.setStrokeColor(Style.controlEdge.cgColor)
    ctx.setLineWidth(1)
    for (index, segments) in cuts {
      let row = CGFloat(index) / 1000
      let p = position(0, row)
      var start = max(-1, (6 - p.x) / (74 * u.x))
      if u.y > 0.05 { start = max(start, (6 - p.y) / (74 * u.y)) }
      let hi = segments.map(\.upperBound).max() ?? 0
      let end = row >= 1.5 ? hi : min(hi + 0.2, (714 - p.x) / (74 * u.x))
      for cut in segments.sorted(by: { $0.lowerBound < $1.lowerBound }) {
        if start < min(cut.lowerBound, end) {
          ctx.move(to: position(start, row))
          ctx.addLine(to: position(min(cut.lowerBound, end), row))
        }
        start = max(start, cut.upperBound)
      }
      if start < end {
        ctx.move(to: position(start, row))
        ctx.addLine(to: position(end, row))
      }
    }
    ctx.strokePath()
    ctx.restoreGState()
  }

  private func plate(_ key: KeyPlate, in ctx: CGContext, dark: Bool) {
    let center = position(key.col, key.row)
    let x = u * key.width
    let y = v * half
    let corners = [center - x + y, center + x + y, center + x - y, center - x - y]
    let arcs = (0..<4).map { Corner(corners[($0 + 3) % 4], corners[$0], corners[($0 + 1) % 4]) }
    let color = key.tone == .modifier ? Style.warning : Style.accent
    let ghost = key.tone == .ghost
    let normal = key.tone == .normal
    ctx.setLineWidth(1.25)
    ctx.setLineJoin(.round)
    ctx.setStrokeColor(color.withAlphaComponent(ghost ? 0.35 : normal ? 0.5 : 0.9).cgColor)
    if depth > 0.01 {
      wall(arcs[0], arcs[1], color, 0.7854, 6, in: ctx)
      wall(arcs[1], arcs[2], color, 0.3491, 5, in: ctx)
    }
    let face = CGMutablePath()
    face.move(to: arcs[0].start)
    for arc in arcs {
      face.addLine(to: arc.start)
      face.addQuadCurve(to: arc.end, control: arc.point)
    }
    face.closeSubpath()
    let intensity: CGFloat = ghost ? 0.22 : normal ? 0.55 : 1
    ctx.saveGState()
    ctx.addPath(face)
    ctx.clip()
    let colors = [
      color.withAlphaComponent((dark ? 0.22 : 0.12) * intensity).cgColor,
      color.withAlphaComponent((dark ? 0.22 : 0.045) * intensity).cgColor,
    ]
    if let gradient = CGGradient(colorsSpace: nil, colors: colors as CFArray, locations: nil) {
      let box = face.boundingBoxOfPath
      ctx.drawLinearGradient(
        gradient, start: box.origin, end: CGPoint(x: box.maxX, y: box.maxY), options: [])
    }
    ctx.restoreGState()
    ctx.addPath(face)
    ctx.strokePath()
    if !ghost {
      ctx.setStrokeColor(color.withAlphaComponent(normal ? 0.22 : 0.4).cgColor)
      ctx.setLineWidth(1)
      ctx.move(to: arcs[2].end)
      ctx.addLine(to: arcs[3].start)
      ctx.addQuadCurve(to: arcs[3].end, control: arcs[3].point)
      ctx.addLine(to: arcs[0].start)
      ctx.strokePath()
    }
    ctx.concatenate(
      .init(
        a: scale, b: scale * u.y, c: v.x, d: v.y + (hypot(1, 2.7569 / 2) - v.y) * f, tx: center.x,
        ty: center.y))
    key.symbol.paint(
      in: NSRect(x: -48, y: -6, width: 96, height: 11), size: 7,
      color: ghost ? color.withAlphaComponent(0.55) : Style.primary, weight: .medium, align: .center
    )
  }

  private func wall(
    _ a: Corner, _ b: Corner, _ color: NSColor, _ angle: CGFloat, _ step: CGFloat, in ctx: CGContext
  ) {
    let p = CGMutablePath()
    let drop = CGPoint(x: 0, y: depth)
    p.move(to: a.middle)
    p.addQuadCurve(to: a.end, control: a.b)
    p.addLine(to: b.start)
    p.addQuadCurve(to: b.middle, control: b.a)
    p.addLine(to: b.middle + drop)
    p.addQuadCurve(to: b.start + drop, control: b.a + drop)
    p.addLine(to: a.end + drop)
    p.addQuadCurve(to: a.middle + drop, control: a.b + drop)
    p.closeSubpath()
    ctx.addPath(p)
    ctx.strokePath()
    ctx.saveGState()
    ctx.addPath(p)
    ctx.clip()
    ctx.setLineWidth(1)
    ctx.setStrokeColor(color.withAlphaComponent(0.4).cgColor)
    ctx.rotate(by: angle)
    let bounds = ctx.boundingBoxOfClipPath
    for x in stride(from: floor(bounds.minX / step) * step, through: bounds.maxX, by: step) {
      ctx.move(to: CGPoint(x: x, y: bounds.minY))
      ctx.addLine(to: CGPoint(x: x, y: bounds.maxY))
    }
    ctx.strokePath()
    ctx.restoreGState()
  }
  private func label(_ key: KeyPlate, in ctx: CGContext) {
    let center = position(key.col, key.row)
    let dot: CGPoint
    switch key.anchor {
    case .far: dot = center - v * half + CGPoint(x: u.y, y: -u.x).unit * 6
    case .left: dot = center - u * key.width - u.unit * 6
    case .right: dot = center + u * key.width + CGPoint(x: v.y, y: -v.x).unit * 12
    }
    let main = key.tone == .main
    let slash = key.symbol == "/"
    let bend = dot + CGPoint(x: key.dx - (main ? 6 * f : 0), y: key.dy - (main ? 56 * f : 0))
    let lines = key.caption.components(separatedBy: "\n")
    let color = key.tone == .modifier ? Style.warning : Style.accent
    let styles: [NSAttributedString.Key: Any] = [
      .font: Style.font(11), .foregroundColor: color, .kern: 0.66,
    ]
    let texts = lines.map { NSAttributedString(string: $0, attributes: styles) }
    let width = (texts.map { $0.size().width }.max() ?? 0) + 3
    let span =
      slash
      ? 60 - 35 * f
      : (key.span < 0 ? -max(-key.span, width) : max(key.span, width) - (main ? 8 * f : 0))
    let end = CGPoint(x: min(bend.x + span, 714), y: bend.y)
    ctx.setFillColor(color.cgColor)
    ctx.fillEllipse(in: CGRect(x: dot.x - 3, y: dot.y - 3, width: 6, height: 6))
    ctx.setStrokeColor(color.withAlphaComponent(0.7).cgColor)
    ctx.setLineWidth(1)
    ctx.setLineDash(phase: 0, lengths: [5, 4])
    ctx.move(to: dot)
    ctx.addLine(to: bend)
    ctx.addLine(to: end)
    ctx.strokePath()
    for (i, text) in texts.reversed().enumerated() {
      let x = key.span < 0 ? end.x : end.x - text.size().width
      text.draw(at: CGPoint(x: x, y: end.y - 19 - 13 * CGFloat(i)))
    }
  }
}
