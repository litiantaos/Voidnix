import AppKit

// 文字使用系统等宽字体，中文由系统回退到苹方。
extension NSColor {
  package convenience init(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) {
    self.init(srgbRed: r / 255, green: g / 255, blue: b / 255, alpha: a)
  }
  package static func pair(_ light: NSColor, _ dark: NSColor) -> NSColor {
    NSColor(name: nil) { $0.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light }
  }
}

package enum Style {
  package static let accent = NSColor(61, 130, 240)
  package static let primary = NSColor.pair(NSColor(30, 35, 50, 0.92), NSColor(245, 245, 247, 0.92))
  package static let secondary = NSColor.pair(
    NSColor(80, 90, 115, 0.88), NSColor(212, 216, 226, 0.76))
  package static let muted = NSColor.pair(
    NSColor(110, 120, 145, 0.72), NSColor(178, 184, 198, 0.54))
  private static let cool = NSColor(100, 120, 160)
  package static let shadowInk = NSColor.pair(NSColor(40, 40, 50), .black)
  package static func wash(_ light: CGFloat, _ dark: CGFloat) -> NSColor {
    .pair(cool.withAlphaComponent(light), NSColor.white.withAlphaComponent(dark))
  }
  package static let mist = NSColor.pair(
    cool.withAlphaComponent(0.12), NSColor(120, 140, 175, 0.16))
  package static let track = wash(0.12, 0.1)
  package static let active = wash(0.11, 0.1)
  package static let divider = wash(0.1, 0.08)
  package static let control = NSColor.pair(NSColor(255, 255, 255, 0.94), NSColor(44, 44, 48, 0.9))
  package static let controlEdge = NSColor.pair(
    NSColor(110, 130, 165, 0.16), NSColor(255, 255, 255, 0.1))
  static let controlHover = NSColor.pair(NSColor(248, 249, 252), NSColor(255, 255, 255, 0.05))
  static let controlDown = NSColor.pair(NSColor(244, 246, 250), NSColor(255, 255, 255, 0.08))
  static let edgeHover = NSColor.pair(NSColor(110, 130, 165, 0.24), NSColor(255, 255, 255, 0.16))
  static let edgeDown = NSColor.pair(NSColor(110, 130, 165, 0.2), NSColor(255, 255, 255, 0.13))
  static let ghostHover = wash(0.08, 0.06)
  static let ghostDown = cool.withAlphaComponent(0.1)
  static let accentHover = NSColor.pair(NSColor(54, 114, 211), NSColor(77, 140, 241))
  static let accentDown = NSColor.pair(NSColor(48, 101, 187), NSColor(92, 150, 242))
  static let dangerFill = NSColor.pair(NSColor(236, 106, 110, 0.04), NSColor(240, 117, 122, 0.1))
  static let dangerDown = NSColor.pair(NSColor(236, 106, 110, 0.08), NSColor(240, 117, 122, 0.16))
  package static let focusRing = NSColor.pair(NSColor(148, 186, 247), NSColor(139, 180, 246))
  package static let panel = NSColor.pair(.white, NSColor(40, 40, 44))
  package static let panelEdge = NSColor.pair(NSColor(0, 0, 0, 0.22), NSColor(255, 255, 255, 0.16))
  package static let success = NSColor.pair(NSColor(61, 154, 106), NSColor(77, 187, 130))
  package static let danger = NSColor.pair(NSColor(236, 106, 110), NSColor(240, 117, 122))
  package static let warning = NSColor.pair(NSColor(217, 137, 26), NSColor(230, 160, 46))
  package static let surface = NSColor.pair(NSColor(248, 248, 249), NSColor(28, 28, 30))
  package static let fill = NSColor.pair(NSColor(246, 246, 248, 0.72), NSColor(28, 28, 30, 0.72))
  package static let edge = NSColor.pair(NSColor(255, 255, 255, 0.98), NSColor(255, 255, 255, 0.06))
  package static let controlRadius: CGFloat = 6
  package static let panelRadius: CGFloat = 10
  package static let cardRadius: CGFloat = 12
  package static let windowRadius: CGFloat = 16
  package static let surfaceEdge = NSColor.pair(
    NSColor(140, 160, 195, 0.28), NSColor(255, 255, 255, 0.1))
  package static let shell = NSColor.pair(NSColor(255, 255, 255, 0.86), NSColor(20, 20, 22, 0.86))
  package static let tint = NSColor.pair(NSColor(239, 243, 247), NSColor(30, 32, 38))
  // 容器、同级控件、控件内部与列表间距分别对应界面的三档留白。
  package static let inset: CGFloat = 12
  package static let spacing: CGFloat = 8
  package static let gap: CGFloat = 6
  package static let controlHeight: CGFloat = 28
  package static let menuInset: CGFloat = 5
  package static let menuRowHeight: CGFloat = 32
  package static let iconSize: CGFloat = 14
  package static let compactIcon: CGFloat = 12
  @MainActor package static let overlayTitle = NSFont.systemFont(ofSize: 13, weight: .medium)
  package static let compactHeight = controlHeight + 2 * gap
  package static let width: CGFloat = 780, height: CGFloat = 520
  package static let size = NSSize(width: width, height: height)
  package static let contentWidth = width - inset * 2
  package static let rowWidth = contentWidth - inset * 2
  static let bar = NSRect(
    x: inset, y: inset, width: contentWidth, height: controlHeight + 2 * inset)
  package static let chrome = bar.maxY + inset
  package static let tile: CGFloat = 42
  package static let rowHeight = tile + 2 * inset
  package static let headingHeight = controlHeight + gap
  package static let rowTile = NSRect(x: inset, y: inset, width: tile, height: tile)
  package static let textStart = rowTile.maxX + inset
  package static func row(y: CGFloat, height: CGFloat = rowHeight, width: CGFloat = Style.width)
    -> NSRect
  {
    NSRect(x: inset, y: y, width: width - 2 * inset, height: height)
  }
  package static let fastest: TimeInterval = 0.1
  package static let fast: TimeInterval = 0.15
  package static let normal: TimeInterval = 0.2
  package static let slow: TimeInterval = 0.3
  @MainActor package static let easeOut = CAMediaTimingFunction(controlPoints: 0, 0, 0.2, 1)
  @MainActor package static let easeInOut = CAMediaTimingFunction(controlPoints: 0.45, 0, 0.2, 1)

  @MainActor package static var motion: Bool {
    !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
  }

  package static func font(_ size: CGFloat, _ weight: NSFont.Weight = .regular) -> NSFont {
    .monospacedSystemFont(ofSize: size, weight: weight)
  }
}

class View: NSView {
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    setup()
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func setup() {}
  func round(_ radius: CGFloat) {
    wantsLayer = true
    layer?.cornerRadius = radius
    layer?.cornerCurve = .continuous
    layer?.masksToBounds = true
  }
  var dark: Bool { effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
}

extension NSRect {
  package func centered(width: CGFloat, height: CGFloat) -> NSRect {
    NSRect(x: midX - width / 2, y: midY - height / 2, width: width, height: height)
  }
  package func square(_ side: CGFloat) -> NSRect { centered(width: side, height: side) }

  func rowLines(detail: Bool) -> (title: NSRect, subtitle: NSRect) {
    let title = centered(width: width, height: 20).offsetBy(dx: 0, dy: detail ? -10 : 0)
    return (title, NSRect(x: minX, y: title.maxY + 4, width: width, height: 16))
  }

  package func rounded(_ radius: CGFloat, fill: NSColor, edge: NSColor? = nil) {
    fill.setFill()
    NSBezierPath(roundedRect: self, xRadius: radius, yRadius: radius).fill()
    if let edge {
      edge.setStroke()
      NSBezierPath(
        roundedRect: insetBy(dx: 0.5, dy: 0.5), xRadius: radius - 0.5, yRadius: radius - 0.5
      )
      .stroke()
    }
  }
}

extension String {
  // 与 paint 保持相同的字距与字重，调用方只决定是否需要对齐到整点。
  package func textWidth(_ size: CGFloat = 12, _ weight: NSFont.Weight = .regular) -> CGFloat {
    (self as NSString).size(withAttributes: [.font: Style.font(size, weight), .kern: 0]).width
  }

  package func paint(
    in rect: NSRect, size: CGFloat, color: NSColor = Style.primary,
    weight: NSFont.Weight = .regular, align: NSTextAlignment = .left,
    truncation: NSLineBreakMode = .byTruncatingTail
  ) {
    guard !rect.isEmpty, !isEmpty else { return }
    NSGraphicsContext.current?.cgContext.setShouldSmoothFonts(false)
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineBreakMode = truncation
    paragraph.allowsDefaultTighteningForTruncation = false
    paragraph.alignment = align
    // 单行行高只取决于字体，避免为了垂直居中对同一段文字执行两次排版。
    let font = Style.font(size, weight)
    let attrs: [NSAttributedString.Key: Any] = [
      // 关闭默认标点压缩，保持中英文混排时与网页相同的全角宽度。
      .font: font, .kern: 0, .foregroundColor: color, .paragraphStyle: paragraph.copy(),
    ]
    let h = ceil(font.ascender - font.descender + font.leading)
    (self as NSString).draw(
      in: NSRect(x: rect.minX, y: rect.midY - h / 2, width: rect.width, height: h),
      withAttributes: attrs)
  }
}

@MainActor package enum Icons {
  private static let apps = NSCache<NSURL, NSImage>()
  private static var symbols: [String: NSImage] = [:]

  package static func app(_ path: URL) -> NSImage {
    if let icon = apps.object(forKey: path as NSURL) { return icon }
    let icon = NSWorkspace.shared.icon(forFile: path.path)
    apps.countLimit = 48
    apps.setObject(icon, forKey: path as NSURL)
    return icon
  }
  package static func draw(_ name: String, in rect: NSRect, color: NSColor) {
    guard let image = Icons.symbol(name) else { return }
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current?.cgContext.beginTransparencyLayer(in: rect, auxiliaryInfo: nil)
    image.draw(
      in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
    color.setFill()
    rect.fill(using: .sourceIn)
    NSGraphicsContext.current?.cgContext.endTransparencyLayer()
    NSGraphicsContext.restoreGraphicsState()
  }
  // 保留 SVG 模板，隐藏面板时交还不同字号和倍率生成的位图。
  static func releaseBitmaps() {
    for image in symbols.values { image.recache() }
  }

  package static func symbol(_ name: String) -> NSImage? {
    guard !name.isEmpty else { return nil }
    if let cached = symbols[name] { return cached }
    guard let url = Bundle.main.url(forResource: name, withExtension: "svg"),
      let image = NSImage(contentsOf: url)
    else { return nil }
    image.isTemplate = true
    symbols[name] = image
    return image
  }
}

extension NSImageView {
  package func show(_ name: String, tint: NSColor) {
    setAccessibilityHidden(true)
    image = Icons.symbol(name)
    imageScaling = .scaleProportionallyUpOrDown
    contentTintColor = tint
  }
}

// 纯色与边线直接参与合成，避免每个底色都占用一张视图大小的绘图缓冲。
package class Surface: NSView {
  package func moveSelection(to rect: NSRect) {
    guard Style.motion, window?.isVisible == true,
      abs(frame.minY - rect.minY) < (superview?.visibleRect.height ?? 0)
    else {
      frame = rect
      return
    }
    NSAnimationContext.runAnimationGroup { ctx in
      ctx.duration = Style.fast
      ctx.timingFunction = Style.easeOut
      animator().frame = rect
    }
  }
  private let fill: NSColor
  private let edge: NSColor?

  package init(_ frame: NSRect, radius: CGFloat, fill: NSColor, edge: NSColor? = nil) {
    self.fill = fill
    self.edge = edge
    super.init(frame: frame)
    wantsLayer = true
    layer?.cornerRadius = radius
    layer?.cornerCurve = .continuous
    layer?.masksToBounds = true
    if edge != nil { layer?.borderWidth = 1 }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override package func hitTest(_ point: NSPoint) -> NSView? {
    let hit = super.hitTest(point)
    return hit === self ? nil : hit
  }
  override package var wantsUpdateLayer: Bool { true }
  override package func updateLayer() {
    layer?.backgroundColor = fill.cgColor
    layer?.borderColor = edge?.cgColor
  }
  override package func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
}

// 搜索条与动作菜单共用。底色、模糊、边线分开，外层阴影不被圆角裁掉。
final class Glass: View {
  private let effect = NSVisualEffectView()
  override func setup() {
    wantsLayer = true
    effect.material = .headerView
    effect.blendingMode = .withinWindow
    effect.state = .active
    effect.wantsLayer = true
    effect.layer?.cornerRadius = Style.panelRadius
    effect.layer?.masksToBounds = true
    addSubview(effect)
    let surface = Surface(bounds, radius: Style.panelRadius, fill: Style.fill, edge: Style.edge)
    surface.autoresizingMask = [.width, .height]
    effect.frame = bounds
    effect.autoresizingMask = [.width, .height]
    effect.addSubview(surface)
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension NSView {
  package func addGlass() { cover(Glass(frame: bounds)) }
}

extension NSView {
  package func bitmap(_ size: NSSize, scale: CGFloat, draw: () -> Void) -> CGImage? {
    guard
      let bitmap = CGContext(
        data: nil, width: Int(size.width * scale), height: Int(size.height * scale),
        bitsPerComponent: 8,
        bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return nil }
    bitmap.translateBy(x: 0, y: size.height * scale)
    bitmap.scaleBy(x: scale, y: -scale)
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(cgContext: bitmap, flipped: true)
    draw()
    return bitmap.makeImage()
  }
}

extension View {
  // 保留边缘的原生倍率与双层阴影，只拉伸不随位置变化的中段。
  func stretch(_ size: NSSize, center: NSRect, draw: () -> Void) {
    let scale = window?.backingScaleFactor ?? 2
    guard let image = bitmap(size, scale: scale, draw: draw) else { return }
    layer?.contentsCenter = NSRect(
      x: center.minX / size.width, y: center.minY / size.height,
      width: center.width / size.width, height: center.height / size.height)
    layer?.contents = image
  }

  enum Elevation { case bar, panel, dialog }

  func shadow(_ rect: NSRect, _ elevation: Elevation) {
    let shadow = NSShadow()
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    let clip = NSBezierPath(rect: bounds)
    clip.append(
      NSBezierPath(roundedRect: rect, xRadius: Style.panelRadius, yRadius: Style.panelRadius))
    clip.windingRule = .evenOdd
    clip.addClip()
    func paint(_ y: CGFloat, _ blur: CGFloat, _ lightOpacity: CGFloat, _ darkOpacity: CGFloat) {
      shadow.shadowColor = Style.shadowInk.withAlphaComponent(dark ? darkOpacity : lightOpacity)
      shadow.shadowOffset = NSSize(width: 0, height: -y)
      shadow.shadowBlurRadius = blur
      shadow.set()
      rect.rounded(Style.panelRadius, fill: Style.surface)
    }
    switch elevation {
    case .bar:
      paint(2, 28, 0.08, 0.36)
      paint(1, 2, 0.05, 0.28)
    case .panel:
      paint(4, 24, 0.1, 0.44)
      paint(2, 6, 0.06, 0.32)
    case .dialog:
      paint(8, 32, 0.14, 0.56)
      paint(2, 8, 0.08, 0.4)
    }
  }
}
