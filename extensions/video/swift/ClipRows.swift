import AppKit
import Bindings
import Launcher

extension Segment {
  var interval: String {
    func code(_ us: Int64) -> String {
      let text = grid.code(us)
      return end - start < 3_600_000_000 && text.hasPrefix("00:") ? String(text.dropFirst(3)) : text
    }
    return code(start) + " → " + code(end)
  }
  var rateText: String { String(format: "%g×", speed) }
}

func clipDuration(_ us: Int64) -> String {
  let seconds = Double(max(0, us)) / 1_000_000
  if seconds < 60 { return String(format: "%.2fs", seconds) }
  return String(format: "%d:%05.2f", Int(seconds) / 60, seconds.truncatingRemainder(dividingBy: 60))
}

extension ClipMeta {
  var name: String { URL(fileURLWithPath: path).lastPathComponent }
  var summary: String {
    let fps = Double(fpsNum) / Double(max(1, fpsDen))
    let rate = fps == floor(fps) ? String(format: "%.0ffps", fps) : String(format: "%.2ffps", fps)
    return "\(displayWidth)×\(displayHeight) · \(rate) · \(formatBytes(sizeBytes, compact:true))"
  }
}

final class ClipRows: NSView {
  static let column: CGFloat = 288
  static let contentWidth = column - 2

  unowned let editor: ClipWindow
  private var drag: ClipDrag?
  private var ghost: Surface?
  private var hovered: Int?
  private var active: Int?
  private var totals = [Int: Int]()
  private let fill = Surface(
    .zero, radius: Style.controlRadius, fill: Style.accent.withAlphaComponent(0.09))
  private let grip = NSImageView()
  private let line = Surface(.zero, radius: 1, fill: Style.accent)
  var sources = false {
    didSet {
      reset()
      active = nil
      hovered = nil
      grip.alphaValue = 0
    }
  }
  override var isFlipped: Bool { true }

  init(_ editor: ClipWindow) {
    self.editor = editor
    super.init(frame: .zero)
    addSubview(fill)
    line.isHidden = true
    addSubview(line)
    grip.show("draggable", tint: Style.secondary)
    grip.alphaValue = 0
    grip.isEditable = false
    addSubview(grip)
    addTrackingArea(
      NSTrackingArea(
        rect: .zero,
        options: [.inVisibleRect, .activeInKeyWindow, .mouseMoved, .mouseEnteredAndExited],
        owner: self))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private var model: CutList { editor.model }
  private var count: Int { sources ? model.sources.count : model.segments.count }
  private let pitch: CGFloat = 59.5
  func card(_ i: Int) -> NSRect {
    Style.row(
      y: Style.inset + CGFloat(i) * pitch, height: pitch - Style.spacing, width: Self.contentWidth)
  }
  func handle(_ i: Int) -> NSRect {
    let r = card(i)
    let width = max(18, CGFloat(String(i + 1).count) * 6 + 8)
    return NSRect(x: r.minX + 9, y: r.midY - 8, width: width, height: 16)
  }
  func reload() {
    frame.size = NSSize(
      width: Self.contentWidth, height: CGFloat(count) * pitch + 2 * Style.inset - Style.spacing)
    totals.removeAll(keepingCapacity: true)
    if sources {
      for s in model.segments { totals[s.source, default: 0] += 1 }
    }
    if let hovered, hovered >= count {
      self.hovered = nil
      grip.alphaValue = 0
    }
    needsDisplay = true
    tick()
  }
  func tick() {
    let next = sources ? model.current?.source : model.selected
    if next != active {
      if let active { setNeedsDisplay(card(active)) }
      active = next
      if let next {
        setNeedsDisplay(card(next))
        if !sources, drag == nil { scrollToVisible(card(next)) }
      }
    }
    fill.isHidden = sources || active == nil
    if !sources, let i = active, model.segments.indices.contains(i) {
      let progress = CGFloat(model.cursor - model.offsets[i]) / CGFloat(model.segments[i].duration)
      var r = card(i).insetBy(dx: 1, dy: 1)
      r.size.width *= min(1, max(0, progress))
      fill.frame = r
    }
  }
  override func draw(_ rect: NSRect) {
    let lo = min(count, max(0, Int(floor((rect.minY - Style.inset) / pitch))))
    let hi = min(count, max(lo, Int(ceil((rect.maxY - Style.inset) / pitch))))
    for i in lo..<hi {
      let r = card(i)
      let source = sources ? i : model.segments[i].source
      let meta = model.sources[source]
      let n = totals[source] ?? 0
      let disabled = sources && n == 0
      NSGraphicsContext.saveGraphicsState()
      defer { NSGraphicsContext.restoreGraphicsState() }
      if disabled || (drag?.index == i && drag?.point != nil) {
        NSGraphicsContext.current?.cgContext.setAlpha(0.5)
      }
      r.rounded(
        Style.controlRadius, fill: hovered == i && !disabled ? Style.controlEdge : .clear,
        edge: active == i ? Style.accent : Style.divider)
      let tag = handle(i)
      if !sources {
        tag.rounded(4, fill: Style.divider)
        if hovered != i {
          String(i + 1).paint(in: tag, size: 10, color: Style.secondary, align: .center)
        }
      }
      let x = sources ? r.minX + 9 : tag.maxX + 8
      let duration = clipDuration(sources ? meta.durationUs : model.segments[i].duration)
      let trailing =
        sources
        ? (n == 0 ? localized("未上轨", "not on timeline") : localized("\(n) 段", "\(n) clips"))
        : model.segments[i].rate == 4 ? "" : model.segments[i].rateText
      func drawLine(_ text: String, _ suffix: String, y: CGFloat, first: Bool) {
        let size: CGFloat = first ? 11 : 10
        let color = first ? Style.secondary : Style.muted
        let space =
          ceil(suffix.textWidth(size)) + 1
        let end = r.maxX - 9
        let width = end - x - (suffix.isEmpty ? 0 : space + 8)
        text.paint(
          in: NSRect(x: x, y: y, width: width, height: first ? 16.5 : 15), size: size, color: color)
        if !suffix.isEmpty {
          suffix.paint(
            in: NSRect(x: end - space, y: y, width: space, height: first ? 16.5 : 15), size: size,
            color: !first && !sources ? Style.accent : color, align: .right)
        }
      }
      drawLine(
        sources ? meta.name : model.segments[i].interval, duration, y: r.minY + 9, first: true)
      drawLine(sources ? meta.summary : meta.name, trailing, y: r.minY + 27.5, first: false)
    }
  }
  private func point(_ event: NSEvent) -> NSPoint { convert(event.locationInWindow, from: nil) }
  private func row(_ p: NSPoint) -> Int? {
    let i = Int(floor((p.y - Style.inset) / pitch))
    return i >= 0 && i < count && card(i).contains(p) ? i : nil
  }
  override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : self }
  private func hover(_ index: Int?) {
    guard hovered != index else { return }
    if let hovered { setNeedsDisplay(card(hovered)) }
    hovered = index
    if let index {
      setNeedsDisplay(card(index))
      grip.frame = handle(index).square(10)
    }
    NSAnimationContext.runAnimationGroup { context in
      context.duration = Style.motion ? Style.fast : 0
      grip.animator().alphaValue = index != nil && !sources ? 1 : 0
    }
  }
  override func mouseMoved(with event: NSEvent) { if drag == nil { hover(row(point(event))) } }
  override func mouseExited(with event: NSEvent) { if drag == nil { hover(nil) } }
  override func mouseDown(with event: NSEvent) {
    let p = point(event)
    guard let i = row(p) else { return }
    if sources {
      if let index = model.segments.firstIndex(where: { $0.source == i }) {
        editor.seek(model.offsets[index])
      }
    } else if handle(i).contains(p) {
      hover(i)
      drag = ClipDrag(index: i, start: p)
    } else {
      editor.seek(model.offsets[i])
    }
  }
  override func mouseDragged(with event: NSEvent) {
    guard let i = drag?.index, model.segments.indices.contains(i), !sources else { return }
    autoscroll(with: event)
    let p = point(event)
    let edge = max(0, min(count, Int(ceil((p.y - card(0).midY) / pitch))))
    drag?.update(p, at: edge, vertical: true)
    guard let drag, drag.point != nil, let root = window?.contentView else { return }
    if ghost == nil {
      let view = Surface(
        NSRect(x: 0, y: 0, width: 232, height: 31), radius: Style.controlRadius,
        fill: Style.surface,
        edge: Style.accent)
      let segment = model.segments[i]
      let label = "\(i+1)  \(segment.interval)  \(clipDuration(segment.duration))"
      let caption = NSTextField.caption(label, size: 11, color: Style.secondary)
      caption.frame = view.bounds.centered(
        width: view.bounds.width - 2 * Style.spacing, height: caption.intrinsicContentSize.height)
      view.addSubview(caption)
      view.alphaValue = 0.9
      root.addSubview(view)
      ghost = view
      setNeedsDisplay(card(i))
    }
    let q = root.convert(event.locationInWindow, from: nil)
    ghost?.setFrameOrigin(NSPoint(x: q.x + 12, y: q.y + 10))
    line.isHidden = drag.boundary == nil
    if let target = drag.boundary {
      let row = card(target)
      line.frame = NSRect(
        x: row.minX, y: row.minY - Style.spacing / 2 - 1, width: row.width, height: 2)
    }
  }
  func reset() {
    ghost?.removeFromSuperview()
    ghost = nil
    line.isHidden = true
    if let drag { setNeedsDisplay(card(drag.index)) }
    drag = nil
  }
  override func mouseUp(with event: NSEvent) {
    guard let drag else { return }
    reset()
    if let target = drag.destination {
      editor.edit { $0.move(drag.index, target) }
    } else if drag.point == nil, model.segments.indices.contains(drag.index) {
      editor.seek(model.offsets[drag.index])
    }
    hover(row(point(event)))
  }
}
