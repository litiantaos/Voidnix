#if VERIFY
  import AppKit
  import Bindings

  /// 在全部显示器外提交真实窗口，不接管键盘、鼠标或全局快捷键。
  @MainActor package enum ReplaySurface {
    package static let enabled: Bool = {
      let mode = CommandLine.arguments.dropFirst().first
      return mode == "test-motion" || mode == "test-surface"
        || ((mode == "test-heavy" || mode == "test-mixed")
          && ProcessInfo.processInfo.environment["VOIDNIX_VERIFY_SURFACE"] == "1")
    }()

    static func position(_ rect: NSRect, zoom: CGFloat = 1) -> NSRect {
      guard enabled else { return rect }
      var r = rect
      r.origin.x = (NSScreen.screens.map { $0.frame.minX }.min() ?? 0) - 200 - rect.width * zoom
      return r
    }

    static func show(_ window: NSWindow) {
      precondition(enabled && !window.isKeyWindow && !NSApp.isActive)
      window.ignoresMouseEvents = true
      precondition(NSScreen.screens.allSatisfy { !$0.frame.intersects(window.frame) })
      if !window.isVisible { window.orderFrontRegardless() }
      precondition(
        window.isVisible && !window.isKeyWindow && !NSApp.isActive
          && NSScreen.screens.allSatisfy { !$0.frame.intersects(window.frame) })
    }
  }

  extension Panel {
    package var lastNotice: NSView? { notices.latest?.contentView }
    package var noticeCount: Int { notices.received }
    package var queuedNotices: [String] { notices.queued }
  }
  /// 读取实际工具定义和已挂载的控件进行回归验证。
  extension Tool {
    package var hasSearch: Bool { search != nil }
  }
  extension Panel {
    package var dropdownRect: NSRect? {
      guard let overlay, overlay.dropdown != nil else { return nil }
      return overlay.convert(overlay.card, to: contentView)
    }

    package var dropdownOptions: [String] { overlay?.dropdown?.labels ?? [] }
    package var dropdownSelection: String { overlay?.dropdown?.activeLabel ?? "" }
    package func rowSelection(_ scroll: NSScrollView) -> NSRect? {
      if let settings = scroll as? SettingsView, let row = settings.indicator {
        return row.convert(row.bounds, to: contentView)
      }
      if scroll === results && results.selected != nil {
        return results.documentView?.convert(results.selectedRect, to: contentView)
      }
      return nil
    }

    package func verifyDropdown(_ check: (Bool, String) -> Void) {
      guard let root = contentView else { return }
      let trigger = Button.menuTrigger("选项")
      root.place(trigger, 160, root.bounds.height - 72, trigger.frame.width, 28)
      defer {
        closeOverlay()
        trigger.removeFromSuperview()
      }
      let anchor = trigger.frame
      var picked = -1
      menu(
        [0, 1], from: trigger, selected: 0, group: { "组 \($0)" }, label: { "选项 \($0)" },
        choose: { picked = $0 })
      guard let popup = overlay, let list = popup.dropdown, let card = dropdownRect else {
        check(false, "分组选择菜单未打开")
        return
      }
      check(
        card.height == 130 && card.minX == anchor.minX && card.maxY == anchor.minY - 4
          && popup.entryShift == 4, "下拉向上翻转，分组标题 28 pt")
      func point(_ y: CGFloat) -> NSPoint { list.convert(NSPoint(x: 16, y: y), to: nil) }
      func mouse(_ type: NSEvent.EventType, _ y: CGFloat) {
        let event = NSEvent.mouseEvent(
          with: type, location: point(y), modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: windowNumber, context: nil,
          eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
        if type == .leftMouseDown { list.mouseDown(with: event) } else { list.mouseUp(with: event) }
      }
      let hit = root.hitTest(list.convert(NSPoint(x: 16, y: 104), to: root.superview))
      check(hit === list, "选项文字和滑块命中同一列表")
      mouse(.leftMouseDown, 14)
      mouse(.leftMouseUp, 14)
      check(picked == -1 && modal && list.index == 1, "不可选择分组标题")
      mouse(.leftMouseDown, 104)
      check(picked == -1 && modal && list.index == 3, "按下只移动高亮")
      mouse(.leftMouseUp, 44)
      check(picked == -1 && modal, "移到另一项松开不执行")
      mouse(.leftMouseDown, 104)
      mouse(.leftMouseUp, 104)
      check(picked == 1 && !modal && !trigger.expanded, "同一项内抬起执行并还原触发器")
      trigger.setFrameOrigin(NSPoint(x: root.bounds.maxX - 80, y: 90))
      menu((0..<50).map { i in Choice("长菜单选项 \(i)") { picked = i } }, from: trigger, selected: 49)
      if let box = dropdownRect {
        check(
          box.maxX <= root.bounds.maxX - 12 && box.minY == trigger.frame.maxY + 4
            && box.maxY <= root.bounds.maxY - 12, "长下拉向下展开，遵守窗口边距")
      } else {
        check(false, "长菜单未打开")
      }
      closeOverlay()
      let arrow = Button("arrow-down-s-line", hint: "普通按钮")
      check(trigger.isSelect && !arrow.isSelect, "相同图标可对应不同的键盘和点击行为")
    }

    // 采样合成器中的位置。仅比较动画起点和终点会漏掉视口边缘的回弹。
    package func verifyListMotion(_ check: (Bool, String) -> Void, settle: (Double) -> Void) {
      guard let root = contentView else { return }
      let settings = SettingsView((0..<24).map { Item("行 \($0)", icon: "file-line") })
      settings.context = { _ in }
      root.addSubview(settings)
      let loader = NSView.spinner()
      let trigger = Button.menuTrigger("菜单")
      root.place(loader, 120, 105, 16, 16)
      root.place(trigger, 165, 105, trigger.frame.width, 28)
      defer {
        trigger.removeFromSuperview()
        loader.removeFromSuperview()
        settings.removeFromSuperview()
      }
      let hits = (0..<24).map { i in
        let path = "/tmp/\(i).txt"
        return Hit(
          owner: "search", identity: path, title: path, detail: path, kind: .file, value: "",
          icon: "")
      }
      settings.reveal("行 9")
      results.update(
        Catalog(tools: []).display(hits, input: "t", tool: nil), index: 9, reveal: true)
      settle(0.3)
      let lists = [settings, results] as [NSScrollView]
      let bars = lists.compactMap {
        $0.documentView?.subviews.first { $0 is ListSelection } as? ListSelection
      }
      guard bars.count == 2, let arrow = trigger.subviews.first else {
        check(false, "未挂载列表或展开图标")
        return
      }
      func box(_ view: NSView) -> NSRect {
        guard let v = view.layer?.presentation(), let parent = root.layer?.presentation() else {
          return .zero
        }
        return v.convert(v.bounds, to: parent)
      }
      var drift: CGFloat = 0
      var badgeDrift: CGFloat = 0
      var pivot: CGFloat = 0
      var visible = true
      func sample(_ edge: CGFloat? = nil) {
        for bar in bars {
          let r = box(bar)
          if let edge { drift = max(drift, abs(edge - r.minY)) }
          guard let badge = bar.badge, let layer = badge.layer?.presentation() else {
            visible = false
            continue
          }
          visible =
            visible && !badge.isHidden && layer.opacity == 1 && layer.contents != nil
            && badge.subviews.isEmpty
          badgeDrift = max(badgeDrift, abs(box(badge).midY - r.midY))
        }
        for view in [loader, arrow] {
          guard let parent = view.layer?.presentation(), let glyph = parent.sublayers?.first,
            glyph.contents != nil
          else {
            pivot = .infinity
            continue
          }
          let p = glyph.convert(CGPoint(x: glyph.bounds.midX, y: glyph.bounds.midY), to: parent)
          pivot = max(pivot, hypot(p.x - parent.bounds.midX, p.y - parent.bounds.midY))
        }
      }
      for up in [false, true] {
        if up {
          settings.reveal("行 4")
          results.move(-6)
          settle(0.3)
        }
        let before = lists.map { $0.contentView.bounds.minY }
        trigger.expanded = !up
        settings.reveal(up ? "行 3" : "行 10")
        results.move(up ? -1 : 1)
        for _ in 0..<16 {
          settle(0.016)
          sample(up ? Style.chrome : Style.height - Style.inset - Style.rowHeight)
        }
        let travel = zip(lists, before).map { $0.contentView.bounds.minY - $1 }
        let step = (Style.rowHeight + Style.gap) * (up ? -1 : 1)
        if travel.contains(where: { $0 != step }) {
          print("设置、搜索列表实际滚动量", travel, "预期", step, "pt")
        }
        check(travel.allSatisfy { $0 == step }, up ? "贴顶向上滚动一行" : "贴底向下滚动一行")
        check((arrow.layer?.sublayers?.first?.transform.m11 ?? 0) == (up ? 1 : -1), "下拉箭头方向")
      }
      settings.reveal("行 4")
      results.move(1)
      for _ in 0..<12 {
        settle(0.016)
        sample()
      }
      print("两端选中框、徽标和旋转中心最大偏差 pt", drift, badgeDrift, pivot)
      check(drift < 0.5 && badgeDrift < 0.5 && visible, "贴边无回弹，键帽和回车图标保持同层居中")
      check(pivot < 0.01, "展开、收起及加载中的图形中心固定")
      let rotor = loader.layer?.sublayers?.first
      check(!Style.motion || rotor?.animation(forKey: "spin") != nil, "加载动画已启动")
      loader.isHidden = true
      check(rotor?.animation(forKey: "spin") == nil, "隐藏后停止旋转")
      loader.isHidden = false
      check(!Style.motion || rotor?.animation(forKey: "spin") != nil, "重新显示后恢复旋转")
      settings.reveal("行 10")
      results.move(6)
      settle(0.3)
      settings.reveal("行 11")
      results.move(1)
      settle(0.04)
      settings.reveal("行 12")
      results.move(1)
      settle(0.3)
      check(
        bars.allSatisfy { abs(box($0).maxY - (Style.height - Style.inset)) < 0.5 },
        "连按时旧动画不覆盖新位置")
      settings.reveal("行 13")
      results.move(1)
      settle(0.05)
      settings.reveal("行 12")
      results.move(-1)
      let offsets = lists.map { $0.contentView.bounds.minY }
      settle(0.3)
      check(lists.map { $0.contentView.bounds.minY } == offsets, "中途反向不再向之前的目标滚动")
      // 两行的跨端移动距离和普通相邻移动相同，不能用距离推断是否绕回。
      for count in [2, 5, 24] {
        settings.update((0..<count).map { Item("行 \($0)") }, selected: "行 0")
        settings.reveal("行 0")
        results.update(Catalog(tools: []).display(Array(hits.prefix(count)), input: "t", tool: nil))
        settle(0.28)
        for up in [true, false] {
          let event = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [],
            timestamp: 0, windowNumber: windowNumber, context: nil, characters: "",
            charactersIgnoringModifiers: "", isARepeat: false, keyCode: up ? 126 : 125)!
          _ = settings.key(event)
          results.move(up ? -1 : 1)
          settle(0.02)
          let first = bars.map(box)
          let origins = lists.map { $0.contentView.bounds.origin }
          settle(0.25)
          check(
            settings.selection == (up ? "行 \(count-1)" : "行 0") && first == bars.map(box)
              && origins == lists.map { $0.contentView.bounds.origin },
            "\(count) 行列表\(up ? "首到尾" : "尾到首")立即定位")
        }
      }
    }

    package func verifyMenuMotion(
      _ check: (Bool, String) -> Void, settle: (Double) -> Void, key: (UInt16) -> Void
    ) {
      guard let root = contentView, isVisible, ReplaySurface.enabled else {
        check(false, "缺少屏外实窗")
        return
      }
      let trigger = Button.menuTrigger("选项")
      root.place(trigger, 160, 110, trigger.frame.width, 28)
      defer {
        closeOverlay()
        trigger.removeFromSuperview()
      }
      let choices = [Choice("一") {}, Choice("二", disabled: true) {}, Choice("三") {}]
      func checkAnimation(_ panel: Overlay, closing: Bool, shift: CGFloat = 0, modal: Bool = false)
      {
        guard Style.motion else { return }
        CATransaction.flush()
        guard let group = panel.layer?.animation(forKey: "popup") as? CAAnimationGroup,
          let move = group.animations?.first as? CABasicAnimation,
          let fade = group.animations?.last as? CABasicAnimation,
          let transform = (closing ? move.toValue : move.fromValue) as? NSValue,
          let easing = group.timingFunction
        else {
          print(
            "下拉动画", panel.window?.isVisible == true, panel.layer?.animationKeys() ?? [],
            panel.layer?.animation(forKey: "popup") as Any)
          check(false, "下拉过渡未提交到合成器")
          return
        }
        let t = transform.caTransform3DValue
        let layer = panel.layer!
        let center = CGPoint(
          x: panel.card.midX - layer.bounds.minX - layer.anchorPoint.x * layer.bounds.width,
          y: panel.card.midY - layer.bounds.minY - layer.anchorPoint.y * layer.bounds.height)
        let moved = center.applying(CATransform3DGetAffineTransform(t))
        let scale: CGFloat = modal ? 0.96 : 0.95
        let easeIn = closing && !modal
        let alpha = (closing ? fade.toValue : fade.fromValue) as? NSNumber
        var control: [Float] = [0, 0]
        easing.getControlPoint(at: easeIn ? 1 : 2, values: &control)
        check(
          abs(group.duration - (modal ? Style.normal : closing ? 0.1 : Style.fast)) < 0.001
            && control == (easeIn ? [0.4, 0] : [0.2, 1])
            && move.keyPath == (modal ? "sublayerTransform" : "transform")
            && abs(t.m11 - scale) < 0.001 && abs(t.m22 - scale) < 0.001
            && abs(moved.x - center.x) < 0.001 && abs(moved.y - center.y - shift) < 0.001
            && alpha == 0,
          "\(type(of: panel)) \(closing ? "退场" : "进场") 围绕面板中心缩放，垂直偏移 \(shift) pt")
      }
      menu(choices)
      if let card = overlay {
        checkAnimation(card, closing: false)
        closeOverlay()
        checkAnimation(card, closing: true)
      } else {
        check(false, "菜单已挂载")
      }
      dialog("测试", "弹窗中心") { _ in }
      if let card = overlay {
        checkAnimation(card, closing: false, modal: true)
        closeOverlay()
        checkAnimation(card, closing: true, modal: true)
      } else {
        check(false, "弹窗已挂载")
      }
      settle(0.22)
      for up in [false, true] {
        trigger.setFrameOrigin(NSPoint(x: 160, y: up ? root.bounds.height - 72 : 110))
        let shift: CGFloat = up ? 4 : -4
        menu(choices, from: trigger)
        guard let popup = overlay, let list = popup.dropdown,
          let marker = list.superview?.subviews.first as? Surface
        else {
          check(false, "缺少下拉选择滑块")
          return
        }
        checkAnimation(popup, closing: false, shift: shift)
        settle(0.18)
        let from = marker.frame.minY
        key(125)
        CATransaction.flush()
        check(list.index == 2, "方向键跳过不可用项")
        if Style.motion {
          let animations =
            marker.layer?.animationKeys()?.compactMap { marker.layer?.animation(forKey: $0) } ?? []
          check(animations.contains { abs($0.duration - Style.fast) < 0.001 }, "滑块移动 150 ms")
        }
        settle(0.18)
        check(marker.frame.minY == from + 64, "滑块抵达第三项")
        key(53)
        check(!modal && !trigger.expanded && popup.hitTest(.zero) == nil, "退场开始立即交还命中和焦点")
        checkAnimation(popup, closing: true, shift: shift)
        // 退场未结束就重新打开，前一个过渡不能撤掉新页面。
        menu(choices, from: trigger)
        settle(0.18)
        check(
          popup.superview == nil && overlay?.superview === root && trigger.expanded, "快速重开时仅卸载上一层")
        key(53)
        settle(0.13)
      }
    }

    package func matchesFile(_ item: [String: String]) -> Bool {
      let path = item["path"]!
      let hit = Hit(
        owner: "search", identity: path, title: item["title"]!, detail: path,
        kind: item["kind"] == "folder" ? .folder : .file, value: "", icon: "")
      guard let row = Catalog(tools: []).display([hit], input: "t", tool: nil).first,
        let parent = row.parent
      else { return false }
      return parent.head == item["head"] && parent.tail == item["tail"]
        && row.glyph.0 == item["icon"] && Icons.symbol(row.glyph.0) != nil
    }
    package func webTarget(_ input: String) -> String {
      guard case .web(let url) = Catalog.web(input).action else { return "" }
      return url?.absoluteString ?? ""
    }
    package func compare(_ tool: Tool, to expected: [String: Any]) -> [String] {
      func mode(_ height: WindowHeight) -> String {
        switch height {
        case .standard: return ""
        case .fit: return "auto"
        case .fixed(let value): return String(Int(value))
        }
      }
      var mismatches = [String]()
      func field(_ name: String, _ actual: Any) {
        if (actual as? NSObject)?.isEqual(expected[name]) != true {
          mismatches.append("\(tool.id) \(name) · \(actual) → \(expected[name] ?? "缺少")")
        }
      }
      field("name", tool.name)
      field("description", tool.description)
      field("icon", tool.icon)
      field("aliases", Array(Set(tool.entry.aliases)).sorted())
      field("order", tool.order)
      if case .prompt(let hint) = tool.searchField {
        field("placeholder", hint)
      } else {
        field("placeholder", "")
      }
      field("disabled", tool.searchField == nil)
      field("hidden", tool.hidden)
      field("height", mode(tool.height))
      field("page", tool.factory != nil)
      let keys =
        tool.shortcut.map { [[$0.id, $0.key.token]] } ?? []
      field("keys", keys)
      let screens = tool.screens.sorted { $0.id < $1.id }.map { screen in
        ["id": screen.id, "title": screen.title, "height": mode(screen.height ?? tool.height)]
      }
      field("screens", screens)
      if !Language.english && tool.factory != nil {
        guard open(tool.id, remember: false), activePage != nil else {
          return mismatches + [tool.id + " 无法打开"]
        }
        field("accessory", (chrome.accessory?.frame.width ?? 0) > 0)
      }
      return mismatches
    }
  }
#endif
