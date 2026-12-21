#if VERIFY
  import AppKit
  import ExtNotes
  import Launcher

  extension Verification {
    func verifyNotes() throws {
      search("/notes")
      key(36)
      settle()
      guard let note = panel.activePage as? NotesPage, let text = note.editor as? NSTextView else {
        check(false, "记事本编辑器")
        return
      }
      try snapshot("notes-empty")
      let noteButtons = note.accessory.subviews.compactMap { $0 as? Button }
      key(48)
      check(panel.firstResponder === noteButtons.first, "记事本 Tab 从正文进入预览按钮")
      key(48, .shift)
      check(panel.firstResponder === noteButtons.last, "Shift Tab 从首项绕回末项")
      key(49)
      check(panel.isSettings, "空格激活设置按钮")
      key(48)
      check(panel.firstResponder === noteButtons.first, "禁用主搜索的工具在子屏只循环右侧按钮")
      key(48)
      key(36)
      check(!panel.isSettings && panel.firstResponder === text, "回车切回记事本并恢复编辑焦点")
      let markdown =
        "# 原生记事本\n\n随手记点什么…\n\n- **Markdown** 预览\n- 保留光标和选区\n\n```swift\nlet window = NSPanel()\n```"
      text.insertText(markdown, replacementRange: NSRange(location: 0, length: 0))
      check(text.string == markdown, "原生文本输入")
      text.setSelectedRange(NSRange(location: 4, length: 2))
      try snapshot("notes")
      note.togglePreview()
      check(
        (note.editor as? NSTextView)?.string.contains("let window = NSPanel()") == true,
        "Markdown 预览")
      try snapshot("preview")
      guard let md = note.editor as? MarkdownView else {
        check(false, "原生预览")
        return
      }
      try verifyMarkdown(md, sample: markdown)
      note.togglePreview()
      check(text.selectedRange().location == 4, "返回编辑保持选区")
      click(.leftMouseDown, at: NSPoint(x: 742, y: 38))
      check(panel.isSettings, "点击记事本设置")
      try snapshot("notes-settings")
      note.togglePreview()
      check(panel.isSettings && note.editor is MarkdownView, "设置中切换预览不离开设置页")
      note.togglePreview()
      click(.leftMouseDown, at: NSPoint(x: 730, y: 225))
      check(panel.modal, "清空记事本弹出确认")
      try snapshot("notes-clear")
      key(53)
      key(53)
      check(!panel.isSettings && panel.currentTool == "notes", "Esc 收起子屏")
      key(53)
      wait { panel.ready }
      work.notes.finish()
      let stored = try String(
        contentsOf: tmp.appendingPathComponent("extensions/notes/note.md"), encoding: .utf8)
      check(stored == markdown, "草稿持久化")
      search("")
      check(panel.titles.first == "记事本", "最近屏")
      key(36)
      let restored = panel.activePage?.editor as? NSTextView
      check(
        panel.activePage !== note && restored?.selectedRange() == NSRange(location: 4, length: 2)
          && restored?.string == markdown, "重建记事本时恢复草稿与选区")
      panel.settings(true)
      panel.replaceQuery("快捷键")
      click(.leftMouseDown, at: NSPoint(x: 43, y: 38))
      check(panel.query.isEmpty && panel.isSettings, "标签关闭优先清空过滤词")
      panel.replaceQuery("快捷键")
      check(panel.open("calculator"), "切换扩展时暂存设置过滤词")
      key(53)
      check(panel.currentTool == "notes" && !panel.isSettings, "Esc 返回上个扩展一级屏")
      key(53)
      wait { panel.ready }
      check(panel.titles.first == "记事本", "返回来源后再退出更新最近屏")
      key(36)
      panel.settings(true)
      panel.replaceQuery("快捷键")
      check(panel.open("calculator", remember: false), "独立打开工具可直接返回首页")
      key(53)
      wait { panel.ready }
      check(panel.selectedTitle == "记事本" && panel.selection == 0, "退出时恢复原有的列表和选中位置")
      search("")
      check(panel.titles.prefix(3).elementsEqual(["计算器", "记事本 · 设置", "记事本"]), "刷新首页后主视图与设置分别记录")
      key(125)
      let beforeResume = panel.titles
      key(36)
      check(panel.isSettings && panel.query == "快捷键", "最近屏恢复设置过滤词")
      key(53)
      check(
        panel.currentTool == nil && panel.ready && panel.titles == beforeResume
          && panel.selection == 1, "从最近屏按 Esc 同步恢复主界面，不重排列表")
      key(36)
      click(.leftMouseDown, at: NSPoint(x: 72, y: 38))
      check(!panel.isSettings && panel.currentTool == "notes", "从最近屏点击标签仍返回主视图")
      key(53)
      wait { panel.ready }
      search("/备忘")
      check(panel.selectedTitle == "记事本", "记事本关键词")
    }

    private func verifyMarkdown(_ md: MarkdownView, sample markdown: String) throws {
      md.display(
        "# 记事本的 Markdown\n\n**粗体**，*斜体*、~~删除线~~、`let x = 42` 和 [Apple](https://apple.com)。\n保留软换行\n\n## 工作清单\n\n3. 第一项\n4. 第二项\n   - 子项目\n   - 子项目 B\n\n- [x] 已完成\n- [ ] 未完成\n\n> 引用内容 **重点**\n> 换行\n\n---\n\n|名称|描述|\n|---|---|\n|Foo|BAR|\n|数值|**1024**|\n\n~~~\nhello\n~~~\n\n```swift extra\nlet foo = \"bar\"\n```"
      )
      try snapshot("rich")
      func attribute(_ key: NSAttributedString.Key, _ target: String) -> Any? {
        let range = (md.string as NSString).range(of: target)
        return range.location == NSNotFound
          ? nil : md.textStorage?.attribute(key, at: range.location, effectiveRange: nil)
      }
      let cell = attribute(.paragraphStyle, "Foo") as? NSParagraphStyle
      check(
        cell?.textBlocks.first is NSTextTableBlock && md.string.contains("工作清单"),
        "表格使用原生单元格，标题与正文可选")
      check((attribute(.link, "Apple") as? URL)?.scheme == "https", "Markdown 外链")
      check(!md.string.contains("[x]") && md.string.contains("未完成"), "嵌套列表和任务标记")
      md.scrollToEndOfDocument(nil)
      try snapshot("rich-end")
      let lines = md.enclosingScrollView?.contentView.subviews.compactMap { $0 as? Surface } ?? []
      check(lines.count == 3 && lines.allSatisfy { $0.frame.height == 1 }, "表格行线和分隔线不占用正文缓冲")
      md.display(
        "### 代码与引用\n\n> 如果是 **第一行**\n> 这就是第二行，含 `Swift`。\n\n```swift test\nfor i in 0..<3 {\n    print(i)\n}\n```\n\n---\n\n#### 链接与行内标记\n\n[打开 Apple](https://apple.com)    **小标题**   _斜体文字_   ~~待删除~~"
      )
      try snapshot("code")
      func backdrops() -> [CAGradientLayer] {
        md.enclosingScrollView?.contentView.subviews.compactMap { $0.layer as? CAGradientLayer }
          ?? []
      }
      let light = backdrops()
      check(
        light.map(\.cornerRadius).sorted() == [4.8, 6, 6]
          && light.allSatisfy { $0.colors?.count == 2 && $0.borderWidth == 1 },
        "引用、行内代码和代码块的渐变、边框与圆角")
      let lightAlpha = light.first?.borderColor?.alpha ?? 0
      panel.appearance = NSAppearance(named: .darkAqua)
      try snapshot("code-dark")
      check((backdrops().first?.borderColor?.alpha ?? 0) > lightAlpha, "预览跟随深色外观")
      panel.appearance = NSAppearance(named: .aqua)
      settle()
      check(backdrops().first?.borderColor?.alpha == lightAlpha, "切回浅色不保留深色边框")
      click(.leftMouseDown, at: NSPoint(x: 736, y: 205))
      check(
        board.string(forType: .string) == "for i in 0..<3 {\n    print(i)\n}", "点击复制代码保留换行和原始缩进")
      try snapshot("code-copied")
      let longCode = (0..<45).map { "let value\($0) = " + String(repeating: "x", count: 100) }
        .joined(
          separator: "\n")
      md.display(
        "```swift\n" + longCode + "\n```\n\n[危险](javascript:alert)"
          + String(repeating: "\n\n下方的正文", count: 55))
      wait { md.ready }
      try snapshot("long-code")
      let pane = md.subviews.compactMap { $0 as? NSScrollView }.first
      check(
        (pane?.documentView?.frame.height ?? 0) > 700
          && (pane?.documentView?.frame.width ?? 0) > 750
          && pane?.frame.height == 256
          && pane?.horizontalScroller?.frame.height == 4 && pane?.verticalScroller?.frame.width == 4
          && pane?.contentView.bounds.height == 252, "超长代码块在 256 pt 内独立滚动，双轴各留 4 pt")

      check(attribute(.link, "危险") == nil, "预览屏蔽非白名单协议")
      if let pane, let code = pane.documentView as? NSTextView {
        check(
          code.textContainerInset == NSSize(width: 12, height: 10)
            && pane.frame.minY + code.textContainerOrigin.y > 55, "首段代码完整保留标题栏和滚动内边距")
        for bar in [pane.horizontalScroller!, pane.verticalScroller!] {
          let knob = bar.rect(for: .knob)
          let point = bar.convert(NSPoint(x: knob.midX, y: knob.midY), to: nil)
          check(bar.bounds.contains(knob) && bar.testPart(point) == .knob, "滚动滑块可命中")
        }
        let offset = md.visibleRect.origin
        code.scroll(NSPoint(x: code.bounds.maxX, y: code.bounds.maxY))
        settle()
        check(
          code.visibleRect.minX > 0 && code.visibleRect.minY > 0 && md.visibleRect.origin == offset,
          "代码滚动不带动外部预览")
        let inside = pane.documentVisibleRect.origin
        md.scrollToEndOfDocument(nil)
        settle()
        check(pane.superview == nil, "代码块离开预览后移除内层视图")
        md.scrollToBeginningOfDocument(nil)
        settle()
        let back = md.subviews.compactMap { $0 as? NSScrollView }.first
        check(back !== pane && back?.documentVisibleRect.origin == inside, "代码块回到预览时恢复两个方向的阅读位置")
      } else {
        check(false, "长代码需要独立可选的正文")
      }
      md.display("> `" + String(repeating: "inline ", count: 40) + "`")
      settle()
      check(
        backdrops().filter { $0.cornerRadius == 4.8 }.count >= 2
          && backdrops().filter { $0.cornerRadius == 6 }.count == 1,
        "引用以跨行代码开头时保留两层装饰")
      md.display("> 第一段\n>\n> 第二段含 `Swift`\n>\n> 第三段\n\n间隔\n\n> 独立引用")
      settle()
      let quotes = backdrops().filter { $0.cornerRadius == 6 }.map(\.frame.height).sorted()
      check(
        quotes.count == 2 && abs(quotes[1] - quotes[0] - 46.2) < 2
          && backdrops().filter { $0.cornerRadius == 4.8 }.count == 1,
        "多段引用合并边框并保留行内代码，分开的引用独立排版")
      md.display("> ```swift\n> let value = 7\n> ```\n>\n> - 第一项\n> - 第二项")
      settle()
      check(
        backdrops().filter { $0.cornerRadius == 6 }.count == 2
          && md.string.contains("let value = 7"), "同一起点的引用和代码各自保留背景")
      let longNote = String(repeating: markdown + "\n\n", count: 120)
      let startPreview = now()
      md.display(longNote)
      let requested = now()
      wait { md.ready }
      print(
        "Markdown", longNote.utf8.count, "字节，提交耗时", requested - startPreview, "ms，解析和装入",
        now() - startPreview, "ms")
      check(md.string.contains("原生记事本") && pane?.superview == nil, "长文预览释放旧的滚动区")
      settle()
      let firstBlocks = backdrops()
      md.scrollToEndOfDocument(nil)
      settle()
      check(
        (1...5).contains(firstBlocks.count) && (1...5).contains(backdrops().count)
          && firstBlocks.allSatisfy { $0.superlayer == nil }, "滚动到长文末尾释放首屏代码装饰")
      md.display(longNote)
      md.display("新预览")
      settle(0.08)
      check(md.ready && md.string == "新预览" && backdrops().isEmpty, "切换预览丢弃晚到结果")
      md.display(markdown)
    }
  }
#endif
