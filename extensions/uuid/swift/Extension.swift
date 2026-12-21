import Bindings
import Foundation
import Launcher

@MainActor package struct Feature: NativeExtension {
  package init(directory: URL) throws {}
  package var tool: Tool {
    Tool(
      id: "uuid", order: 70, name: "UUID",
      description: localized("一键生成 UUID 和短 ID", "Generate UUIDs and short IDs"),
      icon: "fingerprint-line",
      aliases: ["uuid", "guid", "nanoid", "唯一", "标识"],
      search: { _, _, _ in uuidAnswers() })
  }
}
