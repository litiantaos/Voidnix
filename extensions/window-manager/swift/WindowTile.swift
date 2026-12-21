import AppKit
import CoreVideo
import IOSurface
import ImageIO
import Launcher

/// 缩略图按需串行解码，限制滚动时的在途像素和 ImageIO 临时对象。
private actor ThumbnailDecoder {
  static let shared = ThumbnailDecoder()
  func decode(_ data: Data, width w: Int, height h: Int) -> IOSurface? {
    if Task.isCancelled { return nil }
    return autoreleasepool {
      guard let source = CGImageSourceCreateWithData(data as CFData, nil),
        let image = CGImageSourceCreateImageAtIndex(source, 0, nil),
        let pixels = IOSurface(properties: [
          .width: w, .height: h, .bytesPerElement: 4, .pixelFormat: kCVPixelFormatType_32BGRA,
        ]),
        pixels.lock(options: [], seed: nil) == KERN_SUCCESS
      else { return nil }
      do {
        defer { pixels.unlock(options: [], seed: nil) }
        guard
          let ctx = CGContext(
            data: pixels.baseAddress, width: w, height: h, bitsPerComponent: 8,
            bytesPerRow: pixels.bytesPerRow,
            space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGBitmapInfo.byteOrder32Little.rawValue
              | CGImageAlphaInfo.premultipliedFirst.rawValue)
        else { return nil }
        ctx.interpolationQuality = .low
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
      }

      return pixels
    }
  }
}

/// 窗口帧直接交给合成器。标题、选中描边和关闭钮独立变化，补位只移动现有图层。
final class WindowTile: NSView {
  override var isFlipped: Bool { true }
  override var wantsUpdateLayer: Bool { true }
  private let placeholder = NSImageView()
  private let close = NSImageView()
  private let icon = NSImageView()
  private var source: Data?
  private var decoding: Task<Void, Never>?
  private var frameImage: IOSurface?
  private var selected = false
  private var hover = false
  private static let well = Style.wash(0.1728, 0.136)
  private static let emphasized = NSColor.pair(NSColor(0, 0, 0, 0.36), NSColor(255, 255, 255, 0.30))

  init(_ frame: NSRect, name: String, badge: NSImage?) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.masksToBounds = true
    layer?.cornerRadius = Style.panelRadius
    layer?.borderWidth = 2
    let side = (bounds.height - 4) * 0.36
    placeholder.show("window-line", tint: Style.muted)
    place(placeholder, bounds.midX - side / 2, bounds.midY - side / 2, side, side)
    let label = NSTextField.caption(name, size: 12, weight: .medium)
    let w = min(
      bounds.width - 42,
      ceil(name.textWidth(12, .medium)) + 38)
    place(TitlePlate(), -6, bounds.maxY - 74, w + 72, 96)
    label.toolTip = name
    let h = label.intrinsicContentSize.height
    place(label, 57, round(bounds.maxY - 27 - h / 2), w - 32, h)
    if let badge {
      icon.image = badge
      icon.imageScaling = .scaleProportionallyUpOrDown
      icon.wantsLayer = true
      icon.layer?.shadowOpacity = 0.5
      icon.layer?.shadowOffset = CGSize(width: 0, height: -2)
      icon.layer?.shadowRadius = 5
    } else {
      icon.show("window-line", tint: Style.muted)
    }
    place(icon, 6, bounds.maxY - 54, 48, 48)
    close.show("close-line", tint: Style.primary)
    close.toolTip = localized("关闭窗口", "Close Window")
    close.wantsLayer = true
    close.layer?.cornerRadius = Style.panelRadius
    close.layer?.borderWidth = 1
    close.layer?.shadowPath = CGPath(
      ellipseIn: CGRect(x: 0, y: 0, width: 20, height: 20), transform: nil)
    close.imageScaling = .scaleNone
    close.image = close.image?.copy() as? NSImage
    close.image?.size = NSSize(width: 12, height: 12)
    place(close, 6, 6, 20, 20)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
  func show(_ data: Data) {
    // 一张可见卡片只持有最终显示尺寸的共享像素。避免解码缓存和合成表面同时常驻。
    let scale = window?.backingScaleFactor ?? 2
    let w = Int(ceil((bounds.width - 4) * scale))
    let h = Int(ceil((bounds.height - 4) * scale))
    guard source != data else { return }
    source = data
    decoding?.cancel()
    decoding = Task { [weak self] in
      let pixels = await ThumbnailDecoder.shared.decode(data, width: w, height: h)
      guard let self, !Task.isCancelled else { return }
      decoding = nil
      guard let pixels else {
        source = nil
        return
      }
      frameImage = pixels
      placeholder.isHidden = true
      needsDisplay = true
    }
  }
  override func viewWillMove(toWindow target: NSWindow?) {
    if target == nil {
      decoding?.cancel()
      decoding = nil
      source = nil
      frameImage = nil
      layer?.contents = nil
    }
    super.viewWillMove(toWindow: target)
  }
  var ready: Bool { frameImage != nil && decoding == nil }
  func select(_ value: Bool, hover: Bool = false, animate: Bool = true) {
    guard selected != value || self.hover != hover else { return }
    if animate, window?.isVisible == true, Style.motion {
      let layer = selected != value ? layer : close.layer
      let fade = CABasicAnimation(keyPath: "borderColor")
      fade.fromValue = (layer?.presentation() ?? layer)?.borderColor
      fade.duration = Style.fast
      fade.timingFunction = Style.easeOut
      layer?.add(fade, forKey: "borderColor")
    }
    selected = value
    self.hover = hover
    needsDisplay = true
  }
  override func updateLayer() {
    layer?.contents = frameImage
    layer?.backgroundColor = Self.well.cgColor
    layer?.borderColor = (selected ? Style.focusRing : Style.surfaceEdge).cgColor
    placeholder.alphaValue = selected ? 0.90 : 0.55
    close.isHidden = !selected
    let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    close.layer?.backgroundColor = Style.panel.cgColor
    close.layer?.borderColor = (hover ? Self.emphasized : Style.panelEdge).cgColor
    icon.layer?.shadowColor = Style.shadowInk.cgColor
    close.layer?.shadowColor = Style.shadowInk.cgColor
    close.layer?.shadowOpacity = hover ? (dark ? 0.56 : 0.14) : (dark ? 0.35 : 0.12)
    close.layer?.shadowRadius = hover ? 16 : 6
    close.layer?.shadowOffset = CGSize(width: 0, height: hover ? -8 : -2)
  }

  func slide(from start: NSPoint) {
    guard let layer else { return }
    let delta = NSPoint(x: start.x - frame.minX, y: start.y - frame.minY)
    guard delta != .zero else { return }
    let slide = CABasicAnimation(keyPath: "position")
    slide.isAdditive = true
    slide.fromValue = NSValue(point: delta)
    slide.toValue = NSValue(point: .zero)
    slide.timingFunction = Style.easeOut
    slide.duration = 0.24
    layer.add(slide, forKey: "move")
  }
  func leave() {
    let scale = CABasicAnimation(keyPath: "transform.scale")
    scale.fromValue = 1
    scale.toValue = 0.86
    let fade = CABasicAnimation(keyPath: "opacity")
    fade.fromValue = 1
    fade.toValue = 0
    let out = CAAnimationGroup()
    out.animations = [scale, fade]
    out.timingFunction = CAMediaTimingFunction(controlPoints: 0.4, 0, 1, 1)
    out.duration = 0.16
    out.fillMode = .forwards
    out.isRemovedOnCompletion = false
    layer?.add(out, forKey: "leave")
    DispatchQueue.main.asyncAfter(deadline: .now() + out.duration) { [weak self] in
      self?.removeFromSuperview()
    }
  }
}

/// 所有标题共用两张小底图。标题与应用图标保留原生像素。
private final class TitlePlate: NSView {
  private static var images = [Bool: CGImage]()
  override var wantsUpdateLayer: Bool { true }
  init() {
    super.init(frame: .zero)
    wantsLayer = true
    layer?.contentsCenter = CGRect(x: 52.0 / 126, y: 0, width: 22.0 / 126, height: 1)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
  }
  override func updateLayer() {
    let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
    if Self.images[dark] == nil {
      guard
        let bitmap = CGContext(
          data: nil, width: 252, height: 192, bitsPerComponent: 8, bytesPerRow: 0,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
      else { return }
      bitmap.translateBy(x: 0, y: 192)
      bitmap.scaleBy(x: 2, y: -2)
      NSGraphicsContext.saveGraphicsState()
      defer { NSGraphicsContext.restoreGraphicsState() }
      NSGraphicsContext.current = NSGraphicsContext(cgContext: bitmap, flipped: true)
      let shadow = Style.shadowInk
      let bar = NSRect(x: 36, y: 36, width: 54, height: 24)
      bitmap.setShadow(
        offset: CGSize(width: 0, height: -16), blur: 32,
        color: shadow.withAlphaComponent(dark ? 0.56 : 0.14).cgColor)
      bar.rounded(Style.controlRadius, fill: Style.panel)
      bitmap.setShadow(
        offset: CGSize(width: 0, height: -4), blur: 8,
        color: shadow.withAlphaComponent(dark ? 0.4 : 0.08).cgColor)
      bar.rounded(Style.controlRadius, fill: Style.panel, edge: Style.panelEdge)
      Self.images[dark] = bitmap.makeImage()
    }
    layer?.contents = Self.images[dark]
  }
}
