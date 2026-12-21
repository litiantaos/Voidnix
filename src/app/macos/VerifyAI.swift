#if VERIFY
  import AppKit
  import Bindings
  import ExtAgent
  import ExtAiProviders
  import ExtAiGateway
  import Launcher

  extension Verification {
    private func verifyProviders(_ port: UInt16) throws {
      let feature = work.installed.aiProviders
      let endpoint = "http://127.0.0.1:\(port)/v1"
      check(panel.open("ai-gateway"), "未配置时打开网关")
      try snapshot("ai-gateway")
      key(36)
      check(panel.currentTool == "ai-providers", "网关空态跳转提供商")
      try snapshot("ai-providers")
      key(36)
      check(panel.modal, "回车添加提供商")
      try snapshot("ai-providers-form")
      key(36)
      check(panel.modal && feature.providers.isEmpty, "校验失败保留草稿")
      let inputs = fields()
      check(inputs.count == 7 && inputs.last is NSSecureTextField, "表单端点、模型和安全输入")
      let values = ["Local", endpoint, endpoint, endpoint, "test", "默认", "local-test"]
      for (input, value) in zip(inputs, values) { input.stringValue = value }
      action("添加")
      let rows = fields()
      check(rows.count == 8, "新增模型行")
      rows[5].stringValue = "test-2"
      key(36)
      check(!panel.modal && feature.providers.count == 1, "保存提供商")
      check(
        feature.choices.count == 2
          && feature.credentials(for: feature.choices[0].id)?.endpoint == endpoint, "消费者解析多模型"
      )
      check(work.installed.agent.models?.choices == feature.choices, "Agent 获得同一份选项")
      try snapshot("ai-providers-keys")
      key(36, [.command])
      check(panel.modal, "⌘↩ 打开粘贴动作")
      pasteChoice()
      check(board.string(forType: .string) == "local-test", "密钥只写入验证粘贴板")
      key(36)
      check(panel.modal, "回车编辑单把 Key")
      key(53)
      action("添加 Key")
      let keys = fields()
      check(keys.count == 2, "新增密钥表单")
      keys[0].stringValue = "备用"
      keys[1].stringValue = "spare"
      key(36)
      check(feature.choices.count == 4, "多把 Key 交叉模型选项")
      key(125)
      key(36)
      action("删除")
      check(!panel.modal && feature.choices.count == 2, "删除备用 Key 保留首把")
      let root = tmp.appendingPathComponent("extensions/ai-providers")
      let restored = try ExtAiProviders.Feature(directory: root)
      check(restored.providers == feature.providers, "重读独立配置")
      let attrs = try FileManager.default.attributesOfItem(
        atPath: root.appendingPathComponent("config.json").path)
      check((attrs[.posixPermissions] as? NSNumber)?.intValue == 0o600, "Key 文件仅属主可读写")
      key(53)
      check(panel.currentTool == "ai-gateway", "回到原网关页")
      let service = work.installed.aiGateway
      try snapshot("ai-gateway-off")
      key(36)
      wait { service.idle }
      check(service.running && !service.managed, "开启网关不默认接管")
      key(125)
      key(125)
      key(36)
      wait { service.idle }
      check(service.managed, "接管仅作用于临时配置")
      let client = tmp.appendingPathComponent("extensions/ai-gateway/preview/settings.json")
      let saved = try String(contentsOf: client, encoding: .utf8)
      check(saved.contains("test[1m]") && !saved.contains("local-test"), "独立客户端模型不含真实凭据")
      check(service.linkCount == 3, "待命模型和终点共三条连线")
      try snapshot("ai-gateway-on")
      action("配置说明")
      check(panel.modal, "配置说明打开大号 Markdown 弹窗")
      try snapshot("ai-gateway-help")
      key(53)
      func aliases() throws -> [String: String] {
        let json =
          try JSONSerialization.jsonObject(with: Data(contentsOf: client)) as? [String: Any]
        return json?["env"] as? [String: String] ?? [:]
      }
      key(125)
      key(36)
      check(panel.modal, "打开上下文档位")
      key(126)
      key(36)
      wait { service.idle }
      let plain = try aliases()
      check(plain["ANTHROPIC_DEFAULT_OPUS_MODEL"] == "test", "切换上下文后热更新为裸名")
      key(125)
      key(36)
      check(panel.modal, "按提供商分组选择模型")
      try snapshot("ai-gateway-tier")
      key(125)
      key(36)
      wait { service.idle }
      let changed = try aliases()
      check(
        changed["ANTHROPIC_DEFAULT_SONNET_MODEL"] == "test-2"
          && changed["ANTHROPIC_DEFAULT_OPUS_MODEL"] == "test"
          && changed["ANTHROPIC_DEFAULT_HAIKU_MODEL"] == "test", "切换 Sonnet 保留另外两档")
      key(126)
      key(36)
      key(125)
      key(36)
      wait { service.idle }
      let long = try aliases()
      check(
        long["ANTHROPIC_DEFAULT_SONNET_MODEL"] == "test-2[1m]"
          && long["ANTHROPIC_DEFAULT_HAIKU_MODEL"] == "test[1m]", "恢复长上下文，逐档保留选择")
      key(126)
      let config = URLSessionConfiguration.ephemeral
      config.connectionProxyDictionary = [:]
      let session = URLSession(configuration: config)
      defer { session.invalidateAndCancel() }
      var request = URLRequest(
        url: URL(string: "http://127.0.0.1:\(service.port)/v1/chat/completions")!)
      request.httpMethod = "POST"
      request.setValue("application/json", forHTTPHeaderField: "Content-Type")
      request.setValue("Bearer voidnix-editor", forHTTPHeaderField: "Authorization")
      request.httpBody = Data(#"{"model":"test","messages":[{"role":"user","content":"路由"}]}"#.utf8)
      let test = Task { try await session.data(for: request) }
      wait { service.activity > 0 }
      check(service.activity == 1 && service.transfers == 1, "第一条请求同时驱动左右链路")
      try snapshot("ai-gateway-active")
      test.cancel()
      weak var prior: (any Page)?
      prior = panel.activePage
      check(panel.open("calculator"), "离开网关")
      wait { prior == nil }
      check(service.activity == 0, "离开即撤销事件订阅")
      key(53)
      wait { service.activity == 1 }
      check(service.transfers == 0, "重进显示历史，不重放粒子")
      key(36)
      wait { service.idle }
      check(!service.running && !service.managed, "关闭网关解除接管")
      let after = try String(contentsOf: client, encoding: .utf8)
      check(!after.contains("ANTHROPIC_"), "还原接管键")
      key(53)
      wait { panel.ready }
    }
    private func verifyRelaunch() throws {
      let gateway = work.installed.aiGateway
      let file = tmp.appendingPathComponent("extensions/ai-gateway/preview/settings.json")
      func managedOnDisk() throws -> Bool {
        let s = try String(contentsOf: file, encoding: .utf8)
        return s.contains("ANTHROPIC_BASE_URL")
      }
      check(panel.open("ai-gateway"), "恢复前打开独立网关")
      key(36)
      wait { gateway.idle }
      key(125)
      key(125)
      key(36)
      check(flushEdits() && gateway.idle, "修改网关开关后立刻要求退出也会等待写入")
      check(gateway.running && gateway.managed, "为无窗口恢复留下启用配置")
      check(panel.open("agent"), "退出前发起审批")
      let agent = work.installed.agent
      (panel.activePage?.editor as? NSTextView)?.string = "中断"
      key(36)
      wait { agent.waiting }
      check(agent.busy && panel.modal, "退出时审批未决")
      let files = FileManager.default
      let held = file.appendingPathExtension("saved")
      try files.moveItem(at: file, to: held)
      try files.createDirectory(at: file, withIntermediateDirectories: false)
      work.finish()
      check(!flushEdits(), "客户端暂时不可恢复，退出重试能识别失败")
      try files.removeItem(at: file)
      try files.moveItem(at: held, to: file)
      check(flushEdits(), "恢复可写后重试成功")
      check(!agent.busy && !agent.waiting && !panel.modal, "退出取消工具并解除审批")
      check(try !managedOnDisk(), "退出归还客户端配置")
      let expected = agent.reply
      for round in 1...3 {
        try autoreleasepool {
          let startup = try Workspace(root: tmp, board: board, live: false)
          defer { startup.finish() }
          let server = startup.installed.aiGateway
          wait { server.idle }
          check(
            server.running && server.managed && server.port == gateway.port, "第 \(round) 次无界面恢复独立端口"
          )
          check(try managedOnDisk(), "仅接管隔离的客户端")
          check(!startup.panel.isVisible && startup.panel.activePage == nil, "后台启动无界面")
          let restored = startup.installed.agent
          check(!restored.busy && restored.reply == expected, "中止的任务不随重启重发")
        }
        check(try !managedOnDisk(), "无界面退出还原配置")
      }
      check(expected == agent.reply, "旧任务不接收迟到的工具结果")
    }

    func verifyAI() throws {
      guard
        let port = ProcessInfo.processInfo.environment["VOIDNIX_AGENT_PORT"].flatMap(UInt16.init)
      else {
        throw CocoaError(.fileReadUnknown)
      }
      let feature = work.installed.agent
      check(panel.open("agent"), "打开未配置的 Agent")
      try snapshot("agent-setup")
      key(53)
      wait { panel.ready }
      try autoreleasepool { try verifyProviders(port) }
      try autoreleasepool {
        check(panel.open("agent"), "载入临时模型")
        try snapshot("agent-empty")
        let pageHeight = panel.frame.height
        check(
          pageHeight == min(820, (panel.screen ?? NSScreen.main)?.visibleFrame.height ?? 820),
          "Agent 高度与当前屏幕限幅")
        panel.settings(true)
        try snapshot("agent-settings")
        key(53)
      }
      let rounds = max(
        1, min(20, ProcessInfo.processInfo.environment["VOIDNIX_AI_ROUNDS"].flatMap(Int.init) ?? 1))
      for round in 1...rounds {
        try autoreleasepool {
          for (index, choice) in ["同意", "拒绝", "中断"].enumerated() {
            weak var previous: (any Page)?
            autoreleasepool {
              previous = panel.activePage
              (panel.activePage?.editor as? NSTextView)?.string = choice
              key(36)
              check(feature.busy, "AppKit 回车启动请求")
              if round == 1 && index == 0 {
                view.layoutSubtreeIfNeeded()
                let stop = descendants(view).compactMap { $0 as? Button }.first {
                  $0.accessibilityLabel() == "停止生成" && !$0.isHiddenOrHasHiddenAncestor
                }
                if let stop, let holder = stop.superview {
                  let point = NSPoint(x: 2, y: holder.bounds.midY)
                  check(
                    stop.frame == holder.bounds
                      && holder.hitTest(holder.convert(point, to: holder.superview)) === stop,
                    "停止按钮图标两侧的胶囊区域均可点击")
                } else {
                  check(false, "输出中缺少停止按钮")
                }
              }
              if index == 0 { check(panel.open("calculator"), "流式期间允许切换") }
            }
            if index == 0 {
              key(53)
              settle(0.04)
              check(previous == nil, "切换后释放旧 Agent 页面")
              check(panel.currentTool == "agent", "重建页面续接同一任务")
            }
            wait { panel.modal || !feature.busy }
            check(panel.modal && feature.waiting, "工具在审批点等待")
            check(feature.reply.hasPrefix(String(repeating: "中", count: 96)), "分片中文有序合并")
            if index == 0 {
              try snapshot("agent-approve")
              key(36)
            } else if index == 1 {
              key(53)
            } else {
              feature.stop()
            }
            wait { !feature.busy }
            check(!panel.modal && !feature.waiting, "审批弹窗与任务同步收束")
            if index < 2 {
              check(feature.reply.hasSuffix("回读正常"), "工具结果回填后续写")
              check(feature.toolSucceeded == (index == 0), "执行状态与审批一致")
            } else {
              let previous = feature.reply
              settle(0.1)
              check(feature.reply == previous && feature.toolSucceeded == false, "中止不接收晚到事件")
            }
            try snapshot("agent-\(index)")
          }
        }
        settle(0.06)
        if metrics {
          print(String(format: "第 %d 轮 %.2f MiB，峰值 %.2f MiB", round, memory(), peakMemory()))
        }
      }
      feature.finish()
      key(53)
      wait { panel.ready }
      settle(0.25)
      if metrics { print(String(format: "收起后 %.2f MiB，峰值 %.2f MiB", memory(), peakMemory())) }
      let file = tmp.appendingPathComponent("extensions/agent/config.json")
      let attrs = try FileManager.default.attributesOfItem(atPath: file.path)
      check((attrs[.posixPermissions] as? NSNumber)?.intValue == 0o600, "会话文件权限")
      let bytes = try Data(contentsOf: file)
      check(!String(decoding: bytes, as: UTF8.self).contains("local-test"), "会话文件不保存模型密钥")
      let saved = try JSONSerialization.jsonObject(with: bytes) as? [String: Any]
      check(
        saved?["model"] as? String == work.installed.aiProviders.choices.first?.id,
        "首次发送记住使用的模型和密钥标识")
      let restored = try ExtAgent.Feature(directory: file.deletingLastPathComponent())
      check(!restored.busy && restored.reply == feature.reply, "重启恢复消息不重复执行")
      restored.finish()
      try verifyRelaunch()
      print("\(passed) 项通过")
      return
    }

  }
#endif
