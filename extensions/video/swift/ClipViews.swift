import AppKit
import Bindings
import Launcher

/// 命中和绘制共用同一条微秒轴。小于 8 pt 的片段可从相邻窄段中按中心就近选取。
struct Rail {
  let cuts: CutList
  let width: CGFloat
  func x(_ time: Int64) -> CGFloat {
    CGFloat(time) / CGFloat(max(1, cuts.duration)) * width
  }
  func time(at x: CGFloat) -> Int64 {
    Int64((min(1, max(0, x / max(1, width))) * Double(cuts.duration)).rounded())
  }
  func edge(_ index: Int) -> CGFloat { x(cuts.offsets[index]) }
  func center(_ index: Int) -> CGFloat { (edge(index) + edge(index + 1)) / 2 }
  func hit(_ x: CGFloat) -> Int? {
    guard let i = cuts.locate(time(at: x)) else { return nil }
    if edge(i + 1) - edge(i) >= 8, x >= edge(i), x < edge(i + 1) { return i }
    var best: Int?
    var distance = CGFloat.infinity
    let start = cuts.locate(time(at: x - 8)) ?? i
    for j in start..<cuts.segments.count {
      let a = edge(j)
      if a > x + 8 { break }
      let b = edge(j + 1)
      if b - a >= 8 { continue }
      let d = abs(x - (a + b) / 2)
      if d <= 8, d < distance {
        best = j
        distance = d
      }
    }
    return best
  }
  func boundary(at x: CGFloat) -> Int {
    guard let i = cuts.locate(time(at: x)) else { return 0 }
    return x <= center(i) ? i : i + 1
  }
}

/// 插入点定义在原列表边界上。原位拖动不显示指示线，向后移动时扣掉被移走的项。
struct ClipDrag {
  let index: Int
  let start: NSPoint
  var point: NSPoint?
  var boundary: Int?
  var destination: Int? { boundary.map { $0 > index ? $0 - 1 : $0 } }
  mutating func update(_ p: NSPoint, at edge: Int, vertical: Bool = false) {
    if point == nil, hypot(vertical ? 0 : p.x - start.x, p.y - start.y) < 4 { return }
    point = p
    boundary = edge == index || edge == index + 1 ? nil : edge
  }
}

private final class TimeHint: NSView {
  private let line = CAShapeLayer()
  private var stamp = "", detail = ""
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    line.lineDashPattern = [3, 3]
    isHidden = true
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  func hide() {
    isHidden = true
    line.removeFromSuperlayer()
  }
  func show(_ stamp: String, detail: String, x: CGFloat, guide: Bool) {
    guard let parent = superview else { return }
    if self.stamp != stamp || self.detail != detail {
      self.stamp = stamp
      self.detail = detail
      needsDisplay = true
    }
    let w =
      [stamp, detail].reduce(CGFloat(0)) {
        max($0, ceil($1.textWidth(9)))
      } + 8
    let h: CGFloat = detail.isEmpty ? 14 : 27
    let low = parent.bounds.maxY - 4
    frame = NSRect(
      x: max(2, min(x - w / 2, parent.bounds.maxX - w - 4)), y: low - h - 4, width: w, height: h)
    isHidden = false
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    if guide {
      if line.superlayer == nil { parent.layer?.insertSublayer(line, at: 0) }
      let path = CGMutablePath()
      path.move(to: NSPoint(x: x + 0.5, y: 13))
      path.addLine(to: NSPoint(x: x + 0.5, y: low))
      line.strokeColor = Style.muted.cgColor
      line.path = path
    } else {
      line.removeFromSuperlayer()
    }
    CATransaction.commit()
  }
  override func draw(_ rect: NSRect) {
    bounds.rounded(4, fill: NSColor(36, 38, 43), edge: NSColor.white.withAlphaComponent(0.14))
    stamp.paint(
      in: NSRect(x: 4, y: 1, width: bounds.width - 8, height: 12), size: 9,
      color: NSColor.white.withAlphaComponent(0.92))
    if !detail.isEmpty {
      detail.paint(
        in: NSRect(x: 4, y: 12, width: bounds.width - 8, height: 12), size: 9,
        color: NSColor.white.withAlphaComponent(0.6))
    }
  }
}

/// 缩略图带只在编辑、换段或调整窗口时绘制。逐帧播放与悬停只移动小图层。
final class ClipTrack: NSView {
  unowned let editor: ClipWindow
  var film = [Int: [CGImage]]()
  private let playhead = Surface(.zero, radius: 0, fill: Style.accent)
  private let handle = Surface(.zero, radius: 3, fill: Style.accent)
  private let hint = TimeHint()
  private var ghost: Surface?
  private var line: Surface?
  private var drag: ClipDrag?
  private var scrubbing = false
  private var last: Int?
  override var isFlipped: Bool { true }
  init(_ editor: ClipWindow) {
    self.editor = editor
    super.init(frame: .zero)
    wantsLayer = true
    addSubview(playhead)
    addSubview(handle)
    addSubview(hint)
    addTrackingArea(
      NSTrackingArea(
        rect: .zero,
        options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited, .mouseMoved],
        owner: self))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private var model: CutList { editor.model }
  private var rail: Rail { Rail(cuts: model, width: bounds.width) }
  private var track: NSRect {
    NSRect(x: 0, y: 19, width: bounds.width, height: max(28, bounds.height - 23))
  }
  func tick() {
    let selected = model.selected
    if last != selected {
      last = selected
      needsDisplay = true
    }
    let x = rail.x(model.cursor)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    playhead.frame = NSRect(x: x - 0.75, y: 13, width: 1.5, height: track.maxY - 13)
    handle.frame = NSRect(x: x - 4, y: 1, width: 8, height: 11)
    playhead.isHidden = selected == nil
    handle.isHidden = selected == nil
    CATransaction.commit()
  }
  override func layout() {
    super.layout()
    tick()
  }
  private func slot(_ i: Int) -> NSRect {
    NSRect(
      x: rail.edge(i), y: track.minY, width: rail.edge(i + 1) - rail.edge(i), height: track.height)
  }
  private func filmstrip(_ box: NSRect, _ segment: Segment, _ ctx: CGContext) {
    guard box.width > 0, let frames = film[segment.source], !frames.isEmpty else { return }
    let meta = model.sources[segment.source]
    let step = max(24, box.width / 12)
    for dx in stride(from: 0, to: box.width, by: step) {
      let t = segment.start + Int64(Double(segment.end - segment.start) * dx / box.width)
      let i = min(
        frames.count - 1, Int(Double(t) / Double(max(1, meta.durationUs)) * Double(frames.count)))
      let w = min(step + 1, box.width - dx)
      ctx.saveGState()
      ctx.translateBy(x: box.minX + dx, y: box.maxY)
      ctx.scaleBy(x: 1, y: -1)
      ctx.draw(frames[i], in: NSRect(x: 0, y: 0, width: w, height: box.height))
      ctx.restoreGState()
    }
  }
  override func draw(_ dirtyRect: NSRect) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    ctx.saveGState()
    NSBezierPath(roundedRect: track, xRadius: 8, yRadius: 8).addClip()
    Style.divider.setFill()
    track.fill()
    let selected = model.selected
    for (i, s) in model.segments.enumerated() {
      let box = slot(i)
      guard box.intersects(dirtyRect), box.width > 0 else { continue }
      ctx.saveGState()
      if drag?.point != nil && drag?.index == i { ctx.setAlpha(0.55) }
      NSBezierPath(roundedRect: box, xRadius: 6, yRadius: 6).addClip()
      filmstrip(box, s, ctx)
      if s.rate != 4 {
        String(format: "%g×", s.speed).paint(
          in: NSRect(x: box.minX + 3, y: box.minY + 1, width: max(0, box.width - 4), height: 12),
          size: 9, color: Style.accent, weight: .semibold)
      }
      NSColor(236, 106, 110, 0.20).setFill()
      for range in model.cuts(at: i) {
        NSRect(
          x: rail.x(range.lowerBound), y: box.minY,
          width: rail.x(range.upperBound) - rail.x(range.lowerBound), height: box.height
        ).fill()
      }
      ctx.restoreGState()
      if i != selected, box.width > 1 {
        Style.divider.setStroke()
        NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: 6, yRadius: 6).stroke()
      }
    }
    if let a = model.markIn, let b = model.markOut {
      Style.warning.withAlphaComponent(0.12).setFill()
      NSRect(
        x: rail.x(a), y: track.minY, width: max(2, rail.x(b) - rail.x(a)), height: track.height
      ).fill()
    }
    ctx.restoreGState()
    guard let selected else { return }
    var box = slot(selected)
    let pad = max(0, 10 - box.width) / 2
    box = box.insetBy(dx: 0.75 - pad, dy: 0.75)
    let outline = NSBezierPath(roundedRect: box, xRadius: 7, yRadius: 7)
    Style.accent.setStroke()
    outline.lineWidth = 1.5
    outline.stroke()
    for (position, key) in [(model.markIn, "I"), (model.markOut, "O")] {
      guard let position else { continue }
      let x = rail.x(position)
      Style.warning.setFill()
      NSRect(x: x - 0.75, y: 13, width: 1.5, height: track.maxY - 13).fill()
      key.paint(
        in: NSRect(x: min(bounds.width - 8, x + 3), y: 3, width: 8, height: 12), size: 9,
        color: Style.warning, weight: .bold)
    }
    let seconds = Int(model.duration / 1_000_000)
    let interval = seconds <= 15 ? 1 : seconds <= 60 ? 5 : seconds <= 300 ? 30 : 60
    let step = max(interval, (seconds / max(1, Int(bounds.width / 20)) / 60) * 60)
    for sec in stride(from: 0, through: seconds, by: step) {
      let px = rail.x(Int64(sec) * 1_000_000)
      if px > bounds.width - 26 { break }
      String(format: "%d:%02d", sec / 60, sec % 60).paint(
        in: NSRect(x: px + 2, y: 0, width: 65, height: 12), size: 9, color: Style.muted)
      Style.divider.setFill()
      NSRect(x: px, y: 10, width: 1, height: 4).fill()
    }
  }
  private func point(_ event: NSEvent) -> NSPoint { convert(event.locationInWindow, from: nil) }
  private func hover(_ p: NSPoint) {
    guard let segment = model.current else {
      hint.hide()
      return
    }
    let x = min(bounds.width, max(0, p.x))
    var name = ""
    if p.y > track.minY, let i = rail.hit(x) {
      let source = model.sources[model.segments[i].source]
      let file = URL(fileURLWithPath: source.path).lastPathComponent
      name = "\(i+1)·" + (file.count > 14 ? String(file.prefix(13)) + "…" : file)
    }
    hint.show(segment.grid.code(rail.time(at: x)), detail: name, x: x, guide: !scrubbing)
  }
  override func mouseMoved(with event: NSEvent) { if drag == nil { hover(point(event)) } }
  override func mouseExited(with event: NSEvent) { if !scrubbing { hint.hide() } }
  override func mouseDown(with event: NSEvent) {
    guard !model.segments.isEmpty else { return }
    let p = point(event)
    if p.y > track.minY, abs(p.x - rail.x(model.cursor)) > 8, let i = rail.hit(p.x) {
      drag = ClipDrag(index: i, start: p)
    } else {
      scrubbing = true
      scrub(p)
    }
  }
  private func scrub(_ point: NSPoint) {
    editor.seek(rail.time(at: point.x), play: editor.player.playing)
    hover(point)
  }
  override func mouseDragged(with event: NSEvent) {
    let p = point(event)
    if scrubbing {
      scrub(p)
      return
    }
    drag?.update(p, at: rail.boundary(at: p.x))
    guard let drag, drag.point != nil, model.segments.indices.contains(drag.index) else { return }
    hint.hide()
    let source = slot(drag.index)
    if ghost == nil {
      let view = Surface(
        source, radius: Style.controlRadius, fill: Style.active, edge: Style.accent)
      view.alphaValue = 0.9
      addSubview(view)
      ghost = view
      setNeedsDisplay(source)
    }
    ghost?.frame.origin.x = max(0, min(bounds.width - source.width, p.x - source.width / 2))
    if let k = drag.boundary {
      if line == nil {
        let view = Surface(.zero, radius: 1, fill: Style.accent)
        addSubview(view)
        line = view
      }
      line?.frame = NSRect(x: rail.edge(k) - 1, y: 13, width: 2, height: track.maxY - 13)
    }
    line?.isHidden = drag.boundary == nil
  }
  func reset() {
    scrubbing = false
    drag = nil
    hint.hide()
    line?.removeFromSuperview()
    line = nil
    ghost?.removeFromSuperview()
    ghost = nil
  }
  override func mouseUp(with event: NSEvent) {
    let p = point(event)
    let prior = drag
    let scrubbed = scrubbing
    reset()
    if let prior {
      if let target = prior.destination {
        editor.edit { $0.move(prior.index, target) }
      } else if prior.point == nil {
        editor.seek(rail.time(at: prior.start.x), play: editor.player.playing)
      }
      needsDisplay = true
    } else if scrubbed {
      editor.seek(rail.time(at: p.x), play: editor.player.playing)
    }
    if bounds.contains(p) { hover(p) }
  }
}
