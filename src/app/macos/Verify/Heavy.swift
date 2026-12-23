#if VERIFY
  import AppKit
  import Bindings
  import ExtClipboard
  import ExtNotes
  import Launcher

  extension Verification {
    func verifyPinWheels() {
      let size = NSSize(width: 240, height: 120)
      guard
        let card = view.bitmap(
          size, scale: 2,
          draw: {
            Style.accent.setFill()
            NSRect(origin: .zero, size: size).fill()
          })
      else {
        check(false, "钉图测试卡")
        return
      }
      let owner = ImagePins()
      weak var held: ImagePin?
      autoreleasepool {
        let pin = owner.show(card, at: NSRect(origin: .zero, size: size))
        held = pin
        let start = pin.frame
        @MainActor func scroll(_ unit: CGScrollEventUnit, _ delta: Int32) {
          guard
            let source = CGEvent(
              scrollWheelEvent2Source: nil, units: unit, wheelCount: 1,
              wheel1: delta, wheel2: 0, wheel3: 0),
            let event = NSEvent(cgEvent: source)
          else {
            check(false, "构造本地滚轮事件")
            return
          }
          pin.sendEvent(event)
        }
        scroll(.line, 3)
        wait { pin.frame.width > start.width }
        check(abs(pin.frame.width - start.width * exp(120.0 / 600)) < 1, "普通鼠标滚动三行等于 120 点")
        scroll(.pixel, -120)
        wait { abs(pin.frame.width - start.width) < 1 }
        check(abs(pin.frame.width - start.width) < 1, "触控板反向 120 点恢复原尺寸")
        pin.wheel(delta: 2100)
        pin.wheel(delta: -2100)
        pin.wheel(delta: 0.5)
        check(pin.zooming && pin.frame == start, "同帧反向滚动先合并再缩放")
        settle(0.06)
        check(pin.frame == start, "不足一单位的滚动保留到下一帧")
        pin.wheel(delta: 99.5)
        wait { pin.frame.width > start.width }
        check(
          abs(pin.frame.width - start.width * exp(100.0 / 600)) < 1
            && abs(pin.frame.midX - start.midX) < 1, "刷新帧提交完整滚动量并锚定中心")
        pin.wheel(delta: -100)
        let stop = now()
        wait { abs(pin.frame.width - start.width) < 1 }
        check(pin.zooming, "滚动停止后暂缓恢复控件")
        wait { !pin.zooming }
        check(now() - stop >= 215 && abs(pin.frame.midY - start.midY) < 1, "220 ms 后释放刷新链接并恢复控件")
        pin.wheel(delta: 200)
        key(53, in: pin)
        check(!pin.zooming && owner.latest == nil && !pin.hasImage, "关闭时取消未提交的缩放并清空图片")
      }
      settle(0.05)
      check(held == nil && !NSApp.isActive, "显示链接及定时器不保留钉窗")
    }
    /// 合成图在另一个进程生成，不把生成测试数据时的内存计入测量。
    func verifyHeavy() throws {
      let env = ProcessInfo.processInfo.environment
      let rounds = Int(env["VOIDNIX_HEAVY_ROUNDS"] ?? "") ?? 5
      let warm = Int(env["VOIDNIX_MIX_ROUNDS"] ?? "") ?? 5
      let delay = Double(env["VOIDNIX_PREVIEW_REST"] ?? "") ?? 0.025
      let pause = Int(env["VOIDNIX_IDLE_SECONDS"] ?? "") ?? 60
      precondition(
        (NSApp.activationPolicy() == .prohibited || ReplaySurface.enabled) && rounds > 0
          && warm >= 0 && pause >= 0)
      if env["VOIDNIX_SKIP_INDEX"] != "1" {
        let docs = try tmp.appendingPathComponent("files").privateDirectory()
        try Data("本地文档".utf8).write(to: docs.appendingPathComponent("设计文档.md"))
        try prepareIndex(docs)
      }
      if warm > 0 { try cycle(warm) }
      let source = output.appendingPathComponent("heavy.png")
      let image = tmp.appendingPathComponent("extensions/clipboard/images/\(UUID().uuidString).png")
      try FileManager.default.copyItem(at: source, to: image)
      let fileSize = try image.resourceValues(forKeys: [.fileSizeKey]).fileSize!
      let clip = Clip(
        id: 0, kind: "image", content: image.path, source: "Voidnix", time: 0, favorite: false,
        size: Int64(fileSize), width: 3840, height: 2160)
      let inserted = try work.clips.insert(clip: clip)
      check(inserted && fileSize > 10_000_000, "4K 图片直接写入临时历史，文件 \(fileSize) 字节")
      var cold = [Double]()
      var hot = [Double]()
      var pins = [Double]()
      var stalls = [Double]()
      var trends = [Double]()
      for i in 1...rounds {
        weak var previous: AnyObject?
        autoreleasepool {
          panel.present("notes")
          previous = panel.activePage as? NotesPage
          exerciseNote(i, &cold, &hot)
          panel.present("clipboard")
          wait { (panel.activePage as? HistoryPage)?.loading == false }
        }
        settle(0.05)
        check(previous == nil, "第 \(i) 轮已释放记事本")
        weak var lastPin: ImagePin?
        weak var preview: NSView?
        autoreleasepool {
          previous = panel.activePage as? HistoryPage
          guard let page = panel.activePage as? HistoryPage else {
            check(false, "剪贴板已挂载")
            return
          }
          check(page.rowHeights.first == 172, "图片行高度 172 pt")
          key(36, .command)
          key(36)
          wait { panel.modal }
          settle()
          markHeavy("整图预览")
          preview = view.subviews.last
          if let scroll = preview?.subviews.first as? NSScrollView,
            let photo = scroll.documentView?.layer?.sublayers?.first
          {
            check(
              abs(photo.frame.width - scroll.contentSize.width) < 0.5
                && abs(photo.frame.midY - scroll.contentView.bounds.midY) < 0.5
                && scroll.documentView?.bounds.height == scroll.contentSize.height,
              "横图等比满宽，垂直居中且无需滚动")
          } else {
            check(false, "缺少横图预览")
          }
          key(53)
          check(!panel.modal, "关闭整图预览")
        }
        autoreleasepool { settle(delay) }
        markHeavy("钉图前")
        let start = now()
        autoreleasepool {
          key(36, .command)
          key(125)
          key(36)
        }
        var tick = start
        var gap = 0.0
        wait {
          let t = now()
          gap = max(gap, t - tick)
          tick = t
          return work.clipboard.latestPin != nil
        }
        CATransaction.flush()
        let submitted = now()
        stalls.append(max(gap, submitted - tick))
        pins.append(submitted - start)
        markHeavy("钉图已加载")
        autoreleasepool {
          guard let pin = work.clipboard.latestPin else { return }
          lastPin = pin
          pin.contentView?.layoutSubtreeIfNeeded()
          let frame = pin.frame
          let original = pin.bitmap.map(ObjectIdentifier.init)
          check(
            pin.bitmap?.width == 3840 && pin.bitmap?.height == 2160,
            "钉窗图层使用 3840 × 2160 原图")
          for _ in 0..<4 {
            if ReplaySurface.enabled {
              pin.wheel(delta: 85)
              wait { pin.frame.width > frame.width }
              pin.wheel(delta: -85)
              wait { abs(pin.frame.width - frame.width) < 1 }
            } else {
              pin.zoom(delta: 85)
              pin.zoom(delta: -85)
            }
          }
          check(
            original != nil && original == pin.bitmap.map(ObjectIdentifier.init)
              && pin.isVisible == ReplaySurface.enabled && !pin.isKeyWindow
              && abs(frame.midX - pin.frame.midX) < 1
              && abs(frame.midY - pin.frame.midY) < 1, "离屏钉窗缩放时保留原图和中心")
          settle()
          markHeavy("4K 钉窗")
          key(53, in: pin)
          check(!pin.hasImage && work.clipboard.latestPin == nil, "关闭即释放图层内容")
          panel.present()
          wait { panel.ready }
          panel.dismiss()
          CATransaction.flush()
        }
        settle(0.35)
        check(previous == nil && lastPin == nil && preview == nil, "第 \(i) 轮已释放历史和钉窗")
        markHeavy("第 \(i) 轮关窗 350 ms")
        settle(1.25)
        trends.append(memory())
        markHeavy("第 \(i) 轮关窗 1.6 s")
      }
      try verifyLargeCopy(source)
      report("长文首次预览", cold)
      report("相同内容再次预览", hot)
      report("4K 原图读取到离屏钉窗", pins)
      report("4K 钉窗提交前主循环最长间隔", stalls)
      print(String(format: "关窗 1.6 s 中位数 %.2f MiB", trends.sorted()[trends.count / 2]))
      sampleIdle(seconds: pause)
      check(!panel.isVisible && !panel.isKeyWindow && !NSApp.isActive, "全程未前置主窗")
    }

    private func verifyLargeCopy(_ source: URL) throws {
      try autoreleasepool {
        board.clearContents()
        panel.present("clipboard")
        wait { (panel.activePage as? HistoryPage)?.loading == false }
        let start = now()
        key(36)
        wait { !panel.isVisible && board.types?.contains(.png) == true }
        print(String(format: "4K 历史回贴 %.2f ms", now() - start))
        let bytes = try Data(contentsOf: source, options: .alwaysMapped)
        check(board.data(forType: .png) == bytes, "4K 回贴与历史原图逐字节一致")
        board.clearContents()
      }
      settle(0.4)
      markHeavy("4K 历史回贴")
      work.clipboard.monitor(true)
      try autoreleasepool {
        let start = now()
        try work.installed.screenshot!.copyScreen(wait: wait) { key($1, in: $0) }
        print(String(format: "4K 合成屏构造到复制 %.2f ms", now() - start))
        work.clipboard.sample()
        waitForFinish(work.clipboard.finish())
        let images = try work.clips.list(query: "", kind: "image", favorites: false, english: false)
        guard let first = images.first, images.count == 2 else {
          check(false, "4K 截图进入历史")
          return
        }
        let file = try Data(contentsOf: URL(fileURLWithPath: first.content), options: .alwaysMapped)
        check(
          first.width == 3840 && first.height == 2160 && first.source == "Voidnix"
            && file == board.data(forType: .png)
            && NSImage(pasteboard: board)?.size == NSSize(width: 1920, height: 1080),
          "4K 截图完整进入历史，Retina 尺寸和来源正确")
        board.clearContents()
      }
      settle(0.4)
      markHeavy("4K 截图复制")
    }

    private func exerciseNote(_ round: Int, _ cold: inout [Double], _ hot: inout [Double]) {
      guard let note = panel.activePage as? NotesPage else {
        check(false, "记事本已挂载")
        return
      }
      if note.editor is MarkdownView { note.togglePreview() }
      guard let text = note.editor as? NSTextView else {
        check(false, "记事本编辑器")
        return
      }
      let example =
        "# 任务 \(round)\n\n**Markdown** 与 [链接](https://example.org)\n\n- [x] 正文和 `code`\n- [ ] 清单\n\n> 说明和 `value`\n\n|名称|描述|\n|---|---|\n|Foo|BAR|\n|数值|**1024**|\n\n"
      let raw =
        String(repeating: example, count: 14) + "```swift\n"
        + (0..<45).map { "let value\($0) = " + String(repeating: "x", count: 100) }.joined(
          separator: "\n") + "\n```\n\n结束"
      text.insertText(raw, replacementRange: NSRange(location: 0, length: text.string.utf16.count))
      check(text.string == raw, "长文替换后完整保留原文")
      text.setSelectedRange(NSRange(location: 3, length: 0))
      for _ in 0..<90 {
        text.insertText("字", replacementRange: NSRange(location: NSNotFound, length: 0))
        text.deleteBackward(nil)
      }
      check(
        text.string == raw && text.selectedRange() == NSRange(location: 3, length: 0),
        "编辑后内容与选区保持一致")
      for j in 0..<12 {
        autoreleasepool {
          let t = now()
          note.togglePreview()
          guard let md = note.editor as? MarkdownView else {
            check(false, "预览挂载")
            return
          }
          wait { md.ready }
          if j == 0 { cold.append(now() - t) } else { hot.append(now() - t) }
          md.scrollToBeginningOfDocument(nil)
          settle(0.003)
          if j == 0 || j == 11 {
            md.scrollToEndOfDocument(nil)
            settle(0.012)
            check(md.string.contains("结束") && md.string.contains("Foo"), "表格、长代码与末段可达")
            if j == 0 { markHeavy("长文末屏") }
          }
          note.togglePreview()
          CATransaction.flush()
        }
      }
    }

    private func markHeavy(_ label: String) {
      print(
        String(
          format: "%@ %.2f MiB，峰值 %.2f MiB，%@", label, memory(), peakMemory(), residentBreakdown()))
    }
  }
#endif
