import AppKit

/// 带数值的轻量整数滑块，拖动和键盘修改都走同一条更新路径。
package final class ValueSlider: NSView {
  private static let diameter: CGFloat = 12
  private var value: Int
  private let range: ClosedRange<Int>
  private let valueWidth: CGFloat
  private let suffix: String
  private let changed: (Int) -> Void
  override package var isFlipped: Bool { true }
  package init(
    value: Int, range: ClosedRange<Int>, width: CGFloat = 90, valueWidth: CGFloat = 20,
    suffix: String = "", hint: String,
    change: @escaping (Int) -> Void
  ) {
    self.value = max(range.lowerBound, min(range.upperBound, value))
    self.range = range
    self.valueWidth = valueWidth
    self.suffix = suffix
    self.changed = change
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: Style.controlHeight))
    toolTip = hint
    setAccessibilityElement(true)
    setAccessibilityRole(.slider)
    setAccessibilityLabel(hint)
    setAccessibilityValue(self.value)
    setAccessibilityMinValue(range.lowerBound)
    setAccessibilityMaxValue(range.upperBound)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private var length: CGFloat { max(1, bounds.width - valueWidth - Style.gap - Self.diameter) }
  override package func draw(_ rect: NSRect) {
    let frac =
      CGFloat(value - range.lowerBound) / CGFloat(max(1, range.upperBound - range.lowerBound))
    let diameter = Self.diameter
    let rail = NSRect(x: 0, y: bounds.midY - 2, width: length + diameter, height: 4)
    rail.rounded(rail.height / 2, fill: Style.mist)
    let thumb = NSRect(
      x: length * frac, y: bounds.midY - diameter / 2, width: diameter, height: diameter)
    thumb.rounded(diameter / 2, fill: Style.surface)
    let dot = thumb.insetBy(dx: 2, dy: 2)
    dot.rounded(dot.width / 2, fill: Style.accent)
    "\(value)\(suffix)".paint(
      in: NSRect(x: bounds.width - valueWidth, y: 0, width: valueWidth, height: bounds.height),
      size: 12,
      color: Style.secondary, align: .right)
  }
  override package func mouseDown(with event: NSEvent) { mouseDragged(with: event) }
  override package func mouseDragged(with event: NSEvent) {
    let fraction = max(
      0, min(1, (convert(event.locationInWindow, from: nil).x - Self.diameter / 2) / length))
    set(range.lowerBound + Int((fraction * CGFloat(range.upperBound - range.lowerBound)).rounded()))
  }
  private func set(_ proposed: Int) {
    let v = max(range.lowerBound, min(range.upperBound, proposed))
    guard v != value else { return }
    value = v
    setAccessibilityValue(v)
    needsDisplay = true
    changed(v)
  }
  override package func accessibilityPerformIncrement() -> Bool {
    set(value + 1)
    return true
  }
  override package func accessibilityPerformDecrement() -> Bool {
    set(value - 1)
    return true
  }
  override package var acceptsFirstResponder: Bool { true }
  override package func keyDown(with event: NSEvent) {
    switch event.keyCode {
    case 123, 125: set(value - 1)
    case 124, 126: set(value + 1)
    default: super.keyDown(with: event)
    }
  }
}
