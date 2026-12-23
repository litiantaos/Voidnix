#if VERIFY
  import AppKit
  import ExtNotes
  import Launcher

  extension Verification {
    func verifyNoteMotion() throws {
      // 只采集当前应用的内容图层，不截取桌面。录入和删除直接交给 NSTextInputClient。
      panel.present("notes")
      defer { panel.dismiss() }
      settle(0.18)
      if mode == "test-motion" {
        check(
          ReplaySurface.enabled && panel.isVisible && !panel.isKeyWindow && !NSApp.isActive
            && panel.ignoresMouseEvents, "动效窗口在屏幕外，不接管焦点")
      }
      guard let tv = panel.firstResponder as? NSTextView, let scroll = tv.enclosingScrollView,
        let root = scroll.layer,
        let host = root.sublayers?.first(where: { $0.zPosition == 1 })
      else {
        check(false, "记事本输入焦点")
        return
      }
      func layers(_ z: CGFloat) -> [CALayer] {
        host.sublayers?.filter { $0.zPosition == z } ?? []
      }
      func put(_ s: String, _ range: NSRange? = nil) {
        tv.insertText(s, replacementRange: range ?? tv.selectedRange())
      }
      func capture(_ name: String, crop: NSRect? = nil) throws {
        try autoreleasepool {
          let region = crop ?? view.bounds
          let w = Int(region.width * 2)
          let h = Int(region.height * 2)
          guard
            let ctx = CGContext(
              data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
              space: CGColorSpaceCreateDeviceRGB(),
              bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue), let root = view.layer
          else { throw CocoaError(.fileWriteUnknown) }
          ctx.translateBy(x: 0, y: CGFloat(h))
          ctx.scaleBy(x: 2, y: -2)
          ctx.translateBy(x: -region.minX, y: -region.minY)
          (root.presentation() ?? root).render(in: ctx)
          guard let cg = ctx.makeImage(),
            let data = NSBitmapImageRep(cgImage: cg).representation(using: .png, properties: [:])
          else { throw CocoaError(.fileWriteUnknown) }
          try data.write(to: output.appendingPathComponent(name + ".png"))
        }
      }
      let enabled = Style.motion
      check(layers(4).count == 1, "空笔记光标")
      let placeholder = descendants(view).compactMap { $0 as? NSTextField }.first {
        $0.stringValue == localized("随手记点什么…", "Jot something down…")
      }
      check(placeholder?.isHiddenOrHasHiddenAncestor == false, "空笔记显示提示")
      tv.setMarkedText(
        "p", selectedRange: NSRange(location: 1, length: 0),
        replacementRange: NSRange(location: NSNotFound, length: 0))
      check(placeholder?.isHidden == true && tv.hasMarkedText(), "输入法开始组字立即隐藏提示")
      tv.insertText("", replacementRange: tv.markedRange())
      check(placeholder?.isHidden == false && tv.string.isEmpty, "撤回组字恢复提示")
      settle(0.2)
      if mode == "test-motion" && enabled {
        for mode in ["单字", "连打", "拼音"] {
          if mode == "拼音" {
            tv.setMarkedText(
              "mo", selectedRange: NSRange(location: 2, length: 0),
              replacementRange: NSRange(location: NSNotFound, length: 0))
            settle(0.06)
            tv.insertText("墨", replacementRange: tv.markedRange())
          } else {
            put("墨")
          }
          guard let rect = layers(2).first?.sublayers?.last?.frame else {
            check(false, "缺少弹入字形")
            return
          }
          check(scroll.contentView.layer?.mask is CAShapeLayer, "动画仅遮住可见区的字形")
          let w = Int(rect.width * 2)
          let h = Int(rect.height * 2)
          let ctx = CGContext(
            data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
          ctx.translateBy(x: 0, y: CGFloat(h))
          ctx.scaleBy(x: 2, y: -2)
          ctx.translateBy(x: -rect.minX, y: -rect.minY)
          // 读合成后的局部透明度，不主动触发 TextKit 重绘，也不抓取桌面。
          let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
          var ink = [Int]()
          if mode == "连打" {
            settle(0.07)
            put("记")
            settle(0.03)
          } else {
            settle(0.1)
          }
          let until = now() + 300
          while now() < until {
            ctx.clear(rect)
            (root.presentation() ?? root).render(in: ctx)
            ink.append(
              stride(from: 3, to: w * h * 4, by: 4).reduce(0) { $0 + Int(pixels[$1]) } / 255)
            settle(0.004)
          }
          guard let last = ink.last, let low = ink.min() else {
            check(false, "逐帧采样超时")
            return
          }
          print(mode, "交接采样帧数、最低和最终覆盖量", ink.count, low, last)
          check(last > 0 && low * 4 > last * 3, mode + "字形回到原文时逐帧可见")
          check(scroll.contentView.layer?.mask == nil && layers(2).isEmpty, "退场同时释放遮罩和字形")
          put("", NSRange(location: 0, length: tv.string.utf16.count))
          settle(0.35)
        }
      }
      put("原生的记事本\n换行与后缀排版")
      CATransaction.flush()
      check(placeholder?.isHidden == true, "首字进入时已隐藏提示")
      check(!enabled || layers(2).first?.sublayers?.count == 13, "换行不生成独立字形")
      let started = now()
      var ticks = [Int]()
      var stagger = false
      var rebound = false
      for i in 0...20 {
        let left = (started + Double(i * 20) - now()) / 1000
        if left > 0 { settle(left) }
        ticks.append(Int(now() - started))
        if enabled, let letters = layers(2).first?.sublayers,
          let first = letters.first?.presentation()?.transform.m11,
          let last = letters.last?.presentation()?.transform.m11
        {
          stagger = stagger || (first > 0.5 && last < 0.25)
          rebound = rebound || first > 1.03
        }
        try capture("native-\(i)", crop: NSRect(x: 0, y: 76, width: 242, height: 92))
      }
      print("逐帧采样时间 ms", ticks)
      check(!enabled || stagger, "首字已放大时末字仍保持起始大小")
      check(!enabled || rebound, "实测先放大过冲再回到正文尺寸")
      settle(0.08)
      try capture("motion-still")
      check(layers(2).isEmpty && layers(3).isEmpty, "进场和光标拖尾已释放")
      check(layers(4).count == 1, "单光标")
      tv.setSelectedRange(NSRange(location: 2, length: 0))
      settle(0.18)
      put("高性能")
      check(!enabled || (layers(2).first?.sublayers?.count ?? 0) >= 4, "批量弹入和同一行后缀移动")
      settle(0.065)
      try capture("motion-insert")
      tv.deleteBackward(nil)
      settle(0.05)
      try capture("motion-delete")
      put("\n")
      check(
        !enabled
          || layers(2).contains {
            $0.sublayers?.contains { $0.sublayers?.isEmpty == false } == true
          },
        "下方完整行整体移动")
      settle(0.06)
      try capture("motion-line")
      settle(0.38)
      let replace = NSRange(location: NSNotFound, length: 0)
      tv.setMarkedText(
        "shu", selectedRange: NSRange(location: 3, length: 0), replacementRange: replace)
      check(tv.hasMarkedText(), "记事本输入法预编辑")
      tv.insertText("输入", replacementRange: replace)
      check(!tv.hasMarkedText() && tv.string.contains("输入"), "记事本提交中文")
      check(!enabled || !layers(2).isEmpty, "中文提交逐字进场")
      settle(0.43)
      check(layers(2).isEmpty, "连续替换无残留")
      put(
        String(repeating: "文字", count: 1100), NSRange(location: 0, length: tv.string.utf16.count))
      check(layers(2).isEmpty, "大批粘贴不创建逐字图层")
      settle(0.2)
      if enabled {
        tv.scrollToEndOfDocument(nil)
        settle(0.08)
        put("滚")
        let clip = scroll.contentView
        let y = clip.bounds.minY
        clip.scroll(to: NSPoint(x: 0, y: max(0, y - 48)))
        scroll.reflectScrolledClipView(clip)
        settle(0.02)
        check(
          y > 48 && clip.bounds.minY != y && clip.layer?.mask?.bounds == clip.bounds
            && host.bounds == clip.bounds, "长文滚动时遮罩、动画和正文使用同一视口")
        tv.scrollToEndOfDocument(nil)
        settle(0.3)
      }
      print("连击前内存", memory())
      var durations = [Double]()
      var peak = 0
      for i in 0..<180 {
        autoreleasepool {
          let t = now()
          if i % 3 == 2 { tv.deleteBackward(nil) } else { put("字") }
          durations.append(now() - t)
          peak = max(peak, layers(2).count)
          settle(0.009)
          if i % 60 == 59 { print("连击", i + 1, "内存", memory()) }
        }
      }
      settle(0.5)
      report("长文连续插入和删除", durations)
      print("同时在场的动画批次上限", peak, "结束后", layers(2).count, "内存", memory())
      check(layers(2).isEmpty && layers(3).isEmpty, "连击后回收动效图层")
      tv.setSelectedRange(NSRange(location: 0, length: tv.string.utf16.count))
      put("")
      put(String(repeating: "a", count: 49))
      check(layers(2).isEmpty, "超过 48 个新字跳过逐字弹入")
      put("a\u{301}中文")
      check(!enabled || layers(2).first?.sublayers?.count == 3, "组合字符整体弹入")
      panel.dismiss()
      check(
        layers(2).isEmpty && layers(4).isEmpty && scroll.contentView.layer?.mask == nil,
        "隐藏立即停掉动画和光标，清除遮罩")
      settle(2)
      print("记事本隐藏 2 秒后内存", memory())
      panel.present("notes")
      settle(0.10)
      check(layers(4).count == 1 && panel.firstResponder === tv, "再次唤起恢复编辑焦点与光标")
      guard let page = panel.activePage as? NotesPage else {
        check(false, "实窗预览")
        return
      }
      let sample = String(
        repeating: "# 标题\n\n- 第一项\n- 第二项\n\n> 引用\n\n```swift\nlet panel = NSPanel()\n```\n\n",
        count: 60)
      put(sample, NSRange(location: 0, length: tv.string.utf16.count))
      tv.setSelectedRange(NSRange(location: 4, length: 0))
      settle(0.12)
      var durationsPreview = [Double]()
      for i in 1...12 {
        autoreleasepool {
          let t = now()
          page.togglePreview()
          guard let preview = page.editor as? MarkdownView else {
            check(false, "预览焦点")
            return
          }
          wait { preview.ready }
          view.layoutSubtreeIfNeeded()
          view.displayIfNeeded()
          CATransaction.flush()
          durationsPreview.append(now() - t)
          preview.scrollToEndOfDocument(nil)
          settle(0.03)
          if i == 1 {
            let offset = preview.visibleRect.minY
            panel.dismiss()
            check(preview.string.isEmpty, "隐藏时释放预览内容")
            panel.present("notes")
            wait { preview.ready }
            settle(0.08)
            check(offset > 0 && abs(preview.visibleRect.minY - offset) < 2, "重开预览恢复长文滚动位置")
          }
          page.togglePreview()
          settle(0.03)
          if i.isMultiple(of: 4) { print("长文切换", i, "次后内存", memory()) }
        }
      }
      print("实窗 Markdown 字节数", sample.utf8.count)
      print("首次切换预览 ms", durationsPreview[0])
      report("后续长文预览到实窗图层提交", Array(durationsPreview.dropFirst()))
      check(tv.selectedRange().location == 4 && page.editor === tv, "反复切换后编辑选区不变")
      put("新内容", NSRange(location: 0, length: 0))
      page.togglePreview()
      let updated = page.editor as! MarkdownView
      wait { updated.ready }
      check(updated.string.hasPrefix("新内容"), "编辑后不复用旧的 Markdown 排版")
      page.togglePreview()
      check(updated.string.isEmpty, "返回编辑卸下预览正文")
      panel.dismiss()
      settle(3)
      print("反复切换后隐藏 3 秒内存", memory())
    }
  }
#endif
