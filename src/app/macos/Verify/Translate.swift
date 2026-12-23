#if VERIFY
  import AppKit
  import Launcher
  import ExtTranslate
  import ExtAiProviders

  extension Verification {
    private func verifyTransientCopy() {
      let extra = NSPasteboard.PasteboardType("voidnix.test")
      let a = NSPasteboardItem()
      let b = NSPasteboardItem()
      a.setString("原值", forType: .string)
      a.setData(Data([1, 2]), forType: extra)
      b.setString("第二项", forType: .string)
      board.clearContents()
      board.writeObjects([a, b])
      var done = false
      Task {
        let secure = await SelectedText.read(board, selection: .secure) {
          check(false, "安全输入框禁止复制")
        }
        let direct = await SelectedText.read(board, selection: .text(value: " 原样 ")) {
          check(false, "已有选区不再复制")
        }
        let stale = await SelectedText.read(
          board, selection: .text(value: "过期"), focused: { false }
        ) { check(false, "焦点变化禁止复制") }
        check(secure == nil && direct == " 原样 " && stale == nil, "区分安全输入框、原始选区和已切换的焦点")
        let selected = await SelectedText.read(board, selection: .text(value: "  \n")) {
          board.clearContents()
          board.setString("选区", forType: .string)
          check(SelectedText.transient(board), "复制期间跳过剪贴板历史")
        }
        check(selected == "选区" && SelectedText.transient(board), "选区提取，恢复内容不重复入库")
        check(
          board.pasteboardItems?.compactMap { $0.string(forType: .string) } == ["原值", "第二项"]
            && board.pasteboardItems?.first?.data(forType: extra) == Data([1, 2]), "保留所有剪贴板项目及格式")
        let ignored = await SelectedText.read(board) {
          board.clearContents()
          board.setString("连接中", forType: .string)
          DispatchQueue.main.asyncAfter(deadline: .now() + 0.005) { [self] in
            board.clearContents()
            board.setString("用户的新值", forType: .string)
          }
        }
        check(
          ignored == nil && !SelectedText.transient(board)
            && board.string(forType: .string) == "用户的新值", "并发写入优先，禁止复原覆盖")
        var focused = true
        let foreign = await SelectedText.read(
          board, focused: { focused },
          send: {
            focused = false
            board.clearContents()
            board.setString("新窗口的内容", forType: .string)
          })
        check(
          foreign == nil && !SelectedText.transient(board)
            && board.string(forType: .string) == "新窗口的内容", "焦点改变后不读取、不覆盖新窗口的复制内容")
        board.clearContents()
        board.setString("不可见", forType: .concealed)
        let secret = await SelectedText.read(board) { check(false, "禁止复制隐藏数据") }
        check(secret == nil, "跳过标记为敏感的内容")
        board.clearContents()
        done = true
      }
      wait { done }
    }

    func verifyTranslate() throws {
      verifyTransientCopy()
      let feature = work.installed.translate!
      let port = ProcessInfo.processInfo.environment["VOIDNIX_REPLAY_PORT"]!
      let address = "http://127.0.0.1:\(port)/v1"
      check(panel.open("translate"), "打开未配置翻译")
      try snapshot("translate")
      action("去配置")
      check(panel.isSettings, "打开配置子视图")
      try snapshot("translate-settings")
      key(126)
      key(36)
      check(panel.modal, "无模型提示")
      try snapshot("translate-ai-empty")
      action("打开 AI 提供商")
      check(panel.currentTool == "ai-providers", "从翻译跳转提供商")
      key(36)
      let values = ["Local", address, address, address, "test", "默认", "local-test"]
      for (f, v) in zip(fields(), values) { f.stringValue = v }
      action("添加")
      let rows = fields()
      check(rows.count == 8, "添加第二个翻译模型")
      rows[5].stringValue = "test-2"
      key(36)
      wait { !panel.modal }
      check(work.installed.aiProviders!.choices.count == 2, "模型源刷新")
      check(panel.open("translate"), "回到翻译")
      panel.settings(true)
      check(panel.isSettings, "由翻译进入配置")
      key(125)
      key(125)
      key(36)
      let pair = fields()
      check(pair.count == 2 && pair.allSatisfy { $0 is NSSecureTextField }, "两项默认隐藏")
      try snapshot("translate-youdao")
      pair[0].stringValue = " example "
      pair[1].stringValue = "fake"
      action("显示")
      check(
        !(fields()[0] is NSSecureTextField) && fields()[1] is NSSecureTextField
          && fields()[0].stringValue == " example " && fields()[1].stringValue == "fake",
        "只显示当前字段，另一项仍为安全输入并各自保留原值")
      action("隐藏")
      check(fields().allSatisfy { $0 is NSSecureTextField }, "隐藏后两项恢复安全输入")
      key(36)
      check(feature.hasYoudao, "保存有道")
      check(
        flushEdits()
          && isPrivateFile(tmp.appendingPathComponent("extensions/translate/config.json")),
        "有道配置仅属主可读写")
      key(125)
      key(36)
      check(panel.modal, "多模型选择")
      try snapshot("translate-ai")
      key(49)
      key(125)
      key(36)
      key(48)
      guard let editor = panel.firstResponder as? NSTextView else {
        check(false, "Tab 进入提示词")
        return
      }
      editor.string = "SAMPLE {text}"
      key(36, .command)
      check(!panel.modal && feature.modelsCount == 2, "选中两个模型并保存提示词")
      try snapshot("translate-configured")
      key(53)
      check(!panel.isSettings, "Esc 返回输入")
      try snapshot("translate-input")
      guard let text = panel.activePage?.editor as? NSTextView else {
        check(false, "输入框接管焦点")
        return
      }
      panel.makeFirstResponder(text)
      text.insertText("hello", replacementRange: NSRange(location: 0, length: 0))
      check(panel.firstResponder === text, "修改输入时保持选区和焦点")
      key(36)
      wait { !feature.busy }
      let engines = ["有道", "test", "test-2"]
      if feature.results != engines.map({ $0 + " · hello" }) { print("样本结果", feature.results) }
      check(feature.results == engines.map { $0 + " · hello" }, "回车翻译、跳过前缀并保持配置序")
      try snapshot("translate-results")
      key(125)
      key(36, .command)
      check(panel.modal, "选中答案后打开菜单")
      try snapshot("translate-actions")
      key(36)
      check(feature.reading == 1, "开始朗读")
      key(36, .command)
      key(36)
      check(feature.reading == nil, "停止朗读")
      key(36, .command)
      key(125)
      key(36)
      check(board.string(forType: .string) == "test · hello" && !panel.modal, "菜单复制结果并保留页面")
      func translate(_ str: String) {
        check(panel.open("translate", input: .text(str)), "接收文本 \(str)")
        wait { !feature.busy }
      }
      check(panel.open("translate", input: .text("old")) && feature.busy, "开始慢请求")
      settle(0.04)
      translate("fresh")
      settle(0.28)
      check(feature.results == engines.map { $0 + " · fresh" }, "替换后丢弃旧请求")
      translate("error")
      check(feature.failures == 1 && feature.results.last == "test-2 · error", "一个失败不影响其余模型")
      key(36, .command)
      check(!panel.modal, "错误行不可复制或朗读")
      try snapshot("translate-error")
      let n = min(
        100, max(1, Int(ProcessInfo.processInfo.environment["VOIDNIX_TRANSLATE_ROUNDS"] ?? "") ?? 1)
      )
      var samples = [Double]()
      for i in 1...n {
        weak var previous: (any Page)?
        autoreleasepool {
          previous = panel.activePage
          let t = now()
          translate("Round \(i)")
          samples.append(now() - t)
          check(feature.results == engines.map { $0 + " · Round \(i)" }, "三路完成 \(i)")
        }
        if i > 1 { check(previous == nil, "旧翻译页面已释放") }
        if i % 10 == 0 { try snapshot("translate-\(i)") }
      }
      report("三路翻译（含 15ms 回放延迟）", samples)
      key(126)
      key(36)
      check(board.string(forType: .string) == "test-2 · Round \(n)" && !panel.isVisible, "回车复制并收起")
      settle(0.6)
      try snapshot("translate-hidden")
      print("翻译通过 \(passed) 项")
    }
  }
#endif
