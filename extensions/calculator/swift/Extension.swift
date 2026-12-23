import AppKit
import Bindings
import Launcher

package typealias Feature = MathTool
@MainActor package struct MathTool: NativeExtension {
  @concurrent nonisolated package init(directory: URL) async throws {
    history = try Bindings.Calculator(
      path: directory.privateDirectory().appendingPathComponent("history.db").path)
  }
  package let history: Bindings.Calculator
  package var tool: Tool {
    Tool(
      id: "calculator", order: 90, name: localized("计算器", "Calculator"),
      description: localized("输入算式，立即出结果", "Type an expression, get the answer"),
      icon: "calculator-line",
      aliases: ["calc", "calculator", "math", "计算器", "数学"],
      searchField: .prompt(localized("输入算式", "Type an expression")),
      search: { [history] text, _, _ in
        SearchBatch(hits: try history.rows(input: text), pending: nil)
      },
      action: { [history] panel, row in
        guard panel.copyAnswer(row.value), row.kind == .instant else { return }
        DispatchQueue.global(qos: .userInitiated).async {
          do { try history.record(expr: row.detail, value: row.value) } catch { NSLog("计算历史保存失败") }
        }
      })
  }
}
