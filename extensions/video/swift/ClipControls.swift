import AppKit
import Launcher

final class ClipHeader: NSView {
  override func mouseDown(with event: NSEvent) {
    if event.clickCount == 2 { window?.performZoom(nil) } else { window?.performDrag(with: event) }
  }
}

extension NSView {
  fileprivate func fitLabels(
    _ left: NSTextField, _ right: NSTextField, inset: CGFloat, height: CGFloat
  ) {
    left.sizeToFit()
    right.sizeToFit()
    frame.size = NSSize(
      width: 2 * inset + left.frame.width + Style.gap + right.frame.width, height: height)
    left.frame.origin = NSPoint(x: inset, y: bounds.midY - left.frame.height / 2)
    right.frame.origin = NSPoint(
      x: left.frame.maxX + Style.gap, y: bounds.midY - right.frame.height / 2)
  }
}

final class ClipMark: NSView {
  private let key: NSTextField
  private let text = NSTextField.caption("", size: 11)
  private var marked = false
  init(_ letter: String) {
    key = NSTextField.caption(letter, size: 11, weight: .semibold)
    super.init(frame: .zero)
    wantsLayer = true
    layer?.cornerRadius = Style.controlRadius
    addSubview(key)
    addSubview(text)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func show(_ value: String?) {
    marked = value != nil
    let color = marked ? Style.warning : Style.muted
    text.stringValue = value ?? localized("未设", "not set")
    text.textColor = color
    key.textColor = color
    fitLabels(key, text, inset: Style.gap, height: 24)
    needsDisplay = true
  }
  override var wantsUpdateLayer: Bool { true }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
  override func updateLayer() {
    layer?.backgroundColor =
      (marked ? Style.warning.withAlphaComponent(0.12) : Style.divider).cgColor
  }
}

final class ClipTab: NSView {
  private let button: Button
  private let title: NSTextField
  private let count = NSTextField.caption("", size: 10, color: Style.muted)
  init(_ label: String, perform: @escaping () -> Void) {
    button = Button(hint: label, action: perform)
    title = NSTextField.caption(label, size: 12)
    super.init(frame: .zero)
    cover(button)
    addSubview(title)
    addSubview(count)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func show(_ n: Int, active: Bool) {
    title.textColor = active ? Style.accent : Style.primary
    count.stringValue = String(n)
    fitLabels(title, count, inset: Style.inset, height: Style.controlHeight)
  }
  override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : button }
}
