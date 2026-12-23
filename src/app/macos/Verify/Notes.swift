#if VERIFY
  import AppKit
  import ExtNotes
  import Launcher

  extension Verification {
    func verifyNoteConflicts() throws {
      let files = FileManager.default
      let dir = try tmp.appendingPathComponent("NoteConflicts").privateDirectory()
      let local = "草稿"
      let external = "外部"
      func checkChange(_ name: String, exists: Bool = true, change: (URL) throws -> Void) throws {
        let url = dir.appendingPathComponent(name + ".md")
        if exists { try Data("初稿".utf8).write(to: url) }
        let doc = try Document(text: url)
        try change(url)
        let disk = try? Data(contentsOf: url)
        doc.value = local
        check(!flushEdits() && doc.value == local, name + "保留草稿")
        check(!flushEdits() && (try? Data(contentsOf: url)) == disk, name + "重试不覆盖")
        check(flushEdits(resolving: .reload), name + "重新载入原文件")
        check(
          flushEdits() && doc.value == (disk == nil ? "" : external)
            && (try? Data(contentsOf: url)) == disk, name + "重新载入不改原文件")
      }
      try checkChange("外部新建", exists: false) { try Data(external.utf8).write(to: $0) }
      try checkChange("原地修改") { url in
        let handle = try FileHandle(forWritingTo: url)
        try handle.write(contentsOf: Data(external.utf8))
        try handle.close()
      }
      try checkChange("外部删除") { try files.removeItem(at: $0) }

      let linked = dir.appendingPathComponent("linked.md")
      let other = dir.appendingPathComponent("other.md")
      try Data(external.utf8).write(to: linked)
      let doc = try Document(text: linked)
      try files.linkItem(at: linked, to: other)
      doc.value = local
      check(!flushEdits(), "运行中新增硬链接时拒绝写入")
      try files.removeItem(at: linked)
      try files.createSymbolicLink(at: linked, withDestinationURL: other)
      check(
        !flushEdits() && doc.value == local
          && (try? Data(contentsOf: other)) == Data(external.utf8),
        "不跟随新符号链接写入")
      try files.removeItem(at: linked)
      try Data(external.utf8).write(to: linked, options: .atomic)
      check(
        flushEdits() && (try? Data(contentsOf: linked)) == Data(local.utf8)
          && (try? Data(contentsOf: other)) == Data(external.utf8), "链接修复且原文未变时只写回原文件")

      let source = tmp.appendingPathComponent("extensions/notes/note.md")
      let english = Language.english
      let appearance = panel.appearance
      defer {
        Language.english = english
        panel.appearance = appearance
        panel.dismiss()
      }
      panel.present("notes")
      guard let text = panel.activePage?.editor as? NSTextView else { return check(false, "缺少正文") }
      text.insertText("初稿", replacementRange: NSRange(location: 0, length: 0))
      check(flushEdits(), "保存初始笔记")
      try Data(external.utf8).write(to: source, options: .atomic)
      text.insertText(local, replacementRange: NSRange(location: 0, length: 2))
      wait { panel.modal }
      try snapshot("notes-conflict")
      key(36)
      check(!panel.modal && text.string == local && panel.firstResponder === text, "默认回车取消并保留输入焦点")
      check(!flushEdits() && (try? Data(contentsOf: source)) == Data(external.utf8), "退出重试不能代替确认")
      text.insertText("续写", replacementRange: NSRange(location: 2, length: 0))
      wait { panel.modal }
      key(124)
      key(36)
      wait { text.string == external }
      check(flushEdits() && text.undoManager?.canUndo != true, "重新载入后清除旧撤销记录")
      Language.english = true
      panel.appearance = NSAppearance(named: .darkAqua)
      try Data("第一次".utf8).write(to: source, options: .atomic)
      text.insertText("更新", replacementRange: NSRange(location: 2, length: 0))
      wait { panel.modal }
      try snapshot("notes-conflict-en-dark")
      try Data("第二次".utf8).write(to: source, options: .atomic)
      action("Overwrite File")
      wait { panel.modal }
      check(
        text.string == "外部更新" && (try? Data(contentsOf: source)) == Data("第二次".utf8),
        "确认期间原文件再次变化时保留双方并重新确认")
      key(123)
      key(36)
      wait { (try? Data(contentsOf: source)) == Data("外部更新".utf8) }
      check(flushEdits(), "写回后清除待保存状态")
      text.insertText("完成", replacementRange: NSRange(location: 4, length: 0))
      let names = try files.contentsOfDirectory(atPath: source.deletingLastPathComponent().path)
      check(
        flushEdits() && names == ["note.md"]
          && (try? Data(contentsOf: source)) == Data("外部更新完成".utf8),
        "后续仅更新同一份笔记")

      panel.dismiss()
      let outside = Data("重开时读取磁盘".utf8)
      try outside.write(to: source, options: .atomic)
      panel.present("notes")
      wait { text.string == "重开时读取磁盘" }
      check(!panel.modal && text.undoManager?.canUndo != true, "原页面再次唤起时载入外部修改")
      text.setSelectedRange(NSRange(location: 2, length: 0))
      try outside.write(to: source, options: .atomic)
      panel.settings(true)
      panel.settings(false)
      settle()
      check(text.selectedRange().location == 2, "同内容替换不重置光标")

      func edit(_ value: String) {
        text.insertText(
          value, replacementRange: NSRange(location: 0, length: text.string.utf16.count))
      }
      let same = Data("两边相同".utf8)
      try same.write(to: source, options: .atomic)
      let inode = try files.attributesOfItem(atPath: source.path)[.systemFileNumber] as? NSNumber
      edit("两边相同")
      check(flushEdits() && !panel.modal, "两边改成相同正文时直接确认")
      let current = try files.attributesOfItem(atPath: source.path)[.systemFileNumber] as? NSNumber
      check(
        inode != nil && inode == current && text.undoManager?.canUndo == true, "相同正文不改写也不清除撤销记录")
      try outside.write(to: source, options: .atomic)
      edit("尚未保存")
      edit("两边相同")
      check(flushEdits() && text.string == "重开时读取磁盘", "本地改回原值时自动采用外部正文")

      edit("切页前输入")
      panel.dismiss()
      wait { (try? Data(contentsOf: source)) == Data("切页前输入".utf8) }
      try files.removeItem(at: source)
      panel.present("notes")
      wait { text.string.isEmpty }
      check(flushEdits() && !files.fileExists(atPath: source.path), "重开读取外部删除后不重建空文件")
    }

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
      check(flushEdits(), "退出前等待最后一次笔记写入")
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
