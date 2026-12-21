import AppKit
import Launcher

/// 只为屏幕内的图片解码缩略图。单图通过两张图层交替显示，拼接由一个滚动文档绘制。
final class Preview: NSView {
  private let grid = CALayer()
  private let failure = NSTextField.caption(
    localized("无法预览", "Preview unavailable"), size: 12, color: Style.muted, alignment: .center)
  private let tiles = Tiles()
  private lazy var scroll = NSScrollView.plain(tiles)
  private let front = CALayer(), back = CALayer()
  private var request: Task<Void, Never>?
  private var displayed: URL?
  private var loading: URL?
  private var failed = false
  private var stitching = false
  override var isFlipped: Bool { true }
  #if VERIFY
    var animating: Bool { front.animation(forKey: "preview") != nil }
  #endif
  var ready: Bool { stitching ? tiles.ready : (displayed != nil && loading == nil) }
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.cornerRadius = Style.panelRadius
    layer?.masksToBounds = true
    layer?.borderWidth = 1
    grid.magnificationFilter = .nearest
    layer?.addSublayer(grid)
    failure.isHidden = true
    addSubview(failure)
    for plane in [back, front] {
      plane.contentsGravity = .resizeAspect
      plane.masksToBounds = true
      layer?.addSublayer(plane)
    }
    addSubview(scroll)
    NotificationCenter.default.addObserver(
      self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
      object: scroll.contentView)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  @objc private func scrolled() { if stitching { tiles.loadVisible() } }
  override func layout() {
    super.layout()
    scroll.frame = bounds.insetBy(dx: 1, dy: 1)
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    front.frame = scroll.frame
    back.frame = scroll.frame
    CATransaction.commit()
    if stitching { tiles.layoutImages() }
  }
  override var wantsUpdateLayer: Bool { true }
  override func updateLayer() {
    layer?.borderColor = Style.divider.cgColor
    layer?.backgroundColor = stitching ? Style.control.cgColor : nil
    failure.isHidden = !failed
    failure.frame = NSRect(x: 0, y: bounds.midY - 9, width: bounds.width, height: 18)
    grid.isHidden = stitching
    guard !stitching, bounds.width > 0, bounds.height > 0 else { return }
    // 棋盘格按格存储，每格一个像素，最近邻放大，无需重绘整张预览背景。
    let w = Int(ceil(bounds.width / 8))
    let h = Int(ceil(bounds.height / 8))
    guard
      let ctx = CGContext(
        data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { return }
    ctx.setFillColor(Style.active.cgColor)
    for y in 0..<h {
      for x in stride(from: y % 2, to: w, by: 2) {
        ctx.fill(CGRect(x: x, y: y, width: 1, height: 1))
      }
    }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    grid.frame = CGRect(x: 0, y: 0, width: w * 8, height: h * 8)
    grid.contents = ctx.makeImage()
    CATransaction.commit()
  }
  func clear() {
    request?.cancel()
    request = nil
    display(nil, url: nil)
    tiles.reset()
  }
  func update(_ feature: Feature) {
    if stitching != feature.stitch {
      stitching = feature.stitch
      clear()
      needsDisplay = true
    }
    scroll.isHidden = !stitching
    if stitching {
      scroll.frame = bounds.insetBy(dx: 1, dy: 1)
      tiles.feature = feature
      tiles.layoutImages()
      return
    }
    guard let file = feature.current else {
      clear()
      return
    }
    let url = feature.results[file] ?? file
    guard loading != url, loading != nil || displayed != url else { return }
    request?.cancel()
    loading = nil
    if displayed == url {
      back.contents = nil
      return
    }
    loading = url
    let scale = window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2
    let edge = max(32, min(2048, Int(max(bounds.width, bounds.height) * scale)))
    request = Task { [weak self] in
      let image = await Metadata.thumbnail(url, edge: edge)
      guard !Task.isCancelled, let self, loading == url else { return }
      display(image, url: url)
    }
  }
  private func display(_ image: CGImage?, url: URL?) {
    loading = nil
    displayed = image == nil ? nil : url
    failed = image == nil && url != nil
    needsDisplay = true
    let fade = image != nil && front.contents != nil && Style.motion && window != nil
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    back.removeAllAnimations()
    front.removeAllAnimations()
    back.contents = fade ? front.contents : nil
    back.opacity = 0
    front.contents = image
    if fade {
      for plane in [front, back] {
        let alpha = CABasicAnimation(keyPath: "opacity")
        alpha.duration = 0.6
        alpha.fromValue = plane === front ? 0 : 1
        alpha.toValue = plane === front ? 1 : 0
        alpha.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        plane.add(alpha, forKey: "preview")
      }
    }
    CATransaction.commit()
    if fade {
      request = Task { [weak self] in
        do { try await Task.sleep(for: .milliseconds(600)) } catch { return }
        self?.back.contents = nil
      }
    }
  }
}

private final class Tiles: NSView {
  weak var feature: Feature?
  private var items = [(url: URL, rect: NSRect)]()
  private var views = [URL: Tile]()
  override var wantsUpdateLayer: Bool { true }
  override func updateLayer() {}
  private var pending = [URL]()
  private var loader: Task<Void, Never>?
  private var vertical = true
  override var isFlipped: Bool { true }
  var ready: Bool {
    views.values.contains(where: { $0.image != nil }) && pending.isEmpty && loader == nil
  }
  func reset() {
    loader?.cancel()
    loader = nil
    pending.removeAll()
    for view in views.values { view.removeFromSuperview() }
    views.removeAll()
    items.removeAll()
    scroll(.zero)
  }
  func layoutImages() {
    guard let feature, let clip = superview as? NSClipView, clip.bounds.width > 1,
      clip.bounds.height > 1
    else { return }
    let canvas = clip.bounds.size
    if vertical != feature.vertical {
      vertical = feature.vertical
      reset()
    }
    let cross = vertical ? canvas.width / 2 : canvas.height
    var end: CGFloat = 0
    var extent: CGFloat = 0
    items = feature.images.map { url in
      let info = feature.metadata[url]
      let ratio = CGFloat(info?.width ?? 1) / CGFloat(info?.height ?? 1)
      let length = vertical ? cross / ratio : cross * ratio
      let rect =
        vertical
        ? NSRect(x: cross / 2, y: end, width: cross, height: length)
        : NSRect(x: end, y: 0, width: length, height: cross)
      end += length
      extent = max(extent, end)
      end += CGFloat(feature.gap)
      return (url, rect)
    }
    let size =
      vertical
      ? NSSize(width: canvas.width, height: max(extent, canvas.height))
      : NSSize(width: max(extent, canvas.width), height: canvas.height)
    if frame.size != size { frame.size = size }
    needsDisplay = true
    loadVisible()
  }
  func loadVisible() {
    guard !items.isEmpty, let clip = superview as? NSClipView else { return }
    let needed = items.enumerated().lazy.filter { $0.element.rect.intersects(clip.bounds) }.prefix(
      20)
    let urls = Set(needed.map { $0.element.url })
    for (url, view) in views where !urls.contains(url) {
      view.removeFromSuperview()
      views[url] = nil
    }
    pending.removeAll(keepingCapacity: true)
    // 可见项用独立 contents，滚动文档本身不申请完整长图大小的 backing。
    for (index, entry) in needed {
      let view = views[entry.url] ?? Tile(frame: entry.rect)
      if view.superview == nil {
        addSubview(view)
        views[entry.url] = view
      }
      view.frame = entry.rect
      view.update(index, selected: entry.url == feature?.current)
      if view.image == nil && !view.failed { pending.append(entry.url) }
    }
    guard loader == nil, !pending.isEmpty else { return }
    loader = Task { [weak self] in
      while let url = self?.pending.first {
        self?.pending.removeFirst()
        let count = max(1, self?.views.count ?? 1)
        let image = await Metadata.thumbnail(
          url, edge: min(820, Int(sqrt(2400000.0 / Double(count)))))
        guard !Task.isCancelled, let self else { return }
        pending.removeAll { $0 == url }
        views[url]?.image = image
        views[url]?.failed = image == nil
      }
      self?.loader = nil
    }
  }
  override func mouseDown(with event: NSEvent) {
    let p = convert(event.locationInWindow, from: nil)
    if let entry = items.first(where: { $0.rect.contains(p) }) { feature?.select(entry.url) }
  }
}
private final class Tile: NSView {
  var image: CGImage? { didSet { needsDisplay = true } }
  var failed = false
  private let badge = NSTextField.caption("", size: 12, color: .white, alignment: .center)
  private var highlighted = false
  override var wantsUpdateLayer: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.borderColor = Style.accent.cgColor
    badge.drawsBackground = true
    badge.backgroundColor = .black.withAlphaComponent(0.4)
    badge.wantsLayer = true
    addSubview(badge)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func hitTest(_ p: NSPoint) -> NSView? { nil }
  func update(_ number: Int, selected: Bool) {
    highlighted = selected
    badge.stringValue = String(number + 1)
    let w = CGFloat(badge.stringValue.count * 7 + 4)
    badge.frame = CGRect(x: bounds.maxX - w, y: 0, width: w, height: 16)
    layer?.zPosition = CGFloat(1) / CGFloat(number + 1)
    needsDisplay = true
  }
  override func updateLayer() {
    layer?.borderWidth = highlighted ? 2 : 0
    layer?.contents = image
  }
}
