import AppKit

package struct Field {
  let name, value, placeholder: String
  let secret, revealable, multiple: Bool
  let suggest: (([String]) -> String?)?
  package init(
    _ name: String, _ value: String = "", placeholder: String = "", secret: Bool = false,
    revealable: Bool = true,
    multiple: Bool = false, suggest: (([String]) -> String?)? = nil
  ) {
    self.name = name
    self.value = value
    self.placeholder = placeholder
    self.secret = secret
    self.revealable = secret && revealable
    self.multiple = multiple
    self.suggest = suggest
  }
}

final class FormFields: NSView, NSTextFieldDelegate {
  let fields: [Field]
  private var rows: [[NSTextField]] = []
  private weak var active: NSTextField?
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    let center = NotificationCenter.default
    center.removeObserver(self, name: NSWindow.didUpdateNotification, object: nil)
    if let window {
      center.addObserver(
        self, selector: #selector(focusChanged), name: NSWindow.didUpdateNotification,
        object: window)
    }
  }
  @objc private func focusChanged() {
    let field = (window?.firstResponder as? NSTextView)?.delegate as? NSTextField
    guard field !== active else { return }
    active = field
    needsDisplay = true
  }
  override func draw(_ dirtyRect: NSRect) {
    for (i, group) in rows.enumerated() {
      for input in group {
        let rect = NSRect(
          x: 0, y: input.frame.midY - Style.controlHeight / 2, width: fieldWidth(fields[i]),
          height: Style.controlHeight)
        guard rect.intersects(dirtyRect) else { continue }
        rect.rounded(
          Style.controlRadius, fill: Style.control,
          edge: input.currentEditor() != nil ? Style.focusRing : Style.controlEdge)
      }
    }
  }
  override var isFlipped: Bool { true }
  var submitting = false
  override func hitTest(_ point: NSPoint) -> NSView? {
    submitting ? nil : super.hitTest(point)
  }
  var first: NSView? { rows.first?.first }
  var values: [String] { rows.map { $0.map(\.stringValue).joined(separator: "\n") } }

  init(_ fields: [Field], width: CGFloat) {
    self.fields = fields
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: 0))
    rows = fields.map { field in
      let items = field.multiple ? field.value.components(separatedBy: "\n") : [field.value]
      return items.map { input(field, $0) }
    }
    arrange()
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  private func input(_ field: Field, _ value: String, revealed: Bool = false) -> NSTextField {
    let input = NSTextField.input(value, secure: field.secret && (!field.revealable || !revealed))
    if fields.contains(where: { $0.suggest != nil }) { input.delegate = self }
    input.placeholderAttributedString = NSAttributedString(
      string: field.placeholder, attributes: [.font: Style.font(12), .foregroundColor: Style.muted])
    input.setAccessibilityLabel(field.name)
    return input
  }
  func controlTextDidChange(_ notification: Notification) {
    guard let source = notification.object as? NSTextField else { return }
    for (index, field) in fields.enumerated() {
      guard let suggest = field.suggest, let target = rows[index].first, target !== source,
        target.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        let value = suggest(values)
      else { continue }
      target.stringValue = value
    }
  }
  private func toggleSecret(_ i: Int, _ j: Int) {
    window?.makeFirstResponder(nil)
    let current = rows[i][j]
    rows[i][j] = input(fields[i], current.stringValue, revealed: current is NSSecureTextField)
    arrange()
    window?.makeFirstResponder(rows[i][j])
  }
  private func fieldWidth(_ field: Field) -> CGFloat {
    bounds.width - (field.multiple ? Style.controlHeight + Style.gap : 0)
  }
  private func arrange() {
    subviews = []
    var y: CGFloat = 0
    for (i, field) in fields.enumerated() {
      let label = NSTextField.caption(field.name, size: 12, weight: .regular, color: Style.muted)
      place(label, -2, y, bounds.width + 4, 18)
      y += 22
      for (j, editor) in rows[i].enumerated() {
        let w = fieldWidth(field)
        let padding = Style.inset - 2  // NSTextField 自带 2 pt 内边距。
        let eyeX = w - Style.controlHeight - 4
        let right = field.revealable ? eyeX - 2 : w - padding
        editor.center(
          in: NSRect(x: padding, y: y, width: right - padding, height: Style.controlHeight))
        addSubview(editor)
        if field.revealable {
          let revealed = !(editor is NSSecureTextField)
          let eye = Button(
            revealed ? "eye-off-line" : "eye-line",
            hint: revealed ? localized("隐藏", "Hide") : localized("显示", "Reveal")
          ) { [weak self] in
            self?.toggleSecret(i, j)
          }
          eye.plain = true
          eye.color = Style.muted
          place(eye, eyeX, y, Style.controlHeight, Style.controlHeight)
        }
        if field.multiple {
          let add = j == rows[i].count - 1
          let button = Button(
            add ? "add-line" : "close-line",
            hint: add ? localized("添加", "Add") : localized("删除", "Delete")
          ) { [weak self] in
            guard let self else { return }
            if add { rows[i].append(input(field, "")) } else { rows[i].remove(at: j) }
            arrange()
            if let next = rows[i].last {
              window?.makeFirstResponder(next)
              next.scrollToVisible(next.bounds)
            }
          }
          place(button, w + Style.gap, y, Style.controlHeight, Style.controlHeight)
        }
        y += Style.controlHeight + Style.gap
      }
      y += Style.gap
    }
    frame.size.height = y
    needsDisplay = true
    let all = rows.flatMap { $0 }
    for (n, field) in all.enumerated() { field.nextKeyView = all[(n + 1) % all.count] }
  }
}
