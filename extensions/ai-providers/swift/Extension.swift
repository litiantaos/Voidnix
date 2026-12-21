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
  package private(set) var providers: [ProviderDefinition]
  package var changed: (([ProviderDefinition]) -> Void)?

  package init(directory: URL) throws {
    store = ProviderStore(directory: directory.path)
    providers = try store.load()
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
  func save(_ rows: [ProviderDefinition]) throws {
    try store.save(providers: rows)
    providers = rows
    changed?(rows)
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
