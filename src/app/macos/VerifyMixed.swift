#if VERIFY
  import AppKit
  import Bindings
  import ExtClipboard
  import ExtNotes
  import Launcher

  func residentBreakdown() -> String {
    let task = vmUsage()
    var stats = malloc_statistics_t()
    malloc_zone_statistics(nil, &stats)
    return String(
      format: "堆 %.2f，压缩 %.2f，可复用 %.2f，图形 %.2f",
      Double(stats.size_in_use) / 1_048_576, Double(task.compressed) / 1_048_576,
      Double(task.reusable) / 1_048_576,
      Double(task.ledger_tag_graphics_footprint + task.ledger_tag_graphics_footprint_compressed)
        / 1_048_576)
  }
  extension Verification {
    func verifyBinding() {
      for count in [0, 12, 56] {
        let hits = (0..<count).map { i in
          let title = "界面设计草稿 \(i) – 2026.md"
          let path = "/Users/fixture/Projects/Design/Document Library/" + title
          return Hit(
            owner: "search", identity: path, title: title, detail: path, kind: .file, value: "",
            icon: "file-text-line")
        }
        let queue = DispatchQueue(label: "voidnix.verify.binding", qos: .userInteractive)
        var samples = [Double]()
        var scheduled = [Double]()
        var lengths = 0
        for i in 0..<1050 {
          let start = now()
          let rows = fixtureRoundtrip(hits: hits).hits
          let end = now()
          lengths += rows.count
          if i >= 50 { samples.append(end - start) }
          // 故意包含主线程提交与回收结果，区分绑定成本与调度尾延迟。
          var ready = false
          let commit: @MainActor @Sendable ([Hit]) -> Void = { rows in
            if i >= 50 { scheduled.append(now() - end) }
            lengths += rows.count
            ready = true
          }
          queue.async {
            let rows = fixtureRoundtrip(hits: hits).hits
            DispatchQueue.main.async { commit(rows) }
          }
          wait { ready }
        }
        check(lengths == 2100 * count, "\(count) 行传输数量一致")
        report("绑定双向 \(count) 行", samples)
        report("绑定及线程切换 \(count) 行", scheduled)
      }
    }

    private static let historyCount = 500
    private func historyText(_ index: Int) -> String { "剪贴板历史 \(index) - project" }

    func prepareIndex(_ docs: URL) throws {
      let prefix = docs.path + "/"
      for i in 0..<49_999 {
        let name = (i % 11 == 0 ? "设计文档" : "Project") + "-\(i)" + (i % 2 == 0 ? ".md" : ".swift")
        let fd = Darwin.open(prefix + name, O_WRONLY | O_CREAT | O_EXCL, 0o600)
        guard fd >= 0 else { throw CocoaError(.fileWriteUnknown) }
        Darwin.close(fd)
      }
      print(String(format: "准备文件后 %.2f MiB", memory()))
      for i in 0..<Self.historyCount {
        _ = try work.clips.insert(
          clip: Clip(
            id: 0, kind: "text", content: historyText(i), source: "Voidnix", time: 0,
            favorite: false, size: 0, width: 0, height: 0))
      }
      let t = now()
      let total = work.files.scan(roots: [docs.path])
      check(total == 50_000, "实际扫描 50,000 个文件")
      print(String(format: "索引构建 %.2f ms，索引和 500 条记录 footprint %.2f MiB", now() - t, memory()))
    }

    // 与实际激活共享导航、焦点、布局和资源释放。测试不把窗口置前，不安装全局监听。
    func verifyMixed() throws {
      let env = ProcessInfo.processInfo.environment
      let rounds = Int(env["VOIDNIX_MIX_ROUNDS"] ?? "") ?? 50
      let pause = Int(env["VOIDNIX_IDLE_SECONDS"] ?? "") ?? 60
      precondition(
        (NSApp.activationPolicy() == .prohibited || ReplaySurface.enabled) && rounds >= 0
          && pause >= 0)
      check(work.tools.count == 25, "同进程装配全部可见入口")
      let monitor = env["VOIDNIX_MONITOR_BOARD"] == "1"
      if monitor { work.clipboard.monitor(true) }
      if rounds > 0 {
        let docs = try tmp.appendingPathComponent("files").privateDirectory()
        try Data("本地文档".utf8).write(to: docs.appendingPathComponent("设计文档.md"))
        try prepareIndex(docs)
        try cycle(rounds, monitor: monitor)
      }
      settle(1)
      sampleIdle(seconds: pause)
      check(!panel.isVisible && !panel.isKeyWindow, "压测期间窗口保持离屏")
    }

    func cycle(_ rounds: Int, monitor: Bool = false) throws {
      // 轮换首个工具可区分进程首次绘制和扩展自身的分配，同一轮仍覆盖完整集合。
      var tools = work.tools
      let start = ProcessInfo.processInfo.environment["VOIDNIX_MIX_START"]
      if let start {
        guard let index = tools.firstIndex(where: { $0.id == start }) else {
          throw CocoaError(.validationMissingMandatoryProperty)
        }
        tools = Array(tools[index...] + tools[..<index])
      }
      let held = NSMapTable<NSString, AnyObject>.strongToWeakObjects()
      let expressions = [
        "time": "1712345678", "ip": "192.0.2.1", "uuid": "", "base64": "SGVsbG8=",
        "calculator": "2*3+1", "currency": "25 USD", "clipboard": "project",
      ]
      var commits = [Double]()
      var visits = [Double]()
      var trends = [Double]()
      for i in 1...rounds {
        try autoreleasepool {
          // 让真实定时器跨过查询、换页与隐藏。每十轮重新复制一条已有记录。
          let copied = monitor && i % 10 == 1 ? historyText(i / 10 % Self.historyCount) : nil
          if let copied {
            board.clearContents()
            board.setString(copied, forType: .string)
            board.setString("", forType: .voidnixSource)
          }
          if i % 5 == 1 { panel.appearance = NSAppearance(named: i % 10 == 1 ? .aqua : .darkAqua) }
          autoreleasepool {
            panel.present()
            for q in ["/", "jisq", "project", "sjwd", "2+3*4", "//b hello", ""] {
              let t = now()
              search(q)
              view.layoutSubtreeIfNeeded()
              view.displayIfNeeded()
              CATransaction.flush()
              commits.append(now() - t)
            }
          }
          if i == 1 && start != nil { print("首页 " + residentBreakdown()) }
          for tool in tools {
            autoreleasepool {
              let t = now()
              panel.present(tool.id)
              if let query = expressions[tool.id] { panel.replaceQuery(query) }
              wait { panel.ready && (panel.activePage as? HistoryPage)?.loading != true }
              if let page = panel.activePage {
                held.setObject(page, forKey: tool.id as NSString)
                if let note = page as? NotesPage { render(note, first: i == 1) }
              }
              settle(0.004)
              CATransaction.flush()
              visits.append(now() - t)
              if i == 1 { check(panel.currentTool == tool.id, "离屏挂载 " + tool.id) }
              if i == 1 && start != nil { print(tool.id + " " + residentBreakdown()) }
              for screen in tool.screens {
                panel.showScreen(screen.id)
                settle(0.003)
                if i == 1 {
                  check(panel.currentScreen == screen.id, "切入 " + tool.id + "." + screen.id)
                  if start != nil { print(screen.id + " " + residentBreakdown()) }
                }
                panel.showScreen(nil)
              }
              if i == 1 {
                print(String(format: "首轮 %@ %.2f MiB，峰值 %.2f", tool.id, memory(), peakMemory()))
              }
            }
          }
          autoreleasepool {
            panel.present()
            wait { panel.ready }
            panel.dismiss()
            CATransaction.flush()
          }
          settle(0.35)
          if let copied {
            wait { work.clips.recentlyCopied() == copied }
            let rows = try work.clips.list(
              query: copied, kind: "text", favorites: false, english: false)
            check(rows.count == 1 && rows.first?.content == copied, "计时器捕获并去重，第 \(i) 轮")
          }
          trends.append(memory())
          let pages = held.keyEnumerator().allObjects.compactMap { $0 as? String }
            .filter { held.object(forKey: $0 as NSString) != nil }.sorted()
          print(
            String(
              format: "混合第 %d 轮 %.2f MiB，峰值 %.2f，页面 %@", i, trends.last!, peakMemory(),
              pages.joined(separator: " ")))
          if i == 1 || i % 10 == 0 { print(residentBreakdown()) }
        }
      }
      report("混合输入到离屏提交", commits)
      report("切入工具含布局等待", visits)
      if rounds >= 15 {
        let start = trends[5..<10].sorted()[2]
        let end = trends.suffix(5).sorted()[2]
        print(
          String(
            format: "混合第 6–10 轮中位数 %.2f MiB，末五轮 %.2f MiB，变化 %.2f%%", start, end,
            100 * (end / start - 1)))
      }
    }

    private func render(_ note: NotesPage, first: Bool) {
      if let editor = note.editor as? NSTextView, !(editor is MarkdownView) {
        if first {
          let text = String(
            repeating:
              "# 混合使用\n\n**Markdown** 与 [链接](https://example.org)\n\n- 一\n- 二\n\n```swift\nlet item = 42\n```\n\n",
            count: 40)
          editor.insertText(text, replacementRange: NSRange(location: 0, length: 0))
        }
        note.togglePreview()
      }
      guard let preview = note.editor as? MarkdownView else {
        check(false, "预览挂载")
        return
      }
      wait { preview.ready }
      if first { check(preview.string.contains("let item = 42"), "长文预览包含代码块") }
      note.togglePreview()
    }

    func sampleIdle(seconds: Int) {
      let initial = usage()
      let start = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      print(String(format: "空闲开始 %.2f MiB", memory()))
      for offset in stride(from: 0, to: seconds, by: 60) {
        let step = min(60, seconds - offset)
        RunLoop.current.run(until: Date(timeIntervalSinceNow: Double(step)))
        let elapsed = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - start
        var info = proc_taskinfo()
        let size = Int32(MemoryLayout.size(ofValue: info))
        let result = proc_pidinfo(getpid(), PROC_PIDTASKINFO, 0, &info, size)
        let end = usage()
        print(residentBreakdown())
        print(
          String(
            format: "空闲 %d 秒 %.2f MiB，累计 CPU %.2f ms，包唤醒 %llu，中断唤醒 %llu，线程 %d",
            offset + step, memory(), Double(elapsed) / 1_000_000,
            end.ri_pkg_idle_wkups - initial.ri_pkg_idle_wkups,
            end.ri_interrupt_wkups - initial.ri_interrupt_wkups,
            result == size ? info.pti_threadnum : -1))
      }
    }
  }
#endif
