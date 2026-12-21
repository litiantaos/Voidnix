#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  /// 只接收本测试创建的虚拟窗口编号，不查询或操纵用户应用。
  @MainActor private final class DesktopSample: WindowLedgerProtocol {
    let list: [RawWindow]
    let frame: Data
    var focused: [UInt32] = []
    var closed: [UInt32] = []
    var refusals = 0
    var count: Int
    var reads = 0
    init() {
      var entries = [RawWindow]()
      for i in 1...36 {
        let title: String
        if i == 4 {
          title = ""
        } else if i == 3 {
          title = "文稿 · Midnight Sessions 2026 — 编辑中"
        } else {
          title = "Voidnix 窗口 \(i)"
        }
        let pid = Int32(800 + i % 4)
        entries.append(RawWindow(wid: UInt32(i), pid: pid, title: title, focused: i == 1))
      }
      list = entries
      count = 13
      let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 640, pixelsHigh: 400, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 32)!
      NSGraphicsContext.saveGraphicsState()
      NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: image)
      NSGradient(starting: NSColor(204, 225, 250), ending: NSColor(235, 241, 249))?.draw(
        in: NSRect(x: 0, y: 0, width: 640, height: 400), angle: 42)
      NSRect(x: 36, y: 40, width: 568, height: 320).rounded(16, fill: .white)
      for i in 0...5 {
        NSRect(x: 74, y: 284 - i * 38, width: 418 - i * 25, height: 20).rounded(
          4, fill: i == 0 ? Style.accent : Style.active)
      }
      NSGraphicsContext.restoreGraphicsState()
      frame = image.representation(using: .jpeg, properties: [.compressionFactor: 0.90])!
    }
    func list(front: Int32?, launcher: Bool) async throws -> WindowList {
      try await Task.sleep(for: .milliseconds(7))
      return WindowList(
        rows: Array(list.prefix(count)), initialIndex: launcher || count < 2 ? 0 : 1)
    }
    func close(pid: Int32, wid: UInt32) async throws {
      try await Task.sleep(for: .milliseconds(5))
      if refusals > 0 {
        refusals -= 1
        throw CocoaError(.userCancelled)
      }
      closed.append(wid)
    }
    func focus(pid: Int32, wid: UInt32) async throws { focused.append(wid) }
    func activated(pid: Int32) async throws {}
    func targets(front: Int32?, cached: [UInt32], background: Bool) async throws -> [UInt32] {
      list.map(\.wid)
    }
    func thumbnail(wid: UInt32) async throws -> Data? {
      reads += 1
      return frame
    }
  }

  extension Feature {
    package var checkingOptions: (Bool, Bool, Int, Int) {
      let o = document.value
      return (o.layoutEnabled, o.switcherEnabled, o.customWidth, o.customHeight)
    }
    package func verifyWindows(
      rounds: Int, check: (Bool, String) -> Void,
      wait: (() -> Bool) -> Void, settle: (Double) -> Void,
      send: (NSWindow, UInt16, NSEvent.ModifierFlags) -> Void,
      snapshot: (String, NSView) throws -> Void, metric: (String) throws -> Void
    ) throws {
      let controller = overlays
      let sample = DesktopSample()
      controller.ledger = sample
      let screen = NSRect(x: -1440, y: 180, width: 1440, height: 900)
      let region = SnapRegion(
        screen, visible: NSRect(x: -1440, y: 230, width: 1440, height: 818), multiple: true)
      let p = NSPoint(x: -720, y: 1078)
      let outside = NSPoint(x: -951, y: 840)
      let inside = NSPoint(x: -720, y: region.panel.midY)
      func open(_ hold: Bool = false, thumbnails: Bool = true) {
        controller.open(
          front: 801, screen: screen, hold: hold ? .option : [], thumbnails: thumbnails)
      }
      func press(_ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
        if let panel = controller.window {
          send(panel, code, flags)
        } else {
          check(false, "按键送达切换面板 \(code)")
        }
      }
      func click(_ window: NSWindow, _ view: NSView, _ point: NSPoint) {
        // 与主窗离屏验证相同，未上屏的 NSWindow 会忽略鼠标，直接从根视图命中。
        guard let root = window.contentView else {
          check(false, "面板内容视图")
          return
        }
        let hit = root.hitTest(view.convert(point, to: root.superview))
        check(hit === view, "AppKit 命中目标面板")
        for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
          let event = NSEvent.mouseEvent(
            with: kind, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 1,
            windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1,
            pressure: 1)!
          if kind == .leftMouseDown {
            hit?.mouseDown(with: event)
          } else {
            hit?.mouseUp(with: event)
          }
        }
      }
      func ready() { wait { !controller.loading } }
      func config(_ layout: Bool, _ switcher: Bool) {
        controller.configure(Options(layoutEnabled: layout, switcherEnabled: switcher), live: false)
      }
      config(false, false)
      open()
      controller.approach(region, p: p, front: 801)
      check(!controller.loading && controller.window == nil && !controller.monitoring, "双关时不启动或监听")
      config(true, false)
      check(
        !region.triggers(NSPoint(x: -619, y: 1078)) && !region.triggers(NSPoint(x: -720, y: 1073))
          && region.triggers(p), "顶边 200×6 热区")
      check(region.panel == NSRect(x: -930, y: 960, width: 420, height: 80), "负坐标副屏菜单下 8 点")
      let single = SnapRegion(screen, visible: screen, multiple: false)
      check(single.panel.width == 352 && SnapBar(single).zones.count == 11, "单屏五组")
      controller.approach(region, p: p, front: 801)
      guard let bar = controller.bar, let snap = controller.window else {
        throw CocoaError(.fileReadUnknown)
      }
      check(bar.zones.count == 13 && !snap.canBecomeKey, "多屏六组，布局条不抢焦点")
      for (name, r) in bar.zones {
        let point = NSPoint(x: r.minX + 5, y: r.minY + 5)
        check(bar.hit(point) == name, "命中 " + name)
      }
      check(
        bar.follow(p) && !bar.follow(p, now: ProcessInfo.processInfo.systemUptime + 3), "等候移入上限两秒")
      controller.approach(region, p: inside, front: 801)
      snap.appearance = NSAppearance(named: .aqua)
      func checkSurface(_ window: NSWindow) {
        let root = window.contentView
        let material = root?.subviews.first as? NSVisualEffectView
        check(
          window.hasShadow && root?.layer?.cornerRadius == 16
            && root?.layer?.cornerCurve == .continuous && root?.layer?.masksToBounds == true
            && material?.blendingMode == .behindWindow && material?.material == .headerView
            && root?.subviews.compactMap { $0 as? Surface }.count == 1, "共用主窗口的圆角、单层边缘与原生阴影")
      }
      checkSurface(snap)
      try snapshot("wm-snap", snap.contentView!)
      controller.approach(region, p: outside, front: 801)
      controller.approach(region, p: p, front: 801)
      check(controller.bar == nil, "离开收起并抑制立刻重开")
      controller.approach(region, p: outside, front: 801)
      controller.approach(region, p: p, front: 801)
      if let window = controller.window, let next = controller.bar {
        click(window, next, NSPoint(x: 244, y: 40))
      }
      check(controller.bar == nil && controller.window == nil, "点击居中布局后收起")
      config(true, true)
      sample.count = 0
      open()
      ready()
      check(controller.window == nil, "无可切换窗口")
      sample.count = 13
      open(true)
      open(true)
      open(true)
      controller.modifiers([])
      wait { !sample.focused.isEmpty }
      check(sample.focused == [4] && controller.window == nil, "枚举未完成连按两次并松开 Option")
      open()
      config(true, false)
      settle(0.02)
      check(controller.window == nil && !controller.loading, "枚举中关闭开关，不再出窗")
      config(true, true)
      open(thumbnails: false)
      ready()
      guard let grid = controller.grid, let surface = controller.window,
        let root = surface.contentView
      else { throw CocoaError(.fileReadUnknown) }
      surface.appearance = NSAppearance(named: .aqua)
      check(grid.selected == 1 && grid.geometry.columns == 5 && sample.reads == 0, "无权限选次项，不请求图片")
      checkSurface(surface)
      try snapshot("wm-switcher-no-images", root)
      let tile = grid.geometry.tiles[2]
      let point = NSPoint(x: tile.midX, y: tile.midY)
      grid.hover(point, now: 0)
      check(grid.selected == 1, "进入后 250 毫秒内忽略悬停")
      grid.hover(point, now: ProcessInfo.processInfo.systemUptime + 1)
      check(grid.selected == 2, "随后悬停选中")
      press(123)
      press(123)
      press(126)
      check(grid.selected == 10, "首列上移匹配末行最近列")
      press(125)
      check(grid.selected == 1, "末行下移匹配首行最近列")
      press(123)
      press(123)
      check(grid.selected == 12, "向左环绕")
      open()
      check(grid.selected == 0, "快捷键重复步进")
      press(53)
      check(controller.window == nil && sample.focused == [4], "Esc 取消且不前置其他应用")
      let line = GridLayout(screen: screen.size, count: 3, warning: false)
      check(line.next(0, by: -1, vertical: true) == 2, "仅一行上下键退化为环绕")
      let narrow = GridLayout(screen: NSSize(width: 680, height: 460), count: 30, warning: false)
      check(
        narrow.columns == 3 && narrow.content.height > narrow.page.height
          && narrow.size.height <= 364, "窄屏换行与内部滚动")
      open()
      ready()
      wait { controller.cache.identifiers.count == 13 }
      if let win = controller.window, let root = win.contentView {
        win.appearance = NSAppearance(named: .aqua)
        wait {
          controller.grid?.subviews.compactMap { $0 as? WindowTile }.allSatisfy(\.ready) == true
        }
        try snapshot("wm-switcher", root)
        win.appearance = NSAppearance(named: .darkAqua)
        try snapshot("wm-switcher-dark", root)
      }
      sample.refusals = 1
      press(13, [.command])
      wait { !controller.closing }
      check(controller.grid?.rows.count == 13 && sample.closed.isEmpty, "关闭失败保留原卡片")
      press(13, [.control])
      press(13, [.control])
      wait { !controller.closing }
      check(sample.closed == [2] && controller.grid?.current?.wid == 3, "关闭去重并就近选中")
      if let win = controller.window, let g = controller.grid {
        let r = g.geometry.tiles[g.selected]
        click(win, g, NSPoint(x: r.minX + 16, y: r.minY + 16))
      }
      wait { !controller.closing }
      check(sample.closed == [2, 3], "点击当前卡片关闭钮")
      press(36)
      wait { sample.focused.count == 2 }
      check(sample.focused.last == 4 && controller.window == nil, "回车切换窗口")
      open(true)
      ready()
      controller.modifiers([])
      controller.modifiers([])
      wait { sample.focused.count == 3 }
      check(sample.focused.last == 2, "Option 松开提交一次")
      let rebound = WindowPanels.modifier([.control, .shift])
      check(rebound == .control && WindowPanels.modifier([]) == .option, "改绑保留主修饰键，轻点沿用默认提交语义")
      controller.open(front: 801, screen: screen, hold: rebound, thumbnails: false)
      ready()
      controller.modifiers([.control])
      check(
        controller.grid?.current?.wid == 2 && sample.focused.count == 3, "松开 Shift 不提前提交 Control 组合"
      )
      press(13, [.command])
      controller.modifiers([])
      check(controller.closing, "关窗完成之前延迟提交")
      wait { sample.focused.count == 4 }
      check(sample.focused.last == 3 && controller.window == nil, "关窗后只提交补位项")
      open()
      ready()
      controller.window?.resignKey()
      settle(0.02)
      check(controller.grid != nil, "刚呈现时短暂失焦不立刻取消")
      controller.dismiss()
      open()
      ready()
      settle(0.52)
      check(controller.grid != nil, "旧面板失焦确认不影响新面板")
      controller.window?.resignKey()
      wait { controller.grid == nil }
      check(sample.focused.count == 4, "已失焦面板淡出且不抢回焦点")
      sample.count = 1
      open()
      ready()
      press(13, [.command])
      wait { !controller.closing }
      check(controller.window == nil, "末项关闭后销毁网格")
      let testCache = FrameCache()
      for i in 1...6 {
        testCache.insert(Data(repeating: UInt8(i), count: 1024 * 1024), for: UInt32(i))
      }
      check(
        testCache.bytes == 4 * 1024 * 1024 && testCache.identifiers == [3, 4, 5, 6], "缩略图压缩缓存有界")
      testCache.clear()
      try metric("wm-before-series")
      sample.count = 36
      let render = ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_RENDER"] == "1"
      let burst = ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_BURST"] == "1"
      let buffered = ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_SURFACE"] == "1"
      // 在显示器联合边界以外提交真实窗口图层。不成为 key，不接收鼠标，不注册系统监听。
      var stage = screen
      if buffered {
        stage.origin.x = (NSScreen.screens.map { $0.frame.minX }.min() ?? 0) - stage.width - 200
      }
      var frames = [Double]()
      var whole = [Double]()
      var decoded = [Double]()
      var times = [Double]()
      var moves = [Double]()
      var switches = [Double]()
      for round in 1...max(1, rounds) {
        try autoreleasepool {
          let opened = ProcessInfo.processInfo.systemUptime
          let n = sample.reads
          controller.open(front: 801, screen: stage, hold: [], thumbnails: true)
          ready()
          wait { sample.reads >= n + sample.count }
          guard let g = controller.grid, let sheet = controller.window else {
            throw CocoaError(.fileReadUnknown)
          }
          if buffered {
            guard NSScreen.screens.allSatisfy({ !$0.frame.intersects(sheet.frame) }) else {
              throw CocoaError(.fileReadUnknown)
            }
            sheet.ignoresMouseEvents = true
            let clock = ProcessInfo.processInfo.systemUptime
            autoreleasepool {
              sheet.orderFrontRegardless()
              sheet.displayIfNeeded()
              CATransaction.flush()
            }
            frames.append((ProcessInfo.processInfo.systemUptime - clock) * 1000)
            whole.append((ProcessInfo.processInfo.systemUptime - opened) * 1000)
            check(sheet.isVisible && !sheet.isKeyWindow && !controller.monitoring, "后台提交窗口，不抢键盘和焦点")
          }
          @MainActor func allFrames() -> Bool {
            g.subviews.compactMap { $0 as? WindowTile }.allSatisfy(\.ready)
          }
          if buffered {
            autoreleasepool {
              wait { allFrames() }
              sheet.displayIfNeeded()
              CATransaction.flush()
            }
            decoded.append((ProcessInfo.processInfo.systemUptime - opened) * 1000)
            if round == 1 { try metric("wm-first") }
          }
          for _ in 0..<32 {
            if buffered && !burst {
              autoreleasepool {
                press(124)
                sheet.displayIfNeeded()
                CATransaction.flush()
              }
            } else {
              press(124)
            }
          }
          autoreleasepool { wait { allFrames() } }
          if buffered {
            sheet.displayIfNeeded()
            CATransaction.flush()
          }
          check(g.selected == 33 && g.visibleRect.intersects(g.geometry.tiles[33]), "长列表保持可见选区")
          if round == 1 {
            let visible = g.geometry.tiles.filter { $0.intersects(g.visibleRect) }.count
            check(g.subviews.count == visible && visible < g.rows.count, "只挂载可见卡片")
            try snapshot("wm-long", controller.window!.contentView!)
          }
          if render || buffered {
            CATransaction.flush()
            for _ in 0..<4 {
              let start = ProcessInfo.processInfo.systemUptime
              press(123)
              g.displayIfNeeded()
              CATransaction.flush()
              switches.append((ProcessInfo.processInfo.systemUptime - start) * 1000)
              press(124)
              g.displayIfNeeded()
              CATransaction.flush()
            }
          }
          if buffered {
            if round == 1 {
              try metric("wm-expanded")
              if ProcessInfo.processInfo.environment["VOIDNIX_WINDOW_REST"] == "1" {
                settle(1.5)
                try metric("wm-expanded-steady")
                fflush(nil)
              }
              press(13, [.command])
              wait { !controller.closing }
              let tiles = g.subviews.compactMap { $0 as? WindowTile }
              if Style.motion {
                check(
                  tiles.contains { $0.layer?.animation(forKey: "move") != nil }
                    && tiles.contains { $0.layer?.animation(forKey: "leave") != nil },
                  "关窗离场与邻项补位由图层同步提交")
              }
              settle(0.28)
              check(
                g.rows.count == 35
                  && g.subviews.allSatisfy { $0.layer?.animation(forKey: "leave") == nil },
                "离场结束释放旧卡片")
            }
          }
          if render, let view = controller.window?.contentView {
            let started = ProcessInfo.processInfo.systemUptime
            view.layoutSubtreeIfNeeded()
            guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
              throw CocoaError(.fileReadUnknown)
            }
            view.cacheDisplay(in: view.bounds, to: bitmap)
            times.append((ProcessInfo.processInfo.systemUptime - started) * 1000)
            if round == 1 { print("网格栅格尺寸", bitmap.pixelsWide, bitmap.pixelsHigh) }
            let before = ProcessInfo.processInfo.systemUptime
            let old = g.selected
            press(124)
            for index in [old, g.selected] {
              let rect = g.geometry.tiles[index]
              guard let tile = g.bitmapImageRepForCachingDisplay(in: rect) else {
                throw CocoaError(.fileReadUnknown)
              }
              g.cacheDisplay(in: rect, to: tile)
            }
            moves.append((ProcessInfo.processInfo.systemUptime - before) * 1000)
          }
          press(53)
          if buffered { settle(0.14) }
        }
        if round == 1 || round == rounds || round % 5 == 0 { try metric("wm-round-\(round)") }
      }
      if !frames.isEmpty {
        frames.sort()
        decoded.sort()
        print(
          String(
            format: "从唤起到全视口帧图提交中位 %.3f ms，P95 %.3f ms", decoded[decoded.count / 2],
            decoded[Int(ceil(Double(decoded.count) * 0.95)) - 1]))
        whole.sort()
        print(
          String(
            format: "从唤起到首帧提交中位 %.3f ms，P95 %.3f ms", whole[whole.count / 2],
            whole[Int(ceil(Double(whole.count) * 0.95)) - 1]))
        print(
          String(
            format: "整窗首帧提交中位 %.3f ms，P95 %.3f ms", frames[frames.count / 2],
            frames[Int(ceil(Double(frames.count) * 0.95)) - 1]))
      }
      if !switches.isEmpty {
        switches.sort()
        print(
          String(
            format: "换选到图层提交中位 %.3f ms，P95 %.3f ms", switches[switches.count / 2],
            switches[Int(ceil(Double(switches.count) * 0.95)) - 1]))
      }
      if !times.isEmpty {
        times.sort()
        moves.sort()
        print(
          String(
            format: "按键换选并绘制两卡中位 %.2f ms，P95 %.2f ms", moves[moves.count / 2],
            moves[Int(ceil(Double(moves.count) * 0.95)) - 1]))
        print(
          String(
            format: "网格离屏绘制中位 %.2f ms，P95 %.2f ms", times[times.count / 2],
            times[Int(ceil(Double(times.count) * 0.95)) - 1]))
      }
      config(false, false)
      check(
        !controller.monitoring && controller.window == nil && controller.cache.bytes == 0
          && !controller.loading, "长期使用后卸载监听和缓存")
    }
  }
#endif
