import Bindings
import Foundation
import Launcher

@MainActor package struct Feature: NativeExtension {
  package let rates = CurrencyBook()
  package init(directory: URL) throws {}
  package var tool: Tool {
    Tool(
      id: "currency", order: 100, name: localized("汇率", "Currency"),
      description: localized("各国货币实时换算", "Real-time currency conversion"),
      icon: "exchange-cny-line",
      aliases: ["汇率", "货币", "currency", "exchange", "usd", "cny", "eur", "jpy"],
      searchField: .prompt(localized("输入金额，如 100 USD、1万美元", "Enter an amount, e.g. 100 USD")),
      search: { [rates] text, _, english in
        rates.lookup(input: text, inside: true, english: english)
      })
  }
}
