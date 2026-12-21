import AppKit
import Launcher

extension NSView {
  /// 玻璃与放大窗内容自己裁圆角，外层只负责固定轮廓的投影。
  func captureShadow() {
    wantsLayer = true
    clipsToBounds = false
    guard let layer else { return }
    layer.masksToBounds = false
    layer.shadowColor = NSColor.black.cgColor
    layer.shadowOpacity = 0.26
    layer.shadowOffset = CGSize(width: 0, height: 4)
    layer.shadowRadius = 10
    layer.shadowPath = CGPath(
      roundedRect: bounds, cornerWidth: 10, cornerHeight: 10, transform: nil)
  }
}

@MainActor func instructions(restore: Bool) -> Canvas {
  let bar = Canvas()
  bar.addGlass()
  var tips = [
    ("Esc", localized("取消", "Cancel")), ("F", localized("全屏", "Fullscreen")),
    ("C", localized("复制色值", "Copy color value")),
  ]
  if restore { tips.insert(("R", localized("恢复选区", "Restore selection")), at: 2) }
  var x: CGFloat = 7
  for (key, action) in tips {
    let label = NSTextField.caption(key, size: 12, weight: .medium, alignment: .center)
    let w = max(20, label.captionSize.width + 4)
    bar.place(Surface(.zero, radius: 4, fill: Style.mist), x, 7, w, 20)
    bar.place(label, x, 9, w, 17)
    x += w + 4
    let title = NSTextField.caption(action, size: 12, color: Style.secondary, alignment: .center)
    let tw = title.captionSize.width + 2
    bar.place(title, x, 9, tw, 17)
    x += tw + 4
  }
  bar.frame.size = NSSize(width: x + 1, height: 34)
  bar.captureShadow()
  bar.isHidden = true
  return bar
}

@MainActor final class Countdown {
  let view = Canvas()
  private let digit = NSTextField.caption("", size: 48, weight: .semibold, alignment: .center)
  init() {
    let hint = NSTextField.caption(
      localized("即将开始录屏 · Esc 取消", "Recording starts in a moment · Esc to cancel"),
      size: 12, color: Style.secondary, alignment: .center)
    let width = ceil(hint.intrinsicContentSize.width) + 64
    view.frame.size = NSSize(width: width, height: 110)
    view.addGlass()
    view.place(digit, 0, 16, width, 56)
    view.place(hint, 15, 73, width - 30, 17)
    view.isHidden = true
  }
  func set(_ n: Int, in rect: NSRect) {
    digit.stringValue = String(n)
    view.frame.origin = rect.centerPoint.offset(-view.frame.width / 2, -view.frame.height / 2)
    view.isHidden = false
  }
}

final class ShapeHandle: NSView {
  private let index: Int
  init(_ index: Int) {
    self.index = index
    super.init(frame: .zero)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override var isFlipped: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    if index < 8 {
      bounds.rounded(5, fill: .white, edge: Style.accent)
      return
    }
    Style.accent.setStroke()
    let path = NSBezierPath()
    path.lineCapStyle = .round
    path.lineJoinStyle = .round
    path.lineWidth = 1.5
    let center = bounds.centerPoint
    if index == 8 {
      for angle in stride(from: CGFloat(0), to: 360, by: 90) {
        let start = (angle - 26) * CGFloat.pi / 180
        path.move(to: center.offset(4.5 * cos(start), 4.5 * sin(start)))
        path.appendArc(
          withCenter: center, radius: 4.5, startAngle: angle - 26, endAngle: angle + 26)
      }
    } else {
      path.appendArc(withCenter: center, radius: 4, startAngle: 45, endAngle: 330)
      path.move(to: center.offset(3.5, -4.5))
      path.line(to: center.offset(3.5, -2))
      path.line(to: center.offset(1, -2))
    }
    path.stroke()
  }
}
