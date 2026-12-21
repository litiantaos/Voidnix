import AppKit
import Launcher

/// TextKit 始终管理文本、选区和输入法。只在短暂的过渡期间用图层替代可见字形。
final class Editor: NSTextView {
  private struct Line {
    let range: NSRange
    let rect: NSRect
  }
  private struct Edit {
    let old: NSRange
    let count: Int
    let deleted: [CALayer]
    let suffix: [Line]
    let tail: Line?
    let source: String
  }
  private struct Flight {
    let layer: CALayer
    let hidden: [Line]
  }
  private let motion = CALayer()
  private let cutout = CAShapeLayer()
  private var edit: Edit?
  private var flights = [Flight]()
  private var serial = 1
  private let caret = Caret()
  private var markedUpdate = false
  private var active: Bool { window?.isVisible == true && !isHiddenOrHasHiddenAncestor }
  override var shouldDrawInsertionPoint: Bool { false }

  // 正文始终按正常颜色排版。动画在滚动区上方播放，遮罩只覆盖可见区，
  // 两者同一事务撤下，不依赖 TextKit 延迟刷新临时前景色。
  func attachMotion(to scroll: NSScrollView) {
    let clip = scroll.contentView
    scroll.wantsLayer = true
    clip.wantsLayer = true
    motion.masksToBounds = true
    motion.zPosition = 1
    scroll.layer?.addSublayer(motion)
    cutout.fillRule = .evenOdd
    clip.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      self, selector: #selector(syncViewport), name: NSView.boundsDidChangeNotification,
      object: clip)
    syncViewport()
  }
  @objc private func syncViewport() {
    guard let clip = enclosingScrollView?.contentView else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    motion.bounds = clip.bounds
    motion.frame = clip.frame
    updateMask()
    CATransaction.commit()
  }
  private func updateMask() {
    guard let clip = enclosingScrollView?.contentView else { return }
    guard !flights.isEmpty else {
      clip.layer?.mask = nil
      cutout.path = nil
      return
    }
    let path = CGMutablePath()
    path.addRect(clip.bounds)
    for flight in flights {
      for line in flight.hidden { path.addRect(line.rect) }
    }
    cutout.bounds = clip.bounds
    cutout.frame = clip.bounds
    cutout.contentsScale = window?.backingScaleFactor ?? 2
    cutout.path = path
    clip.layer?.mask = cutout
  }

  override func becomeFirstResponder() -> Bool {
    let ok = super.becomeFirstResponder()
    if ok { DispatchQueue.main.async { [weak self] in self?.updateCaret() } }
    return ok
  }
  override func resignFirstResponder() -> Bool {
    guard super.resignFirstResponder() else { return false }
    stopMotion()
    return true
  }
  override func viewWillMove(toWindow newWindow: NSWindow?) {
    if newWindow == nil { stopMotion() }
    super.viewWillMove(toWindow: newWindow)
  }
  func stopMotion() {
    edit = nil
    caret.hide()
    for flight in flights { finish(flight.layer) }
  }
  func updateCaret() {
    guard edit == nil else { return }
    let range = selectedRange()
    guard active, range.location != NSNotFound, range.length == 0,
      window?.firstResponder === self
    else {
      caret.hide()
      return
    }
    let position = lines(range).first?.rect.origin ?? textContainerOrigin
    caret.move(to: CGPoint(x: position.x, y: position.y + 12), in: motion)
  }

  // 预编辑不动原生标记。提交时以组字区作为替换范围，中文候选和一次粘贴走同一条路径。
  override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
    markedUpdate = true
    super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
    markedUpdate = false
  }

  override func shouldChangeText(in range: NSRange, replacementString: String?) -> Bool {
    guard super.shouldChangeText(in: range, replacementString: replacementString) else {
      return false
    }
    if let replacementString { prepare(range, replacement: replacementString) }
    return true
  }
  private func prepare(_ range: NSRange, replacement: String) {
    edit = nil
    // 光标之前仍在弹入的文字继续播放，受此次编辑影响的遮盖必须先解除。
    for f in flights
    where f.hidden.isEmpty || f.hidden.contains(where: { $0.range.upperBound > range.location }) {
      finish(f.layer)
    }
    guard active, !markedUpdate, Style.motion, range.location != NSNotFound,
      range.length <= 4800, replacement.utf16.count <= 4800
    else { return }
    let old = string as NSString
    guard NSMaxRange(range) <= old.length else { return }
    let removed = old.substring(with: range)
    guard removed.unicodeScalars.count + replacement.unicodeScalars.count <= 1200,
      removed != replacement
    else { return }
    let start = NSMaxRange(range)
    // 每个连续可见行内的字形位移相同，按行的交集平移，避免为每个后缀字符建图层。
    let end = old.lineRange(for: NSRange(location: start, length: 0)).upperBound
    var suffix = NSRange(location: start, length: min(200, end - start))
    if suffix.length > 0 { suffix = old.rangeOfComposedCharacterSequences(for: suffix) }
    let tail = end < old.length ? lines(NSRange(location: end, length: 0)).first : nil
    edit = Edit(
      old: range, count: replacement.utf16.count, deleted: lines(range).compactMap(glyph),
      suffix: lines(suffix),
      tail: tail, source: string)
  }
  override func didChangeText() {
    let snapshot = edit
    super.didChangeText()
    edit = nil
    if let snapshot, !hasMarkedText(), active {
      if snapshot.tail != nil { textLayoutManager?.ensureLayout(for: visibleRect) }
      animate(snapshot)
    }
    updateCaret()
  }

  private func interval(_ span: NSRange) -> NSTextRange? {
    guard let m = textLayoutManager, span.location != NSNotFound,
      span.upperBound <= (textStorage?.length ?? 0),
      let a = m.location(m.documentRange.location, offsetBy: span.location),
      let b = m.location(a, offsetBy: span.length)
    else { return nil }
    return NSTextRange(location: a, end: b)
  }

  private func lines(_ span: NSRange) -> [Line] {
    guard let m = textLayoutManager, let range = interval(span) else { return [] }
    let origin = textContainerOrigin
    let clip = visibleRect.insetBy(dx: 0, dy: -48)
    var result = [Line]()
    m.enumerateTextSegments(in: range, type: .standard, options: []) { segment, box, _, _ in
      guard let segment else { return true }
      let rect = box.offsetBy(dx: origin.x, dy: origin.y)
      if span.length > 0 && rect.minY > clip.maxY { return false }
      if span.length > 0 && (rect.maxY < clip.minY || rect.width == 0) { return true }
      let start = m.offset(from: m.documentRange.location, to: segment.location)
      let length = m.offset(from: segment.location, to: segment.endLocation)
      guard start >= 0, length >= 0, start + length <= (textStorage?.length ?? 0) else {
        return true
      }
      if let last = result.last, start < last.range.upperBound { return true }
      result.append(Line(range: NSRange(location: start, length: length), rect: rect))
      return true
    }
    return result
  }
  // 沿设备像素裁剪原有排版，避免交还正文时改变字体、基线与抗锯齿。
  private func glyph(_ line: Line) -> CALayer? {
    guard let manager = textLayoutManager, let range = interval(line.range),
      let fragment = manager.textLayoutFragment(for: range.location),
      !((string as NSString).substring(with: line.range)).allSatisfy({ $0.isWhitespace })
    else { return nil }
    let scale = window?.backingScaleFactor ?? 2
    let rect = backingAlignedRect(line.rect, options: .alignAllEdgesNearest)
    guard rect.width > 0, rect.height > 0 else { return nil }
    let point = CGPoint(
      x: textContainerOrigin.x + fragment.layoutFragmentFrame.minX - rect.minX,
      y: textContainerOrigin.y + fragment.layoutFragmentFrame.minY - rect.minY)
    guard
      let image = bitmap(
        rect.size, scale: scale,
        draw: {
          fragment.draw(at: point, in: NSGraphicsContext.current!.cgContext)
        })
    else { return nil }
    let glyph = CALayer()
    glyph.frame = rect
    glyph.contentsScale = scale
    glyph.contents = image
    return glyph
  }
  private func finish(_ host: CALayer) {
    guard let index = flights.firstIndex(where: { $0.layer === host }) else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    flights.remove(at: index)
    updateMask()
    host.removeFromSuperlayer()
    CATransaction.commit()
  }
  private func animate(_ e: Edit) {
    guard motion.superlayer != nil, let font else { return }
    let current = string as NSString
    let old = e.source as NSString
    let delta = e.count - e.old.length
    let added = NSRange(location: e.old.location, length: e.count)
    guard current.length == old.length + delta, added.upperBound <= current.length else { return }
    let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: Style.primary]
    let host = CALayer()
    host.frame = visibleRect
    host.bounds = visibleRect
    host.zPosition = 2
    var hidden = [Line]()
    func lift(_ line: Line) -> CALayer? {
      guard let glyph = glyph(line) else { return nil }
      hidden.append(Line(range: line.range, rect: glyph.frame))
      return glyph
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    CATransaction.setCompletionBlock { [weak self, weak host] in
      MainActor.assumeIsolated { if let host { self?.finish(host) } }
    }
    for g in e.deleted {
      host.addSublayer(g)
      g.vanish()
    }
    if e.count <= 192, current.substring(with: added).unicodeScalars.count <= 48 {
      var i = added.location
      var offset = 0
      while i < added.upperBound {
        let r = current.rangeOfComposedCharacterSequence(at: i)
        i = r.upperBound
        defer {
          offset += 1
          serial &+= 1
        }
        guard r.location >= added.location, r.upperBound <= added.upperBound,
          let line = lines(r).first, let g = lift(line)
        else { continue }
        host.addSublayer(g)
        g.pop(id: serial, delay: min(0.016 * Double(offset), 0.16))
      }
    }
    for before in e.suffix {
      let dest = NSRange(location: before.range.location + delta, length: before.range.length)
      for line in lines(dest) {
        guard line.range.location >= dest.location else { continue }
        let prefix = NSRange(
          location: before.range.location, length: line.range.location - dest.location)
        let dx =
          before.rect.minX
          + (old.substring(with: prefix) as NSString).size(withAttributes: attrs).width
          - line.rect.minX
        let dy = before.rect.minY - line.rect.minY
        guard abs(dx) > 0.25 || abs(dy) > 0.25,
          let g = lift(line)
        else { continue }
        host.addSublayer(g)
        g.slide(dx: dx, dy: dy)
      }
    }
    if let before = e.tail {
      let start = before.range.location + delta
      if start < current.length, let after = lines(NSRange(location: start, length: 0)).first {
        let dy = before.rect.minY - after.rect.minY
        if abs(dy) > 0.5 {
          let tail = CALayer()
          tail.frame = visibleRect
          tail.bounds = visibleRect
          host.addSublayer(tail)
          for line in lines(NSRange(location: start, length: current.length - start)) {
            if let g = lift(line) {
              tail.addSublayer(g)
            }
          }
          tail.slide(dx: 0, dy: dy)
        }
      }
    }
    if host.sublayers?.isEmpty == false {
      flights.append(Flight(layer: host, hidden: hidden))
      updateMask()
      motion.addSublayer(host)
    }
    CATransaction.commit()
  }
}
