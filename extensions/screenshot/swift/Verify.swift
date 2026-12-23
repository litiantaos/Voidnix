#if VERIFY
  import AppKit
  import Launcher

  extension Feature {
    private func canvas() -> CaptureFrame {
      let ctx = bitmap(960, 600)!
      ctx.setFillColor(NSColor.white.cgColor)
      ctx.fill(CGRect(x: 0, y: 0, width: 960, height: 600))
      ctx.setFillColor(NSColor(255, 59, 48).cgColor)
      ctx.fill(CGRect(x: 0, y: 0, width: 48, height: 600))
      ctx.saveGState()
      ctx.translateBy(x: 0, y: 600)
      ctx.scaleBy(x: 1, y: -1)
      NSGraphicsContext.saveGraphicsState()
      NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
      NSRect(x: 86, y: 82, width: 770, height: 353).rounded(
        13, fill: NSColor(239, 243, 247), edge: Style.divider)
      "VOIDNIX 2026".paint(
        in: NSRect(x: 125, y: 160, width: 700, height: 82), size: 56, color: .black,
        weight: .semibold)
      "Sample text 12345".paint(
        in: NSRect(x: 125, y: 265, width: 680, height: 66), size: 34, color: NSColor(80, 90, 115))
      NSGraphicsContext.restoreGraphicsState()
      ctx.restoreGState()
      return CaptureFrame(
        image: ctx.makeImage()!, display: 0,
        screen: NSRect(x: -960, y: 60, width: 960, height: 600),
        windows: [NSRect(x: 86, y: 82, width: 770, height: 353)])
    }
    /// 仅把截图交给扩展，生成测试图的画布在模拟按键前释放。
    private func retinaFrame() throws -> CaptureFrame {
      let width = 3840
      let height = 2160
      guard let ctx = bitmap(width, height) else { throw CocoaError(.fileReadUnknown) }
      for y in 0..<height {
        ctx.setFillColor(red: 0.43, green: CGFloat(y % 255) / 255, blue: 0.23, alpha: 1)
        ctx.fill(CGRect(x: 0, y: y, width: width, height: 1))
      }
      guard let image = ctx.makeImage() else { throw CocoaError(.fileReadUnknown) }
      return CaptureFrame(
        image: image, display: 0,
        screen: NSRect(x: 0, y: 0, width: width / 2, height: height / 2), windows: [])
    }
    package func copyScreen(
      wait: (() -> Bool) -> Void, send: (NSWindow, UInt16) -> Void
    ) throws {
      let frame = try autoreleasepool { try retinaFrame() }
      display(frame)
      guard let window = overlay else { throw CocoaError(.fileReadUnknown) }
      send(window, 3)
      send(window, 36)
      wait { self.overlay == nil }
    }
    package var recognitionError: String { recognition.error }
    package var recognizing: Bool { recognition.loading }
    package var recognized: String {
      get { recognition.text }
      set { recognition.text = newValue }
    }
    package var editorInput: String? { panel?.pasteboard.string(forType: .string) }

    package func verifyCapture(
      directory: URL, fixture: URL, check: (Bool, String) -> Void,
      wait: (() -> Bool) -> Void, reopen: () throws -> Feature,
      send: (NSWindow, UInt16, NSEvent.ModifierFlags) -> Void,
      snapshot: (String, NSView) throws -> Void
    ) throws {
      config.value.savePath = directory.path
      let source = canvas()
      func open() -> CaptureOverlay {
        display(source)
        overlay!.appearance = NSAppearance(named: .aqua)
        return overlay!
      }
      func key(_ window: NSWindow, _ code: UInt16, _ flags: NSEvent.ModifierFlags = []) {
        send(window, code, flags)
      }
      func mouse(
        _ view: CaptureOverlay, _ type: NSEvent.EventType, _ point: NSPoint,
        _ flags: NSEvent.ModifierFlags = []
      ) {
        let e = NSEvent.mouseEvent(
          with: type, location: view.root.convert(point, to: nil), modifierFlags: flags,
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.windowNumber,
          context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!
        view.sendEvent(e)
      }
      func drag(
        _ w: CaptureOverlay, _ a: NSPoint, _ b: NSPoint, _ flags: NSEvent.ModifierFlags = []
      ) {
        mouse(w, .leftMouseDown, a, flags)
        mouse(w, .leftMouseDragged, b, flags)
        mouse(w, .leftMouseUp, b, flags)
      }
      func button(_ bar: NSView, _ label: String) {
        let b = bar.subviews.compactMap { $0 as? Button }.first { $0.accessibilityLabel() == label }
        check(b != nil, "截屏工具栏 \(label)")
        b?.click?()
      }
      if ProcessInfo.processInfo.environment["VOIDNIX_SHOT_SURFACE"] == "1" {
        try autoreleasepool {
          let sheet = open()
          let x = (NSScreen.screens.map { $0.frame.minX }.min() ?? 0) - sheet.frame.width - 200
          sheet.setFrameOrigin(NSPoint(x: x, y: 0))
          guard NSScreen.screens.allSatisfy({ !$0.frame.intersects(sheet.frame) }) else {
            throw CocoaError(.fileReadUnknown)
          }
          sheet.ignoresMouseEvents = true
          sheet.orderFrontRegardless()
          sheet.displayIfNeeded()
          CATransaction.flush()
          check(sheet.isVisible && !sheet.isKeyWindow, "屏幕范围外提交合成截图，不抢键盘")
          if let display = NSScreen.main {
            var ticks = [CFTimeInterval]()
            sheet.sample = {
              ticks.append(CACurrentMediaTime())
              return NSPoint(x: 200 + ticks.count, y: 200)
            }
            sheet.trackPointer(on: display)
            wait { ticks.count >= 30 }
            let intervals = zip(ticks.dropFirst(), ticks).map { ($0 - $1) * 1000 }.sorted()
            print(
              String(
                format: "截屏刷新回调 实测 %d 帧 P50 %.2f ms P95 %.2f ms",
                ticks.count, intervals[intervals.count / 2], intervals[intervals.count * 95 / 100]))
            check(
              sheet.lensFrame?.origin == NSPoint(x: 60 + ticks.count, y: 220),
              "无 mouseMoved 时放大窗仍跟随刷新，取最后一点")
          }
          key(sheet, 53)
          check(sheet.acceptsMouseMovedEvents, "退出截屏取消指针采样")
          if Style.motion {
            check(
              sheet.root.layer?.animation(forKey: "exit")?.duration == Style.fast
                && sheet.ignoresMouseEvents, "退出立即穿透并淡出 150 ms")
          }
          let next = open()
          wait { !sheet.isVisible && sheet.contentView == nil }
          check(overlay === next, "退出动画只卸载旧面板")
          closeOverlay()
        }
      }
      let r = source.windows[0]
      let begin = NSPoint(x: r.minX, y: r.minY)
      let end = NSPoint(x: r.maxX, y: r.maxY)
      check(
        source.global(r) == NSRect(x: -874, y: 225, width: 770, height: 353), "副屏负坐标与 AppKit 翻转")
      check(source.color(NSPoint(x: 10, y: 22)) == "#FF3B30", "从原图读取颜色")
      let doubled = CaptureFrame(
        image: source.image, display: 1, screen: NSRect(x: 50, y: 80, width: 480, height: 300),
        windows: [])
      check(
        doubled.pixels(NSRect(x: 10, y: 14, width: 80, height: 60))
          == CGRect(x: 20, y: 28, width: 160, height: 120), "两倍图保持物理像素")
      autoreleasepool {
        let screen = open()
        // 同一路径分别回放悬停和拖选。测量 AppKit 提交成本，不把它当作显示器实际帧率。
        @MainActor func replay(_ type: NSEvent.EventType) {
          var samples = [Double]()
          for i in 0..<120 {
            let point = NSPoint(x: 200 + i * 3, y: 200 + i)
            let start = CACurrentMediaTime()
            mouse(screen, type, point)
            screen.root.displayIfNeeded()
            CATransaction.flush()
            samples.append((CACurrentMediaTime() - start) * 1000)
          }
          samples.sort()
          print(
            String(
              format: "截屏 %@ 120 帧提交 P50 %.3f ms P95 %.3f ms",
              type == .mouseMoved ? "悬停" : "拖选", samples[59], samples[113]))
        }
        replay(.mouseMoved)
        mouse(screen, .leftMouseDown, begin)
        replay(.leftMouseDragged)
        mouse(screen, .leftMouseDragged, end)
        mouse(screen, .leftMouseUp, end)
        check(screen.selection == r, "连续移动后落点准确")
        closeOverlay()
      }
      try autoreleasepool {
        let screen = open()
        mouse(screen, .mouseMoved, NSPoint(x: 200, y: 200))
        check(screen.lensFrame?.origin == NSPoint(x: 60, y: 220), "放大镜优先光标左下")
        let tips = screen.root.subviews.compactMap { $0 as? Canvas }.first {
          $0.subviews.contains { ($0 as? NSTextField)?.stringValue == "Esc" }
        }
        let labels = tips?.subviews.compactMap { $0 as? NSTextField } ?? []
        check(
          labels.count >= 6
            && labels.allSatisfy { label in
              !label.clipsCaption
            },
          "底栏给所有按键和说明预留文字内边距")
        check(
          (tips?.layer?.shadowPath != nil && tips?.layer?.masksToBounds == false),
          "提示栏有不被裁剪的阴影")
        if let tips { try snapshot("shot-tips", tips) }
        try snapshot("shot-hover", screen.root)
        mouse(screen, .leftMouseDown, NSPoint(x: 200, y: 200))
        mouse(screen, .leftMouseUp, NSPoint(x: 200, y: 200))
        check(screen.selection == r, "单击吸附窗口")
        check(
          screen.palette.bar.frame == NSRect(x: 86, y: 443, width: 477, height: 36),
          "未选择工具时不显示线宽，工具栏 477×36")
        check(
          screen.palette.bar.layer?.shadowPath != nil
            && screen.palette.bar.layer?.masksToBounds == false,
          "工具栏有不被裁剪的阴影")
        try snapshot("shot-region", screen.root)
        for (i, p) in r.grips.enumerated() {
          mouse(screen, .mouseMoved, p)
          check(
            screen.lensFrame.map {
              source.bounds.contains($0) && !$0.intersects(screen.palette.occupied)
                && !$0.contains(p)
            } == true, "放大窗避开工具栏和控制点 \(i)")
        }
        mouse(screen, .leftMouseDown, r.grips[6])
        mouse(screen, .leftMouseDragged, r.grips[6].offset(0, 12))
        check(
          screen.lensFrame.map { !$0.intersects(screen.palette.occupied) } == true,
          "拖动底边控制点时按当前工具栏位置避让")
        try snapshot("shot-resize", screen.root)
        mouse(screen, .leftMouseDragged, r.grips[6])
        mouse(screen, .leftMouseUp, r.grips[6])
        mouse(screen, .mouseMoved, r.grips[1])
        check(screen.lensFrame?.origin == r.grips[1].offset(-140, 20), "悬停选区边缘时放大镜对准控制点")
        try snapshot("shot-edge", screen.root)
        drag(screen, r.grips[3], NSPoint(x: 880, y: r.midY))
        check(screen.selection?.width == 24 && screen.selection?.minX == 856, "拖过对边后反向调整宽度")
        if let box = screen.selection { drag(screen, box.grips[4], r.grips[3]) }
        check(screen.selection == r, "反向拖动后还原原始边界")
        button(screen.palette.bar, localized("矩形", "Rectangle"))
        drag(screen, NSPoint(x: 115, y: 148), NSPoint(x: 552, y: 250))
        check(screen.marks.count == 1 && screen.selected == 0, "标注并选中")
        let marked = source.render(r, marks: screen.marks)!
        let sub = CaptureFrame(image: marked, display: 0, screen: r, windows: [])
        check(marked.width == 770 && sub.color(NSPoint(x: 29, y: 100)) == "#FF3B30", "合成标注与裁剪坐标一致")
        check(screen.palette.bar.frame.width == 573, "绘制矩形时展开线宽，工具栏宽 573")
        try snapshot("shot-mark", screen.root)
        if let mark = screen.marks.first {
          drag(screen, mark.handles[8], mark.handles[8].offset(-10, 10))
          check(screen.marks.first?.radius == 14, "沿对角线投影调整圆角")
          let rotated = mark.handles[9].rotated(0.37, around: mark.box.centerPoint)
          drag(screen, mark.handles[9], rotated, [.shift])
          check(abs((screen.marks.first?.rotation ?? 0) - .pi / 12) < 1e-6, "Shift 旋转吸附 15°")
        }
        key(screen, 53)
        check(screen.selected == nil && overlay != nil, "Esc 优先取消选中标注")
        key(screen, 6, [.command])
        check(screen.marks.isEmpty, "⌘Z 撤销")
        screen.choose(.arrow)
        drag(screen, NSPoint(x: 650, y: 230), NSPoint(x: 500, y: 202))
        screen.choose(.blur)
        drag(screen, NSPoint(x: 119, y: 260), NSPoint(x: 438, y: 324))
        check(screen.marks.count == 2 && source.render(r, marks: screen.marks) != nil, "箭头与三遍区域模糊")
        key(screen, 51)
        check(screen.marks.count == 1, "删除当前标注")
        screen.commit(.pin)
        guard let pin = pins.latest else { throw CocoaError(.fileReadUnknown) }
        check(overlay == nil && pin.frame.size == r.size, "钉图独立窗口继承尺寸")
        let initial = pin.frame
        for i in 0..<50 {
          pin.zoom(delta: 100)
          if i == 0 {
            check(
              abs(pin.frame.width - initial.width * exp(100.0 / 600)) < 2
                && abs(pin.frame.midX - initial.midX) < 1, "首个滚轮事件按指数放大原图")
          }
          pin.zoom(delta: -100)
        }
        check(
          abs(pin.frame.width - initial.width) < 1 && abs(pin.frame.height - initial.height) < 1
            && abs(pin.frame.midX - initial.midX) < 1 && abs(pin.frame.midY - initial.midY) < 1,
          "百次缩放尺寸与中心无累积漂移")
        key(pin, 53, .shift)
        check(pins.latest === pin && pin.hasImage, "带修饰键的 Esc 不关闭钉图")
        key(pin, 53)
        check(pins.latest == nil && !pin.hasImage, "Esc 立即释放钉图及原图")
        let tiny = NSRect(x: 94, y: 120, width: 24, height: 12)
        let small = pins.show(
          source.image.cropping(to: NSRect(x: 0, y: 0, width: 48, height: 24))!, at: tiny)
        check(
          small.centered && small.frame == NSRect(x: 84, y: 104, width: 44, height: 44),
          "小选区居中显示原图，保留 44 pt 操作区域")
        small.zoom(delta: -1200)
        check(small.frame.width == 44 && small.frame.height == 44, "缩小保留最小操作区域")
        small.close()
      }
      try autoreleasepool {
        let screen = open()
        key(screen, 15)
        check(screen.selection == r, "R 恢复上次选区")
        let reloaded = try reopen()
        check(reloaded.config.value.lastSelection == r, "从磁盘重建扩展，按本地坐标恢复上次实际使用的选区")
        screen.beginScroll()
        check(screen.scrolling, "切到滚动截屏")
        key(screen, 53)
        check(overlay == nil && !screen.ignoresMouseEvents, "滚动截屏退出恢复鼠标")
        let cancelled = open()
        key(cancelled, 3)
        key(cancelled, 53)
        check(config.value.lastSelection == r, "取消全屏不覆盖先前使用的选区")
        let other = open()
        drag(other, begin, end, [.shift])
        check(other.selection?.width == 353 && other.selection?.height == 353, "Shift 约束正方形")
        guard let board = panel?.pasteboard else { throw CocoaError(.fileReadUnknown) }
        key(other, 36)
        board.clearContents()
        board.setString("新复制", forType: .string)
        wait { !other.copying }
        check(overlay === other && editorInput == "新复制", "截图编码期间不覆盖后来复制的内容")
        key(other, 36)
        wait { self.overlay == nil }
        check(
          board.data(forType: .png) != nil && board.types?.contains(.voidnixSource) == true
            && NSImage(pasteboard: board)?.size == NSSize(width: 353, height: 353),
          "回车写入 PNG 与来源标记，按选区大小粘贴")
        let retina = CaptureFrame(
          image: source.image, display: 0, screen: NSRect(x: 0, y: 0, width: 480, height: 300),
          windows: [])
        display(retina)
        guard let high = overlay else { throw CocoaError(.fileReadUnknown) }
        key(high, 3)
        key(high, 36)
        wait { self.overlay == nil }
        guard let image = NSImage(pasteboard: board), let rep = image.representations.first else {
          throw CocoaError(.fileReadUnknown)
        }
        check(
          rep.pixelsWide == 960 && rep.pixelsHigh == 600 && image.size == retina.screen.size,
          "Retina 截图复制后保留原图像素与显示尺寸")
        let pending = open()
        key(pending, 3)
        key(pending, 36)
        let count = board.changeCount
        key(pending, 53)
        check(overlay == nil, "编码期间 Esc 可以直接退出")
        let bad = open()
        key(bad, 3)
        config.value.savePath = fixture.path
        bad.commit(.save)
        wait { !self.finishing }
        check(overlay === bad && config.value.lastSelection != source.bounds, "输出目录无效保留选区与恢复记录")
        check(board.changeCount == count, "取消截图不写入剪贴板或关闭下一次截屏")
        config.value.savePath = directory.path
        let full = open()
        key(full, 3)
        check(full.selection == source.bounds, "F 全屏")
        full.commit(.save)
        wait { !self.finishing }
        let saved = try FileManager.default.contentsOfDirectory(
          at: directory, includingPropertiesForKeys: nil
        ).filter { $0.pathExtension == "png" }
        check(saved.count == 1 && NSImage(contentsOf: saved[0]) != nil, "无覆盖保存实际 PNG")
        let early = open()
        drag(early, begin, end)
        early.commit(.save)
        let color = open()
        wait { !self.finishing }
        check(overlay === color, "旧保存的完成回调不关闭新截图")
        mouse(color, .mouseMoved, NSPoint(x: 5, y: 88))
        key(color, 8)
        check(self.editorInput == "#FF3B30" && overlay == nil, "C 复制取色色值")
      }
      try autoreleasepool {
        let page = open()
        drag(page, begin, end)
        page.choose(.text)
        let p = NSPoint(x: 236.1, y: 338.2)
        drag(page, p, p)
        guard let input = page.input else { throw CocoaError(.fileReadUnknown) }
        check(
          input.mark.a == NSPoint(x: 236, y: 338) && input.mark.box.width == 40, "文字起点取整，初始宽 40")
        check(page.palette.bar.frame.width == 615, "文字样式与字号工具栏宽 615")
        let sample = "轻量 Voidnix"
        input.field.insertText(sample, replacementRange: NSRange(location: 0, length: 0))
        print("文字框尺寸", input.mark.box)
        check(
          input.field.string == sample && input.mark.box.width > 90 && input.mark.box.height == 31,
          "中英混排文字框自适应")
        try snapshot("shot-text", page.root)
        page.pen.filled = true
        page.changedPen()
        try snapshot("shot-filled", page.root)
        let size = input.mark.box
        key(page, 36, [.command])
        check(
          page.marks.first?.box == size && page.selected == nil && page.input == nil,
          "⌘↩ 提交文字保持范围且不复制截图")
        try snapshot("shot-committed", page.root)
        let marked = source.render(r, marks: page.marks)!
        let sub = CaptureFrame(image: marked, display: 0, screen: r, windows: [])
        check(sub.color(NSPoint(x: 146, y: 271)) == "#FF3B30", "底色横向内边距写入截图")
        drag(page, p, p)
        guard let edit = page.input else { throw CocoaError(.fileReadUnknown) }
        check(edit.field.string == sample && edit.mark.box == size, "再次编辑保留底色与宽度")
        drag(page, edit.handle, edit.handle.offset(-55, 0))
        let adjusted = edit.mark.box
        check(adjusted.width == size.width - 55 && adjusted.height > size.height, "文字调宽实时折行")
        let edge = edit.frame.origin.offset(12, 1)
        drag(page, edge, edge.offset(51.4, -49.1))
        check(edit.mark.a == size.origin.offset(51, -49), "拖动虚线边框移动多行文字")
        page.pen.font = 30
        page.changedPen()
        check(edit.mark.box.width == adjusted.width, "手动宽度在调字号时保留")
        try snapshot("shot-wrapped", page.root)
        key(page, 53)
        check(page.marks.first?.box == size && overlay != nil, "编辑中 Esc 放弃修改并保留原标注")
        drag(page, p, p)
        page.input?.field.insertText(
          " 演示", replacementRange: NSRange(location: sample.utf16.count, length: 0))
        page.commit(.copy)
        wait { self.overlay == nil }
        check(
          page.marks.first?.text?.content.string == sample + " 演示" && overlay == nil,
          "导出前自动提交正在编辑的文字")
      }
      try autoreleasepool {
        @MainActor func prepare() throws -> CaptureOverlay {
          let screen = open()
          drag(screen, begin, end)
          screen.beginScroll()
          guard let scroll = screen.scroll else { throw CocoaError(.fileReadUnknown) }
          scroll.sample()
          wait { scroll.ready }
          return screen
        }
        let scroll = try prepare()
        try snapshot("shot-scroll", scroll.root)
        key(scroll, 36)
        wait { self.overlay == nil }
        guard let bytes = panel?.pasteboard.data(forType: .png),
          let image = CGImageSourceCreateWithData(bytes as CFData, nil),
          let info = CGImageSourceCopyPropertiesAtIndex(image, 0, nil) as? [CFString: Any]
        else {
          throw CocoaError(.fileReadUnknown)
        }
        check(
          info[kCGImagePropertyPixelWidth] as? Int == 960
            && info[kCGImagePropertyPixelHeight] as? Int == 1600
            && abs((info[kCGImagePropertyDPIWidth] as? Double ?? 0) - 144) < 0.1,
          "480 pt 选区复制 960×1600 原像素 PNG 并保留 Retina 倍率")
        let retry = try prepare()
        config.value.savePath = fixture.path
        retry.commit(.save)
        wait { retry.scroll?.exporting == false && !self.finishing }
        check(overlay === retry, "滚动截图导出失败后仍可重试")
        let samples = try directory.appendingPathComponent("长截图").privateDirectory()
        config.value.savePath = samples.path
        retry.commit(.save)
        wait { self.overlay == nil && !self.finishing }
        let files = try FileManager.default.contentsOfDirectory(
          at: samples, includingPropertiesForKeys: nil)
        let saved = try files.first.map { try Data(contentsOf: $0) }
        check(files.count == 1 && saved == bytes, "重试保存与剪贴板 PNG 逐字节一致")
        config.value.savePath = directory.path
      }
      if let raw = ProcessInfo.processInfo.environment["VOIDNIX_SHOT_ROUNDS"], let count = Int(raw),
        count > 0
      {
        weak var lastOverlay: CaptureOverlay?
        weak var lastEditor: AnnotationEditor?
        for n in 1...count {
          autoreleasepool {
            let window = open()
            lastOverlay = window
            drag(window, begin, end)
            window.choose(.text)
            let center = r.centerPoint
            drag(window, center, center)
            lastEditor = window.input
            window.input?.field.insertText(
              "第 \(n) 张 · 中文 / Voidnix", replacementRange: NSRange(location: 0, length: 0))
            window.pen.filled = true
            window.changedPen()
            key(window, 36, [.command])
            window.choose(.blur)
            drag(window, begin.offset(15, 22), begin.offset(370, 115))
            window.commit(.pin)
            if let pin = pins.latest {
              pin.zoom(delta: 30)
              pin.close()
            }
          }
          if n == 1 || n % 10 == 0 || n == count {
            wait { lastOverlay == nil && lastEditor == nil }
            check(pins.latest == nil && overlay == nil, "第 \(n) 轮截图、文字编辑和钉图均释放")
            if let panel { try snapshot("shot-heavy-\(n)", panel.contentView!) }
          }
        }
      }
      let menu = open()
      drag(menu, begin, end)
      check(menu.selection == r, "从左上到右下拖选")
      button(menu.palette.bar, localized("录屏", "Record"))
      try snapshot("shot-record", menu.root)
      button(menu.palette.popup, localized("录制系统声音", "Record System Audio"))
      button(menu.palette.popup, localized("录制帧率", "Recording Frame Rate"))
      check(!config.value.recordSystemAudio && config.value.recordFps == 60, "录屏设置即时写入")
      recorder.sample = { url in try FileManager.default.copyItem(at: fixture, to: url) }
      recorder.delay = .milliseconds(250)
      button(menu.palette.popup, localized("开始录屏", "Start Recording"))
      check(recorder.phase == .countdown(3), "开始倒计时")
      try snapshot("shot-countdown", menu.root)
      key(menu, 36)
      check(overlay === menu, "倒计时吞掉回车")
      key(menu, 53)
      wait { !self.busy }
      check(overlay == nil && !busy, "Esc 在倒计时阶段取消")
      let unplugged = open()
      key(unplugged, 3)
      unplugged.record()
      unplugged.displayChanged()
      wait { !self.busy }
      check(overlay == nil && !busy, "倒计时原屏幕失效后取消录屏")
      let disconnected = open()
      key(disconnected, 3)
      disconnected.beginScroll()
      disconnected.ignoresMouseEvents = true
      disconnected.displayChanged()
      check(
        overlay == nil && !disconnected.scrolling && !disconnected.ignoresMouseEvents,
        "显示器变更时停止滚动取帧并恢复鼠标")
      recorder.delay = .milliseconds(10)
      let cancel = open()
      key(cancel, 3)
      recorder.sample = { url in
        try FileManager.default.copyItem(at: fixture, to: url)
        try await Task.sleep(for: .milliseconds(80))
      }
      cancel.record()
      wait { self.recorder.phase == .starting }
      invoke()
      check(recorder.phase == .cancelling && overlay == nil, "启动在途再次唤起只请求取消")
      wait { !self.busy }
      let files = try FileManager.default.contentsOfDirectory(atPath: directory.path)
      check(!files.contains { $0.hasPrefix(".voidnix-native-") }, "在途取消清理本次半成品")
      var collision: URL?
      recorder.sample = { url in
        collision = url
        try Data("保留".utf8).write(to: url, options: .withoutOverwriting)
        throw CocoaError(.fileWriteFileExists)
      }
      let retry = open()
      key(retry, 3)
      retry.record()
      wait { !self.busy }
      check(overlay === retry && !retry.palette.bar.isHidden, "启动失败保留选区并恢复工具栏")
      let occupied = try collision.map { try Data(contentsOf: $0) }
      check(occupied == Data("保留".utf8), "录屏启动失败不删除同名文件")
      if let collision { try FileManager.default.removeItem(at: collision) }
      recorder.sample = { url in try FileManager.default.copyItem(at: fixture, to: url) }
      retry.record()
      wait { self.recorder.phase == .recording }
      check(overlay == nil && recordingSince != nil, "启动成功释放截屏层")
      let item = tool.menu?.build().first as? MenuAction
      check(item?.dynamicTitle?().contains(":") == true, "菜单栏显示录屏时长")
      if let item, let action = item.action {
        check(NSApp.sendAction(action, to: item.target, from: item), "菜单栏停止录屏")
      }
      check(
        recorder.phase == .stopping && tool.menu?.build().first?.isEnabled == false, "收尾中禁用菜单停止操作")
      invoke()
      check(recorder.phase == .stopping, "重复停止只触发一次收尾")
      var waiting = false
      var stopped = false
      Task {
        waiting = true
        await recorder.waitUntilIdle()
        stopped = true
      }
      wait { waiting }
      check(!stopped, "录屏回调抵达前不提前结束等待")
      recorder.completed(.init(success: false, duration: 3003, detail: "模拟非空文件异常收尾"))
      recorder.completed(.init(success: true, duration: 3003, detail: ""))
      wait { stopped }
      let outputs = try FileManager.default.contentsOfDirectory(atPath: directory.path).filter {
        $0.hasPrefix("recording_")
      }
      check(!busy && outputs.count == 1, "异常收尾保留非空视频，重复回调幂等")
    }

    package func verifyTextMask(
      check: (Bool, String) -> Void, settle: (Double) -> Void, wait: (() -> Bool) -> Void
    ) {
      let frame = canvas()
      display(frame)
      guard let window = overlay else {
        check(false, "打开遮罩验证")
        return
      }
      func drag(_ a: NSPoint, _ b: NSPoint) {
        for (kind, p) in [
          (NSEvent.EventType.leftMouseDown, a), (.leftMouseDragged, b), (.leftMouseUp, b),
        ] {
          window.sendEvent(
            NSEvent.mouseEvent(
              with: kind, location: window.root.convert(p, to: nil),
              modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
              windowNumber: window.windowNumber,
              context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!)
        }
      }
      drag(NSPoint(x: 86, y: 82), NSPoint(x: 856, y: 435))
      window.choose(.blur)
      window.pen.textOnly = true
      drag(NSPoint(x: 115, y: 138), NSPoint(x: 676, y: 246))
      window.commit(.copy)
      check(overlay === window, "检测在途暂缓复制")
      drag(NSPoint(x: 335, y: 180), NSPoint(x: 341, y: 277))
      let until = ProcessInfo.processInfo.systemUptime + 65
      while frame.textLines == nil && ProcessInfo.processInfo.systemUptime < until { settle(0.02) }
      check((frame.textLines?.count ?? 0) >= 2, "全图检测两行文本")
      check(window.marks.count == 1 && window.marks[0].box.minY > 220, "检测期间移动文字遮罩")
      drag(NSPoint(x: 699, y: 367), NSPoint(x: 825, y: 407))
      window.commit(.copy)
      check(overlay === window, "空遮罩阻止误导出")
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [.command], timestamp: 0,
        windowNumber: window.windowNumber, context: nil, characters: "z",
        charactersIgnoringModifiers: "z",
        isARepeat: false, keyCode: 6)!
      window.sendEvent(event)
      window.commit(.copy)
      wait { self.overlay == nil }
      check(
        overlay == nil && panel?.pasteboard.canReadObject(forClasses: [NSImage.self]) == true,
        "撤销后沿用有效遮罩完成导出")
    }
    package func startOCR() {
      let frame = canvas()
      display(frame)
      if let image = frame.render(frame.windows[0], marks: []) {
        deliver(image, as: .ocr, at: frame.windows[0])
      }
    }
  }
#endif
