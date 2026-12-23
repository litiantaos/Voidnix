#if VERIFY
  import AppKit
  import Launcher

  extension Verification {
    private func verifyMenuSelection() {
      for tool in ["clipboard", "translate", "settings"] {
        panel.open(tool, screen: tool == "settings" ? nil : Screen.settingsID, remember: false)
        settle(0.3)
        guard
          let rows = descendants(view).compactMap({ $0 as? SettingsView }).first(where: {
            !$0.isHiddenOrHasHiddenAncestor
          }),
          let focus = rows.documentView?.subviews.first(where: { $0 is ListSelection })
        else {
          check(false, "\(tool) 缺少设置列表")
          return
        }
        key(125)
        settle(0.2)
        let selected = rows.selection
        let frame = panel.rowSelection(rows)
        key(36)
        check(panel.modal, "\(tool) 打开第二行下拉菜单")
        key(125)
        settle(0.22)
        let choice = panel.dropdownSelection
        key(36)
        var stable = true
        for _ in 0..<16 {
          settle(0.016)
          guard rows.window === panel, rows.selection == selected,
            !focus.isHiddenOrHasHiddenAncestor,
            panel.rowSelection(rows) == frame, let layer = focus.layer?.presentation(),
            let root = view.layer?.presentation(), let frame,
            abs(layer.convert(layer.bounds, to: root).minY - frame.minY) < 0.5, layer.opacity == 1,
            (layer.backgroundColor?.alpha ?? 0) > 0
          else {
            stable = false
            break
          }
        }
        check(stable && !panel.modal, "\(tool) 从选定到退场始终保留同一行高亮")
        key(36)
        check(panel.modal && panel.dropdownSelection == choice, "\(tool) 再打开保留所选值")
        key(53)
      }
      work.settings.setEnglish(false)
    }

    // 与真实窗口测试共用事件路径。屏外回放使用合成索引，不注册快捷键或文件监听。
    func verifyWindow(_ surface: Bool) throws {
      precondition(surface == ReplaySurface.enabled)
      if surface {
        let docs = try tmp.appendingPathComponent("files").privateDirectory()
        try Data("本地文档".utf8).write(to: docs.appendingPathComponent("设计文档.md"))
        try prepareIndex(docs)
      } else {
        let fileCount = try work.files.watch(fullDisk: false)
        work.files.refreshUsage(fullDisk: false)
        print("实际索引", fileCount)
      }
      settle(0.4)
      let before = NSWorkspace.shared.frontmostApplication?.processIdentifier
      guard let home = work.shortcuts.first(where: { $0.id == "home" }) else {
        throw CocoaError(.fileNoSuchFile)
      }
      work.clipboard.monitor(true)
      var show = [Double]()
      var first = [Double]()
      var inputTimes = [Double]()
      func commit() {
        wait { panel.ready }
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        CATransaction.flush()
      }
      let env = ProcessInfo.processInfo.environment
      let rounds = max(2, Int(env["VOIDNIX_WAKE_ROUNDS"] ?? "") ?? (surface ? 50 : 12))
      let pause = max(0, Double(env["VOIDNIX_WAKE_REST"] ?? "") ?? 0.03)
      for i in 0..<rounds {
        autoreleasepool {
          let t = now()
          home.perform(in: panel)
          wait { panel.editing && panel.isVisible && (surface || panel.isKeyWindow) }
          show.append(now() - t)
          if surface {
            precondition(!panel.isKeyWindow && !NSApp.isActive && panel.ignoresMouseEvents)
          } else if i == 0 {
            check(
              before != nil && before != getpid()
                && NSWorkspace.shared.frontmostApplication?.processIdentifier == before,
              "非激活唤起不抢前台")
            if let screen = panel.screen {
              check(
                abs(screen.visibleFrame.maxY - panel.frame.maxY - screen.visibleFrame.height * 0.18)
                  < 1.1, "主窗口定位")
            }
          }
          let typed = NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber,
            context: nil, characters: "/", charactersIgnoringModifiers: "/", isARepeat: false,
            keyCode: 44)!
          panel.sendEvent(typed)
          commit()
          first.append(now() - t)
          check(input.stringValue == "/" && panel.selectedTitle == "剪贴板", "首键与输入焦点 \(i+1)")
          key(125)
          if i == 0 { check(panel.selection == 1, "实窗列表键盘导航") }
          for q in ["fi", "finder", "jisq", "md", "code", "2+3*4"] {
            let begin = now()
            panel.replaceQuery(q)
            commit()
            inputTimes.append(now() - begin)
          }
          if i == 0 { print(String(format: "首次可见 footprint %.2f MiB", memory())) }
          if !surface {
            check(panel.watchesOutside, "实窗获焦后已接入外部点击")
          }
          key(53)
          settle(pause)
          check(!panel.isVisible && !panel.watchesOutside, "Esc 隐藏主窗口并撤销监听 \(i+1)")
        }
      }
      print(String(format: "首次唤起到输入焦点 %.2f ms，含首键结果提交 %.2f ms", show[0], first[0]))
      report("热唤起到输入焦点", Array(show.dropFirst()))
      report("热唤起含首键结果提交", Array(first.dropFirst()))
      report("输入到实窗图层提交", inputTimes)
      let sample = "公开的测试记录"
      board.clearContents()
      board.setString(sample, forType: .string)
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      wait { work.clips.recentlyCopied() == sample }
      home.perform(in: panel)
      wait { panel.editing && panel.isVisible && (surface || panel.isKeyWindow) }
      let editor = input.currentEditor() as? NSTextView
      check(
        panel.query == sample
          && editor?.selectedRange() == NSRange(location: 0, length: sample.utf16.count),
        "主快捷键填入最近文本并全选")
      editor?.insertText("x", replacementRange: NSRange(location: NSNotFound, length: 0))
      check(panel.query == "x", "首键覆盖剪贴板填充文本")
      home.perform(in: panel)
      check(!panel.isVisible, "再次按主快捷键隐藏")
      work.clipboard.monitor(false)
      if !surface {
        home.perform(in: panel)
        home.perform(in: panel)
        settle(0.03)
        check(!panel.isVisible && !panel.watchesOutside, "同一事件循环内唤起再隐藏不残留监听")
      }
      sampleIdle(
        seconds: Int(ProcessInfo.processInfo.environment["VOIDNIX_IDLE_SECONDS"] ?? "") ?? 60)
      if surface {
        panel.present()
        wait { panel.ready }
        panel.verifyListMotion(check, settle: settle)
        panel.verifyMenuMotion(check, settle: settle) { key($0) }
        verifyMenuSelection()
        panel.message("已复制", seconds: 5)
        panel.message("第二条", seconds: 0.1)
        check(panel.queuedNotices == ["第二条"], "入场期间新消息只入队")
        guard let notice = panel.lastNotice, let floating = notice.window else {
          check(false, "缺少复制提示窗口")
          return
        }
        let backdrop = notice.subviews.compactMap { $0 as? NSVisualEffectView }.first
        check(
          backdrop?.material == .headerView && notice.layer?.cornerRadius == Style.windowRadius
            && notice.subviews.contains { $0 is Surface }, "提示与浮窗共用背景和圆角")
        check(
          !Style.motion || notice.layer?.animation(forKey: "popup")?.duration == 0.3, "提示沿用布局面板入场动效"
        )
        panel.dismiss()
        settle(0.36)
        let screen =
          NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) } ?? NSScreen.main!
        check(
          floating.isVisible && !floating.isKeyWindow && floating.ignoresMouseEvents
            && abs(floating.frame.maxY - screen.visibleFrame.maxY + 40) < 1
            && floating.alphaValue > 0.99, "主窗隐藏后提示独立停靠在可用区域顶部以下 40 pt")
        let items = notice.subviews.filter { $0 is NSImageView || $0 is NSTextField }
        check(
          items.count == 2 && items.allSatisfy { abs($0.frame.midY - notice.bounds.midY) <= 0.5 },
          "提示图标与文字垂直居中")
        func showing(_ text: String) -> Bool {
          panel.lastNotice?.subviews.compactMap { $0 as? NSTextField }.first?.stringValue == text
        }
        let start = now()
        wait { !floating.isVisible }
        check(now() - start >= 620 && showing("第二条"), "停留满一秒且旧窗口退场后才显示第二条")
        guard let second = panel.lastNotice?.window else {
          check(false, "第二条提示窗口")
          return
        }
        settle(0.38)
        let secondStart = now()
        panel.message("第三条", error: true, seconds: 0.1)
        check(second.isVisible && showing("第二条") && panel.queuedNotices == ["第三条"], "停留期间按顺序排队")
        wait { !second.isVisible }
        check(now() - secondStart >= 600 && showing("第三条"), "过短时长按一秒展示，第三条接续")
        wait { panel.lastNotice == nil }
        check(panel.queuedNotices.isEmpty, "提示淡出后释放窗口并清空队列")
        check(!panel.isVisible && !panel.isKeyWindow && !NSApp.isActive, "下拉菜单测试未激活应用")
        verifyPinWheels()
      }
    }
  }
#endif
