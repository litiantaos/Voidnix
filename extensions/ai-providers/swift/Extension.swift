import AppKit
import Bindings
import Launcher

extension ProviderDefinition {
  static func label(_ endpoint: String) -> String {
    let parts = URL(string: endpoint)?.host?.split(separator: ".") ?? []
    return parts.suffix(2).first?.uppercased() ?? ""
  }
  @MainActor var displayName: String {
    guard name.isEmpty else { return name }
    let label = Self.label(chatEndpoint)
    return label.isEmpty ? localized("未命名提供商", "Unnamed Provider") : label
  }
  var monitor: String {
    if !usageKind.isEmpty {
      return ["deepseek-balance", "zhipu-coding-plan"].contains(usageKind) ? usageKind : ""
    }
    guard let host = URL(string: chatEndpoint)?.host?.lowercased() else { return "" }
    func matches(_ suffix: String) -> Bool { host == suffix || host.hasSuffix("." + suffix) }
    if matches("deepseek.com") { return "deepseek-balance" }
    if matches("bigmodel.cn") || matches("zhipuai.cn") || matches("zhipuai.com") {
      return "zhipu-coding-plan"
    }
    return ""
  }
}

@MainActor package final class Feature: NativeExtension, ModelSource {
  let store: ProviderStore
  let credentialsStore: CredentialStore<[ProviderDefinition]>
  package private(set) var providers: [ProviderDefinition]
  package var changed: (([ProviderDefinition]) -> Void)?
  private var operation: Task<Void, Error>?
  private(set) var needsReload = false
  var busy: Bool { operation != nil }

  @concurrent nonisolated package init(directory: URL) async throws {
    let store = ProviderStore(directory: directory.path)
    let credentials = CredentialStore<[ProviderDefinition]>(directory) { rows, transform in
      for i in rows.indices {
        let provider = rows[i]
        for j in provider.keys.indices {
          let slot = provider.keys[j]
          let scope = [
            provider.id, slot.id, provider.chatEndpoint, provider.responsesEndpoint,
            provider.anthropicEndpoint, provider.usageKind,
          ]
          rows[i].keys[j].apiKey = try transform(scope, slot.apiKey)
        }
      }
    }
    providers = try credentials.open(store.load(), migrate: store.migrate)
    credentialsStore = credentials
    self.store = store
  }
  package var tool: Tool {
    Tool(
      id: "ai-providers", order: 35, name: localized("AI 提供商", "AI Providers"),
      description: localized("统一管理 AI 接口与 Key", "Manage AI endpoints and keys in one place"),
      icon: "key-2-line",
      aliases: [
        "ai", "provider", "api", "key", "models", "llm", "模型", "密钥", "提供商", "opencode", "grok",
      ],
      height: .fit,
      page: { [self] panel, _ in ProviderPage(panel: panel, feature: self) })
  }
  func publish(_ rows: [ProviderDefinition]) {
    guard rows != providers else { return }
    providers = rows
    changed?(rows)
  }

  // 页面可以先退出。磁盘操作和列表发布由扩展一起完成，重开时等同一次提交。
  private func update(_ rows: [ProviderDefinition]?, committed: @escaping () -> Void = {})
    -> Task<Void, Error>
  {
    let task = Task {
      defer {
        operation = nil
        PendingEdits.track(self, nil)
      }
      needsReload = true
      let result = try await Task.detached(priority: .userInitiated) { [store, credentialsStore] in
        guard let rows else {
          return try credentialsStore.open(store.load(), migrate: store.migrate)
        }
        try credentialsStore.save(rows, persist: store.save)
        return rows
      }.value
      needsReload = false
      publish(result)
      committed()
    }
    operation = task
    if rows != nil { PendingEdits.track(self) { try await task.value } }
    return task
  }

  func save(_ rows: [ProviderDefinition], committed: @escaping () -> Void) async throws {
    guard !busy else {
      throw ServiceError.Failed(reason: localized("正在更新提供商", "Updating providers"))
    }
    try await update(rows, committed: committed).value
  }

  func reloadIfNeeded() async throws {
    if let operation { _ = await operation.result }
    guard needsReload, !Task.isCancelled else { return }
    try await (operation ?? update(nil)).value
  }

  package var choices: [ModelChoice] {
    var out: [ModelChoice] = []
    for p in providers where !p.chatEndpoint.isEmpty {
      for key in p.keys where !key.apiKey.isEmpty {
        for model in p.models where !model.isEmpty {
          let label = p.keys.count > 1 ? key.label : ""
          out.append(
            .init(
              id: "\(p.id)::\(key.id)::\(model)", provider: p.displayName, key: label,
              model: model))
        }
      }
    }
    return out
  }
  package func credentials(for selection: String) -> Credentials? {
    let parts = selection.components(separatedBy: "::")
    let model = parts.dropFirst(2).joined(separator: "::")
    guard parts.count > 2, let provider = providers.first(where: { $0.id == parts[0] }),
      !provider.chatEndpoint.isEmpty, !model.isEmpty, provider.models.contains(model),
      let key = provider.keys.first(where: { $0.id == parts[1] }), !key.apiKey.isEmpty
    else { return nil }
    return Credentials(
      endpoint: provider.chatEndpoint, apiKey: key.apiKey,
      model: model)
  }
}
