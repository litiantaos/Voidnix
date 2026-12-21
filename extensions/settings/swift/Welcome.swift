import AppKit
import Launcher

/// 仅入场和机位变化时接入屏幕刷新。停止后整页没有定时器。
@MainActor final class Welcome: NSView {
  private let keys: [KeyPlate]
  private let permissions: PermissionCard
  private weak var panel: Panel?
  private var link: CADisplayLink?
  private var entrance = CACurrentMediaTime()
  private var elapsed: CGFloat = 2
  private var expanded = false
  private var fraction: CGFloat = 0
  private var start: CGFloat = 0
  private var changeTime: CFTimeInterval = 0
  override var isFlipped: Bool { true }
  init(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    keys = KeyPlate.layout(panel)
    permissions = PermissionCard(panel, desktop)
    super.init(frame: NSRect(origin: .zero, size: Style.size))
    addSubview(permissions)
    permissions.isHidden = true
    setAccessibilityRole(.group)
    setAccessibilityLabel(localized("唤起窗口", "Summon") + " " + panel.keys.label("home"))
    if Style.motion {
      DispatchQueue.main.async { [weak self] in self?.begin() }
    }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private func begin() {
    guard window?.isVisible == true else { return }
    entrance = CACurrentMediaTime()
    elapsed = 0
    animate()
  }
  private func animate() {
    guard window?.isVisible == true, Style.motion else {
      update(at: max(changeTime, entrance) + 2)
      return
    }
    if link == nil {
      let link = displayLink(target: self, selector: #selector(frameTick(_:)))
      link.add(to: .main, forMode: .common)
      self.link = link
    }
    update(at: CACurrentMediaTime())
  }
  @objc private func frameTick(_ display: CADisplayLink) {
    update(at: window?.isVisible == true ? display.targetTimestamp : CACurrentMediaTime() + 2)
  }
  private func update(at time: CFTimeInterval) {
    elapsed = max(0, time - entrance)
    let t = max(0, min(1, (time - changeTime) / 0.3))
    fraction = start + ((expanded ? 1 : 0) - start) * (1 - pow(1 - t, 3))
    let card = min(1, t * 1.5)
    let alpha = expanded ? 1 - pow(1 - card, 3) : pow(1 - card, 3)
    permissions.isHidden = alpha <= 0
    permissions.alphaValue = alpha
    permissions.frame.origin = CGPoint(
      x: (bounds.width - 640) / 2, y: bounds.height - 146 + 16 * (1 - alpha))
    needsDisplay = true
    if elapsed >= 1.22 && t == 1 {
      link?.invalidate()
      link = nil
    }
  }
  private func setExpanded(_ value: Bool) {
    guard expanded != value else { return }
    expanded = value
    if value {
      permissions.refresh()
    } else {
      permissions.stop()
      window?.makeFirstResponder(superview)
    }
    start = fraction
    changeTime = CACurrentMediaTime()
    animate()
  }
  func handle(_ event: NSEvent) -> Bool {
    switch event.keyCode {
    case 53: panel?.closeOverlay()
    case 124: setExpanded(true)
    case 123: setExpanded(false)
    case 36, 76: if expanded { panel?.closeOverlay() } else { setExpanded(true) }
    default: return false
    }
    return true
  }
  func finish() {
    permissions.stop()
    link?.invalidate()
    link = nil
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window == nil { finish() }
  }
  override func draw(_ rect: NSRect) {
    guard let ctx = NSGraphicsContext.current?.cgContext else { return }
    ctx.setShouldSmoothFonts(false)
    ctx.setFillColor(Style.divider.cgColor)
    for x in stride(from: bounds.midX.truncatingRemainder(dividingBy: 28), to: bounds.width, by: 28)
    {
      for y in stride(
        from: bounds.midY.truncatingRemainder(dividingBy: 28), to: bounds.height, by: 28)
      {
        let d = hypot((x - bounds.midX) / bounds.width, (y - bounds.midY) / bounds.height)
        ctx.setAlpha(min(1, max(0, (0.9 - d) / 0.54)))
        ctx.fillEllipse(in: CGRect(x: x - 1, y: y - 1, width: 2, height: 2))
      }
    }
    func fade(_ delay: CGFloat) -> CGFloat {
      1 - pow(min(1, max(0, 1 - (elapsed - delay) / 0.3)), 3)
    }
    let unit = min(bounds.width / 720, (bounds.height - 20) / 480)
    ctx.saveGState()
    ctx.translateBy(
      x: bounds.midX - 360 * unit, y: bounds.midY - 10 - 240 * unit + 8 * (1 - fade(0)))
    ctx.scaleBy(x: unit, y: unit)
    ctx.setAlpha(fade(0))
    let dark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    Projection(fraction).render(keys, in: ctx, elapsed: elapsed, dark: dark)
    ctx.setAlpha(fade(0.66) * max(0, 1 - 2 * fraction))
    func signature(
      _ text: String, _ y: CGFloat, _ size: CGFloat, _ weight: NSFont.Weight, _ color: NSColor,
      _ fit: Bool
    ) {
      let font = Style.font(size, weight)
      let width = (text as NSString).size(withAttributes: [.font: font]).width
      let spacing = fit ? (96 - width) / CGFloat(max(1, text.count - 1)) : 0
      let attr: [NSAttributedString.Key: Any] = [
        .font: font, .foregroundColor: color, .kern: spacing,
      ]
      text.draw(at: NSPoint(x: 53, y: y - font.ascender), withAttributes: attr)
    }
    signature("Voidnix", 435, 20, .bold, Style.primary, true)
    signature(
      localized("想到就到，触手可及", "Think it, launch it"), 455, 11, .regular, Style.muted,
      !Language.english)
    ctx.restoreGState()
    let next = localized("Enter / → 下一步", "Enter / → next")
    let done = localized("← 上一步 · Enter 开始使用", "← Back · Enter to start")
    for (text, opacity) in [(next, 1 - fraction), (done, fraction)] where opacity > 0 {
      ctx.setAlpha(fade(0.78) * opacity)
      let line = NSAttributedString(
        string: text,
        attributes: [.font: Style.font(10), .kern: 0.4, .foregroundColor: Style.muted])
      line.draw(at: CGPoint(x: bounds.width - 12 - line.size().width, y: bounds.height - 20))
    }
  }
}

private final class PermissionCard: NSView {
  private let desktop: Desktop
  private weak var panel: Panel?
  private var session: Task<Void, Never>?
  override var isFlipped: Bool { true }
  init(_ panel: Panel, _ desktop: Desktop) {
    self.panel = panel
    self.desktop = desktop
    super.init(frame: NSRect(x: 70, y: 374, width: 640, height: 106))
    wantsLayer = true
    layer?.shadowRadius = 13
    layer?.shadowOpacity = 0.07
    layer?.shadowOffset = CGSize(width: 0, height: -3)
    layer?.shadowPath = CGPath(
      roundedRect: bounds, cornerWidth: 10, cornerHeight: 10, transform: nil)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func refresh() {
    for child in subviews { child.removeFromSuperview() }
    let options: [(Privacy, String)] = [
      (.accessibility, localized("窗口管理 · 划词翻译", "Window tools · translation")),
      (.files, localized("文件搜索 · 受保护目录", "Search protected folders")),
      (.screen, localized("截屏 · 录屏 · 窗口缩略图", "Capture · window previews")),
    ]
    for (i, entry) in options.enumerated() {
      let (kind, detail) = entry
      let x = CGFloat([14, 227, 439][i])
      let title = NSTextField.caption(kind.title, size: 13, weight: .medium)
      if title.intrinsicContentSize.width > 190 {
        title.font = .systemFont(ofSize: 11.5, weight: .medium)
      }
      place(title, x, 13, 190, 20)
      place(NSTextField.caption(detail, size: 12, color: Style.muted), x, 39, 190, 17)
      let granted = desktop.live && kind.granted
      if granted {
        let icon = NSImageView()
        icon.show("checkbox-circle-line", tint: Style.success)
        place(icon, x, 70, 14, 14)
        place(
          NSTextField.caption(localized("已授权", "Granted"), size: 12, color: Style.success), x + 20,
          69, 80,
          16)
      }
      let grant = Button.action(
        granted ? localized("管理", "Manage") : localized("授权", "Grant"),
        icon: granted ? "" : "alert-line"
      ) { [weak self] in
        self?.authorize(kind)
      }
      grant.setAccessibilityElement(true)
      grant.setAccessibilityLabel(grant.label + " " + kind.title)
      place(grant, x + (granted ? 100 : 0), 63, Language.english ? 82 : 67, 28)
    }
  }
  private func authorize(_ kind: Privacy) {
    guard let panel, desktop.live else { return }
    // 系统设置可能一直处于前台。先让上一个引导撤掉提示、还原主窗，再打开新页面。
    let previous = session
    previous?.cancel()
    session = Task { [weak self] in
      await previous?.value
      guard !Task.isCancelled else { return }
      await panel.authorize(kind)
      guard !Task.isCancelled else { return }
      self?.session = nil
      self?.refresh()
    }
  }
  func stop() {
    session?.cancel()
    session = nil
  }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(Style.panelRadius, fill: Style.surface, edge: Style.controlEdge)
    Style.divider.setFill()
    for x: CGFloat in [214, 426] { NSRect(x: x, y: 13, width: 1, height: 80).fill() }
  }
}
