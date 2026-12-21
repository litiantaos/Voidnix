import Bindings
import Foundation
import Launcher

@MainActor package struct Feature: NativeExtension {
  let source = IpLookup()
  package init(directory: URL) throws {}
  package var tool: Tool {
    Tool(
      id: "ip", order: 60, name: localized("IP 信息", "IP Info"),
      description: localized("查本机 IP 与归属地", "Check your IP and look up any IP"),
      icon: "global-line",
      aliases: ["ip", "network", "网络", "地址"],
      searchField: .prompt(localized("输入 IP，留空查本机", "Enter an IP, leave empty for local")),
      search: { [source] text, _, english in source.lookup(input: text, english: english) })
  }
}
