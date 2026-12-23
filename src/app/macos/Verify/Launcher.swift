#if VERIFY
  import AppKit
  import Bindings
  import ExtClipboard
  import Launcher

  extension Verification {
    func verifyLauncher() throws {
      let indexStart = now()
      let apps = work.files.discoverApps()
      panel.reload()
      wait { panel.ready }
      print(
        String(
          format: "初始化 %.1f ms，发现应用 %llu 个 %.1f ms", indexStart - start, apps, now() - indexStart))
      if mode == "test-window" || mode == "test-surface" {
        try verifyWindow(mode == "test-surface")
        return
      }
      let docs = tmp.appendingPathComponent("files")
      try FileManager.default.createDirectory(at: docs, withIntermediateDirectories: true)
      try Data("本地文档".utf8).write(to: docs.appendingPathComponent("设计文档.md"))
      _ = work.files.scan(roots: [docs.path])
      autoreleasepool {
        let field = TextArea(width: 756, placeholder: "", rows: 4, maxHeight: 144)
        check(field.frame.height == 106, "四行文本框初始高度")
        field.value = "第一行\n2\n3\n4"
        check(field.frame.height == 106, "四行内容不额外撑高")
        field.value += "\n"
        check(field.frame.height == 126, "末尾换行保留第五行高度")
        field.value += String(repeating: "第一段\n", count: 12)
        check(field.frame.height == 146, "最大高度只限制内框")
        field.value = ""
        check(field.frame.height == 106, "清空后恢复最小行数")
        let auto = TextArea(width: 756, placeholder: "")
        check(auto.frame.height == 46, "单行自适应输入框高度")
        auto.value = "one\ntwo\nthree"
        check(auto.frame.height == 86, "多行自适应输入框高度")
      }
      if mode == "bench" {
        try benchmark(docs)
        return
      }
      check(apps > 0, "应用发现")
      check(view.bounds.size == NSSize(width: 780, height: 520), "原生面板尺寸")
      for (name, query) in [
        ("answer", "2*(4+3)"), ("web", "//b hello"), ("empty", "vxnothing__qa"),
      ] {
        search(query)
        try snapshot(name)
      }
      search("finder")
      check(
        panel.titles.contains(where: { $0.lowercased().contains("finder") || $0.contains("访达") }),
        "真实 Finder 匹配")
      try snapshot("search")
      key(36, .command)
      check(panel.hasActions, "操作面板")
      wait { panel.metadataReady }
      try snapshot("actions")
      guard
        let menu = panel.accessibilityChildren()?.compactMap({ $0 as? NSView })
          .first(where: { $0.accessibilityRole() == .menu }),
        let options = menu.accessibilityChildren() as? [NSAccessibilityElement]
      else {
        check(false, "文件动作菜单可访问")
        return
      }
      let original = board.changeCount
      let point = NSPoint(x: menu.bounds.midX, y: menu.bounds.maxY - Style.menuRowHeight / 2)
      let outside = NSPoint(x: -1, y: point.y)
      pointer(.leftMouseDown, in: menu, at: point)
      check(
        panel.hasActions && options.count == 2 && options[1].isAccessibilitySelected()
          && options[1].accessibilityLabel() == "复制路径", "文件菜单按下只移动选中项")
      pointer(.leftMouseDragged, in: menu, at: outside)
      pointer(.leftMouseUp, in: menu, at: outside)
      check(panel.hasActions && board.changeCount == original, "移出文件菜单松开不执行")
      key(125)
      key(53)
      check(
        !panel.hasActions && !options[1].accessibilityPerformPress()
          && board.changeCount == original, "Esc 关闭文件菜单，退场时不响应过期操作")
      key(36, .command)
      key(36, .command)
      check(!panel.modal && board.changeCount == original, "再次按命令键加回车只收起文件菜单")
      key(36, .command)
      key(125)
      key(36)
      check(
        board.string(forType: .string)?.hasSuffix(".app") == true && !panel.hasActions,
        "操作面板按键复制应用路径")
      settle(2.05)
      search("sjwd")
      check(panel.titles.contains("设计文档.md"), "拼音检索文件")
      search("")
      key(126)
      check(panel.selectedTitle == "输入 / 浏览全部工具", "尾部提示与首尾循环")
      key(36)
      wait { panel.ready }
      check(
        panel.titles == work.tools.map(\.name) && !work.tools.contains { $0.hidden }, "目录顺序与可见入口一致")
      try snapshot("tools")
      check(panel.mountedRows.first == 0 && panel.allocatedRows < 12, "25 个工具只建立首屏和缓冲行")
      key(126)
      settle()
      check(
        panel.selection == 24 && panel.mountedRows.contains(24) && panel.offset > 900, "向上绕回末项并挂载末屏"
      )
      click(.leftMouseDown, at: NSPoint(x: 103, y: 403))
      check(panel.selection == 23, "末屏复用行点击仍对应倒数第二项")
      key(125)
      key(125)
      settle()
      check(panel.selection == 0 && panel.offset < 1 && panel.mountedRows.contains(0), "向下绕回首项复用首屏")
      for _ in 0..<150 { key(125) }
      settle(0.24)
      check(
        panel.selection == 0 && panel.mountedRows.contains(0) && panel.allocatedRows < 12,
        "快速连续导航不累积行控件")
      search("/calc")
      let listPosition = panel.titles.firstIndex(of: "计算器")
      check(listPosition != nil && listPosition! < 6, "筛选工具列表能定位计算器")
      let tapY = 147 + 72 * CGFloat(listPosition!)
      click(.leftMouseDown, at: NSPoint(x: 103, y: tapY))
      check(panel.selection == listPosition, "鼠标单击选择")
      click(.leftMouseDown, at: NSPoint(x: 103, y: tapY), count: 2)
      wait { panel.ready }
      check(panel.currentTool == "calculator", "鼠标双击打开计算器")
      try snapshot("calc-empty")
      search("2*(4+3)")
      check(panel.selectedTitle == "= 14", "计算结果")
      try snapshot("calculator")
      key(36)
      check(board.string(forType: .string) == "14", "复制结果到专用剪贴板")
      wait { (try? work.math.rows(input: "").first?.value) == "14" }
      search("")
      check(panel.selectedTitle == "= 14", "计算器历史")
      search("2^3")
      check(panel.titles == ["= 8", "= 14"], "即时答案排在历史上方")
      key(125)
      try snapshot("calc-history")
      key(36)
      check(
        board.string(forType: .string) == "14" && (try? work.math.rows(input: "").count) == 1,
        "回车复制历史且不重复保存")
      key(53)
      wait { panel.ready }
      check(panel.query == "/calc" && panel.selection == listPosition, "恢复查询与选中项")
      search("2^3")
      check(panel.selectedTitle == "= 8", "全局即时答案")
      panel.replaceQuery("zzz")
      key(36)
      wait { panel.ready }
      check(board.string(forType: .string) == "14", "迟到结果不能执行")
      for q in ["a", "md", "1+1", "22", "/jisq"] { panel.replaceQuery(q) }
      wait { panel.ready }
      check(panel.selectedTitle == "计算器", "快速输入与混拼")
      search("//example.org")
      check(panel.selectedTitle == "打开链接", "网址识别")
      search("//b hello")
      check(panel.selectedTitle == "Bing 搜索", "网页模式")
      try verifyNotes()
      try verifyClipboard(docs)
      panel.appearance = NSAppearance(named: .darkAqua)
      search("/")
      try snapshot("dark")
      panel.makeFirstResponder(input)
      if let editor = input.currentEditor() as? NSTextView {
        editor.setMarkedText(
          "ji", selectedRange: NSRange(location: 2, length: 0),
          replacementRange: NSRange(location: NSNotFound, length: 0))
        check(panel.composing, "输入法预编辑")
        editor.insertText("计算器", replacementRange: NSRange(location: NSNotFound, length: 0))
        wait { panel.ready }
        check(!panel.composing && panel.titles.contains("计算器"), "提交中文")
      }
      print("\(passed) 项通过")
    }

    private func benchmark(_ docs: URL) throws {
      print(String(format: "空载 footprint %.2f MiB", memory()))
      // 只构造一次目录路径，避免测试准备阶段把五万个临时 NSURL 留在自动释放池里。
      try prepareIndex(docs)
      let cases = [
        "sa", "term", "jisq", "/", "/js", "中文", "2*3+1", "md", "project", "sjwd", "swift", "-237",
        "zzzzz", "剪贴", "code", "finder",
      ]
      var queryTimes = [Double]()
      var counts = 0
      for i in 0..<1100 {
        let q = cases[i % cases.count]
        work.engine.clearCache()
        let t = now()
        let hits = work.engine.query(input: q, ticket: Ticket(), english: false).hits
        if i >= 100 { queryTimes.append(now() - t) }
        counts += hits.count
      }
      check(counts > 0, "查询返回真实结果")
      report("Rust 检索及绑定往返（无缓存）", queryTimes)
      let backspace = ["s", "sw", "swi", "swif", "swift"]
      for cached in [false, true] {
        for q in backspace {
          _ = work.engine.query(input: q, ticket: Ticket(), english: false)
        }
        var returns = [Double]()
        for i in 0..<1000 {
          let q = backspace[backspace.count - 1 - i % backspace.count]
          if !cached { work.engine.clearCache() }
          let t = now()
          _ = work.engine.query(input: q, ticket: Ticket(), english: false)
          returns.append(now() - t)
        }
        report(cached ? "删字回退及绑定往返" : "同词重查及绑定往返", returns)
      }
      print(String(format: "检索阶段高水位 %.2f MiB", peakMemory()))
      var updateWork = [Double]()
      var updates = [Double]()
      var commits = [Double]()
      var trend = [Double]()
      for i in 0..<50 {
        work.engine.clearCache()
        autoreleasepool {
          for q in cases {
            let t = now()
            search(q)
            view.layoutSubtreeIfNeeded()
            updates.append(now() - t)
            updateWork.append(panel.listMilliseconds)
            view.displayIfNeeded()
            CATransaction.flush()
            commits.append(now() - t)
          }
          for dest in ["/calc", "/notes", "/clipboard"] {
            search(dest)
            key(36)
            wait { panel.ready && ((panel.activePage as? HistoryPage)?.loading != true) }
            settle(0.005)
            key(53)
            wait { panel.ready }
          }
          search("")
        }
        settle(0.01)
        trend.append(memory())
        if i % 10 == 9 { print(String(format: "第 %d 轮 %.2f MiB", i + 1, memory())) }
      }
      report("主线程列表更新", updateWork)
      report("输入到离屏列表布局", updates)
      report("输入到离屏图层提交", commits)
      print(
        String(
          format: "50 轮 footprint 第 6–10 轮中位数 %.2f MiB，末 5 轮 %.2f MiB，峰值采样 %.2f MiB",
          trend[5..<10].sorted()[2], trend.suffix(5).sorted()[2], trend.max()!))
    }
  }
#endif
