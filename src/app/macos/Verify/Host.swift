#if VERIFY
  import AppKit
  import Bindings
  import Launcher
  import ExtAwake
  import ExtClipboard
  import ExtSettings
  import Synchronization

  private final class WorkFeed: WorkTaskProtocol {
    private let events: Mutex<ArraySlice<WorkProgress>>
    init(_ events: WorkProgress...) { self.events = Mutex(events[...]) }
    func next() async -> WorkProgress? { events.withLock { $0.popFirst() } }
    func cancel() { events.withLock { $0.removeAll() } }
    func shutdown() async { cancel() }
  }

  private final class UnmarkableItem: NSPasteboardItem {
    override func setString(_ string: String, forType type: NSPasteboard.PasteboardType) -> Bool {
      type == .string && super.setString(string, forType: type)
    }
  }

  extension Verification {
    func verifyHost() throws {
      check(
        ServiceError.Failed(reason: "服务失败").localizedDescription == "服务失败"
          && StorageError.Failure(reason: "保存失败").localizedDescription == "保存失败"
          && StorageError.Stale.localizedDescription == "记录已失效", "服务与存储异常不显示绑定类型名")
      let conflict = ServiceError.ConfigChanged(version: nil)
      check(conflict.localizedDescription == "配置已在外部更改", "保留中文配置冲突提示")
      Language.english = true
      check(
        StorageError.Stale.localizedDescription == "This record is no longer available."
          && StorageError.InvalidPath.localizedDescription
            == "The database or journal path is unavailable."
          && conflict.localizedDescription == "Settings changed on disk.", "错误类型按当前语言显示")
      let background = try replay {
        await Task.detached { StorageError.Stale.localizedDescription }.value
      }
      check(background == StorageError.Stale.localizedDescription, "后台读取错误详情与界面使用同一语言")
      let detail = "SQLite " + String(repeating: "detail ", count: 100)
      check(
        ServiceError.Failed(reason: detail).localizedDescription == detail
          && StorageError.Failure(reason: detail).localizedDescription == detail, "英文环境完整保留系统和服务详情")
      Language.english = false
      check(!work.settings.system.production, "隔离验证不启用日常快捷键或采集")
      let ids = work.installed.all.map { $0.tool.id }
      check(ids.count == 26 && Set(ids).count == ids.count, "装配 26 个独立扩展")
      check(work.tools.count == 25 && !work.tools.contains { $0.id == "search" }, "可见扩展 25 个")
      check(work.menuSections.map(\.order) == [30, 40, 110, 160], "菜单按扩展贡献顺序合并")
      check(work.shortcuts.count == 8 && Set(work.shortcuts.map(\.id)).count == 8, "主键和七个扩展快捷键")
      verifyPresentation()
      verifyButtons()
      let helper = try Process(helper: "VisionReader")
      check(
        helper.environment?["PATH"] == "/usr/bin:/bin:/usr/sbin:/sbin"
          && helper.environment?["HOME"] == ProcessInfo.processInfo.environment["HOME"]
          && helper.environment?["VOIDNIX_METRICS"] == nil
          && helper.environment?["HTTPS_PROXY"] == nil
          && helper.executableURL?.lastPathComponent == "VisionReader", "辅助进程使用独立环境")
      try verifyWorkTask()
      try verifyInstance()
      try verifyDataGuard()
      try verifyPartialStartup()
      try verifyDocuments()
      try verifyMenu()
      try verifyCatalog()
      try verifySearch()
      try verifyBackspace()
      verifyPasteTarget()
      try verifyKeys()
      try verifyNoteConflicts()
      print("宿主验证通过 \(passed) 项")
    }

    private func verifyPresentation() {
      var shows = 0
      var dismissals = 0
      let probe = Panel(
        tools: [], onShow: { _ in shows += 1 },
        provider: { _, _, _ in SearchBatch(hits: [], pending: nil) })
      probe.pasteboard = board
      probe.onDismiss = { dismissals += 1 }
      probe.present()
      probe.present()
      probe.dismiss()
      probe.dismiss()
      check(shows == 2 && dismissals == 1, "每次唤起只通知一次，重复隐藏不重复清理")
    }

    private func verifyButtons() {
      var fired = 0
      let b = Button("add-line") { fired += 1 }
      view.addSubview(b)
      defer { b.removeFromSuperview() }
      func mouse(_ kind: NSEvent.EventType, inside: Bool = true) {
        pointer(
          kind, in: b, at: NSPoint(x: inside ? b.bounds.midX : b.bounds.maxX + 10, y: b.bounds.midY)
        )
      }
      mouse(.leftMouseDown)
      check(fired == 0, "按下普通按钮暂不执行")
      mouse(.leftMouseDragged, inside: false)
      mouse(.leftMouseUp, inside: false)
      check(fired == 0, "移出按钮松开取消")
      mouse(.leftMouseDown)
      mouse(.leftMouseDragged, inside: false)
      mouse(.leftMouseDragged)
      mouse(.leftMouseUp)
      check(fired == 1, "拖回按钮内松开仅触发一次")
      mouse(.leftMouseDown)
      b.enabled = false
      mouse(.leftMouseUp)
      check(!b.accessibilityPerformPress() && fired == 1, "禁用时鼠标和辅助功能均不触发")
      b.enabled = true
      check(b.accessibilityPerformPress() && fired == 2, "辅助功能使用相同按钮动作")
    }

    private func verifySearch() throws {
      let data = try Data(contentsOf: URL(fileURLWithPath: "tests/search-reference.json"))
      let reference = try JSONSerialization.jsonObject(with: data) as! [String: Any]
      var diff = [String]()
      let cases = reference["scores"] as! [[Any]]
      for row in cases {
        let text = row[0] as! String
        let q = row[1] as! String
        let expected = row[2] as! Int
        let value = fixtureScore(text: text, query: q)
        if value != expected { diff.append("打分 \(text) · \(q) · \(value) → \(expected)") }
      }
      print("逐字段 \(cases.count) 项，差异 \(diff.count)")
      for (i, queries) in (reference["rankings"] as! [[[String: Any]]]).enumerated() {
        Language.english = i == 1
        let entries = work.installed.all.map(\.tool)
        let rates = CurrencyBook()
        var warm = false
        let first = rates.lookup(input: "1 USD", inside: false, english: Language.english)
        Task {
          _ = await first.pending?.complete(ticket: Ticket())
          warm = true
        }
        wait { warm }
        let engine = Engine(
          files: try FileIndex(path: ":memory:"), clips: try ClipboardStore(path: ":memory:"),
          math: work.math,
          rates: rates, tools: entries.map(\.entry))
        let start = diff.count
        for item in queries {
          let q = item["q"] as! String
          let expected = item["order"] as! [String]
          let ids = engine.query(input: "/" + q, ticket: Ticket(), english: Language.english).hits
            .map(\.owner)
          if ids != expected {
            diff.append(
              "工具 \(i) · \(q) · \(ids.joined(separator:",")) → \(expected.joined(separator:","))")
          }
        }
        print("工具列表 \(i) · \(queries.count) 项，差异 \(diff.count-start)")
        let samples = (reference["global"] as! [[[String: Any]]])[i]
        let offset = diff.count
        for item in samples {
          let q = item["q"] as! String
          let expected = item["rows"] as! [[String]]
          let batch = engine.query(input: q, ticket: Ticket(), english: Language.english)
          let rows = batch.hits.map { [$0.owner, $0.title, $0.detail] }
          if rows != expected || batch.pending != nil {
            let index = zip(rows, expected).prefix { $0.0 == $0.1 }.count
            let old =
              expected.indices.contains(index) ? expected[index].joined(separator: " ") : "∅"
            let new = rows.indices.contains(index) ? rows[index].joined(separator: " ") : "∅"
            diff.append("全局 \(i) · \(q) · 第 \(index+1) 行 \(new) → \(old)")
          }
        }
        print("全局结果 \(i) · \(samples.count) 项，差异 \(diff.count-offset)")
      }
      Language.english = false
      let files = reference["files"] as! [[String: String]]
      let missed = files.filter { !panel.matchesFile($0) }
      print("图标与父路径 \(files.count) 项，差异 \(missed.count)")
      for item in missed { diff.append("文件 \(item["path"]!) · \(item["icon"]!)") }
      let links = reference["links"] as! [[String: String]]
      let start = diff.count
      for item in links {
        let input = item["input"]!
        let url = item["url"]!
        let target = panel.webTarget(input)
        if target != url { diff.append("网页 \(input) · \(target) → \(url)") }
      }
      print("网页 \(links.count) 项，差异 \(diff.count-start)")
      for error in diff { print(error) }
      check(diff.isEmpty, "拼音、两种语言的工具列表、全局混排与网页目标逐项一致")
    }
    private func verifyPasteTarget() {
      panel.present()
      wait { panel.ready }
      check(board.name != .general && panel.pasteboard.name == board.name, "测试仅使用独立剪贴板")
      let first = panel.pasteTarget()!
      let version = board.changeCount
      check(
        panel.copy("newer") && board.pasteboardItems?.count == 1
          && board.pasteboardItems?.first?.types.contains(.voidnixSource) == true,
        "文本与来源标记同一项写入")
      let stale = NSPasteboardItem()
      stale.setString("stale", forType: .string)
      check(
        !board.writeItem(stale, replacing: version) && board.string(forType: .string) == "newer",
        "旧代次写入不清空新内容")
      let unchanged = board.changeCount
      let hidden = UnmarkableItem(text: "fixture", concealed: true)
      let plain = UnmarkableItem(text: "fixture")
      check(
        hidden == nil && plain != nil && !board.writeItem(hidden, replacing: unchanged)
          && !board.writeItem(plain, replacing: unchanged)
          && board.changeCount == unchanged && board.string(forType: .string) == "newer",
        "敏感或来源标记失败时保留原内容和代次")
      var done = false
      Task {
        let changed = await panel.paste(.text("obsolete", concealed: true), to: first)
        check(!changed && board.string(forType: .string) == "newer", "读取期间的新复制优先")
        let second = panel.pasteTarget()!
        panel.dismiss()
        panel.present()
        let current = panel.pasteTarget()!
        let switched = await panel.paste(.text("obsolete", concealed: true), to: second)
        check(!switched && board.string(forType: .string) == "newer", "重新唤起后不再提交上次粘贴")
        let pasted = await panel.paste(.text("current"), to: current)
        check(
          pasted && board.string(forType: .string) == "current"
            && board.types?.contains(.concealed) == false, "目标和剪贴板未变时只写当前普通文本")
        done = true
      }
      wait { done }
    }

    private func verifyBackspace() throws {
      let word = "trial8query"
      let body = word + "-history"
      let root = try tmp.appendingPathComponent("Session").privateDirectory()
      let file = root.appendingPathComponent(word + ".txt")
      try Data().write(to: file)
      let index = work.files
      _ = index.scan(roots: [root.path])
      _ = try work.clips.insert(
        clip: Clip(
          id: 0, kind: "text", content: body, source: "Trial", time: 0, favorite: false, size: 0,
          width: 0, height: 0))
      panel.present()
      search(word)
      check(panel.titles == [file.lastPathComponent, body], "会话内同词召回文件与历史")
      search(word + "1")
      search(word)
      check(panel.titles == [file.lastPathComponent, body], "删字返回相同结果")
      try work.clips.clear()
      search(word)
      check(panel.titles == [file.lastPathComponent], "历史清空后回退不显示旧剪贴板")
      key(36, .command)
      wait { panel.metadataReady }
      check(panel.hasActions, "文件操作面板读取本轮目标")
      let before = board.changeCount
      try FileManager.default.moveItem(at: file, to: root.appendingPathComponent("moved.txt"))
      key(125)
      key(36)
      check(!panel.hasActions && board.changeCount == before, "操作期间文件消失时不写旧路径")
      _ = index.scan(roots: [])
      search(word)
      check(panel.titles.isEmpty, "索引替换使旧结果失效")
      search("/")
      key(125)
      key(125)
      let selected = panel.selection
      search("/a")
      check(selected == 2 && panel.selection == selected, "工具列表逐字筛选保留有效行号")
      search("/calculator")
      check(panel.selection == 0, "筛选后行号越界回到第一行")
      search("a")
      key(125)
      search("i")
      check(panel.selection == 1, "全局逐字输入保留有效行号")
      search("/")
      check(panel.selection == 0, "从全局进入工具列表回到第一项")
      search("搜索")
      check(panel.titles.prefix(2) == ["AI Agent", "搜索"], "全局同分按注册顺序保留隐藏入口")
      key(125)
      check(panel.selectedTitle == "搜索", "可以选中搜索入口")
      key(36)
      wait { panel.ready }
      check(panel.currentTool == "search", "可从全局结果进入应用和文件专属查询")
      key(53)
      wait { panel.ready }
      check(panel.currentTool == nil && panel.query == "搜索", "退出后恢复全局查询")
      search("")
      check(!panel.titles.contains("搜索"), "默认最近屏不暴露隐藏入口")
      panel.dismiss()
    }

    private func verifyCatalog() throws {
      let path = URL(fileURLWithPath: "tests/reference.json")
      let catalog =
        try JSONSerialization.jsonObject(with: Data(contentsOf: path)) as! [[[String: Any]]]
      let docs = try tmp.appendingPathComponent("Reference").privateDirectory()
      let name = "voidsample8391"
      let file = docs.appendingPathComponent(name + ".md")
      try Data().write(to: file)
      _ = work.files.scan(roots: [docs.path])
      _ = try work.clips.insert(
        clip: Clip(
          id: 0, kind: "text", content: name, source: "trial", time: 0, favorite: false, size: 0,
          width: 0, height: 0))
      let hits = work.engine.query(input: name, ticket: Ticket(), english: false).hits
      let sources = Set(hits.map(\.owner)).union(work.tools.filter(\.hasSearch).map(\.id))
      let expected = Set(
        catalog[0].compactMap { $0["dynamic"] as? Bool == true ? $0["id"] as? String : nil })
      check(sources == expected && sources.count == 8, "文件、剪贴板和六个扩展的查询来源完整")
      try verifyResultActions(file)
      defer { Language.english = false }
      var mismatches: [String] = []
      for (index, records) in catalog.enumerated() {
        Language.english = index == 1
        let actual = Dictionary(
          uniqueKeysWithValues: work.installed.all.map { ($0.tool.id, $0.tool) })
        check(Set(actual.keys) == Set(records.map { $0["id"] as! String }), "逐个核对扩展目录")
        for row in records {
          guard let id = row["id"] as? String, let tool = actual[id] else { continue }
          autoreleasepool { mismatches += panel.compare(tool, to: row) }
        }
      }
      for mismatch in mismatches { print("差异", mismatch) }
      check(mismatches.isEmpty, "两种语言的扩展入口、页面、附件、键位和子屏与现版相符")
    }

    private func verifyResultActions(_ file: URL) throws {
      let name = file.deletingPathExtension().lastPathComponent
      panel.present()
      search(name)
      work.settings.setEnglish(true)
      defer { work.settings.setEnglish(false) }
      wait { panel.ready }
      check(
        panel.titles == [file.lastPathComponent, name] && panel.selection == 0,
        "切换语言重建目录后保留文件和剪贴板结果")
      // 移走索引中的文件，只走打开失败分支，不启动外部应用。
      try FileManager.default.removeItem(at: file)
      let notices = panel.noticeCount
      key(36)
      check(panel.noticeCount == notices + 1, "隐藏搜索工具只执行一次文件打开动作")
      key(125)
      key(36)
      wait { board.string(forType: .string) == name }
      check(board.types?.contains(ClipboardService.replay) == true, "全局历史结果由剪贴板工具回贴")
      panel.present()
      search("23*17")
      key(36)
      wait { (try? work.math.rows(input: "").first?.value) == "391" }
      check(
        board.string(forType: .string) == "391" && panel.noticeCount == notices + 2,
        "重新唤起后全局计算结果只复制一次并写入历史")
    }

    private func verifyKeys() throws {
      let bindings = panel.keys
      check(work.shortcuts.allSatisfy { !bindings.registered($0.id) }, "预览默认不注册全局按键")
      check(
        KeyStroke("Alt+C")?.code == 8 && KeyStroke(code: 8, flags: .option)?.token == "Alt+C",
        "物理 C 不受 Option 合成字符影响")
      for token in [
        "Alt+Space", "Alt+Tab", "Shift+;", "CommandOrControl+Control+Alt+ArrowUp", "Alt+Numpad1",
        "Control+F19", "Alt+1", "Alt+\\",
      ] {
        check(KeyStroke(token)?.token == token, "键位双向转换 " + token)
      }
      check(
        KeyStroke("Alt+1") != KeyStroke("Alt+Numpad1") && KeyStroke("Alt+Alt+3") == nil
          && KeyStroke("Alt+") == nil, "小键盘独立，拒绝非法组合")
      check(bindings.enable("home", true) && bindings.enable("clipboard", true), "模拟系统接受默认主键和剪贴板键")
      check(panel.open("settings"), "打开快捷键设置")
      key(125)
      key(125)
      func begin() {
        key(36)
        precondition(panel.recordingShortcut && !panel.modal)
      }
      begin()
      bindings.simulate("clipboard")
      check(
        !panel.recordingShortcut && panel.currentTool == "settings"
          && bindings.conflicts.contains("home")
          && bindings.label("home") == "⌥Space" && bindings.registered("home"),
        "录入已注册热键不执行原动作，冲突保留主键")
      try snapshot("settings-conflict")
      bindings.reserve(KeyStroke("Alt+F5")!)
      begin()
      key(96, .option)
      check(
        bindings.registered("home") && bindings.label("home") == "⌥Space"
          && work.settings.shortcuts["home"] == nil,
        "外部占键失败不改变已注册键或持久化配置")
      begin()
      key(49, [.control, .option])
      check(
        bindings.conflicts.isEmpty && bindings.label("home") == "⌃⌥Space"
          && work.settings.shortcuts["home"] == "Control+Alt+Space", "换键成功后清除冲突并保存")
      begin()
      bindings.receive(1)
      check(panel.recordingShortcut, "迟到的上一代快捷键不触发录制")
      bindings.simulate("home")
      check(!panel.recordingShortcut && bindings.label("home") == "⌃⌥Space", "录入同一组合不丢失注册")
      begin()
      key(51)
      check(
        bindings.label("home").isEmpty && !bindings.registered("home")
          && work.settings.shortcuts["home"] == "",
        "删除清空主键并注销")
      try snapshot("settings-key-empty")
      begin()
      key(49, .option)
      check(bindings.registered("home") && work.settings.shortcuts["home"] == nil, "恢复默认键不保留覆盖")
      begin()
      key(36)
      check(!panel.recordingShortcut && bindings.label("home") == "⌥Space", "回车取消录制")
      begin()
      key(8, [.control, .option, .command, .shift])
      check(bindings.label("home") == "⌃⌥⇧C", "最多保留三个修饰键")
      begin()
      key(49, .option)
      begin()
      check(panel.open("notes") && !panel.recordingShortcut, "离开设置结束录制")
      check(
        bindings.enable("home", false) && bindings.enable("clipboard", false)
          && !bindings.registered("clipboard"), "显式关闭释放注册")
      bindings.reserve(KeyStroke("Alt+Space")!)
      check(!bindings.enable("home", true) && !work.settings.onboarded, "模拟启动时主键被外部应用占用")
      check(work.begin() && panel.modal, "首次启动先展示引导")
      key(53)
      check(work.settings.onboarded && panel.modal, "引导关闭后展示冲突，保留设置入口")
      try snapshot("host-conflict")
      key(36)
      check(!panel.modal && panel.currentTool == "settings", "从冲突卡片进入设置")
      check(work.begin() && panel.modal, "非首次启动直接提示冲突")
      key(53)
      check(!panel.modal && bindings.conflicts.contains("home"), "稍后处理会保留设置行提示")
      bindings.enable("home", false)
      check(work.begin() && !panel.modal, "无冲突的独立预览仍打开主窗，不重复展示初始引导")
    }

    func flushEdits(resolving choice: DocumentConflict.Choice? = nil) -> Bool {
      var saved: Bool?
      Task {
        do {
          try await PendingEdits.flush()
          saved = choice == nil
        } catch let conflict as DocumentConflict {
          guard let choice else {
            saved = false
            return
          }
          do {
            try await conflict.resolve(choice)
            saved = true
          } catch { saved = false }
        } catch { saved = false }
      }
      wait { saved != nil }
      return saved == true
    }

    private func verifyDocuments() throws {
      struct Options: Codable, Sendable, Equatable {
        var enabled = false
        var limit = 10
      }
      let dir = try tmp.appendingPathComponent("DocumentsTrial").privateDirectory()
      let path = dir.appendingPathComponent("data.json")
      let old = Data(#"{"limit":20}"#.utf8)
      try old.write(to: path)
      func preferences() throws -> Document<Options> {
        try replay {
          try await Document(preferences: dir, filename: "data.json", initial: Options())
        }
      }
      let prefs = try preferences()
      let unchanged = try Data(contentsOf: path)
      check(prefs.value == Options(limit: 20) && unchanged == old, "仅补齐缺失偏好，读取不覆盖原件")
      for json in [#"{"enabled":1,"limit":"bad"}"#, "{"] {
        let bytes = Data(json.utf8)
        try bytes.write(to: path)
        do {
          _ = try preferences()
          check(false, "拒绝错误配置")
        } catch {
          let after = try Data(contentsOf: path)
          check(after == bytes, "保留无法解码的原文件")
        }
      }
      let linked = dir.appendingPathComponent("link")
      try FileManager.default.createSymbolicLink(at: linked, withDestinationURL: path)
      do {
        _ = try Document(text: linked)
        check(false, "禁止读取链接到外面的笔记")
      } catch { check(true, "禁止读取链接到外面的笔记") }

      let sibling = dir.appendingPathComponent("sibling")
      try FileManager.default.linkItem(at: path, to: sibling)
      do {
        _ = try Document(text: sibling)
        check(false, "拒绝其他应用数据的硬链接")
      } catch { check(true, "拒绝其他应用数据的硬链接") }

      let blocked = dir.appendingPathComponent("blocked")
      let target = blocked.appendingPathComponent("note.md")
      let note = try Document(text: target)
      try Data().write(to: blocked)
      var reason: String?
      note.failure = { reason = $0 }
      note.value = "未保存"
      note.save()
      wait { reason != nil }
      check(!flushEdits(), "退出检查能识别异步写入失败")
      try FileManager.default.moveItem(at: blocked, to: dir.appendingPathComponent("moved"))
      check(flushEdits(), "解决路径冲突后重试成功")
      let recovered = try Document(text: target)
      check(recovered.value == "未保存", "错误后仍能取回未落盘的内容")

      let finishing = NSObject()
      PendingEdits.track(finishing) {
        PendingEdits.track(finishing, nil)
        note.value = "服务收尾"
      }
      let flushed = flushEdits()
      let latest = try Document(text: target)
      check(flushed && latest.value == note.value, "收尾期间新加入的编辑在同一轮保存")

      let other = dir.appendingPathComponent("other")
      let retryPath = other.appendingPathComponent("note.md")
      let blockedNote = try Document(text: retryPath)
      try Data().write(to: other)
      blockedNote.value = "留待重试"
      note.value = "独立保存"
      let partial = flushEdits()
      let saved = try Document(text: target)
      check(!partial && saved.value == note.value, "一个写者失败不阻塞其他编辑落盘")
      try FileManager.default.removeItem(at: other)
      check(flushEdits(), "恢复后只重试未写入的文档")
      let retried = try Document(text: retryPath)
      check(retried.value == blockedNote.value, "重试保存最后一次编辑")
      for i in 0...50 {
        note.value = "新内容 \(i)\nUnicode e\u{301} 记事本\n"
        if i % 7 == 0 { note.save() }
      }
      check(flushEdits(), "连续合并写入后立刻退出")
      let final = try Data(contentsOf: target)
      check(
        final == Data(note.value.utf8) && isPrivateFile(target),
        "旧回调不覆盖最后一次修改，纯文本逐字节相同且仅本人可读")
      let extra = try FileManager.default.contentsOfDirectory(atPath: blocked.path)
      check(extra == ["note.md"], "原子替换后没有临时文件残留")
    }
    private func verifyDataGuard() throws {
      let files = FileManager.default
      let root = try tmp.appendingPathComponent("startup").privateDirectory()
      let marker = root.appendingPathComponent(".native-data")
      func reject(_ name: String, initialize: Bool = true) {
        do {
          try App.checkData(root, initialize: initialize)
          check(false, name)
        } catch { check(true, name) }
      }
      reject("部署检查不能创建数据标记", initialize: false)
      let extensions = try root.appendingPathComponent("extensions").privateDirectory()
      reject("已有扩展时不得创建新标记")
      try files.moveItem(at: extensions, to: tmp.appendingPathComponent("saved-extensions"))
      check(!files.fileExists(atPath: marker.path), "拒绝启动不写入格式标记")
      try App.checkData(root, initialize: true)
      try App.checkData(root)
      let bytes = try Data(contentsOf: marker)
      check(bytes == Data("1\n".utf8), "全新安装的标记可在下次启动时原样读取")
      let config = try root.appendingPathComponent("config").privateDirectory()
      let old = config.appendingPathComponent("settings.json")
      try Data("{}".utf8).write(to: old)
      reject("拒绝混用两套配置目录")
      try files.removeItem(at: config)
      try Data("2\n".utf8).write(to: marker)
      reject("拒绝未知数据版本")
      let other = tmp.appendingPathComponent("other-format")
      try Data("1\n".utf8).write(to: other)
      try files.removeItem(at: marker)
      try files.createSymbolicLink(at: marker, withDestinationURL: other)
      reject("格式标记不能通过链接借用")
      try files.removeItem(at: marker)
      try App.checkData(root, initialize: true)
      try files.createSymbolicLink(
        at: extensions, withDestinationURL: other.deletingLastPathComponent())
      reject("扩展根不能指向另一份数据")
      try files.removeItem(at: extensions)
      try extensions.privateDirectory()
      let history = extensions.appendingPathComponent("clipboard")
      let outside = try tmp.appendingPathComponent("separate-data").privateDirectory()
      for entry in [history, history.appendingPathComponent("images")] {
        try files.createSymbolicLink(at: entry, withDestinationURL: outside)
        do {
          _ = try replayWorkspace(root, board: board)
          check(false, "拒绝跨目录历史")
        } catch {
          let untouched = try files.contentsOfDirectory(atPath: outside.path)
          check(untouched.isEmpty, "扩展或图片目录是链接时不会在目标创建文件")
        }
        try files.removeItem(at: entry)
        try history.privateDirectory()
      }
      let link = tmp.appendingPathComponent("linked-root")
      try files.createSymbolicLink(at: link, withDestinationURL: root)
      do {
        _ = try InstanceLock(link)
        check(false, "拒绝链接根目录")
      } catch {
        check(
          !files.fileExists(atPath: root.appendingPathComponent(".instance.lock").path),
          "拒绝链接根目录且不触碰目标的锁")
      }
    }
    private func verifyWorkTask() throws {
      let path = tmp.appendingPathComponent("result")
      try replay { [self] in
        let progress = WorkProgress(
          state: .running, fraction: 0.5, detail: "half", outputs: [], processed: 2, skipped: 0)
        var done = progress
        done.state = .completed
        done.fraction = 1
        done.outputs = [path.path]
        let feed = WorkFeed(progress, done)
        var seen = [WorkProgress]()
        let final = await feed.wait { seen.append($0) }
        check(try final.outputURL == path && final == done && seen == [progress], "进度和最终文件只交付一次")
        let missing = await feed.wait()
        check(missing.state == .failed && !missing.detail.isEmpty, "无终态结束明确报告失败")
        var failure = progress
        failure.state = .failed
        let failed = await WorkFeed(failure).wait()
        do {
          _ = try failed.outputURL
          check(false, "失败不能当作输出文件")
        } catch { check(error.localizedDescription == failure.detail, "错误详情透传") }
        let active = WorkFeed(progress, done)
        let reader = Task {
          await active.wait { _ in withUnsafeCurrentTask { $0?.cancel() } }
        }
        let interrupted = await reader.value
        let completed = await active.wait()
        check(interrupted.state == .cancelled && completed == done, "取消等待保留后台任务的最终结果")
        var cancelled = progress
        cancelled.state = .cancelled
        let stopped = await WorkFeed(cancelled).wait()
        do {
          _ = try stopped.outputURL
          check(false, "取消不产生输出文件")
        } catch is CancellationError { check(stopped == cancelled, "任务取消与失败可区分") }
        done.outputs = []
        check((try? done.outputURL) == nil, "文件任务缺少路径时拒绝成功")
      }
    }

    private func verifyPartialStartup() throws {
      let root = tmp.appendingPathComponent("startup")
      let extensions = root.appendingPathComponent("extensions")
      func corrupt(_ id: String, _ name: String = "config.json") throws -> URL {
        let file = try extensions.appendingPathComponent(id).privateDirectory()
          .appendingPathComponent(name)
        try Data("{".utf8).write(to: file)
        return file
      }
      let prefs = try corrupt("settings", "preferences.json")
      var failures = [String]()
      var issues = [String: String]()
      func skip(_ id: String, _ error: Error) -> Bool {
        failures.append(id)
        issues[id] = ExtensionLoader.issue(id, error)
        return false
      }
      do {
        _ = try replayWorkspace(root, board: board, retry: skip)
        check(false, "全局设置损坏时停止启动")
      } catch {
        check(try Data(contentsOf: prefs) == Data("{".utf8) && failures.isEmpty, "全局设置不降级或覆盖")
      }
      try FileManager.default.removeItem(at: prefs)
      let archive = try corrupt("archive")
      let providers = try corrupt("ai-providers")
      let partial = try replayWorkspace(root, board: board, retry: skip)
      check(
        failures.sorted() == ["ai-providers", "archive"] && partial.installed.archive == nil
          && !partial.panel.open("archive") && !partial.panel.hasTool("ai-gateway")
          && partial.panel.hasTool("agent"), "仅跳过损坏工具和依赖提供商的网关")
      check(
        ["archive", "ai-providers"].allSatisfy { id in
          guard let issue = issues[id] else { return false }
          return issue.contains("extensions/\(id)/config.json") && issue.contains("JSON")
            && !issue.contains(root.path)
        }, "启动错误标明配置文件和检查方法")
      let secret = "sensitive-fixture"
      let safe = ExtensionLoader.issue("ai-providers", ServiceError.Failed(reason: secret))
      check(!safe.contains(secret), "启动提示不回显配置内容")
      let note = extensions.appendingPathComponent("notes/note.md")
      try note.deletingLastPathComponent().privateDirectory()
      try Data([0xff]).write(to: note)
      do {
        _ = try Document(text: note)
        check(false, "启动时拒绝非 UTF-8 笔记")
      } catch {
        let issue = ExtensionLoader.issue("notes", error)
        check(issue.contains("extensions/notes/note.md") && issue.contains("UTF-8"), "笔记错误指明文件和编码")
      }
      try FileManager.default.removeItem(at: note)
      partial.panel.present()
      partial.panel.replaceQuery("2+3*4")
      wait { partial.panel.ready }
      check(partial.panel.selectedTitle == "= 14", "跳过工具后仍能正常使用启动器")
      check(partial.panel.open("translate", screen: Screen.settingsID), "提供商未载入仍可配置其他翻译服务")
      key(126, in: partial.panel)
      let row = descendants(partial.panel.contentView!).compactMap { $0 as? SettingsView }.first
      key(36, in: partial.panel)
      check(row?.selection == "service-ai" && !partial.panel.modal, "模型来源不可用时禁止保存空选择")
      waitForFinish(partial.finish())
      check(
        try [archive, providers].allSatisfy { try Data(contentsOf: $0) == Data("{".utf8) },
        "启动和退出都不覆盖损坏的原文件")
      try FileManager.default.removeItem(at: providers)
      failures.removeAll()
      let restored = try replayWorkspace(root, board: board) { id, _ in
        failures.append(id)
        guard id == "archive", failures.count == 1 else { return false }
        try Data(#"{"level":3}"#.utf8).write(to: archive)
        return true
      }
      check(
        failures == ["archive"] && restored.panel.hasTool("archive")
          && restored.panel.hasTool("ai-gateway"), "原地修复后重试，之前暂停的工具也能重新加载")
      waitForFinish(restored.finish())
    }

    private func verifyInstance() throws {
      let location = tmp.appendingPathComponent("owner")
      let path = location.appendingPathComponent(".instance.lock")
      func probe() throws -> Int32 {
        let process = Process(isolated: Bundle.main.executableURL!)
        process.arguments = ["test-instance", location.path]
        try process.run()
        process.waitUntilExit()
        return process.terminationStatus
      }
      check(
        Desktop.identifier == "com.litiantao.voidnix.native.verify" && !Desktop.release
          && !Desktop(directory: tmp, live: true).production, "验证包不具有正式资源的所有权")
      check(
        Bundle.main.bundleIdentifier == Desktop.identifier && Upgrade.identifier == AppID.trial
          && Desktop.releaseID == "com.litiantao.voidnix"
          && Set([AppID.release, AppID.preview, AppID.candidate, AppID.verify, AppID.trial]).count
            == 5,
        "回放标识与应用包一致，升级演练、候选、预览和正式应用相互隔离")
      try autoreleasepool {
        let owner = try InstanceLock(location)
        let other = try InstanceLock(tmp.appendingPathComponent("unrelated"))
        let duplicate = try InstanceLock(location)
        let child = try probe()
        withExtendedLifetime((owner, other)) {
          check(
            owner != nil && other != nil && duplicate == nil && child == 73, "实例互斥覆盖独立进程，目录间互不影响")
        }
      }
      let stale = FileManager.default.fileExists(atPath: path.path)
      let acquired = try probe()
      let reclaimed = try InstanceLock(location)
      check(stale && acquired == 0 && reclaimed != nil, "上个进程退出或遗留锁文件后均可再次取得所有权")
      let attack = try tmp.appendingPathComponent("linked").privateDirectory()
      try FileManager.default.createSymbolicLink(
        at: attack.appendingPathComponent(".instance.lock"), withDestinationURL: path)
      do {
        _ = try InstanceLock(attack)
        check(false, "拒绝符号链接锁文件")
      } catch { check(true, "拒绝符号链接锁文件") }
    }
    private func verifyMenu() throws {
      // 固定最长普通项和行数，排除启用唤醒后新出现的子菜单本身需要更宽的情况。
      var enabled = false
      var presses = 0
      let probe = StatusMenu { _ in
        [
          MenuAction("这条普通菜单项始终决定整列宽度"),
          MenuAction("开启唤醒", checked: enabled, perform: { presses += 1 }),
          MenuAction("Disabled option", checked: true),
        ]
      }
      probe.menuWillOpen(probe.menu)
      let width = probe.menu.size.width
      for value in [true, false] {
        enabled = value
        probe.refresh()
        let row = probe.menu.items[1]
        let mark = row.view?.subviews.compactMap { $0 as? NSTextField }.first {
          $0.stringValue == "✓"
        }
        check(probe.menu.size.width == width && row.state == .off, "开关变化不为普通项预留左侧状态列")
        check(
          mark?.isHidden == !value && row.view?.accessibilityValue() as? Bool == value,
          "右侧勾选与辅助功能状态同步")
      }
      let rows = probe.menu.items.compactMap(\.view)
      guard rows.count == 2 else { throw CocoaError(.coderInvalidValue) }
      for child in rows {
        child.setFrameSize(NSSize(width: width + Style.inset, height: child.frame.height))
        let fields = child.subviews.compactMap { $0 as? NSTextField }
        guard let title = fields.first(where: { $0.stringValue != "✓" }),
          let mark = fields.first(where: { $0.stringValue == "✓" })
        else { throw CocoaError(.coderInvalidValue) }
        check(
          abs(title.frame.minX - (child.bounds.maxX - mark.frame.maxX)) <= 0.5
            && title.frame.maxX + Style.gap <= mark.frame.minX
            && fields.allSatisfy { abs($0.frame.midY - child.bounds.midY) <= 0.5 },
          "菜单展开后文字与勾选列两端对齐并垂直居中")
      }
      check(rows[0].accessibilityPerformPress() && presses == 1, "辅助功能按下菜单开关只执行一次")
      check(
        !rows[1].isAccessibilityEnabled() && !rows[1].accessibilityPerformPress() && presses == 1,
        "禁用的勾选项不接收辅助功能动作")
      probe.menuDidClose(probe.menu)

      let status = work.makeMenu()
      let menu = status.menu
      func show() {
        status.menuNeedsUpdate(menu)
        status.menuWillOpen(menu)
      }
      func close() {
        status.menuDidClose(menu)
        wait { menu.numberOfItems == 0 }
      }
      show()
      check(
        menu.items.map(\.title) == ["打开 Voidnix", "检查更新", "", "退出"]
          && menu.items[2].isSeparatorItem,
        "默认菜单与现版基础项和分隔线一致")
      close()
      let awake = work.installed.awake!
      check(panel.open("awake"), "设置唤醒菜单")
      key(125)
      key(36)
      check(awake.menuVisible && !awake.enabled, "只启用菜单显示")
      weak var toggle: NSMenuItem?
      weak var choice: NSMenuItem?
      weak var submenu: NSMenu?
      autoreleasepool {
        show()
        check(menu.items[3].title == "保持系统唤醒" && !menu.items[3].isEnabled, "分组标题禁用")
        toggle = menu.item(at: 4)
        check(
          toggle?.view?.frame.height == 22 && (toggle as? MenuAction)?.checked == false,
          "原生勾选项行高与状态")
        menu.performActionForItem(at: 4)
        wait { !awake.finishing }
        check(
          awake.enabled && menu.items.count == 9 && toggle === menu.item(at: 4)
            && (toggle as? MenuAction)?.checked == true
            && menu.items.allSatisfy { $0.state == .off },
          "切换后当前行保留，原菜单加入两个子菜单")
        submenu = menu.item(at: 5)?.submenu
        status.menuWillOpen(submenu!)
        choice = submenu?.item(at: 1)
        submenu?.performActionForItem(at: 1)
        wait { !awake.finishing }
        check(
          awake.privacy && menu.item(at: 5)?.submenu === submenu && choice === submenu?.item(at: 1)
            && (choice as? MenuAction)?.checked == true
            && (submenu?.item(at: 0) as? MenuAction)?.checked == false
            && submenu?.items.allSatisfy { $0.state == .off } == true, "子菜单选择原位刷新，勾选保留")
        status.menuDidClose(submenu!)
        menu.performActionForItem(at: 4)
        wait { !awake.finishing }
        check(
          !awake.enabled && (toggle as? MenuAction)?.checked == false && menu.numberOfItems == 7,
          "关闭后收回屏幕策略")
        close()
      }
      settle()
      check(toggle == nil && choice == nil && submenu == nil, "菜单关闭清理临时动作与子菜单")
      let before = memory()
      for _ in 0..<100 {
        autoreleasepool {
          show()
          status.refresh()
          status.menuDidClose(menu)
          wait { menu.numberOfItems == 0 }
        }
      }
      print(String(format: "菜单百轮 前 %.2f MiB 后 %.2f MiB", before, memory()))
      check(menu.items.isEmpty && !awake.watching, "重复开闭不残留动作与心跳")
      var ticks = 0
      let clock = StatusMenu { _ in
        [
          MenuAction(
            "0",
            update: {
              ticks += 1
              return String(ticks)
            })
        ]
      }
      clock.menuWillOpen(clock.menu)
      wait { ticks > 0 }
      check(clock.menu.items[0].title == String(ticks), "录屏计时或系统状态动态标题")
      clock.menuDidClose(clock.menu)
      let last = ticks
      settle(1.1)
      check(ticks == last && clock.menu.items.isEmpty, "收起后无计时刷新")
      show()
      menu.performActionForItem(at: menu.numberOfItems - 1)
      check(work.settings.system.terminated, "菜单退出只通知隔离宿主")
      close()
    }
  }
#endif
