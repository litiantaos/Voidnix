import AppKit

/// 所有可选文字共用一个 TextKit 文档。只绘制当前可见的装饰，复制按钮不占用排版位置。
package final class MarkdownView: NSTextView {
  private var decorations = [MarkdownLayout.Decoration]()
  // 只在同一份长文来回切换时复用解析结果。首次修改或隐藏面板即丢弃。
  private var prepared: (raw: String, layout: MarkdownLayout)?
  private var job: Task<Void, Never>?
  private var blocks = [MarkdownLayout.Decoration]()
  private var visible = [Int: Block]()
  private var fragments = [NSRect: NSView]()
  private weak var observedClip: NSClipView?
  private var hover: Int?
  private var copied = [Int: TimeInterval]()
  // 移出视口后只记住实际滚动过的代码位置，不持有内层排版器。
  private var offsets = [Int: NSPoint]()
  package var copyCode: ((String) -> Bool)?
  package var ready: Bool { job == nil }

  package func clear(keepingLayout: Bool = false) {
    if !keepingLayout { prepared = nil }
    segments.removeAll()
    guard job != nil || textStorage?.length != 0 || observedClip != nil else { return }
    job?.cancel()
    job = nil
    if let observedClip {
      NotificationCenter.default.removeObserver(
        self, name: NSView.boundsDidChangeNotification, object: observedClip)
      self.observedClip = nil
    }
    for block in visible.values { block.detach() }
    visible.removeAll()
    for view in fragments.values { view.removeFromSuperview() }
    fragments.removeAll()
    blocks.removeAll()
    hover = nil
    copied.removeAll()
    offsets.removeAll()
    decorations.removeAll()
    textStorage?.setAttributedString(NSAttributedString(string: ""))
  }
  private func prepare(inset: NSSize) {
    linkTextAttributes = [.foregroundColor: Style.accent, .cursor: NSCursor.pointingHand]
    textContainerInset = inset
    enclosingScrollView?.contentInsets = NSEdgeInsets()
    if trackingAreas.isEmpty
      || !trackingAreas.contains(where: { $0.owner as? MarkdownView === self })
    {
      addTrackingArea(
        NSTrackingArea(
          rect: .zero,
          options: [.activeAlways, .inVisibleRect, .mouseMoved, .mouseEnteredAndExited], owner: self
        ))
    }
  }
  package func display(_ raw: String, offset: NSPoint = .zero) {
    clear(keepingLayout: prepared?.raw.utf8.elementsEqual(raw.utf8) == true)
    prepare(inset: NSSize(width: 12, height: 12))
    if raw.isEmpty {
      textStorage?.setAttributedString(
        NSAttributedString(
          string: localized("还没有内容", "Nothing here yet"),
          attributes: [.font: Style.font(14), .foregroundColor: Style.muted]))
      return
    }
    // 短笔记当帧显示。长文解析可取消，离开预览后不回填旧文档。
    if let prepared {
      apply(prepared.layout, offset: offset)
    } else if raw.utf8.count < 2048 {
      apply(MarkdownLayout(Self.parse(raw)), offset: offset)
    } else {
      job = Task { [weak self] in
        let result = await Self.parseLong(raw)
        guard !Task.isCancelled, let self else { return }
        prepared = (raw, result)
        apply(result, offset: offset)
        job = nil
      }
    }
  }
  package static func attributed(_ raw: String) -> NSAttributedString {
    MarkdownLayout(parse(raw)).text
  }
  private nonisolated static func parse(_ raw: String) -> AttributedString {
    (try? AttributedString(
      markdown: raw, options: .init(failurePolicy: .returnPartiallyParsedIfPossible)))
      ?? AttributedString(raw)
  }
  @concurrent private static func parseLong(_ raw: String) async -> sending MarkdownLayout {
    autoreleasepool { MarkdownLayout(Task.isCancelled ? AttributedString() : parse(raw)) }
  }
  private func apply(_ layout: MarkdownLayout, offset: NSPoint) {
    register(layout, at: 0)
    enclosingScrollView?.contentInsets.bottom = layout.bottomInset
    textStorage?.setAttributedString(layout.text)
    setSelectedRange(NSRange(location: 0, length: 0))
    if offset != .zero, let textContainer { layoutManager?.ensureLayout(for: textContainer) }
    enclosingScrollView?.contentView.scroll(to: offset)
    needsDisplay = true
    observeBlocks()
  }
  // 同一份流式文档只替换有变化的末块，保留已完成部分的排版、选区与代码滚动位置。
  private var segments: [(raw: String, start: Int, bottom: CGFloat)] = []
  #if VERIFY
    package private(set) var parsedSegments = 0
  #endif
  package func displayBlocks(_ parts: [String]) -> CGFloat {
    guard let storage = textStorage, let manager = layoutManager, let box = textContainer else {
      return 0
    }
    var shared = 0
    while shared < min(parts.count, segments.count),
      parts[shared].utf8.elementsEqual(segments[shared].raw.utf8)
    { shared += 1 }
    if shared < parts.count || shared < segments.count {
      if segments.isEmpty { prepare(inset: .zero) }
      let cut = shared < segments.count ? segments[shared].start : storage.length
      let previous = selectedRange()
      // 先清理旧范围，避免文本长度缩短时附件还引用旧的字符位置。
      if shared < segments.count {
        segments.removeSubrange(shared...)
        decorations.removeAll { $0.range.location >= cut }
        blocks.removeAll { $0.range.location >= cut }
        for id in visible.keys where id >= blocks.count {
          visible.removeValue(forKey: id)?.detach()
        }
        if let hover, hover >= blocks.count { self.hover = nil }
        for id in copied.keys where id >= blocks.count { copied[id] = nil }
        for id in offsets.keys where id >= blocks.count { offsets[id] = nil }
      }
      storage.beginEditing()
      if storage.length > cut {
        storage.deleteCharacters(in: NSRange(location: cut, length: storage.length - cut))
      }
      for raw in parts.dropFirst(shared) {
        let layout = MarkdownLayout(Self.parse(raw))
        #if VERIFY
          parsedSegments += 1
        #endif
        let start = storage.length
        if start > 0, layout.text.length > 0 {
          let attrs = storage.attributes(at: start - 1, effectiveRange: nil)
          storage.append(NSAttributedString(string: "\n", attributes: attrs))
          let style =
            (layout.text.attribute(.paragraphStyle, at: 0, effectiveRange: nil) as? NSParagraphStyle)?
            .mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
          style.paragraphSpacingBefore += 9.1 + (segments.last?.bottom ?? 0)
          let first = (layout.text.string as NSString).paragraphRange(
            for: NSRange(location: 0, length: 0))
          layout.text.addAttribute(.paragraphStyle, value: style, range: first)
        }
        register(layout, at: storage.length)
        storage.append(layout.text)
        segments.append((raw, start, layout.bottomInset))
      }
      storage.endEditing()
      if previous.length > 0 && NSMaxRange(previous) <= storage.length {
        setSelectedRange(previous)
      }
      needsDisplay = true
    }
    manager.ensureLayout(for: box)
    let height = ceil(manager.usedRect(for: box).height + (segments.last?.bottom ?? 0))
    frame.size.height = height
    if let scroll = enclosingScrollView {
      scroll.frame.size.height = height
      observeBlocks()
    }
    return height
  }
  private func register(_ layout: MarkdownLayout, at offset: Int) {
    for item in layout.decorations {
      let range = NSRange(location: item.range.location + offset, length: item.range.length)
      let d = MarkdownLayout.Decoration(kind: item.kind, range: range, indent: item.indent)
      switch d.kind {
      case .quote, .code, .inlineCode, .rule: blocks.append(d)
      default: decorations.append(d)
      }
    }
  }
  private func observeBlocks() {
    if observedClip != nil {
      syncBlocks()
      return
    }
    guard let clip = enclosingScrollView?.contentView, !blocks.isEmpty else { return }
    wantsLayer = true
    observedClip = clip
    NotificationCenter.default.addObserver(
      self, selector: #selector(syncBlocks), name: NSView.boundsDidChangeNotification, object: clip)
    syncBlocks()
  }

  // 可见范围上下预留一个代码栏。滚动只增删进出视口的背景，保留其余代码区的独立滚动位置。
  @objc private func syncBlocks() {
    guard let clip = observedClip else { return }
    let range = characters(in: visibleRect)
    var keep = Set<Int>()
    var next = [NSRect: NSView]()
    for (id, d) in blocks.enumerated() where NSIntersectionRange(d.range, range).length > 0 {
      // 行内代码可跨行，首字也可与引用重合。小装饰按可见行框复用。
      switch d.kind {
      case .inlineCode:
        for rect in inlineRects(NSIntersectionRange(d.range, range)) {
          next[rect] = fragments.removeValue(forKey: rect) ?? backdrop(rect, in: clip, radius: 4.8)
        }
        continue
      case .rule(let offset):
        var rect = line(d.range.location)
        rect.origin.y = (rect.origin.y + offset).rounded()
        rect.size.height = 1
        next[rect] = fragments.removeValue(forKey: rect) ?? divider(rect, in: clip)
        continue
      default: break
      }
      keep.insert(id)
      guard visible[id] == nil else { continue }
      var row = line(d.range.location)
      row.origin.x += d.indent
      row.size.width -= d.indent
      let tail = line(d.range.upperBound - 1)
      let top: CGFloat
      let bottom: CGFloat
      if case .quote(let before, let after) = d.kind {
        top = row.minY - before
        bottom = tail.maxY + after
      } else {
        top = row.minY - 46
        bottom = tail.maxY + 11
      }
      let rect = NSRect(x: row.minX, y: top, width: row.width, height: bottom - top)
      let block = backdrop(rect, in: clip, radius: Style.controlRadius)
      visible[id] = block
      if case .code(let language, let raw, let scroll) = d.kind {
        let header = CodeHeader(frame: NSRect(x: 0, y: 0, width: rect.width, height: 36))
        header.language = language
        header.copied = copied[id] != nil
        block.addSubview(header)
        block.header = header
        if scroll {
          let pane = codePane(raw, in: row.insetBy(dx: 1, dy: -10))
          if let offset = offsets.removeValue(forKey: id) { pane.documentView?.scroll(offset) }
          block.pane = pane
        }
      }
    }
    for view in fragments.values { view.removeFromSuperview() }
    fragments = next
    for id in visible.keys where !keep.contains(id) {
      let block = visible.removeValue(forKey: id)
      if let p = block?.pane?.documentVisibleRect.origin, p != .zero { offsets[id] = p }
      block?.detach()
      if hover == id { hover = nil }
    }
  }

  private func divider(_ rect: NSRect, in clip: NSClipView) -> NSView {
    let view = Surface(convert(rect, to: clip), radius: 0, fill: Style.divider)
    clip.addSubview(view, positioned: .below, relativeTo: self)
    return view
  }

  private func backdrop(_ rect: NSRect, in clip: NSClipView, radius: CGFloat) -> Block {
    let block = Block(frame: convert(rect, to: clip))
    block.round(radius)
    clip.addSubview(block, positioned: .below, relativeTo: self)
    return block
  }

  private func inlineRects(_ range: NSRange) -> [NSRect] {
    guard let layoutManager, let textContainer else { return [] }
    let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
    var rects = [NSRect]()
    let origin = textContainerOrigin
    layoutManager.enumerateEnclosingRects(
      forGlyphRange: glyphs, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0),
      in: textContainer
    ) { r, _ in
      rects.append(
        NSRect(
          x: r.minX + origin.x - 1, y: r.midY + origin.y - 9.7, width: r.width + 2, height: 19.4)
      )
    }
    return rects
  }

  private func codePane(_ raw: String, in frame: NSRect) -> NSScrollView {
    let pane = NSScrollView(frame: frame)
    pane.drawsBackground = false
    pane.automaticallyAdjustsContentInsets = false
    pane.scrollerStyle = .legacy
    pane.autohidesScrollers = true
    pane.verticalScroller = CodeScroller(frame: NSRect(x: 0, y: 0, width: 4, height: frame.height))
    pane.horizontalScroller = CodeScroller(frame: NSRect(x: 0, y: 0, width: frame.width, height: 4))
    pane.hasHorizontalScroller = true
    pane.hasVerticalScroller = true
    // 内层是单一行高的纯文本。交给 TextKit 2 分片绘制，基线不再额外上移。
    let code = NSTextView(usingTextLayoutManager: true)
    code.frame = pane.contentView.bounds
    code.textContainerInset = NSSize(width: 12, height: 10)
    code.isEditable = false
    code.drawsBackground = false
    code.isVerticallyResizable = true
    code.isHorizontallyResizable = true
    code.maxSize = NSSize(
      width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
    code.textContainer?.widthTracksTextView = false
    code.textContainer?.lineFragmentPadding = 0
    code.textContainer?.containerSize = code.maxSize
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = 18.6
    style.maximumLineHeight = 18.6
    code.textStorage?.setAttributedString(
      NSAttributedString(
        string: raw,
        attributes: [
          .font: Style.font(12), .paragraphStyle: style, .foregroundColor: Style.primary,
        ]))
    code.sizeToFit()
    code.setFrameOrigin(.zero)
    pane.documentView = code
    addSubview(pane)
    return pane
  }
  private func characters(in rect: NSRect) -> NSRange {
    guard let layoutManager, let textContainer else { return NSRange() }
    let area = rect.insetBy(dx: 0, dy: -52).offsetBy(
      dx: -textContainerOrigin.x, dy: -textContainerOrigin.y)
    return layoutManager.characterRange(
      forGlyphRange: layoutManager.glyphRange(forBoundingRect: area, in: textContainer),
      actualGlyphRange: nil)
  }
  private func line(_ index: Int) -> NSRect {
    guard let layoutManager, let textStorage, index < textStorage.length else { return .zero }
    let glyph = layoutManager.glyphIndexForCharacter(at: index)
    guard glyph < layoutManager.numberOfGlyphs else { return .zero }
    let fragment = layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
    let style =
      textStorage.attribute(.paragraphStyle, at: index, effectiveRange: nil) as? NSParagraphStyle
    let height = style?.minimumLineHeight ?? fragment.height
    return NSRect(
      x: textContainerOrigin.x, y: textContainerOrigin.y + fragment.maxY - height,
      width: bounds.width - 2 * textContainerOrigin.x, height: height)
  }
  private func codeAt(_ point: NSPoint) -> Int? {
    // 引用和内部代码可能从同一字符开始。以块序号定位，只命中当前可见的标题栏。
    visible.first { _, block in
      guard let header = block.header else { return false }
      return header.button.contains(header.convert(point, from: self))
    }?.key
  }
  private func updateHover(_ id: Int?) {
    guard id != hover else { return }
    if let hover { visible[hover]?.header?.hovered = false }
    hover = id
    if let id { visible[id]?.header?.hovered = true }
  }
  override package func mouseMoved(with event: NSEvent) {
    updateHover(codeAt(convert(event.locationInWindow, from: nil)))
    if hover != nil { NSCursor.pointingHand.set() } else { super.mouseMoved(with: event) }
  }
  override package func mouseExited(with event: NSEvent) {
    updateHover(nil)
    super.mouseExited(with: event)
  }
  override package func mouseDown(with event: NSEvent) {
    if let id = codeAt(convert(event.locationInWindow, from: nil)),
      case .code(_, let source, _) = blocks[id].kind
    {
      guard !source.isEmpty, copyCode?(source) == true else { return }
      let stamp = ProcessInfo.processInfo.systemUptime
      copied[id] = stamp
      visible[id]?.header?.copied = true
      DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { [weak self] in
        guard self?.copied[id] == stamp else { return }
        self?.copied[id] = nil
        self?.visible[id]?.header?.copied = false
      }
    } else {
      super.mouseDown(with: event)
    }
  }
  override package func drawBackground(in rect: NSRect) {
    super.drawBackground(in: rect)
    guard !decorations.isEmpty else { return }
    let visible = characters(in: rect)
    for d in decorations where NSIntersectionRange(d.range, visible).length > 0 {
      var first = line(d.range.location)
      first.origin.x += d.indent
      first.size.width -= d.indent
      switch d.kind {
      case .heading(let level):
        let h: CGFloat = level == 1 ? 17.92 : 15.96
        NSRect(x: first.minX, y: first.midY - h / 2, width: level == 1 ? 4 : 3.5, height: h)
          .rounded(
            2, fill: level == 1 ? Style.accent : Style.accent.withAlphaComponent(0.78))
      case .marker(let label):
        label.paint(
          in: first.offsetBy(dx: 0, dy: 1), size: 11.9, color: Style.muted, weight: .medium)
      case .task(let done):
        let frame = NSRect(x: first.minX, y: first.midY - 6, width: 12, height: 12)
        frame.rounded(
          3.5, fill: done ? Style.accent.withAlphaComponent(0.6) : Style.surface,
          edge: done ? nil : Style.secondary.withAlphaComponent(0.45))
        if done { "✓".paint(in: frame, size: 11, color: .white, weight: .semibold, align: .center) }
      case .inlineCode, .quote, .code, .rule: break
      }
    }
  }
}

// 背景在文字下方随裁剪视图滚动。只有代码栏需要小幅位图，整块渐变由合成器绘制。
private final class Block: View {
  var header: CodeHeader?
  var pane: NSScrollView?
  override func makeBackingLayer() -> CALayer {
    let gradient = CAGradientLayer()
    gradient.startPoint = CGPoint(x: 0, y: 0.5)
    gradient.endPoint = CGPoint(x: 1, y: 0.5)
    gradient.borderWidth = 1
    updateColors(gradient)
    return gradient
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    if let gradient = layer as? CAGradientLayer { updateColors(gradient) }
  }
  private func updateColors(_ gradient: CAGradientLayer) {
    gradient.colors = [
      Style.accent.withAlphaComponent(dark ? 0.055 : 0.025).cgColor,
      Style.accent.withAlphaComponent(0).cgColor,
    ]
    gradient.borderColor = Style.accent.withAlphaComponent(dark ? 0.22 : 0.12).cgColor
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  func detach() {
    pane?.removeFromSuperview()
    removeFromSuperview()
  }
}

// 内边距属于滚动内容。保留系统的滚轮、滑块拖动和轨道点击，只绘制 4 pt 的滚动条。
private final class CodeScroller: NSScroller {
  private static let hover = Launcher.Style.wash(0.16, 0.14)
  override class func scrollerWidth(
    for controlSize: NSControl.ControlSize, scrollerStyle: NSScroller.Style
  ) -> CGFloat { 4 }
  override func rect(for part: NSScroller.Part) -> NSRect {
    if part == .knobSlot { return bounds }
    guard part == .knob else { return super.rect(for: part) }
    let vertical = bounds.height > bounds.width
    let span = vertical ? bounds.height : bounds.width
    let length = min(span, max(12, span * knobProportion))
    let offset = (span - length) * CGFloat(doubleValue)
    return vertical
      ? NSRect(x: 0, y: offset, width: bounds.width, height: length)
      : NSRect(x: offset, y: 0, width: length, height: bounds.height)
  }
  private var hovered = false
  override init(frame: NSRect) {
    super.init(frame: frame)
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self,
        userInfo: nil))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func mouseEntered(with event: NSEvent) {
    hovered = true
    needsDisplay = true
  }
  override func mouseExited(with event: NSEvent) {
    hovered = false
    needsDisplay = true
  }
  override func draw(_ dirtyRect: NSRect) {
    guard isEnabled else { return }
    rect(for: .knob).rounded(2, fill: hovered ? Self.hover : Launcher.Style.track)
  }
}

private final class CodeHeader: View {
  var language = ""
  var hovered = false { didSet { needsDisplay = true } }
  var copied = false { didSet { needsDisplay = true } }
  var button: NSRect { NSRect(x: bounds.maxX - 33, y: 5, width: 26, height: 26) }

  override func draw(_ dirtyRect: NSRect) {
    Style.accent.withAlphaComponent(dark ? 0.18 : 0.09).setFill()
    NSRect(x: 1, y: 35, width: bounds.width - 2, height: 1).fill()
    language.paint(
      in: NSRect(x: 13, y: 1, width: bounds.width - 65, height: 34), size: 11, color: Style.muted)
    if hovered { button.rounded(5, fill: Style.mist) }
    Icons.draw(
      copied ? "check-line" : "file-copy-line", in: button.insetBy(dx: 6.5, dy: 6.5),
      color: copied ? Style.accent : hovered ? Style.primary : Style.muted)
  }
}
