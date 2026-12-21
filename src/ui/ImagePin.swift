import AppKit

/// 每个调用者拥有自己的窗口集合，共用渲染与事件处理。原图只由内容图层强持有。
@MainActor package final class ImagePins {
  private var windows = [ImagePin]()
  package init() {}
  @discardableResult package func show(_ image: CGImage, at target: NSRect? = nil) -> ImagePin {
    let pin = ImagePin(image, at: target)
    windows.append(pin)
    pin.disposed = { [weak self, weak pin] in self?.windows.removeAll { $0 === pin } }
    #if VERIFY
      if ReplaySurface.enabled { ReplaySurface.show(pin) }
    #else
      pin.orderFrontRegardless()
      pin.makeKey()
    #endif
    return pin
  }
  package func finish() { for pin in windows { pin.close() } }
  #if VERIFY
    package var latest: ImagePin? { windows.last }
  #endif
}

package final class ImagePin: NSPanel {
  fileprivate var disposed: (() -> Void)?
  private let size: NSSize
  private static let minimum: CGFloat = 44
  private var scale: CGFloat = 1
  private var anchor = NSPoint.zero, lastZoom = -Double.infinity
  private let photo = CALayer()
  private let opacity = Canvas(), closeBar = Canvas()
  private var hover = false
  private var pending: CGFloat = 0
  private var refresh: CADisplayLink?
  private var restoring: Timer?
  override package var canBecomeKey: Bool { true }

  fileprivate init(_ image: CGImage, at target: NSRect?) {
    let center = NSEvent.mouseLocation
    let screen = NSScreen.screens.first { $0.frame.contains(center) } ?? NSScreen.main
    let area = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
    let backing = screen?.backingScaleFactor ?? 1
    let w = CGFloat(image.width)
    let h = CGFloat(image.height)
    let k = min(1 / backing, 0.9 * area.width / w, 0.9 * area.height / h)
    let content = target?.size ?? NSSize(width: w * k, height: h * k)
    size = NSSize(
      width: max(Self.minimum, content.width), height: max(Self.minimum, content.height))
    // 截图保留选区中心，剪贴板图片以光标为中心，并避开菜单栏和 Dock。
    let origin: NSPoint
    if let target {
      origin = NSPoint(x: target.midX - size.width / 2, y: target.midY - size.height / 2)
    } else {
      origin = NSPoint(
        x: max(area.minX, min(center.x - size.width / 2, area.maxX - size.width)),
        y: max(area.minY, min(center.y - size.height / 2, area.maxY - size.height)))
    }
    var frame = NSRect(origin: origin, size: size)
    #if VERIFY
      frame = ReplaySurface.position(frame, zoom: 8)
    #endif
    super.init(
      contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
      defer: true)
    isOpaque = false
    isReleasedWhenClosed = false
    hasShadow = true
    hidesOnDeactivate = false
    backgroundColor = .clear
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]
    level = .statusBar
    let root = Canvas(frame: NSRect(origin: .zero, size: size))
    root.wantsLayer = true
    root.layer?.cornerRadius = Style.panelRadius
    root.layer?.cornerCurve = .continuous
    root.layer?.masksToBounds = true
    photo.frame = root.bounds
    photo.autoresizingMask = [.layerWidthSizable, .layerHeightSizable]
    if content != size {
      photo.contentsScale = backing
      photo.contentsGravity = .center
      photo.backgroundColor = NSColor.windowBackgroundColor.cgColor
    } else {
      photo.contentsGravity = .resize
    }
    photo.contents = image
    root.layer?.addSublayer(photo)
    contentView = root
    root.addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.activeAlways, .mouseEnteredAndExited, .inVisibleRect], owner: self))
    let slider = ValueSlider(
      value: 100, range: 20...100, width: 118, valueWidth: 32, suffix: "%",
      hint: localized("透明度", "Opacity")
    ) { [weak self] value in
      self?.alphaValue = CGFloat(value) / 100
    }
    let dismiss = Button("close-line", hint: localized("关闭 (Esc)", "Close (Esc)")) { [weak self] in
      self?.close()
    }
    dismiss.plain = true
    for (bar, control) in [(opacity, slider as NSView), (closeBar, dismiss as NSView)] {
      bar.addGlass()
      bar.addSubview(control)
      bar.wantsLayer = true
      bar.layer?.shadowOpacity = 0.12
      bar.layer?.shadowRadius = 6
      bar.layer?.shadowOffset = CGSize(width: 0, height: 3)
      bar.isHidden = true
      root.addSubview(bar)
    }
    slider.frame.origin.x = Style.inset
    opacity.frame.size = NSSize(
      width: slider.frame.width + 2 * Style.inset, height: slider.frame.height)
    closeBar.frame.size = dismiss.frame.size
    root.arrange = { [weak self] r in
      guard let self else { return }
      let width = r.width >= controlsWidth ? controlsWidth : closeBar.frame.width
      let x = r.midX - width / 2
      let y = r.maxY - Style.inset - closeBar.frame.height
      opacity.setFrameOrigin(NSPoint(x: x, y: y))
      closeBar.setFrameOrigin(NSPoint(x: x + width - closeBar.frame.width, y: y))
      updateControls()
    }
  }
  override package func mouseEntered(with event: NSEvent) {
    hover = true
    updateControls()
  }
  override package func mouseExited(with event: NSEvent) {
    hover = false
    updateControls()
  }
  private var controlsWidth: CGFloat { opacity.frame.width + Style.spacing + closeBar.frame.width }
  private func updateControls() {
    let show = hover && restoring == nil
    opacity.setPopupVisible(show && frame.width >= controlsWidth)
    closeBar.setPopupVisible(show)
  }
  #if VERIFY
    package var hasImage: Bool { photo.contents != nil }
    package var bitmap: CGImage? { photo.contents.map { $0 as! CGImage } }
    package var centered: Bool { photo.contentsGravity == .center }
    package var zooming: Bool { restoring != nil }
  #endif
  // 同一帧内先合并方向相反的增量。没有新输入时暂停回调，滚动结束后释放显示链接。
  package func wheel(delta: CGFloat) {
    guard delta.isFinite, photo.contents != nil else { return }
    pending += delta
    if let restoring {
      restoring.fireDate = Date(timeIntervalSinceNow: 0.22)
    } else {
      let timer = Timer(
        timeInterval: 0.22, target: self, selector: #selector(endZoom(_:)), userInfo: nil,
        repeats: false)
      RunLoop.main.add(timer, forMode: .common)
      restoring = timer
      updateControls()
      refresh = (screen ?? NSScreen.main)?.displayLink(
        target: self, selector: #selector(applyWheel(_:)))
      refresh?.add(to: .main, forMode: .common)
    }
    refresh?.isPaused = false
    if refresh == nil { applyWheel(nil) }
  }
  @objc private func applyWheel(_ link: CADisplayLink?) {
    link?.isPaused = true
    guard abs(pending) >= 1 else { return }
    let delta = pending
    pending = 0
    zoom(delta: delta)
  }
  @objc private func endZoom(_ timer: Timer?) {
    refresh?.invalidate()
    refresh = nil
    restoring?.invalidate()
    restoring = nil
    updateControls()
  }
  package func zoom(delta: CGFloat) {
    guard delta.isFinite else { return }
    // 一次连续滚动共用中心和原始尺寸，避免窗口服务器逐帧像素取整造成偏移。
    let now = ProcessInfo.processInfo.systemUptime
    if now - lastZoom > 0.25 { anchor = NSPoint(x: frame.midX, y: frame.midY) }
    lastZoom = now
    scale = max(0.2, min(8, scale * exp(delta / 600)))
    let factor = max(scale, Self.minimum / min(size.width, size.height))
    let w = size.width * factor
    let h = size.height * factor
    setFrame(NSRect(x: anchor.x - w / 2, y: anchor.y - h / 2, width: w, height: h), display: false)
  }
  override package func sendEvent(_ event: NSEvent) {
    switch event.type {
    case .keyDown
    where event.keyCode == 53
      && event.modifierFlags.intersection([.command, .option, .shift, .control]).isEmpty:
      close()
    case .scrollWheel: wheel(delta: event.verticalScrollPoints)
    case .leftMouseDown:
      if [opacity, closeBar].contains(where: {
        !$0.isHidden && $0.alphaValue > 0.01
          && $0.bounds.contains($0.convert(event.locationInWindow, from: nil))
      }) {
        super.sendEvent(event)
      } else {
        lastZoom = -Double.infinity
        performDrag(with: event)
      }
    default: super.sendEvent(event)
    }
  }
  override package func close() {
    hover = false
    pending = 0
    endZoom(nil)
    photo.contents = nil
    super.close()
    disposed?()
    disposed = nil
  }
}
