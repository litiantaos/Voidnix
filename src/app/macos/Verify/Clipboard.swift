#if VERIFY
  import AppKit
  import Bindings
  import ExtClipboard
  import Launcher
  import SQLite3
  import UniformTypeIdentifiers

  extension Verification {
    func verifyClipboard(_ docs: URL) throws {
      try verifyClipboardEditing()
      try verifyClipboardStorage(docs)
      try verifyImagePaste()
      try verifyFilePaste(docs)
      let long = String(repeating: "文", count: 300) + "全文末尾"
      _ = try work.clips.insert(clip: sample(long))
      for i in 0..<100 { _ = try work.clips.insert(clip: sample("记录 \(i)")) }
      search("/clipboard")
      key(36)
      guard let page = panel.activePage as? HistoryPage,
        let scroll = page.body.subviews.first as? NSScrollView, let list = scroll.documentView
      else {
        check(false, "可滚动的历史列表")
        return
      }
      wait { !page.loading }
      let firstCells = list.subviews.filter { $0.frame.width == list.frame.width }
      key(126)
      wait { !page.loading }
      settle(0.2)
      check(
        scroll.contentView.bounds.minY > 2000 && (1...10).contains(firstCells.count)
          && firstCells.allSatisfy { $0.superview == nil } && list.subviews.count <= 11,
        "剪贴板首尾跳转只保留可见行")
      key(125)
      settle(0.2)
      check(scroll.contentView.bounds.minY < 1, "剪贴板末项回到首项")
      key(0, .command)
      check(page.selectedCount == 101, "全选包含尚未显示的历史记录")
      key(53)
      panel.replaceQuery("记录")
      panel.replaceQuery("全文末尾")
      wait { !page.loading && page.count == 1 }
      key(36)
      wait { board.string(forType: .string) == long }
      check(page.count == 1 && board.string(forType: .string) == long, "快速改查长文本末尾并回贴完整内容")
      key(53)
      wait { panel.ready }
    }

    private func sample(_ value: String) -> Clip {
      Clip(
        id: 0, kind: "text", content: value, source: "Voidnix", time: 0, favorite: false, size: 0,
        width: 0, height: 0)
    }

    private func verifyClipboardEditing() throws {
      search("/clipboard")
      key(36)
      wait { (panel.activePage as? HistoryPage)?.loading == false }
      try snapshot("clipboard-empty")
      key(53)
      wait { panel.ready }
      work.clipboard.monitor(true)
      board.clearContents()
      board.setString("temporary", forType: .string)
      board.setString("", forType: .concealed)
      work.clipboard.sample()
      board.clearContents()
      board.setString("  公开的测试记录\n", forType: .string)
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      wait {
        (try? work.clips.list(query: "", kind: "all", favorites: false, english: false).count) == 1
      }
      waitForFinish(work.clipboard.finish())
      let captured = try work.clips.list(query: "", kind: "all", favorites: false, english: false)
      check(captured.map(\.content) == ["公开的测试记录"], "只采集新内容并忽略受保护项目")
      for value in ["#3d82f0", "第一行\n第二行\n第三行", "Hello Voidnix"] {
        _ = try work.clips.insert(clip: sample(value))
      }
      search("公开")
      check(panel.titles.contains("公开的测试记录"), "主窗搜索剪贴板")
      search("/clipboard")
      key(36)
      guard let history = panel.activePage as? HistoryPage else {
        check(false, "剪贴板页面")
        return
      }
      wait { !history.loading }
      check(history.count == 4, "历史列表")
      check(history.rowHeights == [66, 104, 66, 66], "剪贴板多行内容保持现版高度")
      let red = Swatch.parse("hsl(360 100% 50%)")?.usingColorSpace(.sRGB)
      check(
        Swatch.parse("#fa08\n颜色") != nil
          && Swatch.parse("rgba(0, 0, 0, 0.2)")?.alphaComponent == 0.2
          && (red?.redComponent ?? 0) > 0.99 && Swatch.parse("文本") == nil, "首行色块与透明通道")
      let readable = descendants(view).filter {
        $0.accessibilityRole() == .row && $0.isAccessibilityElement()
          && !$0.isHiddenOrHasHiddenAncestor
      }
      check(
        readable.count == 4 && readable.filter { $0.isAccessibilitySelected() }.count == 1
          && readable.contains { $0.accessibilityLabel() == "Hello Voidnix" }, "可见剪贴板行可读且仅有一个选中项")
      try snapshot("clipboard")
      let controls = history.accessory.subviews.compactMap { $0 as? Button }
      guard controls.count == 3 else {
        check(false, "剪贴板三个附加控件")
        return
      }
      key(48)
      check(panel.firstResponder === controls.first, "Tab 从搜索框进入类型选择器")
      key(125)
      check(panel.modal, "方向键展开类型选择器")
      key(48)
      check(!panel.modal && panel.firstResponder === controls[1], "下拉打开时 Tab 收起并移到收藏")
      controls[2].enabled = false
      key(48)
      check(panel.firstResponder is NSTextView, "正向跳过禁用按钮并回到搜索框")
      controls[2].enabled = true
      key(48, .shift)
      check(panel.firstResponder === controls.last, "搜索框反向跳到末项")
      key(48)
      key(125, .shift)
      check(history.selectedCount == 2, "Shift 范围多选")
      try snapshot("clip-multi")
      key(53)
      check(history.selectedCount == 0 && panel.currentTool == "clipboard", "Esc 优先退出多选")
      click(.leftMouseDown, at: NSPoint(x: 646, y: 38))
      check(panel.modal, "展开类型过滤")
      try snapshot("clip-types")
      key(53)
      key(36, .command)
      try snapshot("clip-menu")
      key(36, .command)
      check(!panel.modal, "再次按下快捷键收起动作菜单")
      key(126)
      key(0, .command)
      check(history.selectedCount == 4, "快捷键全选当前历史")
      key(53)
      key(36, .command)
      key(36)
      wait { panel.modal }
      check(panel.modal, "剪贴板预览")
      try snapshot("clip-preview")
      key(53)
      key(36, .command)
      key(125)
      key(36)
      wait {
        (try? work.clips.list(query: "", kind: "all", favorites: true, english: false).count) == 1
      }
      check(true, "收藏持久化")
      settle()
      key(36, .command)
      key(125)
      key(125)
      key(36)
      wait { panel.modal }
      guard let field = panel.firstResponder as? NSTextView else {
        check(false, "激活编辑框")
        return
      }
      try snapshot("clip-edit")
      field.string = "edited value"
      key(36, .command)
      wait {
        (try? work.clips.list(query: "edited", kind: "all", favorites: true, english: false).count)
          == 1
      }
      check(!panel.modal, "修改已收藏文本")
      panel.replaceQuery("edited")
      wait { !history.loading }
      key(36)
      wait { board.string(forType: .string) == "edited value" }
      check(board.types?.contains(ClipboardService.replay) == true, "回写内容与防重复采集标记")
      waitForFinish(work.clipboard.finish())
      check(work.clips.recentlyCopied() == nil, "粘贴旧记录只更新排序，不触发最近复制填入")
      func confirmDelete() {
        key(36, .command)
        key(125)
        key(125)
        key(125)
        key(36)
      }
      confirmDelete()
      check(panel.modal, "删除确认")
      key(53)
      check(!panel.modal && history.count == 1, "取消删除保留内容")
      confirmDelete()
      key(36)
      wait { history.count == 0 }
      check(!panel.modal, "确认删除清理记录")
      panel.replaceQuery("#3d82")
      wait { !history.loading }
      check(history.count == 1, "剪贴板筛选")
    }

    private func verifyFilePaste(_ docs: URL) throws {
      let other = tmp.appendingPathComponent("第二 份.txt")
      try Data().write(to: other)
      let urls = [docs.appendingPathComponent("设计文档.md"), other]
      work.clipboard.monitor(true)
      board.clearContents()
      board.writeObjects(urls as [NSURL])
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      waitForFinish(work.clipboard.finish())
      let files = try work.clips.list(query: "", kind: "file", favorites: false, english: false)
      check(files.count == urls.count, "采集两个独立文件")
      search("/clipboard")
      key(36)
      wait { (panel.activePage as? HistoryPage)?.loading == false }
      key(0, .command)
      let before = board.changeCount
      key(36)
      wait { board.changeCount != before }
      let pasted =
        board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true])
        as? [URL]
      check(
        pasted?.map(\.path) == files.map(\.content)
          && board.types?.contains(ClipboardService.replay) == true
          && board.types?.contains(.concealed) == false, "多文件回贴保持顺序和防重复标记")
      key(53)
      key(53)
      wait { panel.ready }
      try work.clips.clear()
    }

    private func verifyImagePaste() throws {
      let jpg = tmp.appendingPathComponent("photo.jpg")
      try sampleImage(jpg, format: .jpeg)
      work.clipboard.monitor(true)
      board.clearContents()
      board.writeObjects([jpg as NSURL])
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      waitForFinish(work.clipboard.finish())
      let images = try work.clips.list(query: "", kind: "image", favorites: false, english: false)
      guard let clip = images.first else { throw CocoaError(.fileReadUnknown) }
      let stored = URL(fileURLWithPath: clip.content)
      let raw = try Data(contentsOf: jpg)
      let saved = try Data(contentsOf: stored)
      check(images.count == 1 && saved == raw && stored.pathExtension == "jpg", "保留 JPEG 文件原始字节")
      search("/clipboard")
      key(36)
      wait { (panel.activePage as? HistoryPage)?.loading == false }
      board.clearContents()
      key(36)
      wait { board.data(forType: .png) != nil }
      guard let bytes = board.data(forType: .png),
        let src = CGImageSourceCreateWithData(bytes as CFData, nil),
        let image = CGImageSourceCreateImageAtIndex(src, 0, nil)
      else { throw CocoaError(.fileReadCorruptFile) }
      check(
        CGImageSourceGetType(src) as String? == UTType.png.identifier
          && image.width == clip.width && image.height == clip.height, "JPEG 回贴为完整 PNG")
      board.clearContents()
      board.setString("保留", forType: .string)
      try Data([0, 1, 2]).write(to: stored)
      let before = panel.noticeCount
      key(36)
      wait { panel.noticeCount > before }
      check(board.string(forType: .string) == "保留", "历史图片损坏时不清空粘贴板")
      key(53)
      wait { panel.ready }
      try work.clips.clear()
    }

    private func verifyClipboardStorage(_ docs: URL) throws {
      click(.leftMouseDown, at: NSPoint(x: 742, y: 38))
      check(panel.isSettings, "点击剪贴板设置")
      try snapshot("clipboard-settings")
      let historyRoot = tmp.appendingPathComponent("extensions/clipboard")
      func sql(_ statement: String) throws {
        var connection: OpaquePointer?
        defer { sqlite3_close(connection) }
        guard
          sqlite3_open_v2(
            historyRoot.appendingPathComponent("clipboard.db").path,
            &connection, SQLITE_OPEN_READWRITE, nil) == SQLITE_OK,
          sqlite3_exec(connection, statement, nil, nil, nil) == SQLITE_OK
        else {
          throw CocoaError(.fileWriteUnknown)
        }
      }
      try sql("INSERT INTO clips VALUES(23456,'text','expired','App',1,0,0,0,0)")
      func shorten() {
        guard
          let trigger = descendants(view).compactMap({ $0 as? Button }).first(
            where: { !$0.isHiddenOrHasHiddenAncestor && $0.label == "30 天" })
        else {
          check(false, "保留期下拉入口")
          return
        }
        trigger.click?()
        key(126)
        key(36)
        wait { panel.modal }
        let labels = descendants(view).compactMap { ($0 as? Button)?.label }
        check(labels.contains("删除并更改"), "保留期缩短且存在过期条目时先确认")
      }
      shorten()
      try snapshot("clipboard-retention")
      key(53)
      check(
        (try? work.clips.retention().days) == 30
          && (try? work.clips.fetch(ids: [23456]).count) == 1, "取消修改不丢记录")
      shorten()
      key(36)
      wait { (try? work.clips.retention().days) == 15 }
      check((try? work.clips.fetch(ids: [23456])) == nil, "确认后应用保留期并清理过期记录")
      settle()
      click(.leftMouseDown, at: NSPoint(x: 732, y: 286))
      check(panel.modal, "清空剪贴板确认")
      try snapshot("clip-clear")
      key(53)
      key(53)
      key(53)
      wait { panel.ready }
      check(panel.currentTool == nil, "返回主窗口")
      work.clipboard.monitor(true)
      let fixture =
        metrics
        ? tmp.appendingPathComponent("tall.png")
        : output.appendingPathComponent("clipboard-empty.png")
      if metrics { try sampleImage(fixture, width: 320, height: 3200, subject: true) }
      func copyFixture() throws {
        board.clearContents()
        board.setData(try Data(contentsOf: fixture), forType: .png)
        board.setString("", forType: .voidnixSource)
        work.clipboard.sample()
      }
      let beforeFailure = panel.noticeCount
      try sql(
        "CREATE TRIGGER fail_insert BEFORE INSERT ON clips BEGIN SELECT RAISE(ABORT,'fixture'); END"
      )
      try copyFixture()
      waitForFinish(work.clipboard.finish())
      wait { panel.noticeCount > beforeFailure }
      let leftovers = try FileManager.default.contentsOfDirectory(
        atPath:
          historyRoot.appendingPathComponent("images").path)
      let records = try work.clips.list(query: "", kind: "image", favorites: false, english: false)
      check(
        records.isEmpty && leftovers.isEmpty && panel.noticeCount == beforeFailure + 1,
        "写入失败提示一次，无图片残留或无效记录")
      try sql("DROP TRIGGER fail_insert")
      work.clipboard.monitor(true)
      try copyFixture()
      board.clearContents()
      board.writeObjects([docs.appendingPathComponent("设计文档.md") as NSURL])
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      waitForFinish(work.clipboard.finish())
      let images = try work.clips.list(query: "", kind: "image", favorites: false, english: false)
      let files = try work.clips.list(query: "", kind: "file", favorites: false, english: false)
      check(
        images.count == 1 && images[0].width > 0
          && FileManager.default.fileExists(atPath: images[0].content), "图片入库并保存尺寸")
      check(files.count == 1 && files[0].content.hasSuffix("设计文档.md"), "文件路径采集与类型筛选")
      try work.clips.favorite(id: images[0].id)
      work.clipboard.monitor(true)
      board.clearContents()
      board.writeObjects([fixture as NSURL])
      board.setString("", forType: .voidnixSource)
      work.clipboard.sample()
      waitForFinish(work.clipboard.finish())
      let repeated = try work.clips.list(query: "", kind: "image", favorites: false, english: false)
      let directory = URL(fileURLWithPath: images[0].content).deletingLastPathComponent()
      let assets = try FileManager.default.contentsOfDirectory(atPath: directory.path)
      check(
        repeated.count == 1 && repeated.first?.id == images.first?.id
          && repeated.first?.favorite == true && assets.count == 1, "文件和粘贴板中的同一张图复用收藏记录与单一文件")
      try work.clips.clear()
      check(FileManager.default.fileExists(atPath: images[0].content), "清空保留收藏图片")
      search("/clipboard")
      key(36)
      guard let gallery = panel.activePage as? HistoryPage else {
        check(false, "图片历史")
        return
      }
      wait { !gallery.loading }
      check(gallery.count == 1, "仅保留收藏图片")
      key(36, .command)
      key(36)
      wait { panel.modal }
      try snapshot("clip-image")
      guard let preview = view.subviews.last?.subviews.first as? NSScrollView,
        let document = preview.documentView,
        let photo = document.layer?.sublayers?.first, photo.contents != nil
      else {
        check(false, "图片预览滚动容器")
        return
      }
      let clip = preview.contentView
      let aspect = CGFloat(images[0].height) / CGFloat(images[0].width)
      check(
        abs(photo.frame.width - clip.bounds.width) < 0.5
          && abs(photo.frame.height - clip.bounds.width * aspect) <= 1
          && document.frame.width == clip.bounds.width, "图片等比铺满可用宽度，无横向滚动")
      if metrics {
        let pixels = photo.contents as! CGImage
        check(pixels.width == 320 && pixels.height == 3200, "长图按宽度解码，保留原图细节")
        check(
          document.isFlipped && clip.bounds.minY == 0
            && document.bounds.height > clip.bounds.height, "长图从顶部开始预览")
        guard
          let source = CGEvent(
            scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 1, wheel1: -132, wheel2: 0,
            wheel3: 0), let wheel = NSEvent(cgEvent: source)
        else {
          check(false, "构造触控板事件")
          return
        }
        document.scrollWheel(with: wheel)
        wait { clip.bounds.minY > 0 }
        check(clip.bounds.minX == 0, "纵向滚动不产生横移")
        document.scrollToVisible(NSRect(x: 0, y: document.bounds.maxY - 1, width: 1, height: 1))
        settle()
        check(abs(clip.bounds.maxY - photo.frame.maxY) <= 1, "长图可滚动至底部")
        key(53)
        key(36, .command)
        key(36)
        wait { panel.modal }
        settle()
        let reopened = view.subviews.last?.subviews.first as? NSScrollView
        check(reopened !== preview && reopened?.contentView.bounds.minY == 0, "关闭后重开预览回到顶部")
      }
      key(53)
      let bytes = try Data(contentsOf: fixture)
      board.clearContents()
      key(36)
      wait { board.data(forType: .png) != nil }
      check(
        board.data(forType: .png) == bytes
          && board.types?.contains(ClipboardService.replay) == true,
        "从历史回贴 PNG 保留原始字节及防重复标记")
      key(53)
      wait { panel.ready }
      check(gallery.count == 0, "离开剪贴板释放历史行")
      try work.clips.favorite(id: images[0].id)
      try work.clips.clear()
      check(!FileManager.default.fileExists(atPath: images[0].content), "清理未收藏图片文件")
    }
  }
#endif
