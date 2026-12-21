import AppKit

package struct Choice {
  let name, icon: String
  let danger, disabled, separated: Bool
  let perform: (() -> Void)?
  var heading: Bool { perform == nil }
  var height: CGFloat { heading ? Style.controlHeight : Style.menuRowHeight }
  package init(
    _ name: String, _ icon: String = "", danger: Bool = false, disabled: Bool = false,
    separated: Bool = false, perform: (() -> Void)? = nil
  ) {
    self.name = name
    self.icon = icon
    self.danger = danger
    self.disabled = disabled || perform == nil
    self.separated = separated
    self.perform = perform
  }
}

/// 下拉窗复用面板的浮层。背景、滑动高亮和可见文字各绘制一次，无逐项控件或逐帧重排。
final class Dropdown: View {
  private static let dividerGap: CGFloat = 9
  private let items: [Choice]
  let header: NSView?
  #if VERIFY
    var labels: [String] { items.filter { !$0.heading }.map(\.name) }
    var activeLabel: String { items[index].name }
  #endif
  private let tops: [CGFloat]
  private let total: CGFloat
  private let marker = Surface(.zero, radius: Style.controlRadius, fill: Style.active)
  private weak var popup: Overlay?
  private var offset: CGFloat = 0
  private var pressed: Int?
  private(set) var index: Int

  init(
    _ items: [Choice], selected: Int, popup: Overlay, limit: NSSize? = nil, header: NSView? = nil
  ) {
    self.header = header
    let inset = Style.menuInset
    let extra = header?.frame.height ?? 0
    self.popup = popup
    self.items = items
    self.index =
      items.indices.contains(selected) && !items[selected].disabled
      ? selected : (items.firstIndex { !$0.disabled } ?? 0)
    var y: CGFloat = 0
    var width = header?.frame.width ?? popup.trigger?.bounds.width ?? 84
    var starts = [CGFloat]()
    for item in items {
      if item.separated { y += Self.dividerGap }
      starts.append(y)
      y += item.height
      if limit == nil {
        let text = item.name.textWidth(item.heading ? 12 : 14, .medium)
        width = max(
          width, text + 2 * (Style.inset + inset) + (item.icon.isEmpty ? 0 : Button.iconSpace))
      }
    }
    tops = starts
    total = y
    let viewport = popup.bounds
    let area = viewport.insetBy(dx: Style.inset, dy: Style.inset)
    let w = min(area.width, limit?.width ?? min(width, viewport.width * 0.8))
    var h = min(area.height, limit?.height ?? .greatestFiniteMagnitude, y + 2 * inset + extra)
    var card = NSRect(x: area.maxX - w, y: area.maxY - h, width: w, height: h)
    if let trigger = popup.trigger, let root = trigger.window?.contentView {
      let anchor = root.convert(trigger.bounds, from: trigger)
      let below = area.maxY - anchor.maxY - 4
      let above = anchor.minY - 4 - area.minY
      let up = below < h && above > below
      h = max(2 * inset, min(h, up ? above : below))
      let x = anchor.minX + w <= area.maxX ? anchor.minX : anchor.maxX - w
      card = NSRect(
        x: max(area.minX, min(area.maxX - w, x)), y: up ? anchor.minY - 4 - h : anchor.maxY + 4,
        width: w, height: h)
      popup.entryShift = up ? 4 : -4
    }
    // 阴影之外不建绘图缓冲，面板仍在事件分发前拦截外部点击。
    let frame = viewport.intersection(card.insetBy(dx: -48, dy: -48)).integral
    popup.frame = frame
    popup.card = card.offsetBy(dx: -frame.minX, dy: -frame.minY)
    var entries = popup.card.insetBy(dx: inset, dy: inset)
    entries.origin.y += extra
    entries.size.height -= extra
    let clip = View(frame: entries)
    super.init(frame: clip.bounds)
    clip.wantsLayer = true
    clip.layer?.masksToBounds = true
    clip.addSubview(marker)
    clip.addSubview(self)
    popup.addSubview(Glass(frame: popup.card))
    if let header {
      header.setFrameOrigin(popup.card.origin)
      popup.addSubview(header)
    }
    popup.addSubview(clip)
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.activeAlways, .mouseMoved, .inVisibleRect], owner: self))
    setAccessibilityElement(true)
    setAccessibilityRole(.menu)
    highlight(index, animated: false)
  }

  // 仅在辅助功能请求时创建，沿用绘制和键盘选择的索引与几何。
  private lazy var options = items.indices.map { Option(self, $0) }
  override func accessibilityChildren() -> [Any]? { options }

  private final class Option: NSAccessibilityElement {
    let index: Int
    var menu: Dropdown? { accessibilityParent() as? Dropdown }
    @MainActor init(_ menu: Dropdown, _ index: Int) {
      self.index = index
      super.init()
      let item = menu.items[index]
      setAccessibilityParent(menu)
      setAccessibilityRole(item.heading ? .staticText : .menuItem)
      setAccessibilityLabel(item.name)
      setAccessibilityEnabled(!item.disabled)
    }
    // AppKit 在主线程回调，NSAccessibilityElement 的覆写签名没有标注 MainActor。
    override func accessibilityFrame() -> NSRect {
      MainActor.assumeIsolated { [menu, index] in
        guard let menu, let window = menu.window else { return .zero }
        return window.convertToScreen(menu.convert(menu.rect(index), to: nil))
      }
    }
    override func isAccessibilitySelected() -> Bool {
      MainActor.assumeIsolated { [menu, index] in menu?.index == index }
    }
    override func accessibilityPerformPress() -> Bool {
      MainActor.assumeIsolated { [menu, index] in menu?.choose(index) ?? false }
    }
  }

  private func rect(_ i: Int) -> NSRect {
    NSRect(x: 0, y: tops[i] - offset, width: bounds.width, height: items[i].height)
  }

  private func highlight(_ i: Int, animated: Bool = true, reveal: Bool = true) {
    index = i
    if reveal {
      offset = max(0, min(tops[i], max(offset, tops[i] + items[i].height - bounds.height)))
    }
    placeMarker(animated)
    setAccessibilityValue(items[i].name)
  }

  private func placeMarker(_ animated: Bool) {
    marker.isHidden = items[index].disabled
    let target = rect(index)
    if animated { marker.moveSelection(to: target) } else { marker.frame = target }
    needsDisplay = true
  }

  func key(_ event: NSEvent) {
    switch event.keyCode {
    case 48: popup?.close()
    case 125, 126:
      let step = event.keyCode == 125 ? 1 : -1
      var i = index
      for _ in items {
        i = (i + items.count + step) % items.count
        if !items[i].disabled {
          highlight(i, animated: step > 0 ? i > index : i < index)
          break
        }
      }
    case 36, 49, 76:
      if event.modifierFlags.contains(.command) && popup?.trigger?.isSelect != true {
        popup?.close()
      } else {
        choose(index)
      }
    default: break
    }
  }

  @discardableResult private func choose(_ i: Int) -> Bool {
    guard !items[i].disabled, let popup, !popup.leaving else { return false }
    popup.close()
    items[i].perform?()
    return true
  }
  private func row(_ event: NSEvent) -> Int? {
    let point = convert(event.locationInWindow, from: nil)
    guard bounds.contains(point) else { return nil }
    return items.indices.first { !items[$0].disabled && rect($0).contains(point) }
  }
  override func mouseMoved(with event: NSEvent) {
    if let i = row(event), i != index { highlight(i, reveal: false) }
  }
  override func mouseDragged(with event: NSEvent) { mouseMoved(with: event) }
  override func mouseDown(with event: NSEvent) {
    pressed = row(event)
    mouseMoved(with: event)
  }
  override func mouseUp(with event: NSEvent) {
    defer { pressed = nil }
    if let pressed, row(event) == pressed { choose(pressed) }
  }
  override func scrollWheel(with event: NSEvent) {
    offset = max(0, min(total - bounds.height, offset - event.verticalScrollPoints))
    placeMarker(false)
  }
  override func draw(_ dirtyRect: NSRect) {
    for (i, item) in items.enumerated() {
      let frame = rect(i)
      if frame.maxY < dirtyRect.minY { continue }
      if frame.minY - Self.dividerGap > dirtyRect.maxY { break }
      if item.separated {
        Style.divider.setFill()
        NSRect(x: 0, y: frame.minY - ceil(Self.dividerGap / 2), width: frame.width, height: 1)
          .fill()
      }
      let ink =
        item.heading
        ? Style.muted
        : item.danger ? Style.danger : i == index && !item.disabled ? Style.accent : Style.secondary
      let color =
        item.disabled && !item.heading ? ink.withAlphaComponent(ink.alphaComponent * 0.4) : ink
      var x = Style.inset
      if !item.icon.isEmpty {
        Icons.draw(
          item.icon,
          in: NSRect(
            x: x, y: frame.midY - Style.iconSize / 2, width: Style.iconSize, height: Style.iconSize),
          color: color)
        x += Button.iconSpace
      }
      item.name.paint(
        in: NSRect(
          x: x, y: frame.minY, width: max(0, frame.width - x - Style.inset), height: frame.height),
        size: item.heading ? 12 : 14, color: color, weight: .medium)
    }
  }
}

extension Button {
  package static func menuTrigger(_ title: String, maximum: CGFloat = 248) -> Button {
    let width = fittedWidth(title, icon: true)
    let button = Button("arrow-down-s-line", label: title, width: min(maximum, width))
    button.setAccessibilityRole(.popUpButton)
    button.setAccessibilityValue(title)
    return button
  }

  package static func select<Value: Equatable>(
    _ panel: Panel, _ value: Value, _ options: [(Value, String)], change: @escaping (Value) -> Void
  ) -> Button {
    let index = options.firstIndex { $0.0 == value } ?? 0
    let button = menuTrigger(options.isEmpty ? "" : options[index].1)
    button.click = { [weak panel, weak button] in
      panel?.menu(
        options.map { key, name in Choice(name) { change(key) } }, from: button, selected: index)
    }
    return button
  }
}

extension Panel {
  /// 分组标签不可选，键盘和鼠标沿用同一套下拉菜单行为。
  package func menu<Value: Equatable>(
    _ values: [Value], from button: Button?, selected: Value?,
    group: (Value) -> String, label: (Value) -> String, choose: @escaping (Value) -> Void
  ) {
    var items = [Choice]()
    var current = ""
    var index = 0
    for value in values {
      let section = group(value)
      if section != current {
        current = section
        if !current.isEmpty {
          items.append(Choice(section))
        }
      }
      if selected == value { index = items.count }
      items.append(Choice(label(value)) { choose(value) })
    }
    menu(items, from: button, selected: index)
  }
}
extension NSWindow {
  /// 独立文档窗与主面板共用选择菜单、滚动与进退场。独立窗只在弹出时接管焦点。
  package func handleMenuEvent(_ event: NSEvent) -> Bool {
    guard let menu = firstResponder as? Overlay, !menu.leaving else { return false }
    if (event.type == .leftMouseDown || event.type == .rightMouseDown) && menu.outside(event) {
      menu.close()
      return true
    }
    return event.type == .keyDown && menu.handle(event)
  }
  package func dismissMenu() { (firstResponder as? Overlay)?.close() }
  package func menu(
    _ options: [Choice], from button: Button? = nil, selected: Int = 0, size: NSSize? = nil
  ) {
    guard !options.isEmpty, let contentView else { return }
    if let button, button.isSelect {
      (button.enclosingScrollView as? SettingsView)?.selectControl(button)
    }
    let overlay = Overlay(frame: contentView.bounds)
    overlay.trigger = button
    overlay.dropdown = Dropdown(options, selected: selected, popup: overlay, limit: size)
    if button?.isSelect == true { button?.expanded = true }
    if let panel = self as? Panel {
      panel.mount(overlay)
    } else {
      dismissMenu()
      overlay.appear(in: contentView)
      overlay.focus()
    }
  }
}
