import AppKit
import Bindings
import Launcher

@MainActor final class ProviderPage: Page {
  unowned let panel: Panel
  private let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  private let list = SettingsView()
  private var queries: [Task<Void, Never>] = []
  private var usage: [String: Meter] = [:]
  private var countdown: Task<Void, Never>?
  private var needsRefresh = true
  private var canEdit: Bool { !needsRefresh && !feature.busy && panel.activePage === self }
  var body: NSView { root }
  var preferredHeight: CGFloat { max(Style.height, list.preferredHeight) }
  var accessory: NSView {
    .toolbar(
      Button("information-line", hint: localized("配置说明", "Config Guide")) { [weak self] in
        self?.guide()
      },
      Button("add-line", hint: localized("添加提供商", "Add Provider")) { [weak self] in self?.provider()
      })
  }

  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    list.context = { [weak self] id in self?.actions(id) }
  }
  private func guide() {
    panel.guide(
      localized("使用说明", "Usage Guide"),
      localized(
        """
        **AI Agent、翻译和 AI 网关** 共用这里的模型与密钥。

        - 添加提供商时填写 Chat Completions 地址和密钥。可选填 Responses 与 Anthropic Messages 地址。
        - 接入外部工具时使用网关的本地地址和占位密钥。网关按模型选择提供商并轮换密钥。
        - 选中密钥后按 **Cmd+Enter** 可粘贴密钥、接口地址或模型名。
        """,
        """
        **AI Agent, Translate, and AI Gateway** share the models and keys configured here.

        - Enter a Chat Completions URL and an API key. Responses and Anthropic Messages URLs are optional.
        - Connect external tools using the gateway’s local address and a placeholder key. The gateway routes by model and rotates keys.
        - Select a key and press **Cmd+Enter** to paste the key, an endpoint, or a model name.
        """
      ))
  }
  func input(_ query: String) {
    guard needsRefresh, queries.isEmpty else { return }
    guard feature.needsReload || feature.busy else { return fetchUsage() }
    queries.append(
      Task { [weak self, feature] in
        do {
          try await feature.reloadIfNeeded()
          guard !Task.isCancelled, let self, panel.activePage === self else { return }
          usage.removeAll()
          fetchUsage()
        } catch {
          guard !Task.isCancelled, let self, panel.activePage === self else { return }
          panel.message(error.localizedDescription, error: true)
        }
      })
  }
  private func refresh() {
    if feature.providers.isEmpty {
      list.update([])
      root.subviews = []
      root.cover(
        setupState(
          localized("请添加 AI 提供商", "Please add an AI provider"),
          action: .action(localized("添加提供商", "Add Provider"), primary: true) { [weak self] in
            self?.provider()
          }))
    } else {
      var items: [Item] = []
      for p in feature.providers {
        let header = Canvas(frame: NSRect(x: 0, y: 0, width: Style.rowWidth, height: 28))
        let name = NSTextField.caption(p.displayName, size: 12, weight: .medium, color: Style.muted)
        name.sizeToFit()
        let w = min(650, ceil(name.frame.width) + 2)
        header.place(name, 0, 5, w, 18)
        let edit = Button(Screen.settingsIcon(), hint: localized("编辑提供商", "Edit Provider")) {
          [weak self] in
          self?.provider(p)
        }
        let add = Button("add-line", hint: localized("添加 Key", "Add Key")) { [weak self] in
          self?.edit(p)
        }
        header.place(edit, header.bounds.width - 64, 0, 28, 28)
        header.place(add, header.bounds.width - 28, 0, 28, 28)
        for (i, slot) in p.keys.enumerated() {
          items.append(
            Item(
              "", id: slot.id, control: usage[slot.id],
              heading: i == 0 ? header : nil
            ) { [weak self] in self?.edit(p, slot) })
        }
      }
      list.update(items)
      if list.superview == nil {
        root.subviews = []
        root.cover(list)
      }
    }
    if panel.activePage === self { panel.resizeForContent() }
  }

  private func fetchUsage() {
    deactivate()
    needsRefresh = false
    var visible = [String: Meter]()
    for provider in feature.providers {
      let kind = provider.monitor
      for slot in provider.keys {
        let key = slot.apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !kind.isEmpty, !key.isEmpty else {
          visible[slot.id] = Meter(slot, .plain)
          continue
        }
        visible[slot.id] = usage[slot.id] ?? Meter(slot, .loading)
        queries.append(
          Task { [weak self, store = feature.store, endpoint = provider.chatEndpoint] in
            let state: Usage
            do {
              state = try await Usage.read(store, kind: kind, key: key, endpoint: endpoint)
            } catch {
              state = .failure(error.localizedDescription)
            }
            guard !Task.isCancelled, let self else { return }
            usage[slot.id] = Meter(slot, state)
            refresh()
            if !state.windows.isEmpty { scheduleCountdown() }
          })
      }
    }
    usage = visible
    refresh()
  }
  private func scheduleCountdown() {
    guard countdown == nil else { return }
    countdown = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .seconds(30)) } catch { return }
        guard let self else { return }
        for meter in usage.values where !meter.usage.windows.isEmpty { meter.update() }
      }
    }
  }
  func deactivate() {
    needsRefresh = true
    countdown?.cancel()
    countdown = nil
    for task in queries { task.cancel() }
    queries.removeAll()
  }
  private func commit(_ p: ProviderDefinition, remove: Bool = false, reveal index: Int? = nil)
    async -> String?
  {
    var rows = feature.providers
    if let i = rows.firstIndex(where: { $0.id == p.id }) {
      if remove { rows.remove(at: i) } else { rows[i] = p }
    } else if !remove {
      rows.append(p)
    }
    do {
      try await feature.save(rows) { [weak self] in
        guard let self, !needsRefresh, panel.activePage === self else { return }
        usage.removeAll()
        fetchUsage()
        if let index {
          let visible = feature.providers.flatMap(\.keys)
          if !visible.isEmpty { list.reveal(visible[min(index, visible.count - 1)].id) }
        }
      }
      return nil
    } catch ServiceError.InvalidRecord(let index, let key) {
      if let key {
        return localized(
          "第 \(index + 1) 个提供商的第 \(key + 1) 把密钥标识为空或重复。",
          "Provider \(index + 1) has a missing or duplicate ID for key \(key + 1).")
      }
      return localized(
        "第 \(index + 1) 个提供商的标识为空或重复，或未配置密钥。",
        "Provider \(index + 1) needs a unique ID and at least one key.")
    } catch ServiceError.ConfigChanged {
      return localized(
        "提供商配置已在外部更改，请重新打开 AI 提供商。",
        "Settings changed on disk. Reopen AI Providers.")
    } catch {
      return error.localizedDescription
    }
  }
  private func provider(_ original: ProviderDefinition? = nil) {
    guard canEdit else { return }
    var fields = [
      Field(localized("名称", "Name"), original?.name ?? "", placeholder: "EXAMPLE"),
      Field(
        "Chat Completions URL", original?.chatEndpoint ?? "",
        placeholder: "https://api.example.com/v1"),
      Field(
        "Responses URL", original?.responsesEndpoint ?? "",
        placeholder: "https://api.example.com/v1"),
      Field(
        "Anthropic Messages URL", original?.anthropicEndpoint ?? "",
        placeholder: "https://open.bigmodel.cn/api/anthropic"),
      Field(
        localized("模型 ID", "Model ID"), original?.models.joined(separator: "\n") ?? "",
        placeholder: localized("模型 ID", "Model ID"), multiple: true),
    ]
    if original == nil {
      fields += [
        Field(localized("备注", "Note"), placeholder: localized("默认", "Default")),
        Field("API Key", secret: true),
      ]
    }
    let title =
      original == nil ? localized("添加提供商", "Add Provider") : localized("编辑提供商", "Edit Provider")
    panel.form(
      title, fields: fields, remove: original.map { deleteAction($0) },
      submit: { [weak self] values in
        let v = values.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        guard !v[1].isEmpty else {
          return localized("请填写 Chat Completions URL", "Please enter the Chat Completions URL")
        }
        if original == nil && v[6].isEmpty {
          return localized("请填写 API Key", "Please enter the API Key")
        }
        let models = v[4].components(separatedBy: CharacterSet(charactersIn: ",，\n")).map {
          $0.trimmingCharacters(in: .whitespaces)
        }.filter { !$0.isEmpty }
        let keys =
          original?.keys ?? [
            ProviderKey(
              id: UUID().uuidString, label: v[5].isEmpty ? localized("默认", "Default") : v[5],
              apiKey: v[6])
          ]
        return await self?.commit(
          ProviderDefinition(
            id: original?.id ?? UUID().uuidString,
            name: v[0].isEmpty ? ProviderDefinition.label(v[1]) : v[0], chatEndpoint: v[1],
            responsesEndpoint: v[2],
            anthropicEndpoint: v[3], models: models, keys: keys,
            usageKind: original?.usageKind ?? ""))
      })
  }
  private func edit(_ p: ProviderDefinition, _ old: ProviderKey? = nil) {
    guard canEdit else { return }
    let fields = [
      Field(
        localized("备注", "Note"), old?.label ?? "",
        placeholder: localized("主号 / 备用", "Primary / Backup")),
      Field("API Key", old?.apiKey ?? "", secret: true),
    ]
    panel.form(
      old == nil ? localized("添加 Key", "Add Key") : localized("编辑 Key", "Edit Key"), fields: fields,
      size: .small,
      remove: p.keys.count > 1 ? old.map { deleteAction(p, $0) } : nil,
      submit: { [weak self] values in
        let label = values[0].trimmingCharacters(in: .whitespacesAndNewlines)
        let apiKey = values[1].trimmingCharacters(in: .whitespacesAndNewlines)
        var updated = p
        let slot = ProviderKey(
          id: old?.id ?? UUID().uuidString, label: label.isEmpty ? "Key" : label, apiKey: apiKey)
        if let i = p.keys.firstIndex(where: { $0.id == slot.id }) {
          updated.keys[i] = slot
        } else {
          updated.keys.append(slot)
        }
        return await self?.commit(updated)
      })
  }

  private func deleteAction(_ provider: ProviderDefinition, _ key: ProviderKey? = nil)
    -> @MainActor () async -> String?
  {
    { [weak self] in await self?.remove(provider, key) }
  }
  private func remove(_ provider: ProviderDefinition, _ key: ProviderKey?) async -> String? {
    let order = feature.providers.flatMap(\.keys).map(\.id)
    let index = order.firstIndex { $0 == list.selection } ?? 0
    var changed = provider
    if let key { changed.keys.removeAll { $0.id == key.id } }
    if let error = await commit(changed, remove: key == nil, reveal: index) { return error }
    if canEdit, key != nil { panel.message(localized("已删除 Key", "Key deleted")) }
    return nil
  }
  private func actions(_ id: String) {
    guard canEdit else { return }
    for p in feature.providers {
      guard let slot = p.keys.first(where: { $0.id == id }) else { continue }
      let models = p.models.filter { !$0.isEmpty }
      func paste(
        _ name: String, _ value: String, _ icon: String = "links-line", concealed: Bool = false
      ) -> Choice {
        Choice(localized("粘贴 ", "Paste ") + name, icon, disabled: value.isEmpty) { [weak panel] in
          guard let panel, let target = panel.pasteTarget() else { return }
          Task { [weak panel] in
            await panel?.paste(.text(value, concealed: concealed), to: target)
          }
        }
      }
      var items = [
        paste("Key", slot.apiKey, "key-2-line", concealed: true),
        paste("Chat Completions URL", p.chatEndpoint),
      ]
      if !p.responsesEndpoint.isEmpty {
        items.append(paste("Responses URL", p.responsesEndpoint))
      }
      if !p.anthropicEndpoint.isEmpty {
        items.append(paste("Anthropic Messages URL", p.anthropicEndpoint))
      }
      if models.isEmpty {
        items.append(paste(localized("模型", "Model"), "", "cpu-line"))
      } else {
        items += models.map { paste($0, $0, "cpu-line") }
      }
      if p.keys.count > 1 {
        items.append(
          Choice(
            localized("删除 Key", "Delete Key"), "delete-bin-line", danger: true, separated: true
          ) { [weak self] in
            Task.immediate { @MainActor in
              guard let self, let error = await self.remove(p, slot), self.canEdit else { return }
              self.panel.message(error, error: true)
            }
          })
      }
      panel.menu(items)
      return
    }
  }
  func key(_ event: NSEvent) -> Bool {
    if feature.providers.isEmpty && event.isReturn {
      provider()
      return true
    }
    return list.key(event)
  }
}
