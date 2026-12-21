import AppKit

/// AppKit 管理视图图层的锚点。只让需要旋转的图形拥有自己的中心锚点，布局和命中区不参与旋转。
final class GlyphView: View {
  private var symbol = ""
  private var rotor: CALayer?
  var tint = Style.primary { didSet { needsDisplay = true } }

  func show(_ name: String, tint: NSColor) {
    self.tint = tint
    guard symbol != name else { return }
    symbol = name
    if rotor == nil && (name == "loader-4-line" || name == "arrow-down-s-line") {
      wantsLayer = true
      let icon = CALayer()
      icon.anchorPoint = CGPoint(x: 0.5, y: 0.5)
      rotor = icon
      layer?.contents = nil
      layer?.addSublayer(icon)
    }
    spin()
  }

  override func draw(_ rect: NSRect) {
    Icons.draw(symbol, in: bounds, color: tint)
  }
  override var wantsUpdateLayer: Bool { rotor != nil }
  override func updateLayer() {
    guard let rotor, !bounds.isEmpty else { return }
    let scale = window?.backingScaleFactor ?? 2
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rotor.bounds = bounds
    rotor.position = CGPoint(x: bounds.midX, y: bounds.midY)
    rotor.contentsScale = scale
    rotor.contents = bitmap(bounds.size, scale: scale) {
      Icons.draw(symbol, in: bounds, color: tint)
    }
    CATransaction.commit()
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    needsDisplay = true
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    spin()
  }
  override func viewDidHide() {
    super.viewDidHide()
    rotor?.removeAnimation(forKey: "spin")
  }
  override func viewDidUnhide() {
    super.viewDidUnhide()
    spin()
  }
  private func spin() {
    guard let rotor else { return }
    guard symbol == "loader-4-line", window != nil, !isHiddenOrHasHiddenAncestor, Style.motion
    else {
      rotor.removeAnimation(forKey: "spin")
      return
    }
    guard rotor.animation(forKey: "spin") == nil else { return }
    let spin = CABasicAnimation(keyPath: "transform.rotation.z")
    spin.fromValue = 0
    spin.toValue = 2 * CGFloat.pi
    spin.repeatCount = .infinity
    spin.duration = 1
    rotor.add(spin, forKey: "spin")
  }

  func pointUp(_ up: Bool) {
    guard let rotor else { return }
    let current = (rotor.presentation() ?? rotor).transform
    let angle: CGFloat = up ? .pi : 0
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    rotor.transform = CATransform3DMakeRotation(angle, 0, 0, 1)
    CATransaction.commit()
    rotor.removeAnimation(forKey: "turn")
    guard Style.motion, window?.isVisible == true else { return }
    let turn = CABasicAnimation(keyPath: "transform.rotation.z")
    turn.fromValue = abs(atan2(current.m12, current.m11))
    turn.toValue = angle
    turn.duration = Style.normal
    turn.timingFunction = Style.easeOut
    rotor.add(turn, forKey: "turn")
  }
}

extension NSView {
  package static func spinner() -> NSView {
    let icon = GlyphView()
    icon.show("loader-4-line", tint: Style.muted)
    return icon
  }
}

@MainActor package enum Language {
  package static var english = false
}

@MainActor package func localized(_ zh: String, _ en: String) -> String {
  Language.english ? en : zh
}

/// 页面与滚动文档统一使用左上角坐标。普通容器不创建绘制缓冲。
package final class Canvas: NSView {
  package var arrange: ((NSRect) -> Void)?
  package var click: ((NSPoint, NSEvent) -> Void)?
  override package var isFlipped: Bool { true }
  override package func layout() {
    super.layout()
    arrange?(bounds)
  }
  override package func mouseDown(with event: NSEvent) {
    if let click {
      click(convert(event.locationInWindow, from: nil), event)
    } else {
      super.mouseDown(with: event)
    }
  }
}

extension NSView {
  package func cover(_ view: NSView) {
    view.frame = bounds
    view.autoresizingMask = [.width, .height]
    addSubview(view)
  }
  package func place(_ view: NSView, _ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat) {
    view.frame = NSRect(x: x, y: y, width: w, height: h)
    if view.superview !== self { addSubview(view) }
  }
}

extension NSTextField {
  /// 单行标签的 cellSize 包含两侧绘制留白。intrinsicContentSize 只给出内容宽度。
  package var captionSize: NSSize {
    let size = cell?.cellSize ?? intrinsicContentSize
    return NSSize(width: ceil(size.width), height: ceil(size.height))
  }

  #if VERIFY
    package var clipsCaption: Bool {
      guard let cell, !stringValue.isEmpty else { return false }
      return !cell.expansionFrame(withFrame: bounds, in: self).isEmpty
    }
  #endif
  package static func caption(
    _ text: String, size: CGFloat = 14, weight: NSFont.Weight = .regular,
    color: NSColor = Style.primary, alignment: NSTextAlignment = .left
  ) -> NSTextField {
    let field = NSTextField(labelWithString: text)
    field.font = Style.font(size, weight)
    field.textColor = color
    field.alignment = alignment
    field.lineBreakMode = .byTruncatingTail
    field.cell?.usesSingleLineMode = true
    return field
  }
}

extension NSScrollView {
  package static func plain(_ document: NSView) -> NSScrollView {
    let scroll = NSScrollView()
    scroll.drawsBackground = false
    scroll.automaticallyAdjustsContentInsets = false
    scroll.contentView.postsBoundsChangedNotifications = true
    scroll.documentView = document
    return scroll
  }
}

extension Button {
  package static func action(
    _ title: String, primary: Bool = false, danger: Bool = false, icon: String = "",
    perform: @escaping () -> Void
  ) -> Button {
    let width = fittedWidth(title, icon: !icon.isEmpty, primary: primary)
    let b = Button(icon, label: title, width: width, action: perform)
    if !icon.isEmpty { b.leadingIcon = true }
    b.primary = primary
    b.color = primary ? .white : danger ? Style.danger : Style.primary
    return b
  }
  package static func toggle(_ enabled: Bool, change: @escaping (Bool) -> Void) -> Button {
    let label = enabled ? localized("已开启", "On") : localized("已关闭", "Off")
    let button = Button.action(label, primary: enabled) { change(!enabled) }
    button.setAccessibilityRole(.checkBox)
    button.setAccessibilityValue(enabled)
    return button
  }
  package static func shortcut(_ panel: Panel, _ id: String, changed: (() -> Void)? = nil) -> Button
  {
    let field = ShortcutField(panel, id, changed: changed)
    let button = Button(width: field.frame.width)
    button.setAccessibilityLabel(panel.keys.label(id))
    button.addSubview(field)
    button.click = { [weak field] in
      guard let field else { return }
      field.window?.makeFirstResponder(field)
    }
    return button
  }
}

/// 空状态、文件标题共用同一份字体与段落属性测量和绘制。
final class ParagraphLabel: View {
  let value: NSAttributedString
  init(
    _ text: String, width: CGFloat, size: CGFloat, color: NSColor, line: CGFloat,
    weight: NSFont.Weight = .regular, alignment: NSTextAlignment = .center
  ) {
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = line
    style.maximumLineHeight = line
    style.alignment = alignment
    value = NSAttributedString(
      string: text,
      attributes: [
        .font: Style.font(size, weight), .kern: 0, .foregroundColor: color,
        .paragraphStyle: style.copy(),
      ])
    let height = value.boundingRect(
      with: NSSize(width: width, height: CGFloat.greatestFiniteMagnitude),
      options: [.usesLineFragmentOrigin]
    ).height
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: max(line, ceil(height))))
    setAccessibilityElement(true)
    setAccessibilityRole(.staticText)
    setAccessibilityValue(text)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func draw(_ dirtyRect: NSRect) {
    NSGraphicsContext.current?.cgContext.setShouldSmoothFonts(false)
    value.draw(with: bounds, options: [.usesLineFragmentOrigin])
  }
}

@MainActor package func setupState(
  _ title: String, icon: String = "key-2-line", detail: String = "",
  offset: CGFloat = Style.chrome / 2, color: NSColor = Style.muted,
  action: Button? = nil
) -> NSView {
  let body = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  let content = Canvas()
  let width: CGFloat = 480
  var h: CGFloat = 0
  func append(_ view: NSView) {
    if h > 0 { h += Style.inset }
    view.setFrameOrigin(NSPoint(x: (width - view.frame.width) / 2, y: h))
    content.addSubview(view)
    h += view.frame.height
  }
  if !icon.isEmpty {
    let image = GlyphView(frame: NSRect(x: 0, y: 0, width: 24, height: 24))
    image.show(icon, tint: color)
    image.setAccessibilityHidden(true)
    append(image)
  }
  if !title.isEmpty {
    append(ParagraphLabel(title, width: width, size: 14, color: color, line: 20, weight: .medium))
  }
  if !detail.isEmpty {
    append(ParagraphLabel(detail, width: width, size: 12, color: Style.muted, line: 16))
  }
  if let action { append(action) }
  body.addSubview(content)
  let height = h
  body.arrange = { rect in
    content.frame = NSRect(
      x: rect.midX - width / 2, y: round(rect.midY + offset - height / 2), width: width,
      height: height)
  }
  return body
}
