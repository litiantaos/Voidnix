import AppKit

/// 与输入法共享同一份文本状态。预编辑、撤销、程序赋值和提交都只看存储变化。
package final class TextHint: NSTextField, @MainActor NSTextStorageDelegate {
  package init(_ title: String, weight: NSFont.Weight = .medium, lines: Int = 1) {
    super.init(frame: .zero)
    isEditable = false
    isSelectable = false
    isBordered = false
    drawsBackground = false
    font = Style.font(14, weight)
    textColor = Style.muted
    maximumNumberOfLines = lines
    cell?.usesSingleLineMode = lines == 1
    lineBreakMode = lines == 1 ? .byTruncatingTail : .byWordWrapping
    stringValue = title
    setAccessibilityElement(false)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override package func hitTest(_ point: NSPoint) -> NSView? { nil }
  package func follow(_ editor: NSTextView, hidden: Bool = false) {
    editor.textStorage?.delegate = hidden ? nil : self
    isHidden = hidden || !editor.string.isEmpty
  }
  package func textStorage(
    _ storage: NSTextStorage, didProcessEditing mask: NSTextStorageEditActions,
    range: NSRange, changeInLength delta: Int
  ) {
    if mask.contains(.editedCharacters) { isHidden = storage.length > 0 }
  }
}

/// 可自适应高度或在固定行数内滚动的纯文本框。输入法、撤销和选择由 NSTextView 管理。
package final class TextArea: NSView, NSTextViewDelegate {
  package let editor = NSTextView()
  // 内框每侧 12 pt，外框每侧 1 pt。maxHeight 只约束内框，与 BaseTextarea 一致。
  private static let line: CGFloat = 20
  private static let inset = Style.inset + 1
  private let scroll = NSScrollView()
  private let history = UndoManager()
  package func undoManager(for view: NSTextView) -> UndoManager? { history }
  private let hint: TextHint
  private let rows: Int
  private let maxHeight: CGFloat?
  private let radius: CGFloat
  package var change: ((String) -> Void)?
  package var value: String {
    get { editor.string }
    set {
      guard editor.string != newValue else { return }
      editor.string = newValue
      editor.setSelectedRange(NSRange(location: newValue.utf16.count, length: 0))
      fit()
    }
  }
  override package var isFlipped: Bool { true }
  package init(
    width: CGFloat, placeholder: String, rows: Int = 0, radius: CGFloat = Style.controlRadius,
    maxHeight: CGFloat? = nil
  ) {
    self.rows = rows
    self.maxHeight = maxHeight
    self.radius = radius
    hint = TextHint(placeholder, lines: max(1, rows))
    super.init(
      frame: NSRect(
        x: 0, y: 0, width: width, height: CGFloat(max(1, rows)) * Self.line + 2 * Self.inset))
    let paragraph = NSMutableParagraphStyle()
    paragraph.minimumLineHeight = Self.line
    paragraph.maximumLineHeight = Self.line
    let font = Style.font(14, .medium)
    editor.font = font
    editor.defaultParagraphStyle = paragraph
    editor.typingAttributes = [
      .font: font, .paragraphStyle: paragraph, .foregroundColor: Style.primary,
    ]
    editor.textColor = Style.primary
    editor.insertionPointColor = Style.accent
    editor.isRichText = false
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticSpellingCorrectionEnabled = false
    editor.allowsUndo = true
    editor.drawsBackground = false
    editor.isVerticallyResizable = true
    editor.isHorizontallyResizable = false
    editor.textContainer?.lineFragmentPadding = 0
    editor.textContainer?.widthTracksTextView = true
    editor.textContainer?.containerSize = NSSize(
      width: width - 2 * Self.inset, height: .greatestFiniteMagnitude)
    editor.frame.size = bounds.insetBy(dx: Self.inset, dy: Self.inset).size
    editor.setAccessibilityLabel(placeholder)
    editor.delegate = self
    hint.follow(editor)
    addSubview(hint)
    scroll.drawsBackground = false
    scroll.automaticallyAdjustsContentInsets = false
    scroll.documentView = editor
    addSubview(scroll)
    fit()
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override package func setFrameSize(_ size: NSSize) {
    super.setFrameSize(size)
    if rows > 0, maxHeight == nil, scroll.superview != nil { fit() }
  }
  private func fit() {
    let w = bounds.width - 2 * Self.inset
    if rows == 0 || maxHeight != nil, let manager = editor.layoutManager,
      let box = editor.textContainer
    {
      manager.ensureLayout(for: box)
      let content = max(manager.usedRect(for: box).maxY, manager.extraLineFragmentUsedRect.maxY)
      let lines = max(CGFloat(max(1, rows)), ceil(content / Self.line))
      frame.size.height = min(
        lines * Self.line + 2 * Self.inset, (maxHeight ?? .greatestFiniteMagnitude) + 2)
    }
    scroll.frame = bounds.insetBy(dx: Self.inset, dy: Self.inset)
    hint.frame = scroll.frame.insetBy(dx: -2, dy: 0)
    editor.minSize = NSSize(width: w, height: scroll.bounds.height)
    editor.setFrameSize(
      NSSize(
        width: w,
        height: rows == 0 ? scroll.bounds.height : max(editor.frame.height, scroll.bounds.height)))
    needsDisplay = true
  }
  package func textDidChange(_ notification: Notification) {
    fit()
    change?(editor.string)
  }
  package func textDidBeginEditing(_ notification: Notification) { needsDisplay = true }
  package func textDidEndEditing(_ notification: Notification) { needsDisplay = true }
  override package func mouseDown(with event: NSEvent) { window?.makeFirstResponder(editor) }
  override package func draw(_ dirtyRect: NSRect) {
    let focused = window?.firstResponder === editor
    bounds.rounded(radius, fill: Style.fill, edge: focused ? Style.focusRing : Style.controlEdge)
  }
}

extension NSScrollView {
  /// 只量一屏。短文整体居中，长文从首行开始排版，由 TextKit 按视口分段绘制。
  @MainActor package static func textPreview(_ string: String, in frame: NSRect) -> NSScrollView {
    let reader = NSTextView(usingTextLayoutManager: true)
    let scroll = plain(reader)
    scroll.frame = frame
    scroll.horizontalScrollElasticity = .none
    let paragraph = NSMutableParagraphStyle()
    let font = Style.font(14)
    let line = font.pointSize * 1.625
    paragraph.minimumLineHeight = line
    paragraph.maximumLineHeight = line
    let content = NSAttributedString(
      string: string,
      attributes: [.font: font, .paragraphStyle: paragraph, .foregroundColor: Style.primary])
    let size = scroll.contentSize
    let measured = content.boundingRect(
      with: NSSize(width: size.width, height: size.height + line), options: .usesLineFragmentOrigin)
    reader.frame = NSRect(origin: .zero, size: size)
    reader.drawsBackground = false
    reader.isEditable = false
    reader.isHorizontallyResizable = false
    reader.isVerticallyResizable = true
    reader.textContainer?.lineFragmentPadding = 0
    reader.textContainer?.widthTracksTextView = true
    if measured.height <= size.height {
      reader.textContainerInset = NSSize(
        width: max(0, floor((size.width - measured.width) / 2)),
        height: floor((size.height - measured.height) / 2))
    }
    reader.textStorage?.setAttributedString(content)
    return scroll
  }
}
