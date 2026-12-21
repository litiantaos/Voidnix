import AppKit

/// 菜单打开时才创建条目。勾选项通过自绘视图接收鼠标抬起，保留当前菜单和子菜单。
@MainActor package final class MenuAction: NSMenuItem {
  fileprivate var invoke: (() -> Void)?
  package private(set) var dynamicTitle: (() -> String)?
  // 右侧勾选由 MenuChoice 绘制。给 NSMenuItem.state 赋 .on 会让 AppKit 缩进整列。
  package private(set) var checked: Bool?
  fileprivate var choice: Bool { checked != nil }

  package init(
    _ label: String, checked: Bool? = nil, update: (() -> String)? = nil,
    perform: (() -> Void)? = nil
  ) {
    invoke = perform
    dynamicTitle = update
    self.checked = checked
    super.init(title: label, action: nil, keyEquivalent: "")
    target = self
    action = perform == nil ? nil : #selector(run)
    isEnabled = perform != nil
  }
  @available(*, unavailable) required init(coder: NSCoder) { fatalError() }
  @objc fileprivate func run() { if isEnabled { invoke?() } }

  fileprivate func replace(with item: MenuAction) {
    invoke = item.invoke
    dynamicTitle = item.dynamicTitle
    action = item.action
    isEnabled = item.isEnabled
    if title != item.title { title = item.title }
    checked = item.checked
    (view as? MenuChoice)?.show(self)
  }
}

private final class MenuChoice: NSView {
  private let label = NSTextField(labelWithString: "")
  private let check = NSTextField(labelWithString: "✓")
  private var selection: NSVisualEffectView?

  init(_ item: MenuAction) {
    super.init(frame: NSRect(x: 0, y: 0, width: 120, height: 22))
    autoresizingMask = .width
    label.font = .menuFont(ofSize: 0)
    check.font = .boldSystemFont(ofSize: 12)
    label.lineBreakMode = .byTruncatingTail
    label.autoresizingMask = .width
    check.sizeToFit()
    check.autoresizingMask = .minXMargin
    for field in [label, check] {
      field.setAccessibilityElement(false)
      addSubview(field)
    }
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.inVisibleRect, .mouseEnteredAndExited, .activeAlways], owner: self,
        userInfo: nil))
    setAccessibilityElement(true)
    setAccessibilityRole(.menuItem)
    show(item)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  func show(_ item: MenuAction) {
    if label.stringValue != item.title {
      label.stringValue = item.title
      label.sizeToFit()
      let size = label.frame.size
      let inset: CGFloat = 14
      let reserved = 2 * inset + Style.gap + check.frame.width
      let needed = ceil(size.width + reserved)
      if needed > bounds.width { setFrameSize(NSSize(width: needed, height: bounds.height)) }
      label.frame = NSRect(
        x: inset, y: (bounds.midY - size.height / 2).rounded(),
        width: bounds.width - reserved, height: size.height)
      check.setFrameOrigin(
        NSPoint(
          x: bounds.maxX - inset - check.frame.width,
          y: (bounds.midY - check.frame.height / 2).rounded()))
      setAccessibilityLabel(item.title)
    }
    check.isHidden = item.checked != true
    setAccessibilityValue(!check.isHidden)
    setAccessibilityEnabled(item.isEnabled)
    if !item.isEnabled || selection == nil { hover(false) }
  }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    if window == nil { hover(false) }
  }
  override func hitTest(_ point: NSPoint) -> NSView? { frame.contains(point) ? self : nil }
  override func mouseEntered(with event: NSEvent) { hover(isAccessibilityEnabled()) }
  override func mouseExited(with event: NSEvent) { hover(false) }
  override func mouseDown(with event: NSEvent) {}
  override func mouseUp(with event: NSEvent) {
    if bounds.contains(convert(event.locationInWindow, from: nil)) {
      _ = accessibilityPerformPress()
    }
  }
  override func accessibilityPerformPress() -> Bool {
    guard let item = enclosingMenuItem as? MenuAction, item.isEnabled else { return false }
    item.run()
    return true
  }

  private func hover(_ on: Bool) {
    // 长节点列表仅为实际悬停的行创建选中背景。
    if on && selection == nil {
      let effect = NSVisualEffectView(frame: bounds.insetBy(dx: Style.menuInset, dy: 0))
      effect.autoresizingMask = [.width, .height]
      effect.material = .selection
      effect.blendingMode = .behindWindow
      effect.state = .active
      effect.isEmphasized = true
      effect.wantsLayer = true
      effect.layer?.cornerCurve = .continuous
      effect.layer?.cornerRadius = 4
      effect.layer?.masksToBounds = true
      addSubview(effect, positioned: .below, relativeTo: label)
      selection = effect
    }
    if !on {
      selection?.removeFromSuperview()
      selection = nil
    }
    label.textColor =
      on
      ? .selectedMenuItemTextColor
      : (isAccessibilityEnabled() ? .labelColor : .disabledControlTextColor)
    check.textColor = label.textColor
  }
}

/// 这份对象只在跟踪期间保留菜单内容。更新时复用被跟踪的原生条目，关闭后再释放动作。
@MainActor package final class StatusMenu: NSObject, NSMenuDelegate {
  package let menu = NSMenu()
  private let build: (Bool) -> [NSMenuItem]
  private var alternate = false
  private var open = false
  private var clock: Timer?

  package init(_ build: @escaping (Bool) -> [NSMenuItem]) {
    self.build = build
    super.init()
    menu.delegate = self
    menu.autoenablesItems = false
  }

  package func menuNeedsUpdate(_ menu: NSMenu) {
    if menu === self.menu && !open {
      alternate = NSApp.currentEvent?.modifierFlags.contains(.option) == true
      sync(menu, build(alternate))
    }
  }

  package func menuWillOpen(_ menu: NSMenu) {
    if menu === self.menu {
      open = true
      if menu.items.isEmpty { sync(menu, build(alternate)) }
      updateTimer()
    }
    for case let item as MenuAction in menu.items where item.choice && item.view == nil {
      item.view = MenuChoice(item)
    }
  }
  package func menuDidClose(_ menu: NSMenu) {
    guard menu === self.menu else { return }
    open = false
    updateTimer()
    // AppKit 在 didClose 后才派发普通菜单项的 action。
    DispatchQueue.main.async { [weak self] in
      guard let self, !open else { return }
      self.menu.removeAllItems()
    }
  }

  package func refresh() {
    guard open else { return }
    sync(menu, build(alternate))
    menuWillOpen(menu)
  }
  private func updateTimer() {
    if !open || !menu.items.contains(where: { ($0 as? MenuAction)?.dynamicTitle != nil }) {
      clock?.invalidate()
      clock = nil
      return
    }
    guard clock == nil else { return }
    let timer = Timer(timeInterval: 1, repeats: true) { [weak self] timer in
      guard let self else {
        timer.invalidate()
        return
      }
      MainActor.assumeIsolated {
        for case let item as MenuAction in self.menu.items {
          if let text = item.dynamicTitle?(), item.title != text { item.title = text }
        }
      }
    }
    RunLoop.main.add(timer, forMode: .common)
    clock = timer
  }
  private func sync(_ target: NSMenu, _ entries: [NSMenuItem]) {
    target.autoenablesItems = false
    target.delegate = self
    for (i, row) in entries.enumerated() {
      let old = i < target.numberOfItems ? target.item(at: i) : nil
      if let old, old.identifier == row.identifier {
        if old.isSeparatorItem && row.isSeparatorItem { continue }
        if let current = old as? MenuAction, let next = row as? MenuAction,
          current.choice == next.choice
        {
          current.replace(with: next)
          continue
        }
        if let submenu = old.submenu, let next = row.submenu {
          if old.title != row.title { old.title = row.title }
          let children = next.items
          next.removeAllItems()
          sync(submenu, children)
          if open { menuWillOpen(submenu) }
          continue
        }
        if old.title == row.title && old.action == nil && row.action == nil && old.submenu == nil
          && row.submenu == nil
        {
          continue
        }
      }
      if let old { target.removeItem(old) }
      if let submenu = row.submenu {
        submenu.delegate = self
        submenu.autoenablesItems = false
      }
      target.insertItem(row, at: i)
    }
    while target.numberOfItems > entries.count { target.removeItem(at: target.numberOfItems - 1) }
  }
}
