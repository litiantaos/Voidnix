#if VERIFY
  import AppKit
  import Launcher
  import ExtAiProviders

  extension Verification {
    func pasteChoice() {
      let before = board.changeCount
      key(36)
      wait { board.changeCount != before }
      check(board.types?.contains(.voidnixSource) == true, "提供商粘贴带来源标记")
    }

    func verifyProviders() throws {
      let feature = work.installed.aiProviders
      try feature.installExample()
      feature.verifyFormatting(check)
      check(
        feature.choices.count == 5 && feature.choices.first?.label == "glm-5 · 主号", "多 Key 备注与选择顺序")
      check(feature.credentials(for: "z::missing::glm-5") == nil, "不把失效凭据解析成其他 Key")
      check(panel.open("ai-providers"), "打开提供商")
      try snapshot("providers-loading")
      wait { feature.ready(in: view) }
      try snapshot("providers")
      key(36, .command)
      check(panel.modal, "动作菜单")
      try snapshot("providers-actions")
      key(125)
      key(125)
      pasteChoice()
      check(
        board.string(forType: .string) == "https://open.bigmodel.cn/api/v1", "粘贴独立 Responses 地址")
      key(36)
      check(panel.modal && fields().count == 2, "编辑首个 Key")
      try snapshot("providers-key")
      key(53)
      action("配置说明")
      check(panel.modal, "打开帮助")
      try snapshot("providers-help")
      key(36)
      action("添加提供商")
      try snapshot("providers-add")
      key(53)
      key(125)
      key(36, .command)
      key(126)
      key(36)
      check(
        !panel.modal && feature.choices.count == 3 && feature.choices[0].label == "glm-5",
        "移除备用 Key 并同步选用标签")
      key(126)
      key(36)
      let controls = fields()
      check(controls.count == 2, "编辑密钥")
      controls[1].stringValue = "weekly-example"
      key(36)
      wait { feature.ready(in: view) }
      try snapshot("providers-weekly")
      key(36, .command)
      key(126)
      pasteChoice()
      check(board.string(forType: .string) == "glm-4", "保留最后一把 Key，菜单末项为模型")
      var picked = -1
      let options = (0..<40).map { i in Choice("Model \(i)", disabled: i % 3 == 0) { picked = i } }
      panel.menu(options)
      key(126)
      key(36)
      check(picked == 38, "长菜单滚动并跳过头尾禁用项")
      panel.menu(options)
      for _ in 0..<18 { key(125) }
      try snapshot("providers-scroll")
      key(36)
      check(picked == 28, "滚动后选中正确项")
      let n = max(
        1,
        min(
          80, ProcessInfo.processInfo.environment["VOIDNIX_PROVIDER_ROUNDS"].flatMap(Int.init) ?? 1)
      )
      for i in 1...n {
        weak var old: (any Page)?
        autoreleasepool {
          old = panel.activePage
          key(53)
          check(panel.currentTool == nil, "离开用量页")
          check(panel.open("ai-providers"), "重开第 \(i) 轮")
          wait { feature.ready(in: view) }
        }
        if i > 1 { check(old == nil, "按需释放监控页") }
        if i % 10 == 0 { try snapshot("providers-\(i)") }
      }
      try snapshot("providers-after")
      print("提供商通过 \(passed) 项")
    }
  }
#endif
