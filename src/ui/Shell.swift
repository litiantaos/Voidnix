import AppKit

extension NSScreen {
  package static var atPointer: NSScreen? {
    let screens = NSScreen.screens
    guard screens.count > 1 else { return screens.first }
    let point = NSEvent.mouseLocation
    return screens.first { $0.frame.contains(point) } ?? NSScreen.main
  }
}

extension NSView {
  /// 主窗与独立浮窗共用连续圆角、材质和内缘。外阴影只由 NSWindow 生成。
  package func addWindowBackground() {
    wantsLayer = true
    layer?.cornerRadius = Style.windowRadius
    layer?.cornerCurve = .continuous
    layer?.masksToBounds = true
    let backdrop = NSVisualEffectView(frame: bounds)
    backdrop.material = .headerView
    backdrop.blendingMode = .behindWindow
    backdrop.state = .active
    cover(backdrop)
    cover(
      Surface(
        bounds, radius: Style.windowRadius, fill: Style.shell,
        edge: .pair(NSColor(255, 255, 255, 0.4), NSColor(255, 255, 255, 0.025))))
  }
}

final class Shell: View {
  private let fogA = Fog(second: false)
  private let fogB = Fog(second: true)

  override func setup() {
    addWindowBackground()
    addSubview(fogA)
    addSubview(fogB)
    fitFog()
  }

  override func resizeSubviews(withOldSize oldSize: NSSize) {
    super.resizeSubviews(withOldSize: oldSize)
    fitFog()
  }
  private func fitFog() {
    fogA.fit(bounds.size)
    fogB.fit(bounds.size)
  }

  func animateFog(_ run: Bool) {
    for fog in [fogA, fogB] {
      fog.layer?.removeAnimation(forKey: "focus")
      if run && Style.motion { fog.play() }
    }
  }
}

// 仅在尺寸与外观变化时更新柔边，位移、缩放与透明度由合成器播放一轮。
private final class Fog: View {
  let second: Bool
  private var padding: CGFloat { (second ? 52 : 48) * 3 }
  private var ellipse: NSRect { bounds.insetBy(dx: padding, dy: padding) }

  init(second: Bool) {
    self.second = second
    super.init(frame: .zero)
    wantsLayer = true
    alphaValue = second ? 0.58 : 0.72
  }

  func fit(_ size: NSSize) {
    let unit =
      second
      ? NSRect(x: 0.42, y: 0.48, width: 0.54, height: 0.46)
      : NSRect(x: 0.10, y: 0.06, width: 0.58, height: 0.48)
    let shape = unit.applying(CGAffineTransform(scaleX: size.width, y: size.height))
    let target = shape.insetBy(dx: -padding, dy: -padding)
    guard target != frame else { return }
    frame = target
    needsDisplay = true
  }

  // 模糊半径至少 48 pt，每 4 pt 采样一次仍有 12 个样本。只降低雾纹理分辨率。
  override var wantsUpdateLayer: Bool { true }
  override func updateLayer() {
    let color: NSColor =
      second
      ? .pair(NSColor(205, 218, 245, 0.24), NSColor(50, 70, 120, 0.22))
      : .pair(NSColor(215, 230, 255, 0.32), NSColor(60, 80, 130, 0.30))
    let width = Int(ceil(bounds.width / 4))
    let height = Int(ceil(bounds.height / 4))
    guard
      let bitmap = CGContext(
        data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    // 椭圆本身在画布外，只把柔边投影落在纹理中心。
    let shape = ellipse.applying(CGAffineTransform(scaleX: 0.25, y: 0.25))
    let offset = CGFloat(2 * width)
    bitmap.setShadow(
      offset: CGSize(width: offset, height: 0), blur: second ? 26 : 24, color: color.cgColor)
    bitmap.fillEllipse(in: shape.offsetBy(dx: -offset, dy: 0))
    layer?.contents = bitmap.makeImage()
  }

  func play() {
    let frames: [(CGFloat, CGFloat, CGFloat, CGFloat)] =
      second
      ? [
        (0, 0, 1.02, 0), (-5, -4, 1.05, -2), (-3, -7, 1.06, -3), (6, -4, 1.02, 2), (5, 4, 0.98, 2),
        (0, 0, 1.02, 0),
      ]
      : [
        (0, 0, 1, 0), (6, 3, 1.04, 3), (4, 7, 1.06, 1), (-5, 5, 0.98, -2), (-4, -2, 1.02, -1),
        (0, 0, 1, 0),
      ]
    let movement = CAKeyframeAnimation(keyPath: "transform")
    movement.values = frames.map { x, y, s, r in
      let t = CATransform3DMakeTranslation(ellipse.width * x / 100, ellipse.height * y / 100, 0)
      return NSValue(
        caTransform3D: CATransform3DScale(CATransform3DRotate(t, r * .pi / 180, 0, 0, 1), s, s, 1))
    }
    let opacity = CAKeyframeAnimation(keyPath: "opacity")
    opacity.values =
      second ? [0.58, 0.66, 0.5, 0.62, 0.54, 0.58] : [0.72, 0.8, 0.65, 0.76, 0.68, 0.72]
    let group = CAAnimationGroup()
    group.duration = second ? 9.5 : 8
    group.animations = [movement, opacity]
    for a in [movement, opacity] {
      a.duration = group.duration
      a.keyTimes = second ? [0, 0.18, 0.38, 0.58, 0.78, 1] : [0, 0.2, 0.4, 0.6, 0.8, 1]
      a.timingFunctions = Array(
        repeating: CAMediaTimingFunction(controlPoints: 0.4, 0.05, 0.2, 1), count: 5)
    }
    layer?.add(group, forKey: "focus")
  }
}

private final class SearchField: NSTextField {
  override func draw(_ dirtyRect: NSRect) {
    NSGraphicsContext.current?.cgContext.setShouldSmoothFonts(false)
    super.draw(dirtyRect)
  }
}

private final class Tag: View {
  var title = "" {
    didSet {
      needsDisplay = true
      setAccessibilityLabel(title)
    }
  }
  override func setup() {
    setAccessibilityElement(true)
    setAccessibilityRole(.button)
  }
  override func accessibilityPerformPress() -> Bool {
    guard !isHidden, let back = (superview as? Chrome)?.onBack else { return false }
    back()
    return true
  }
  override func draw(_ rect: NSRect) {
    bounds.rounded(Style.controlRadius, fill: Style.ghostHover)
    let x = Style.inset + Button.iconSpace
    title.paint(
      in: NSRect(x: x, y: 0, width: bounds.width - x, height: bounds.height), size: 12,
      color: Style.secondary)
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
/// AppKit 26 为动态子树向父视图登记属性依赖，移走子树后仍可能保留到父视图释放。
/// 将这一批依赖的所有者限定在一次窗口会话。容器本身不参与鼠标命中。
final class PageHost: NSScrollView {
  override var isFlipped: Bool { true }
  override init(frame frameRect: NSRect) {
    super.init(frame: frameRect)
    drawsBackground = false
    automaticallyAdjustsContentInsets = false
    horizontalScrollElasticity = .none
    verticalScrollElasticity = .none
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func scrollWheel(with event: NSEvent) { nextResponder?.scrollWheel(with: event) }
  override func hitTest(_ point: NSPoint) -> NSView? {
    let hit = super.hitTest(point)
    return hit === self || hit === contentView ? nil : hit
  }
  func attach(to parent: NSView, below sibling: NSView) {
    guard superview == nil else { return }
    frame = parent.bounds
    autoresizingMask = [.width, .height]
    parent.addSubview(self, positioned: .below, relativeTo: sibling)
  }
}

final class Chrome: View {
  private let tagView = Tag()
  let input: NSTextField = SearchField()
  private let tagIcon = NSImageView()
  private let close = NSImageView()
  private var tagRect = NSRect.zero
  var onBack: (() -> Void)?
  var trailing: Button? {
    didSet {
      oldValue?.removeFromSuperview()
      if let trailing { addSubview(trailing) }
    }
  }
  var accessory: NSView? {
    didSet {
      guard oldValue !== accessory else { return }
      oldValue?.removeFromSuperview()
      if let accessory { addSubview(accessory) }
    }
  }
  var onClose: (() -> Void)?
  private var tracking: NSTrackingArea?
  private let bar = Style.bar

  override func setup() {
    addSubview(Glass(frame: bar))
    input.isBezeled = false
    input.drawsBackground = false
    input.focusRingType = .none
    input.font = Style.font(16)
    input.textColor = Style.primary
    input.cell?.usesSingleLineMode = true
    input.cell?.isScrollable = true
    input.lineBreakMode = .byClipping
    input.allowsEditingTextAttributes = false
    addSubview(input)
    addSubview(tagView)
    addSubview(tagIcon)
    addSubview(close)
    close.show("close-line", tint: Style.secondary)
    configure(nil)
  }

  func configure(_ target: Tool?, screen: Screen? = nil) {
    if let target {
      let width = target.name.textWidth() + 2 * Style.inset + Button.iconSpace
      tagRect = NSRect(
        x: bar.minX + Style.inset, y: bar.midY - Style.controlHeight / 2,
        width: width, height: Style.controlHeight)
      tagIcon.show(target.icon, tint: Style.muted)
      tagIcon.frame = NSRect(
        x: tagRect.minX + Style.inset, y: bar.midY - Style.iconSize / 2,
        width: Style.iconSize, height: Style.iconSize)
      close.frame = tagIcon.frame.square(12)
    } else {
      tagRect = .zero
    }
    tagView.frame = tagRect
    tagView.title = target?.name ?? ""
    tagView.isHidden = target == nil
    tagIcon.isHidden = target == nil
    close.isHidden = target == nil
    tagIcon.alphaValue = 1
    close.alphaValue = 0
    let x = (target == nil ? bar.minX : tagRect.maxX) + Style.inset
    var right = bar.maxX - Style.inset
    if let trailing {
      trailing.setFrameOrigin(
        NSPoint(x: right - trailing.frame.width, y: bar.midY - trailing.frame.height / 2))
      right -= trailing.frame.width + Style.inset
    }
    if let accessory {
      accessory.setFrameOrigin(
        NSPoint(
          x: right - accessory.frame.width, y: bar.midY - accessory.frame.height / 2))
    }
    let prompt: String?
    if let screen {
      prompt = localized("搜索\(screen.title)", "Search \(screen.title)")
    } else if let target {
      switch target.searchField {
      case .standard: prompt = localized("在 \(target.name) 中搜索", "Search in \(target.name)")
      case .prompt(let value): prompt = value
      case nil: prompt = nil
      }
    } else {
      prompt = localized("搜索应用、文件、扩展等", "Search apps, files, extensions…")
    }
    input.isHidden = prompt == nil
    input.setAccessibilityLabel(prompt)
    let promptChanged = input.placeholderAttributedString?.string != prompt
    input.placeholderAttributedString = prompt.map {
      NSAttributedString(
        string: $0, attributes: [.font: Style.font(16), .foregroundColor: Style.muted])
    }
    // 保留焦点进入扩展时，已有的共享编辑器仍持有上一页的提示。
    if promptChanged, let editor = input.currentEditor() {
      _ = input.cell?.setUpFieldEditorAttributes(editor)
    }
    let h = input.cell!.cellSize.height
    input.frame = NSRect(
      x: x - 2, y: bar.midY - h / 2 + 0.5,
      width: max(0, right - x + 2 - (accessory.map { $0.frame.width + Style.spacing } ?? 0)),
      height: h)
    updateTrackingAreas()
  }

  // 顶部渐变和搜索框阴影的中段沿水平方向不变。两端按屏幕倍率原样绘制，拉伸中间一列。
  override var wantsUpdateLayer: Bool { true }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    needsDisplay = true
  }
  override func updateLayer() {
    let side: CGFloat = 88
    let size = NSSize(width: side * 2 + 1, height: bounds.height)
    stretch(size, center: NSRect(x: side, y: 0, width: 1, height: size.height)) {
      NSGradient(starting: Style.tint, ending: Style.tint.withAlphaComponent(0))?.draw(
        in: NSRect(origin: .zero, size: size), angle: 90)
      shadow(
        NSRect(x: bar.minX, y: bar.minY, width: size.width - 2 * bar.minX, height: bar.height), .bar
      )
    }
  }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let tracking {
      removeTrackingArea(tracking)
      self.tracking = nil
    }
    guard !tagRect.isEmpty else { return }
    let area = NSTrackingArea(
      rect: tagRect, options: [.activeAlways, .mouseEnteredAndExited], owner: self)
    addTrackingArea(area)
    tracking = area
  }
  override func mouseEntered(with event: NSEvent) { hover(true) }
  override func mouseExited(with event: NSEvent) { hover(false) }
  private func hover(_ over: Bool) {
    NSAnimationContext.runAnimationGroup { ctx in
      ctx.duration = Style.motion ? Style.fast : 0
      close.animator().alphaValue = over ? 1 : 0
      tagIcon.animator().alphaValue = over ? 0 : 1
    }
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard let hit = super.hitTest(point) else { return nil }
    return hit == tagIcon || hit == close ? self : hit
  }
  override func mouseDown(with event: NSEvent) {
    let p = convert(event.locationInWindow, from: nil)
    if tagRect.contains(p) {
      if tagIcon.frame.insetBy(dx: -2, dy: -2).contains(p) { onClose?() } else { onBack?() }
    } else if bar.contains(p) && !input.isHidden {
      window?.makeFirstResponder(input)
    } else if event.clickCount == 1 {
      window?.performDrag(with: event)
    }
  }
}
