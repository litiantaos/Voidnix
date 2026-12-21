import AppKit

extension NSTextField {
  static func input(_ value: String, secure: Bool, alignment: NSTextAlignment = .left)
    -> NSTextField
  {
    let field = secure ? NSSecureTextField() : NSTextField()
    field.isBordered = false
    field.focusRingType = .none
    field.drawsBackground = false
    field.font = Style.font(12)
    field.textColor = Style.primary
    field.alignment = alignment
    field.cell?.usesSingleLineMode = true
    field.cell?.isScrollable = true
    field.lineBreakMode = .byClipping
    field.stringValue = value
    return field
  }
  func center(in area: NSRect) {
    let h = min(area.height, ceil(intrinsicContentSize.height))
    frame = NSRect(x: area.minX, y: area.midY - h / 2, width: area.width, height: h)
  }
}

/// 紧凑行内输入，输入时保留草稿，失焦时由调用方校验并返回最终显示值。
package final class InlineField: NSView, NSTextFieldDelegate {
  package let field: NSTextField
  package var change: ((String) -> Void)?
  private let commit: (String) -> String
  private var focused = false { didSet { needsDisplay = true } }
  package init(
    _ value: String, width: CGFloat, alignment: NSTextAlignment = .center, secure: Bool = false,
    trailing: CGFloat = 0,
    commit: @escaping (String) -> String
  ) {
    self.commit = commit
    field = .input(value, secure: secure, alignment: alignment)
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: Style.controlHeight))
    field.delegate = self
    var area = bounds.insetBy(dx: Style.gap, dy: 0)
    area.size.width -= trailing
    field.center(in: area)
    addSubview(field)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  package func focus() {
    window?.makeFirstResponder(field)
    field.selectText(nil)
  }
  package var editing: Bool { field.currentEditor() != nil }
  package func controlTextDidChange(_ obj: Notification) { change?(field.stringValue) }
  package func controlTextDidBeginEditing(_ obj: Notification) { focused = true }
  package func controlTextDidEndEditing(_ obj: Notification) {
    focused = false
    field.stringValue = commit(field.stringValue)
  }
  override package func mouseDown(with event: NSEvent) { focus() }
  override package func draw(_ dirtyRect: NSRect) {
    bounds.rounded(
      Style.controlRadius, fill: Style.control,
      edge: focused || editing ? Style.focusRing : Style.controlEdge)
  }
}
