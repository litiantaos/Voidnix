#if VERIFY
  import AppKit
  import Bindings
  import Launcher
  import ExtAiProviders
  import ExtClipboard
  import ExtAgent
  import ExtImage
  import ExtTranslate

  extension Verification {
    func pasteChoice(concealed: Bool = false) {
      let before = board.changeCount
      key(36)
      wait { board.changeCount != before }
      let items = board.pasteboardItems ?? []
      check(
        items.count == 1 && items[0].types.contains(.string)
          && items[0].types.contains(.voidnixSource)
          && items[0].types.contains(.concealed) == concealed,
        "提供商内容及标记在同一项，仅密钥标记为敏感")
    }

    private func verifyCredentials() throws {
      let root = tmp.appendingPathComponent("credential-fixtures")
      func legacy(_ id: String, _ json: String) throws -> URL {
        let path = try root.appendingPathComponent(id).privateDirectory()
        try Data(json.utf8).write(to: path.appendingPathComponent("config.json"))
        return path
      }
      func raw(_ dir: URL) throws -> String {
        try String(contentsOf: dir.appendingPathComponent("config.json"), encoding: .utf8)
      }
      let agent = try legacy(
        "agent",
        #"{"model":"","messages":[],"searchKey":"sample-tavily","requireApproval":true,"extra":42}"#
      )
      let image = try legacy("image", #"{"briaToken":"sample-bria"}"#)
      let translate = try legacy(
        "translate", #"{"appKey":"sample-app","appSecret":"sample-youdao"}"#)
      let provider = try legacy(
        "ai-providers",
        #"{"providers":[{"id":"p","name":"P","chatEndpoint":"https://a.example/v1","models":["m"],"keys":[{"id":"k","label":"K","apiKey":"sample-provider"}]}]}"#
      )
      let before = try raw(translate)
      CredentialFixture.items.withLock { $0.locked = true }
      do {
        _ = try replayExtension(ExtTranslate.Feature.self, at: translate)
        check(false, "钥匙串锁定不迁移")
      } catch {
        check(try raw(translate) == before, "钥匙串锁定时保留原配置")
      }
      CredentialFixture.items.withLock { $0.locked = false }
      for _ in 0..<2 {
        let chat = try replayExtension(ExtAgent.Feature.self, at: agent)
        let photos = try replayExtension(ExtImage.Feature.self, at: image)
        let translation = try replayExtension(ExtTranslate.Feature.self, at: translate)
        let source = try replayExtension(ExtAiProviders.Feature.self, at: provider)
        check(
          chat.searchKey == "sample-tavily" && photos.token == "sample-bria"
            && translation.hasYoudao
            && source.credentials(for: "p::k::m")?.apiKey == "sample-provider",
          "四类凭据迁移与重新打开")
      }
      for dir in [agent, image, translate, provider] {
        let saved = try raw(dir)
        check(!saved.contains("sample-") && saved.contains(credentialPrefix()), "配置仅保存凭据引用")
      }
      check(try raw(agent).contains("extra"), "迁移保留未建模字段")
      let moved = try raw(provider).replacingOccurrences(of: "a.example", with: "b.example")
      _ = try legacy("ai-providers", moved)
      let redirected = try replayExtension(ExtAiProviders.Feature.self, at: provider)
      check(
        redirected.choices.isEmpty && redirected.providers[0].keys[0].apiKey.isEmpty,
        "外部改地址后不向新地址提供密钥")
      let saved = try raw(image)
      let references = CredentialFixture.items.withLock { state in
        let refs = state.values
        state.values.removeAll()
        return refs
      }
      defer { CredentialFixture.items.withLock { $0.values = references } }
      let restored = try replayExtension(ExtImage.Feature.self, at: image)
      check(try restored.token.isEmpty && raw(image) == saved, "仅恢复配置时保留引用并允许重新填写")
      restored.configure(cloud: true, token: "new-bria")
      check(flushEdits(), "重新填写凭据后保存")
      let fresh = try replayExtension(ExtImage.Feature.self, at: image)
      check(try fresh.token == "new-bria" && !raw(image).contains("new-bria"), "新凭据从钥匙串恢复")
      fresh.configure(cloud: false)
      check(flushEdits() && CredentialFixture.items.withLock { $0.values.isEmpty }, "清空凭据后移除对应条目")
    }

    func verifyProviders() throws {
      try verifyCredentials()
      let feature = work.installed.aiProviders!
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
      check(board.name != .general && panel.pasteboard.name == board.name, "仅采集独立剪贴板")
      work.clipboard.monitor(true)
      pasteChoice()
      let url = feature.providers[0].responsesEndpoint
      check(board.string(forType: .string) == url, "粘贴独立 Responses 地址")
      work.clipboard.sample()
      wait { work.clips.recentlyCopied() == url }
      let history = try work.clips.list(query: "", kind: "all", favorites: false, english: false)
      check(history.map(\.content) == [url] && history.first?.source == "Voidnix", "地址正常进入历史")
      key(36, .command)
      pasteChoice(concealed: true)
      let secret = feature.providers[0].keys[0].apiKey
      check(board.string(forType: .string) == secret, "粘贴示例密钥")
      work.clipboard.sample()
      waitForFinish(work.clipboard.finish())
      let after = try work.clips.list(query: "", kind: "all", favorites: false, english: false)
      let results = try work.clips.list(
        query: secret, kind: "all", favorites: false, english: false)
      work.clipboard.monitor(true)
      panel.present(fill: true)
      wait { panel.ready }
      check(
        after == history && results.isEmpty && panel.query == url,
        "密钥不进入历史、搜索或最近填充，原记录不变")
      panel.dismiss()
      check(panel.open("ai-providers"), "填充后返回提供商")
      wait { feature.ready(in: view) }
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
      wait { feature.choices.count == 3 }
      check(
        !panel.modal && feature.choices.count == 3 && feature.choices[0].label == "glm-5",
        "移除备用 Key 并同步选用标签")
      key(126)
      key(36)
      let controls = fields()
      check(controls.count == 2, "编辑密钥")
      controls[1].stringValue = "weekly-example"
      key(36)
      wait { !panel.modal }
      check(
        feature.providers[0].keys.count == 1
          && feature.providers[0].keys[0].apiKey == "weekly-example", "紧接删除编辑主号不会恢复备用 Key")
      wait { feature.ready(in: view) }
      try snapshot("providers-weekly")
      key(36, .command)
      key(126)
      pasteChoice()
      check(board.string(forType: .string) == "glm-4", "保留最后一把 Key，菜单末项为模型")
      work.clipboard.sample()
      wait { work.clips.recentlyCopied() == "glm-4" }
      waitForFinish(work.clipboard.finish())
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
      try verifyProviderConflict()
      print("提供商通过 \(passed) 项")
    }

    private func verifyProviderConflict() throws {
      let feature = work.installed.aiProviders!
      let path = tmp.appendingPathComponent("extensions/ai-providers/config.json")
      let listener = feature.changed
      var publications = 0
      feature.changed = { rows in
        publications += 1
        listener?(rows)
      }
      defer { feature.changed = listener }

      action("添加 Key")
      let inputs = fields()
      check(inputs.count == 2, "添加临时密钥")
      inputs[0].stringValue = "备用"
      inputs[1].stringValue = "backup-example"
      key(36)
      key(36)
      key(53)
      key(53)
      check(panel.open("ai-providers"), "提交后立即离开并重开")
      wait { feature.idle && feature.ready(in: view) }
      let saved = feature.providers
      check(saved[0].keys.count == 2 && publications == 1, "重复回车只提交和通知一次")

      let prior = CredentialFixture.items.withLock { $0.values }
      let external = Data(#"{"providers":[]}"#.utf8)
      key(36)
      let draft = fields()
      check(draft.count == 2, "打开待冲突的密钥表单")
      draft[0].stringValue = "尚未提交"
      try external.write(to: path, options: .atomic)
      key(36)
      wait {
        descendants(view).contains { ($0 as? NSTextField)?.stringValue.contains("外部更改") == true }
      }
      check(panel.modal && fields().first?.stringValue == "尚未提交", "冲突在原表单提示并保留输入")
      try snapshot("providers-conflict")
      check(
        draft.allSatisfy { $0.visibleRect.contains($0.bounds) && $0.window === panel },
        "冲突提示不裁切原输入框")
      Language.english = true
      key(36)
      wait {
        descendants(view).contains {
          ($0 as? NSTextField)?.stringValue == "Settings changed on disk. Reopen AI Providers."
        }
      }
      check(
        draft.allSatisfy { $0.visibleRect.contains($0.bounds) } && draft[0].stringValue == "尚未提交",
        "英文保存冲突仍显示完整表单和草稿")
      Language.english = false
      action("删除")
      wait { feature.idle }
      check(panel.modal && fields().first?.stringValue == "尚未提交", "表单删除冲突保留输入")
      key(53)
      key(36, .command)
      key(126)
      key(36)
      wait { feature.idle }
      check(try Data(contentsOf: path) == external, "编辑和两种删除均保留外部配置")
      check(feature.providers == saved && publications == 1, "冲突不发布草稿或通知网关")
      check(CredentialFixture.items.withLock { $0.values == prior }, "冲突回收新密钥并保留原密钥")
      key(53)
      check(panel.open("ai-providers"), "取消后再进入提供商")
      wait { feature.providers.isEmpty }
      check(feature.choices.isEmpty && publications == 2, "仅发布重读成功的磁盘配置")
    }
  }
#endif
