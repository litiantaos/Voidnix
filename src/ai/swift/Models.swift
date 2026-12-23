import Foundation

/// 选择键由消费者持久化。只在发请求时取一把凭据。
package struct ModelChoice: Sendable, Equatable {
  package let id, provider, key, model: String
  package var title: String {
    [provider, key, model].filter { !$0.isEmpty }.joined(separator: " · ")
  }
  package var label: String { key.isEmpty ? model : model + " · " + key }
  package init(id: String, provider: String, key: String, model: String) {
    self.id = id
    self.provider = provider
    self.key = key
    self.model = model
  }
}

package struct Credentials: Sendable {
  package let endpoint, apiKey, model: String
  package init(endpoint: String, apiKey: String, model: String) {
    self.endpoint = endpoint
    self.apiKey = apiKey
    self.model = model
  }
}

@MainActor package protocol ModelSource: AnyObject {
  var choices: [ModelChoice] { get }
  func credentials(for selection: String) -> Credentials?
}

@MainActor package var modelSourceUnavailable: String {
  localized("AI 提供商未载入", "AI Providers unavailable")
}

extension Item {
  /// 未载入的提供商不能当成空列表，否则保存时会清掉已有选择。
  package static func models(
    _ source: (any ModelSource)?, _ title: String, _ detail: String, id: String? = nil,
    group: String, action: @escaping () -> Void
  ) -> Item {
    Item(
      title, source == nil ? modelSourceUnavailable : detail, id: id, group: group,
      action: source == nil ? nil : action)
  }
}
