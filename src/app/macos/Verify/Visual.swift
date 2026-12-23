#if VERIFY
  import AppKit
  import Bindings
  import ExtClipboard
  import ExtNotes
  import Launcher

  extension Verification {
    private func verifySettingsButton(_ tool: Tool) {
      for selected in [true, false] {
        let buttons = descendants(input.superview!).compactMap { $0 as? Button }.filter {
          !$0.isHiddenOrHasHiddenAncestor && $0.symbol == Screen.settingsIcon(selected: selected)
        }
        let title: String =
          switch tool.id {
          case "proxy": localized("代理设置", "Proxy Settings")
          case "image" where selected: localized("关闭设置", "Close Settings")
          default: localized("设置", "Settings")
          }
        check(
          buttons.count == 1 && buttons.first?.accessibilityLabel() == title,
          "\(tool.id) 齿轮选中状态和辅助提示")
        check(
          buttons[0].accessibilityPerformPress() && panel.isSettings != selected
            && panel.currentTool == tool.id, "\(tool.id) 齿轮在本工具内切换设置")
      }
    }

    // 每种语言先通过设置切换，重新装配本地化后的工具。截图只读取本进程内容视图。
    func verifyVisual() throws {
      precondition(NSApp.activationPolicy() == .prohibited && !metrics)
      work.installed.systemStatus!.sample = statusExample()
      let group = output.lastPathComponent
      let dark = group.hasSuffix("-dark")
      work.settings.setEnglish(group.hasPrefix("en-"))
      work.installed.screenshot!.recognized = "Voidnix 2026"
      work.settings.setTheme(dark ? 2 : 1)
      try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
      var frames = [String: [String: Any]]()
      func controls() -> [Button] {
        descendants(view).compactMap { $0 as? Button }.filter { button in
          guard !button.label.isEmpty,
            !button.isHiddenOrHasHiddenAncestor
          else { return false }
          let r = button.convert(button.bounds, to: view)
          return view.bounds.contains(NSPoint(x: r.midX, y: r.midY))
        }.sorted { a, b in
          let p = a.convert(a.bounds, to: view)
          let q = b.convert(b.bounds, to: view)
          return (p.minY, p.minX) < (q.minY, q.minX)
        }
      }
      func focus() -> [String: Any] {
        guard let responder = panel.firstResponder else { return [:] }
        var result: [String: Any] = ["type": String(describing: type(of: responder))]
        if let target = responder as? NSView {
          let r = target.convert(target.bounds, to: view)
          result["rect"] = [r.minX, r.minY, r.width, r.height]
        }
        return result
      }
      func capture(_ id: String, dropdowns: Bool = true) throws {
        wait { panel.ready }
        settle(0.08)
        try snapshot(id)
        if let body = panel.activePage?.body {
          check(body.frame.size == view.bounds.size, id + " 页面跟随窗口尺寸")
        }
        for case let list as SettingsView in descendants(view)
        where !list.isHiddenOrHasHiddenAncestor {
          check(list.labelsCoverViewport, id + " 可见区无缺行")
        }
        let bar = input.superview!
        let buttons = descendants(bar).compactMap { $0 as? Button }.filter {
          !$0.isHiddenOrHasHiddenAncestor
        }
        verifyControlLayout(in: bar, name: id)
        let labels = controls()
        let triggers = labels.filter { $0.enabled && $0.accessibilityRole() == .popUpButton }
        var rows = descendants(view).compactMap { $0 as? NSScrollView }
          .filter { !$0.isHiddenOrHasHiddenAncestor }
          .compactMap { panel.rowSelection($0) }
          .filter { view.bounds.intersects($0) }
          .map { [$0.minX, $0.minY, $0.width, $0.height] }
        if let row = (panel.activePage as? HistoryPage)?.focusedRow(in: view),
          view.bounds.intersects(row)
        {
          rows.append([row.minX, row.minY, row.width, row.height])
        }
        let menu = panel.dropdownRect.map { [$0.minX, $0.minY, $0.width, $0.height] } ?? []
        frames[id] = [
          "focus": focus(),
          "menu": menu,
          "options": panel.dropdownOptions,
          "highlight": panel.dropdownSelection,
          "rows": rows,
          "controls": labels.map { b in
            let r = b.convert(b.bounds, to: view)
            return [
              "name": b.label, "enabled": b.enabled, "rect": [r.minX, r.minY, r.width, r.height],
            ] as [String: Any]
          },
          "triggers": triggers.map { b in
            let r = b.convert(b.bounds, to: view)
            return [r.minX, r.minY, r.width, r.height]
          },
          "width": view.bounds.width, "height": view.bounds.height,
          "placeholder": input.isHidden ? "" : input.placeholderAttributedString?.string ?? "",
          "editable": !input.isHidden,
          "x": input.frame.minX + 2,
          "buttons": buttons.map { b in
            let r = b.convert(b.bounds, to: bar)
            return [r.minX, r.minY, r.width, r.height]
          },
        ]
        if dropdowns {
          for (index, button) in triggers.enumerated() {
            check(button.accessibilityPerformPress() && panel.dropdownRect != nil, id + " 展开下拉菜单")
            try capture(id + ".select-\(index)", dropdowns: false)
            key(53)
            check(!panel.modal, id + " 关闭下拉菜单")
          }
        }
      }
      panel.present()
      try capture("home")
      for (i, text) in ["/", "/sj", "2+3*4", "jisq", "//b voidnix"].enumerated() {
        search(text)
        try capture("query-\(i)")
      }
      search("")
      let ordered = work.tools.sorted { $0.id < $1.id }
      for tool in dark ? Array(ordered.reversed()) : ordered {
        try autoreleasepool {
          check(panel.open(tool.id, remember: false), group + " " + tool.id)
          try capture(tool.id)
          if let history = panel.activePage as? HistoryPage {
            struct Example: Decodable {
              let content: String
              let kind: String?
              let source: String
              let favorite: Bool?
              let size: Int64?
            }
            let url = URL(fileURLWithPath: "tests/clips.json")
            let examples = try JSONDecoder().decode([Example].self, from: Data(contentsOf: url))
            for item in examples.reversed() {
              let inserted = try work.clips.insert(
                clip: Clip(
                  id: 0, kind: item.kind ?? "text", content: item.content, source: item.source,
                  time: 0, favorite: false, size: item.size ?? 0, width: 0, height: 0))
              check(inserted, "插入合成剪贴记录")
            }
            let rows = try work.clips.list(query: "", kind: "all", favorites: false, english: false)
            check(rows.map(\.content) == examples.map(\.content), "剪贴板记录按时间和序号倒序")
            for (row, item) in zip(rows, examples) where item.favorite == true {
              try work.clips.favorite(id: row.id)
            }
            // 随截图记录实际落库时间，便于核对回放样本。
            try JSONEncoder().encode(rows.map(\.time)).write(
              to: output.appendingPathComponent("clip-times.json"))
            history.input("")
            wait { !history.loading && history.count == examples.count }
            try capture("clipboard.items", dropdowns: false)
            key(36, .command)
            try capture("clipboard.menu", dropdowns: false)
            key(53)
            key(125, .shift)
            key(125, .shift)
            check(history.selectedCount == 3, "Shift 扩选三行")
            try capture("clipboard.multi", dropdowns: false)
            key(36, .command)
            try capture("clipboard.multi-menu", dropdowns: false)
            key(53)
            key(53)
            check(history.selectedCount == 0, "Esc 退出多选")
            search("规范")
            wait { !history.loading && history.count == 1 }
            try capture("clipboard.search", dropdowns: false)
            search("")
            wait { !history.loading && history.count == examples.count }
            if let star = descendants(view).compactMap({ $0 as? Button }).first(where: {
              $0.symbol == "star-line"
            }) {
              check(star.accessibilityPerformPress(), "查看收藏记录")
              wait {
                !history.loading && history.count == examples.filter { $0.favorite == true }.count
              }
              try capture("clipboard.favorites", dropdowns: false)
              check(star.accessibilityPerformPress(), "返回全部记录")
              wait { !history.loading && history.count == examples.count }
            } else {
              check(false, "剪贴板收藏按钮")
            }
          }
          if let note = panel.activePage as? NotesPage, let editor = note.editor as? NSTextView {
            struct Example: Decodable {
              let key: String
              let text: String
            }
            let url = URL(fileURLWithPath: "tests/notes.json")
            let examples = try JSONDecoder().decode([Example].self, from: Data(contentsOf: url))
            for example in examples {
              if example.text != editor.string {
                editor.insertText(
                  example.text,
                  replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
              }
              check(editor.string == example.text, "记事本输入 " + example.key)
              let preview = !example.key.hasPrefix("edit")
              if preview {
                note.togglePreview()
                wait { (note.editor as? MarkdownView)?.ready == true }
              }
              let id = "notes." + example.key
              try capture(id)
              guard let md = note.editor as? MarkdownView else { continue }
              if example.key == "code" {
                click(.leftMouseDown, at: NSPoint(x: 735, y: 135))
                let copied = board.string(forType: .string) ?? ""
                check(copied.hasPrefix("let item = 42"), "从记事本预览复制首段代码")
                try capture(id + ".copied")
                frames[id + ".copied"]?["copied"] = copied
              } else if example.key == "long" || example.key == "scroll" {
                let clip =
                  example.key == "long"
                  ? md.enclosingScrollView : md.subviews.compactMap { $0 as? NSScrollView }.first
                if let clip, let doc = clip.documentView {
                  let y = doc.bounds.height - clip.contentView.bounds.height
                  check(y > 0, id + " 可纵向滚动")
                  doc.scroll(NSPoint(x: 0, y: y))
                  try capture(id + ".bottom")
                  if example.key == "scroll" {
                    let x = doc.bounds.width - clip.contentView.bounds.width
                    check(x > 0, "长行可横向滚动")
                    doc.scroll(NSPoint(x: x, y: 0))
                    try capture(id + ".right")
                  }
                } else {
                  check(false, id + " 缺少滚动区域")
                }
              }
              note.togglePreview()
            }
            editor.insertText(
              "", replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
          }
          for screen in tool.screens {
            panel.showScreen(screen.id)
            check(panel.currentScreen == screen.id, tool.id + " " + screen.id)
            try capture(tool.id + "." + screen.id)
            if screen.id == Screen.settingsID { verifySettingsButton(tool) }
          }
        }
      }
      panel.present()
      panel.dismiss()
      check(!panel.isVisible && !panel.isKeyWindow, "只进行离屏绘制")
      try JSONSerialization.data(
        withJSONObject: frames, options: [.prettyPrinted, .sortedKeys]
      )
      .write(to: output.appendingPathComponent("frames.json"))
    }
  }
#endif
