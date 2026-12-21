import AppKit

extension NSEvent {
  package var isReturn: Bool { keyCode == 36 || keyCode == 76 }

  // 与现版的滚轮单位一致。触控板已经按点上报，普通滚轮每行折算 40 点。
  var verticalScrollPoints: CGFloat {
    scrollingDeltaY * (hasPreciseScrollingDeltas ? 1 : 40)
  }
}

package final class Button: NSView {
  override package var toolTip: String? {
    didSet { setAccessibilityLabel(toolTip ?? label) }
  }
  package var label = "" {
    didSet {
      if toolTip == nil { setAccessibilityLabel(label) }
      needsDisplay = true
      needsLayout = true
    }
  }
  package var color: NSColor = Style.primary {
    didSet {
      image.tint = color
      needsDisplay = true
    }
  }
  package var symbol = "" {
    didSet {
      image.show(symbol, tint: color)
      needsLayout = true
      needsDisplay = true
    }
  }
  private var action: (() -> Void)?
  package var click: (() -> Void)? {
    get { enabled ? action : nil }
    set { action = newValue }
  }
  package var enabled = true {
    didSet {
      image.alphaValue = enabled ? 1 : primary ? 0.88 : 0.45
      setAccessibilityEnabled(enabled)
      if !enabled {
        hover = false
        pressed = false
      }
      needsDisplay = true
    }
  }
  private let image = GlyphView()
  private var hover = false
  var leadingIcon = false { didSet { needsLayout = true } }
  package var primary = false {
    didSet {
      needsLayout = true
      needsDisplay = true
    }
  }
  static let iconSpace = Style.iconSize + Style.spacing
  private static func padding(_ primary: Bool) -> CGFloat { Style.inset + (primary ? 0 : 1) }
  package static func fittedWidth(_ label: String, icon: Bool, primary: Bool = false) -> CGFloat {
    guard !label.isEmpty else { return Style.controlHeight }
    return label.textWidth(12, .medium) + 2 * padding(primary) + (icon ? iconSpace : 0)
  }
  var expanded = false {
    didSet {
      needsDisplay = true
      image.pointUp(expanded)
      if isSelect { setAccessibilityExpanded(expanded) }
    }
  }
  package var plain = false
  package var active = false { didSet { needsDisplay = true } }
  override package var isFlipped: Bool { true }
  package init(
    _ symbol: String = "", hint: String = "", label: String = "",
    width: CGFloat = Style.controlHeight,
    action: (() -> Void)? = nil
  ) {
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: Style.controlHeight))
    self.label = label
    self.click = action
    addSubview(image)
    self.symbol = symbol
    image.show(symbol, tint: label.isEmpty ? color : Style.muted)
    positionIcon()
    let name = hint.isEmpty ? label : hint
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
    setAccessibilityLabel(name)
    if !hint.isEmpty { toolTip = hint }
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override package func hitTest(_ point: NSPoint) -> NSView? {
    super.hitTest(point) == nil ? nil : self
  }
  private var pressed = false
  private func pointer(inside: Bool, down: Bool) {
    guard inside != hover || down != pressed else { return }
    hover = inside
    pressed = down
    if Style.motion && window?.isVisible == true, let layer {
      let fade = CATransition()
      fade.type = .fade
      fade.duration = Style.fast
      fade.timingFunction = Style.easeOut
      layer.add(fade, forKey: "feedback")
    }
    needsDisplay = true
  }
  override package func mouseEntered(with event: NSEvent) {
    pointer(inside: enabled, down: pressed)
  }
  override package func mouseExited(with event: NSEvent) { pointer(inside: false, down: pressed) }
  override package var mouseDownCanMoveWindow: Bool { false }
  override package func mouseDown(with event: NSEvent) {
    guard enabled else { return }
    // 选择器按下即展开，普通按钮只有在同一按钮内松开才执行。
    if isSelect {
      click?()
      return
    }
    pointer(inside: true, down: true)
  }
  override package func mouseDragged(with event: NSEvent) {
    if pressed {
      pointer(inside: bounds.contains(convert(event.locationInWindow, from: nil)), down: true)
    }
  }
  override package func mouseUp(with event: NSEvent) {
    guard pressed else { return }
    let inside = bounds.contains(convert(event.locationInWindow, from: nil))
    pointer(inside: inside, down: false)
    if inside && window != nil && !isHiddenOrHasHiddenAncestor { click?() }
  }
  override package func layout() {
    super.layout()
    positionIcon()
  }
  private func positionIcon() {
    var box = bounds.square(Style.iconSize)
    if !label.isEmpty {
      let edge = Self.padding(primary)
      box.origin.x = leadingIcon ? edge : bounds.maxX - edge - box.width
    }
    image.frame = box
  }
  override package func becomeFirstResponder() -> Bool {
    needsDisplay = true
    return super.becomeFirstResponder()
  }
  override package func resignFirstResponder() -> Bool {
    needsDisplay = true
    return super.resignFirstResponder()
  }
  override package func accessibilityPerformPress() -> Bool {
    guard enabled, let click else { return false }
    click()
    return true
  }
  override package func accessibilityPerformShowMenu() -> Bool {
    isSelect && (expanded || accessibilityPerformPress())
  }
  var isSelect: Bool { accessibilityRole() == .popUpButton }
  private var face: (NSColor, NSColor?) {
    let down = hover && pressed
    let focused = window?.firstResponder === self || expanded
    if primary {
      let fill =
        !enabled
        ? Style.accent.withAlphaComponent(0.6)
        : down ? Style.accentDown : hover ? Style.accentHover : Style.accent
      return (fill, focused ? .white.withAlphaComponent(0.72) : nil)
    }
    if color == Style.danger {
      let line = Style.danger.withAlphaComponent(down ? 0.56 : hover ? 0.48 : 0.22)
      return (down ? Style.dangerDown : Style.dangerFill, line)
    }
    if active { return (Style.active, nil) }
    if plain { return (down ? Style.ghostDown : hover ? Style.ghostHover : .clear, nil) }
    let fill = down ? Style.controlDown : hover ? Style.controlHover : Style.control
    let edge = down ? Style.edgeDown : hover ? Style.edgeHover : Style.controlEdge
    return (fill, focused ? Style.focusRing : edge)
  }
  override package func draw(_ rect: NSRect) {
    let (fill, edge) = face
    bounds.rounded(Style.controlRadius, fill: fill, edge: edge)
    guard !label.isEmpty else { return }
    let ink =
      enabled ? color : color.withAlphaComponent(color.alphaComponent * (primary ? 0.88 : 0.45))
    var box = bounds.insetBy(dx: 4, dy: 0)
    if !symbol.isEmpty {
      let extra = Self.iconSpace
      box.size.width -= extra
      if leadingIcon { box.origin.x += extra }
    }
    label.paint(in: box, size: 12, color: ink, weight: .medium, align: .center)
  }
}
private final class Badge: View {
  override func setup() { wantsLayer = true }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(4, fill: Style.surface, edge: Style.divider)
    Icons.draw(
      "corner-down-left-line", in: NSRect(x: 16, y: 4, width: 11, height: 11), color: Style.muted)
    "⌘".paint(
      in: NSRect(x: 6, y: 0, width: 10, height: 19), size: 11, color: Style.muted, weight: .medium)
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension NSView {
  @MainActor package static func returnBadge() -> NSView {
    Badge(frame: NSRect(x: 0, y: 0, width: 34, height: 19))
  }

  @MainActor package static func toolbar(_ buttons: Button...) -> NSView {
    toolbar(buttons)
  }
  @MainActor package static func toolbar(_ buttons: [Button], gap: CGFloat = Style.spacing)
    -> NSView
  {
    let bar = NSView()
    let height = buttons.map { $0.frame.height }.max() ?? 0
    var x: CGFloat = 0
    for b in buttons {
      bar.addSubview(b)
      b.setFrameOrigin(NSPoint(x: x, y: (height - b.frame.height) / 2))
      x += b.frame.width + gap
    }
    bar.frame.size = NSSize(width: max(0, x - gap), height: height)
    return bar
  }
}

extension NSView {
  /// 已存在的浮层保留编辑状态，复用与菜单相同的进退场曲线。
  package func setPopupVisible(_ visible: Bool) {
    let target: CGFloat = visible ? 1 : 0
    guard isHidden || alphaValue != target else { return }
    if !visible && isHidden { return }
    isHidden = false
    alphaValue = target
    animatePopup(!visible, at: bounds, scale: 0.95, modal: false) { [weak self] in
      if !visible && self?.alphaValue == 0 { self?.isHidden = true }
    }
  }
  fileprivate func animatePopup(
    _ closing: Bool, at card: NSRect, scale: CGFloat, modal: Bool, shift: CGFloat = 0,
    floating: Bool = false, completion: (@MainActor () -> Void)? = nil
  ) {
    let previous = layer?.presentation()
    layer?.removeAnimation(forKey: "popup")
    wantsLayer = true
    guard window?.isVisible == true, Style.motion, let backing = layer else {
      completion?()
      return
    }
    let duration =
      modal ? Style.normal : closing ? Style.fastest : floating ? Style.slow : Style.fast
    // 以卡片中心为准，保留 AppKit 管理的视图锚点。
    let b = backing.bounds
    let anchor = backing.anchorPoint
    let dx = (card.midX - b.minX - b.width * anchor.x) * (1 - scale)
    let dy = (card.midY - b.minY - b.height * anchor.y) * (1 - scale) + shift
    let transform = CATransform3DScale(CATransform3DMakeTranslation(dx, dy, 0), scale, scale, 1)
    let move = CABasicAnimation(keyPath: modal ? "sublayerTransform" : "transform")
    let fade = CABasicAnimation(keyPath: "opacity")
    let current =
      modal ? previous?.sublayerTransform : previous?.transform
    move.fromValue = closing ? current ?? CATransform3DIdentity : transform
    move.toValue = closing ? transform : CATransform3DIdentity
    fade.fromValue = closing ? previous?.opacity ?? 1 : 0
    fade.toValue = closing ? 0 : 1
    let animation = CAAnimationGroup()
    animation.animations = [move, fade]
    animation.duration = duration
    move.duration = duration
    fade.duration = duration
    if floating && !closing {
      let spring = CAMediaTimingFunction(controlPoints: 0.34, 1.56, 0.64, 1)
      move.timingFunction = spring
      fade.timingFunction = spring
    } else {
      animation.timingFunction =
        closing && !modal ? CAMediaTimingFunction(controlPoints: 0.4, 0, 1, 1) : Style.easeOut
    }
    if closing {
      animation.fillMode = .forwards
      animation.isRemovedOnCompletion = false
    }
    CATransaction.begin()
    if let completion {
      CATransaction.setCompletionBlock { MainActor.assumeIsolated { completion() } }
    }
    backing.add(animation, forKey: "popup")
    CATransaction.commit()
  }
}

extension NSWindow {
  /// 顶部提示和布局面板共用位移和弹性。居中的窗口只缩放。
  package func animatePanel(
    enter: Bool, fromTop: Bool = true, completion: (@MainActor () -> Void)? = nil
  ) {
    guard let view = contentView else {
      completion?()
      return
    }
    view.animatePopup(
      !enter, at: view.bounds, scale: enter ? 0.94 : (fromTop ? 0.96 : 0.97),
      modal: false, shift: fromTop ? (enter ? 12 : 8) : 0, floating: true, completion: completion)
  }
}

/// 浮层统一使用主题的进退场曲线。退场开始即交还命中测试和键盘焦点。
final class Overlay: View {
  var card = NSRect.zero
  fileprivate var modal = false
  var entryShift: CGFloat = 0
  private(set) var leaving = false
  func disappear() { transition(true) }
  // addSubview 返回后图层和窗口才都就绪。提前添加动画会被 AppKit 在挂载时移除。
  func appear(in parent: NSView) {
    wantsLayer = true
    parent.addSubview(self)
    transition(false)
  }
  private func transition(_ closing: Bool) {
    leaving = closing
    let full = card == bounds
    animatePopup(
      closing, at: card, scale: full ? 1 : modal ? 0.96 : 0.95, modal: modal, shift: entryShift
    ) {
      [weak self] in if closing { self?.removeFromSuperview() }
    }
  }
  weak var trigger: Button?
  var dropdown: Dropdown?
  var select: ((String) -> Void)?
  var cancel: (() -> Void)?
  var submitForm: (() -> Void)?
  var initialFocus: NSView?
  var coverKey: ((NSEvent) -> Bool)?
  var contentKey: ((NSEvent) -> Bool)?
  var editor: NSTextView?
  private var panel: Panel? { window as? Panel }
  func close() {
    if let panel {
      panel.closeOverlay()
    } else {
      trigger?.expanded = false
      window?.makeFirstResponder(nil)
      disappear()
    }
  }
  func focus() {
    window?.makeFirstResponder(initialFocus ?? editor ?? self)
  }
  override var acceptsFirstResponder: Bool { true }
  func outside(_ event: NSEvent) -> Bool {
    !card.contains(convert(event.locationInWindow, from: nil))
  }
  func handle(_ event: NSEvent) -> Bool {
    if let coverKey { return coverKey(event) }
    if event.keyCode == 53 {
      close()
      return true
    }
    if let contentKey { return contentKey(event) }
    if card == bounds { return false }
    if let dropdown {
      dropdown.key(event)
      return true
    }
    if event.isReturn && (editor == nil || event.modifierFlags.contains(.command)) {
      commit()
      return true
    }
    return initialFocus == nil && editor == nil
  }
  func commit() {
    if let submitForm {
      submitForm()
      return
    }
    let text = editor?.string ?? ""
    cancel = nil
    close()
    select?(text)
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    leaving ? nil : super.hitTest(point)
  }
  override var wantsUpdateLayer: Bool { dropdown == nil }
  override func updateLayer() {
    layer?.backgroundColor =
      (coverKey != nil
      ? NSColor.clear : modal ? NSColor.black.withAlphaComponent(dark ? 0.55 : 0.4) : Style.surface)
      .cgColor
  }
  override func draw(_ dirtyRect: NSRect) {
    shadow(card, .panel)
  }
}

extension Panel {
  package func closeOverlay() {
    guard let overlay else { return }
    overlay.trigger?.expanded = false
    overlay.disappear()
    self.overlay = nil
    focus()
    overlay.cancel?()
    overlay.cancel = nil
  }
  func mount(_ layer: Overlay) {
    closeOverlay()
    overlay = layer
    layer.modal = layer.dropdown == nil && layer.card != layer.bounds
    if let contentView { layer.appear(in: contentView) }
    layer.focus()
  }
}

extension Panel {
  /// 整窗视图沿用模态的焦点和退出机制，保留下面的搜索现场。
  package func cover(
    _ view: NSView, key: @escaping (NSEvent) -> Bool, finished: @escaping () -> Void
  ) {
    let layer = Overlay(frame: contentView!.bounds)
    layer.card = layer.bounds
    layer.coverKey = key
    layer.cancel = { [weak self] in
      self?.chrome.isHidden = false
      self?.activePage?.body.isHidden = false
      self?.results.isHidden = self?.activePage != nil
      self?.focus()
      finished()
    }
    view.frame = layer.bounds
    view.autoresizingMask = [.width, .height]
    layer.addSubview(view)
    mount(layer)
    chrome.isHidden = true
    activePage?.body.isHidden = true
    results.isHidden = true
  }
  package func preview(_ view: NSView) {
    let overlay = Overlay(frame: contentView!.bounds)
    overlay.card = overlay.bounds
    view.frame = overlay.bounds.insetBy(dx: Style.inset, dy: Style.inset)
    overlay.addSubview(view)
    mount(overlay)
  }
  package func message(_ text: String, error: Bool = false, seconds: Double = 2) {
    notices.display(
      text, error: error, seconds: seconds,
      screen: NSScreen.atPointer ?? screen)
  }
}
