import AppKit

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
    layer.onClose = { [weak self, weak layer] in
      guard let self, overlay === layer else { return }
      closeOverlay()
    }
    layer.modal = layer.dropdown == nil && layer.card != layer.bounds
    if let contentView { layer.appear(in: contentView) }
    layer.focus()
  }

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

extension Button {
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
