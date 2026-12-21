import Bindings
import Foundation
import Launcher

@MainActor package struct Feature: NativeExtension {
  package init(directory: URL) throws {}
  package var tool: Tool {
    Tool(
      id: "base64", order: 80, name: "Base64",
      description: localized("Base64 编码与解码", "Encode and decode Base64"), icon: "code-s-slash-line",
      aliases: ["编码", "解码", "encode", "decode", "base64"],
      searchField: .prompt(localized("输入要编码或解码的文本", "Enter text to encode or decode")),
      search: { text, _, english in base64Answers(input: text, english: english) })
  }
}
