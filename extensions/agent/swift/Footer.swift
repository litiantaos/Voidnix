import AppKit
import Launcher

final class Composer: NSTextView {
  var focusChanged: ((Bool) -> Void)?
  override func becomeFirstResponder() -> Bool {
    let ok = super.becomeFirstResponder()
    if ok { focusChanged?(true) }
    return ok
  }
  override func resignFirstResponder() -> Bool {
    let ok = super.resignFirstResponder()
    if ok { focusChanged?(false) }
    return ok
  }
}

/// 渐隐区只覆盖输入框周围，不给整页消息创建合成遮罩。
final class Footer: NSView {
  private let fade = CAGradientLayer()
  private let panel = CALayer()
  var focused = false { didSet { needsDisplay = true } }
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.addSublayer(fade)
    panel.cornerRadius = Style.panelRadius
    panel.borderWidth = 1
    panel.shadowColor = NSColor.black.cgColor
    panel.shadowOpacity = 0.08
    panel.shadowRadius = 12
    panel.shadowOffset = CGSize(width: 0, height: 4)
    layer?.addSublayer(panel)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override var wantsUpdateLayer: Bool { true }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
  override func updateLayer() {
    fade.colors = [Style.tint.withAlphaComponent(0).cgColor, Style.tint.cgColor]
    panel.backgroundColor = Style.fill.cgColor
    panel.borderColor = (focused ? Style.focusRing : Style.edge).cgColor
  }
  override func layout() {
    super.layout()
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    fade.frame = bounds
    panel.frame = bounds.insetBy(dx: Style.inset, dy: Style.inset)
    panel.shadowPath = CGPath(
      roundedRect: panel.bounds, cornerWidth: panel.cornerRadius, cornerHeight: panel.cornerRadius,
      transform: nil)
    CATransaction.commit()
  }
}

final class FloatingAction: NSView {
  private let button: Button
  private let fill = CALayer()
  private var aurora: CAGradientLayer?
  private var showing = false
  var click: (() -> Void)? {
    get { button.click }
    set { button.click = newValue }
  }
  init(_ symbol: String, hint: String, width: CGFloat) {
    button = Button(symbol, hint: hint)
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: button.frame.height + 2))
    button.plain = true
    button.color = Style.primary
    let radius = bounds.height / 2
    button.frame = bounds
    button.wantsLayer = true
    button.layer?.cornerRadius = radius
    button.layer?.masksToBounds = true
    wantsLayer = true
    layer?.shadowColor = NSColor.black.cgColor
    layer?.shadowPath = CGPath(
      roundedRect: bounds, cornerWidth: radius, cornerHeight: radius, transform: nil)
    layer?.shadowOffset = CGSize(width: 0, height: -3)
    layer?.shadowRadius = 8
    layer?.shadowOpacity = 0.16
    fill.frame = bounds
    fill.cornerRadius = radius
    fill.borderWidth = 1
    fill.masksToBounds = true
    layer?.addSublayer(fill)
    if symbol == "stop-mini-fill" {
      button.setAccessibilityLabel(localized("停止生成", "Stop generating"))
      let light = CAGradientLayer()
      light.type = .conic
      light.frame = bounds.square(ceil(hypot(bounds.width, bounds.height)))
      light.startPoint = CGPoint(x: 0.5, y: 0.5)
      light.endPoint = CGPoint(x: 0.5, y: 1)
      light.colors = [
        Style.accent.withAlphaComponent(0.24).cgColor, NSColor.clear.cgColor,
        Style.warning.withAlphaComponent(0.22).cgColor,
        Style.accent.withAlphaComponent(0.24).cgColor,
      ]
      fill.addSublayer(light)
      aurora = light
    }
    addSubview(button)
    isHidden = true
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override var wantsUpdateLayer: Bool { true }
  override func updateLayer() {
    fill.backgroundColor = Style.control.cgColor
    fill.borderColor = Style.edge.cgColor
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
  func place(visible: Bool, x: CGFloat, y: CGFloat) {
    let target = NSPoint(x: x, y: y)
    let animated = window?.isVisible == true && Style.motion
    let moving = animated && showing && visible && target.x != frame.minX
    if moving {
      NSAnimationContext.runAnimationGroup { context in
        context.duration = Style.normal
        context.timingFunction = Style.easeOut
        animator().setFrameOrigin(target)
      }
    } else if frame.origin != target {
      setFrameOrigin(target)
    }
    guard visible != showing else { return }
    showing = visible
    aurora?.removeAllAnimations()
    if animated && visible, let aurora {
      let rotation = CABasicAnimation(keyPath: "transform.rotation.z")
      rotation.fromValue = 0
      rotation.toValue = Double.pi * 2
      rotation.repeatCount = .infinity
      rotation.duration = 5.5
      aurora.add(rotation, forKey: "spin")
    }
    setPopupVisible(visible)
  }
}
