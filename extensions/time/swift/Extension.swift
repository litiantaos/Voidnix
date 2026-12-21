import Bindings
import Foundation
import Launcher

@MainActor package struct Feature: NativeExtension {
  package init(directory: URL) throws {}
  package var tool: Tool {
    Tool(
      id: "time", order: 50, name: localized("时间戳", "Timestamp"),
      description: localized("时间戳与日期互转", "Convert timestamps and dates"), icon: "time-line",
      aliases: ["时间", "时间戳", "timestamp", "date", "unix", "epoch"],
      searchField: .prompt(localized("输入时间戳或日期", "Enter a timestamp or date")),
      search: { text, _, english in timeAnswers(input: text, english: english) })
  }
}
