import AppKit
import Launcher

extension Pen {
  var lineHeight: CGFloat { (font * 1.3).rounded() }
  var pad: CGFloat { filled ? (font * 0.35).rounded() : 0 }
  var corner: CGFloat { min(lineHeight / 2, max(4, (font * 0.3).rounded())) }
  var attributes: [NSAttributedString.Key: Any] {
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = lineHeight
    style.maximumLineHeight = lineHeight
    style.lineBreakMode = .byWordWrapping
    return [
      .font: NSFont.systemFont(ofSize: font), .foregroundColor: textColor,
      .paragraphStyle: style,
    ]
  }
}

/// 编辑、展示和合成沿用同一组 TextKit 字形与换行，提交只卸下输入视图。
@MainActor final class TextBlock {
  let content = NSTextStorage()
  private let layout = NSLayoutManager()
  let container = NSTextContainer(size: NSSize(width: 40, height: CGFloat.greatestFiniteMagnitude))

  init() {
    container.lineFragmentPadding = 0
    layout.addTextContainer(container)
    content.addLayoutManager(layout)
  }
  func size(width: CGFloat, lineHeight: CGFloat) -> NSSize {
    container.containerSize.width = width
    layout.ensureLayout(for: container)
    let used = layout.usedRect(for: container)
    let height = max(lineHeight, used.maxY, layout.extraLineFragmentRect.maxY)
    return NSSize(width: width, height: ceil(height))
  }
  func draw(at origin: NSPoint) {
    layout.drawGlyphs(forGlyphRange: layout.glyphRange(for: container), at: origin)
  }
}

final class AnnotationEditor: NSView, NSTextViewDelegate {
  let block = TextBlock()
  let field: NSTextView
  private let box: NSRect
  private(set) var point: NSPoint
  private var pen: Pen
  private var width: CGFloat
  private var manual = false
  private let history = UndoManager()
  private let outline = CAShapeLayer()
  private let grip = Surface(.zero, radius: 5, fill: .white, edge: Style.accent)
  override var isFlipped: Bool { true }
  var handle: NSPoint { NSPoint(x: frame.maxX, y: frame.midY) }
  var mark: Mark {
    Mark(tool: .text, a: point, b: point.offset(width, field.frame.height), pen: pen, text: block)
  }

  init(at origin: NSPoint, in selection: NSRect, pen: Pen, original: Mark?) {
    self.pen = pen
    box = selection
    point = NSPoint(x: origin.x.rounded(), y: origin.y.rounded())
    width = original?.box.width ?? 40
    field = NSTextView(frame: .zero, textContainer: block.container)
    super.init(frame: .zero)
    wantsLayer = true
    clipsToBounds = false
    outline.fillColor = nil
    outline.strokeColor = Style.accent.cgColor
    outline.lineWidth = 1
    outline.lineDashPattern = [3, 2]
    layer?.addSublayer(outline)
    field.isRichText = false
    field.allowsUndo = true
    field.isHorizontallyResizable = false
    field.isVerticallyResizable = false
    field.textContainerInset = .zero
    field.drawsBackground = false
    field.isAutomaticDashSubstitutionEnabled = false
    field.isAutomaticQuoteSubstitutionEnabled = false
    field.isAutomaticTextReplacementEnabled = false
    field.isAutomaticSpellingCorrectionEnabled = false
    field.isContinuousSpellCheckingEnabled = false
    block.container.widthTracksTextView = false
    block.container.heightTracksTextView = false
    field.string = original?.text?.content.string ?? ""
    field.delegate = self
    addSubview(field)
    addSubview(grip)
    update(pen)
    field.setSelectedRange(NSRange(location: block.content.length, length: 0))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  func undoManager(for view: NSTextView) -> UndoManager? { history }
  func textDidChange(_ notification: Notification) { resize(automatic: !manual) }
  func update(_ next: Pen) {
    let changed = pen.font != next.font
    pen = next
    let attrs = pen.attributes
    block.content.setAttributes(attrs, range: NSRange(location: 0, length: block.content.length))
    field.typingAttributes = attrs
    field.defaultParagraphStyle = attrs[.paragraphStyle] as? NSParagraphStyle
    field.insertionPointColor = pen.textColor
    resize(automatic: changed && !manual)
  }

  private func resize(automatic: Bool) {
    if automatic {
      let natural = (field.string as NSString).size(withAttributes: pen.attributes).width
      width = max(16, min(ceil(natural), box.maxX - point.x - 10))
    }
    let size = block.size(width: width, lineHeight: pen.lineHeight)
    let inset = pen.pad + 4
    frame = NSRect(
      x: point.x - inset, y: point.y - 4,
      width: width + inset * 2, height: size.height + 8)
    field.frame = NSRect(origin: NSPoint(x: inset, y: 4), size: size)
    grip.frame = NSRect(x: bounds.width - 5, y: bounds.midY - 5, width: 10, height: 10)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    outline.frame = bounds
    let r = pen.corner + 4
    outline.path = CGPath(
      roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5),
      cornerWidth: r, cornerHeight: r, transform: nil)
    CATransaction.commit()
    needsDisplay = true
  }
  func drag(from start: NSRect, dx: CGFloat, dy: CGFloat, resize: Bool) {
    if resize {
      manual = true
      width = max(40, min(box.maxX - point.x - 10 - pen.pad, start.width + dx))
      self.resize(automatic: false)
    } else if max(abs(dx), abs(dy)) >= 3 || start.origin != point {
      let rect = start.clampedOrigin(
        in: NSRect(
          x: box.minX, y: box.minY, width: max(0, box.width - pen.pad), height: box.height), dx: dx,
        dy: dy)
      point = NSPoint(x: rect.minX.rounded(), y: rect.minY.rounded())
      frame.origin = point.offset(-4 - pen.pad, -4)
    }
  }
  override func draw(_ dirtyRect: NSRect) {
    if pen.filled { bounds.insetBy(dx: 4, dy: 4).rounded(pen.corner, fill: pen.ink) }
  }
}
