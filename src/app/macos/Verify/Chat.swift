#if VERIFY
  import AppKit
  import ExtAiProviders
  import ExtAgent
  import Launcher

  extension Verification {
    func verifyChat() throws {
      let agent = work.installed.agent!
      var times = [Double]()
      try agent.exercisePolicy(check)
      agent.exerciseStream(check) { times.append($0) }
      report("增量排版", times)
      weak var retired: NSView?
      weak var expired: NSView?
      weak var history: UndoManager?
      autoreleasepool {
        check(panel.open("ai-providers"), "进入临时模型源")
        key(36)
        let address = "http://127.0.0.1:9999/v1"
        for (f, v) in zip(fields(), ["Local", address, "", "", "test", "默认", "local-test"]) {
          f.stringValue = v
        }
        action("添加")
        let form = fields()
        check(form.count == 8, "多模型表单")
        form[5].stringValue = "test-2"
        key(36)
        wait { !panel.modal }
        key(53)
      }
      try autoreleasepool {
        agent.sample()
        check(panel.open("agent"), "读取对话样本")
        try snapshot("agent-sample")
        guard let area = panel.activePage?.editor as? NSTextView else {
          check(false, "聊天输入")
          return
        }
        @MainActor func insert(_ value: String) {
          panel.makeFirstResponder(area)
          area.insertText(
            value, replacementRange: NSRange(location: 0, length: area.string.utf16.count))
          settle(0.01)
        }
        panel.makeFirstResponder(area)
        guard let clip = area.enclosingScrollView?.contentView,
          let placeholder = descendants(view).compactMap({ $0 as? NSTextField }).first(where: {
            $0.stringValue == localized("聊点什么…", "Chat about anything…")
          })
        else {
          check(false, "聊天输入框提示")
          return
        }
        @MainActor func checkCaret(_ title: String) {
          let point = area.firstRect(forCharacterRange: area.selectedRange(), actualRange: nil)
          let caret = clip.convert(panel.convertFromScreen(point), from: nil)
          let delta = caret.midY - clip.bounds.midY
          check(
            caret.height > 0 && abs(delta) <= 0.5 && clip.bounds.height == 43,
            title + "光标垂直居中，偏差 " + String(describing: delta) + " pt")
        }
        checkCaret("空框")
        check(
          !placeholder.isHidden
            && abs(placeholder.convert(placeholder.bounds, to: clip).midY - clip.bounds.midY)
              <= 0.5,
          "空草稿提示居中")
        let replacement = NSRange(location: NSNotFound, length: 0)
        area.setMarkedText(
          "pin", selectedRange: NSRange(location: 3, length: 0), replacementRange: replacement)
        checkCaret("拼音")
        check(area.hasMarkedText() && placeholder.isHidden, "组字首帧即隐藏提示")
        area.insertText("", replacementRange: area.markedRange())
        settle(0.02)
        check(area.string.isEmpty && !placeholder.isHidden, "取消拼音恢复空草稿提示")
        area.setMarkedText(
          "pin", selectedRange: NSRange(location: 3, length: 0), replacementRange: replacement)
        area.insertText("拼", replacementRange: replacement)
        settle(0.02)
        checkCaret("中文")
        check(area.string == "拼" && !area.hasMarkedText() && placeholder.isHidden, "提交中文不重复显示提示")
        insert("Apple")
        checkCaret("英文")
        insert("Apple\n苹果")
        check(clip.bounds.height == 66, "两行仍按 23 pt 增高")
        insert("草稿 /")
        try snapshot("agent-slash")
        guard
          let commands = descendants(view).first(where: {
            $0.accessibilityLabel() == "斜杠命令" && !$0.isHiddenOrHasHiddenAncestor
          })
        else {
          check(false, "斜杠菜单未挂载")
          return
        }
        check(
          commands.accessibilityCustomActions()?.map(\.name) == ["新会话", "切换模型", "历史消息"]
            && commands.accessibilityValue() as? String == "新会话", "可访问的斜杠命令和高亮项")
        let first = NSPoint(x: commands.bounds.midX, y: Style.menuInset + Style.menuRowHeight / 2)
        let outside = NSPoint(x: -1, y: first.y)
        pointer(.leftMouseDown, in: commands, at: first)
        pointer(.leftMouseDragged, in: commands, at: outside)
        pointer(.leftMouseUp, in: commands, at: outside)
        check(
          !commands.isHidden && agent.count == 4 && area.string == "草稿 /",
          "斜杠命令横向移出松开不清空会话")
        key(125)
        check(commands.accessibilityValue() as? String == "切换模型", "方向键同步命令名称")
        key(53)
        check(area.string == "草稿 /" && panel.currentTool == "agent", "Esc 仅折叠斜杠菜单")
        check(!commands.accessibilityPerformPress(), "收起后不可误执行命令")
        action("历史消息")
        check(panel.modal, "历史下拉")
        try snapshot("agent-history")
        key(53)
        insert("下一段 /")
        check(!commands.isHidden, "新输入重新打开命令")
        let historyPoint = NSPoint(x: first.x, y: first.y + 2 * Style.menuRowHeight)
        pointer(.leftMouseDown, in: commands, at: historyPoint)
        pointer(.leftMouseUp, in: commands, at: historyPoint)
        check(panel.modal && area.string == "下一段", "同一命令内松开，打开历史且保留正文")
        key(53)
        insert("保留 /mx")
        key(36)
        check(area.string == "保留" && panel.modal, "拼音切换模型且保留草稿")
        try snapshot("agent-model")
        key(125)
        key(36)
        check(agent.chosen == "test-2" && panel.firstResponder === area, "模型改变后焦点回输入")
        insert("第二句\n  /历史")
        key(36)
        check(panel.modal && area.string == "第二句", "多行中文命令")
        key(36)
        check(!panel.modal && panel.firstResponder === area, "选中历史消息后回焦")
        insert("上下文 /new")
        key(123)
        check(
          !descendants(view).contains {
            $0.accessibilityLabel() == "斜杠命令" && !$0.isHiddenOrHasHiddenAncestor
          }, "光标左移关闭候选")
        retired = panel.activePage?.body
        key(53)
        check(panel.currentTool == nil && agent.count == 4, "移动光标收起菜单，Esc 正常退回")
      }
      settle()
      check(retired == nil, "卸下首屏对话和输入框")
      autoreleasepool {
        check(panel.open("agent"), "重新打开聊天")
        guard let composer = panel.activePage?.editor as? NSTextView else {
          check(false, "恢复草稿")
          return
        }
        check(composer.string == "上下文 /new", "保留上一次输入")
        let urls = ["a b.txt", "中文.txt"].map { tmp.appendingPathComponent($0) }
        board.clearContents()
        board.writeObjects(urls.map { $0 as NSURL })
        composer.string = "查看👇替换"
        composer.setSelectedRange((composer.string as NSString).range(of: "替换"))
        key(9, .command)
        check(composer.string == "查看👇 `\(urls[0].path)` `\(urls[1].path)` ", "多文件引用替换选区和自动空格")
        panel.settings(true)
      }
      try autoreleasepool {
        try snapshot("agent-settings")
        key(125)
        key(125)
        key(36)
        let field = fields()
        check(field.count == 1 && field.first is NSSecureTextField, "搜索密钥安全输入")
        field[0].stringValue = " fake "
        key(36)
        check(agent.searchKey == "fake", "搜索密钥去首尾空格")
        key(125)
        key(36)
        guard let prompt = panel.firstResponder as? NSTextView else {
          check(false, "提示词编辑器")
          return
        }
        retired = prompt
        expired = prompt.superview?.superview?.superview
        history = prompt.undoManager
        try snapshot("agent-prompt")
        let original = agent.prompt
        prompt.string = "改写"
        action("重置")
        check(prompt.string == original, "提示词重置")
        prompt.string = "未保存"
        key(53)
        check(agent.prompt == original, "Esc 放弃提示词")
        key(36)
        (panel.firstResponder as? NSTextView)?.string = " 已保存 "
        key(36, .command)
        check(agent.prompt == "已保存", "保存新提示词")
        key(53)
      }
      check(expired == nil && history == nil, "卸下提示词控件和独立撤销栈")
      let closed = now()
      wait { retired == nil }
      print(String(format: "文本系统延迟释放 %.1f ms", now() - closed))
      check(retired == nil, "卸下提示词编辑器")
      try snapshot("chat-prompt-closed")
      try autoreleasepool {
        agent.sample(15)
        try snapshot("agent-many")
        action("历史消息")
        key(125)
        key(36)
        settle(0.32)
        try snapshot("agent-near-top")
        check(agent.offset != nil, "跳转离开底部")
        check(panel.open("calculator"), "阅读时离开")
        key(53)
        settle()
        check(agent.offset != nil, "返回恢复历史阅读位置")
        action("滚到底部")
        settle(0.32)
        check(agent.offset == nil, "滚动到底后重新贴底")
      }
      let rounds = max(
        1,
        min(100, ProcessInfo.processInfo.environment["VOIDNIX_CHAT_ROUNDS"].flatMap(Int.init) ?? 1))
      for i in 1...rounds {
        weak var previous: (any Page)?
        try autoreleasepool {
          previous = panel.activePage
          check(panel.open("calculator"), "离开对话")
          key(53)
          check(panel.currentTool == "agent" && agent.count == 60, "重建可见消息")
          if i % 10 == 0 { try snapshot("chat-\(i)") }
        }
        if i > 1 { check(previous == nil, "旧对话页面回收") }
      }
      let replacementModels = try replayExtension(
        ExtAiProviders.Feature.self, at: tmp.appendingPathComponent("other"))
      try replacementModels.installExample()
      check(panel.open("calculator"), "在其他页面移除当前提供商")
      agent.models = nil
      key(53)
      check(agent.count == 60 && panel.activePage?.editor != nil, "无可用提供商时仍可阅读历史、编辑草稿")
      check(panel.open("calculator"), "在其他页面配置不同的提供商")
      agent.models = replacementModels
      key(53)
      check(agent.chosen.isEmpty, "已有对话的模型失效后不自动换提供商")
      autoreleasepool {
        guard let draft = panel.activePage?.editor as? NSTextView else {
          check(false, "恢复对话")
          return
        }
        draft.insertText(
          "保留草稿", replacementRange: NSRange(location: 0, length: draft.string.utf16.count))
        key(36)
        check(
          panel.modal && !agent.busy && agent.count == 60 && draft.string == "保留草稿",
          "失效时回车仅打开模型列表，保留会话和草稿")
        if panel.modal {
          key(53)
          check(agent.chosen.isEmpty && draft.string == "保留草稿", "取消重选保留草稿")
          key(36)
          key(36)
          check(
            agent.chosen == replacementModels.choices.first?.label && !agent.busy
              && agent.count == 60, "确认切换后仍需手动发送")
        }
        draft.insertText(
          "保留草稿 /新建", replacementRange: NSRange(location: 0, length: draft.string.utf16.count))
        key(36)
        check(agent.count == 0 && draft.string == "保留草稿", "新会话清历史，保留命令前的文字")
        key(53)
      }
      wait { panel.ready }
      settle(0.3)
      try snapshot("chat-after")
      print("对话测验通过 \(passed) 项")
    }
  }
#endif
