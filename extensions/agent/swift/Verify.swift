#if VERIFY
  import AppKit
  import Launcher
  import Bindings

  extension Feature {
    package var offset: CGFloat? { conversation.page?.offset }
    package var chosen: String { conversation.selectedModel?.label ?? "" }
    package var prompt: String { conversation.document.value.systemPrompt }
    package var searchKey: String { conversation.document.value.searchKey }
    package var count: Int { conversation.messages.count }
    package func sample(_ repeats: Int = 1) {
      conversation.clear()
      conversation.document.value.model = conversation.selectedModel?.id ?? ""
      for _ in 0..<repeats {
        conversation.document.value.messages += [
          Message(user: true, parts: [.init(kind: .text, text: "列一个提纲")]),
          Message(
            user: false,
            parts: [
              .init(kind: .reasoning, text: "第一步\n第二步\n第三步\n第四步"),
              .init(
                kind: .tool, text: "ready", id: "z", name: "run_command", arguments: "{}", ok: true),
              .init(kind: .text, text: "这是 **原生** 版本。\n\n- 打开窗口\n- 输入查询\n\n使用 `Enter` 确认。"),
            ]),
          Message(user: true, parts: [.init(kind: .text, text: "下一步\n检查设置")]),
          Message(
            user: false,
            parts: [
              .init(
                kind: .tool, text: #"{"answer":"搜索摘要"}"#, id: "w", name: "web_search",
                arguments: #"{"query":"Voidnix"}"#, ok: true),
              .init(kind: .notice, text: "已停止"),
            ]),
        ]
      }
      conversation.page?.render()
    }
    package func exercisePolicy(_ check: (Bool, String) -> Void) throws {
      let encoder = JSONEncoder()
      let decoder = JSONDecoder()
      var chat = Chat()
      let standard = chat.systemPrompt
      check(chat.requireApproval && standard.contains("包括只读命令"), "默认逐条审批所有命令")
      chat.requireApproval = false
      check(chat.systemPrompt.contains("审批已关闭"), "免审批的内置提示与程序一致")
      let legacy: [String: Any] = [
        "model": "local", "messages": [], "searchKey": "", "requireApproval": false,
        "prompt": Chat.previousPrompt, "maxTurns": 50, "maxCpuSeconds": 30, "maxMemoryMb": 512,
        "maxOpenFiles": 64, "executionTimeout": 30, "maxOutputBytes": 1_048_576,
      ]
      func read(_ values: [String: Any]) throws -> Chat {
        try decoder.decode(Chat.self, from: JSONSerialization.data(withJSONObject: values))
      }
      let restored = try read(legacy)
      check(restored.systemPrompt == chat.systemPrompt && restored.model == "local", "旧内置提示跟随审批开关")
      let saved = try JSONSerialization.jsonObject(with: encoder.encode(restored)) as? [String: Any]
      check(saved?.count == 4 && restored.limits == agentDefaultLimits(), "只保存资源覆盖值和自定义提示")
      var edited = legacy
      edited["prompt"] = Chat.previousPrompt + " 补充"
      edited["maxCpuSeconds"] = 27
      edited["maxTurns"] = 77
      chat = try read(edited)
      chat.requireApproval = true
      chat = try decoder.decode(Chat.self, from: encoder.encode(chat))
      check(chat.systemPrompt == Chat.previousPrompt + " 补充", "审批开关不覆盖自定义提示")
      check(chat.limits.maxTurns == 77 && chat.limits.maxCpuSeconds == 27, "保留旧资源覆盖值")
      chat.systemPrompt = ""
      chat = try decoder.decode(Chat.self, from: encoder.encode(chat))
      check(chat.systemPrompt.isEmpty, "主动清空提示不会恢复默认值")
      chat.systemPrompt = chat.defaultPrompt
      chat.requireApproval = false
      check(chat.systemPrompt == restored.systemPrompt, "重置后内置提示继续跟随开关")
    }

    private func exerciseHistory(_ check: (Bool, String) -> Void) {
      let view = Transcript()
      var chat = Chat()
      var sizes = [UUID: NSSize]()
      func message(_ n: Int) -> Message {
        Message(user: true, parts: [.init(kind: .text, text: "消息 \(n)")])
      }
      chat.messages = (0..<100).map(message)
      view.update(chat.messages, measured: &sizes)
      view.restore(1800)
      guard let document = view.scroll.documentView,
        let row = document.subviews.first(where: {
          !$0.isHidden && !$0.frame.isEmpty
            && view.scroll.documentVisibleRect.contains($0.frame)
        })
      else {
        check(false, "长对话包含完整可见的消息")
        return
      }
      let position = row.frame.minY - view.scroll.documentVisibleRect.minY
      chat.messages += [message(100), message(101)]
      chat.prune(&sizes)
      view.update(chat.messages, measured: &sizes)
      check(sizes.count == 100 && row.superview === document, "裁掉两条旧消息，保留可见气泡")
      check(
        view.savedOffset != nil
          && abs(row.frame.minY - view.scroll.documentVisibleRect.minY - position) < 1,
        "裁剪历史后仍停留在正在阅读的同一行")
      view.scrollToEnd()
      chat.messages += [message(102), message(103)]
      chat.prune(&sizes)
      view.update(chat.messages, measured: &sizes)
      check(
        view.savedOffset == nil
          && abs(view.scroll.documentVisibleRect.maxY - document.frame.maxY) < 1,
        "已贴底时继续跟随新消息")
      view.update([], measured: &sizes)
      check(row.superview == nil && view.savedOffset == nil, "清空会话后释放气泡和滚动位置")
    }
    package func exerciseStream(_ check: (Bool, String) -> Void, measure: (Double) -> Void) {
      autoreleasepool { exerciseHistory(check) }
      check(Slash.token("同意 /模型")?.0 == "同意" && Slash.token(" /hist")?.1 == "hist", "只识别末尾独立命令")
      check(
        Slash.token("/new ") == nil && Slash.token("x/y") == nil && Slash.token("a\n/mod 后") == nil,
        "排除文件名、除号与非末尾命令")
      var blocks = StreamBlocks()
      let source =
        "绪论\n\n- 1\n\n- 2\n\n  续行\n\n> 引用\n\n> 第二段\n\n```swift\nlet x=1\n\nprint(x)\n```\n\n最后一行"
      var input = ""
      for symbol in source {
        input.append(symbol)
        blocks.consume(input, streaming: true)
      }
      check(
        blocks.blocks.count == 4 && blocks.blocks.last?.contains("print(x)") == true
          && blocks.tail == "最后一行", "跨空行列表、引用和围栏不拆段")
      blocks.consume(input, streaming: false)
      check(blocks.blocks.count == 5 && blocks.tail.isEmpty, "末行归入 Markdown")
      autoreleasepool {
        let view = Reply(frame: NSRect(x: 0, y: 0, width: 730, height: 23))
        var value = ""
        var height: CGFloat = 0
        for i in 0..<120 {
          autoreleasepool {
            let t = ProcessInfo.processInfo.systemUptime
            value += "第 **\(i+1)** 段：中文与 🧪\n\n"
            height = view.update(value, streaming: true)
            measure((ProcessInfo.processInfo.systemUptime - t) * 1000)
          }
        }
        check(view.parseCount == 120 && height > 2000, "120 块仅解析 120 次")
        for c in "新输入" {
          value.append(c)
          _ = view.update(value, streaming: true)
        }
        check(view.parseCount == 120, "末行逐字不解析旧块")
        _ = view.update(value, streaming: false)
        check(view.parseCount == 121 && view.content.hasSuffix("新输入"), "收尾仅补末块")
      }
    }
  }
#endif
