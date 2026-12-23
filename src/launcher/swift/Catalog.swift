import AppKit
import Bindings

package typealias Provider = @Sendable (String, Ticket, Bool) throws -> SearchBatch
package struct Tool: Sendable {
  package enum SearchField: Sendable {
    case standard
    case prompt(String)
  }
  package let id: String
  package let name, description, icon: String
  package let searchField: SearchField?
  package let order: Int
  package let hidden: Bool
  package let screens: [Screen]
  package let shortcut: Shortcut?
  package let menu: MenuSection?
  let height: WindowHeight
  let action: (@MainActor @Sendable (Panel, Hit) -> Void)?
  let fileTypes: FileTypes
  let receive: (@MainActor @Sendable (Panel, String?, Transfer) -> Delivery)?
  package let entry: Entry
  let factory: (@MainActor @Sendable (Panel, Bool) -> any Page)?
  let search: Provider?
  package init(
    id: String, order: Int, name: String, description: String, icon: String, aliases: [String],
    searchField: SearchField? = nil, hidden: Bool = false,
    height: WindowHeight = .standard, screens: [Screen] = [], search: Provider? = nil,
    shortcut: Shortcut? = nil, menu: MenuSection? = nil,
    action: (@MainActor @Sendable (Panel, Hit) -> Void)? = nil,
    fileTypes: FileTypes = .none,
    receive: (@MainActor @Sendable (Panel, String?, Transfer) -> Delivery)? = nil,
    page: (@MainActor @Sendable (Panel, Bool) -> any Page)? = nil
  ) {
    precondition(Set(screens.map(\.id)).count == screens.count)
    precondition(
      Set(screens.map(\.title)).count == screens.count && screens.allSatisfy { !$0.title.isEmpty })
    self.order = order
    self.hidden = hidden
    self.searchField = searchField
    self.height = height
    self.screens = screens
    self.shortcut = shortcut
    self.menu = menu
    self.action = action
    self.fileTypes = fileTypes
    self.receive = receive
    self.id = id
    self.name = name
    self.description = description
    self.icon = icon
    self.search = search
    factory = page
    entry = Entry(
      order: hidden ? nil : UInt32(order), id: id, name: name, description: description,
      aliases: aliases)
  }
}

@MainActor package protocol Page: AnyObject {
  var summary: String { get }
  var body: NSView { get }
  var accessory: NSView { get }
  var editor: NSView? { get }
  var preferredHeight: CGFloat { get }
  func configure(_ screen: String?)
  func input(_ query: String)
  func key(_ event: NSEvent) -> Bool
  func deactivate()
}
extension Page {
  package var summary: String { "" }
  package var preferredHeight: CGFloat { Style.height }
  package var accessory: NSView { NSView(frame: .zero) }
  package func configure(_ screen: String?) {}
  package var editor: NSView? { nil }
  package func input(_ query: String) {}
  package func key(_ event: NSEvent) -> Bool { false }
  package func deactivate() {}
}

struct Result {
  enum Action {
    case choose(Hit)
    case web(URL?)
    case enter(Tool, String, screen: String? = nil, filter: String = "")
    case tools
  }
  enum Group: String {
    case recent = "最近"
    case application = "应用"
    case tool = "扩展"
    case file = "文件"
    case clipboard = "剪贴板"
    case web = "网页搜索"
    @MainActor var label: String {
      guard Language.english else { return rawValue }
      return switch self {
      case .recent: "Recent"
      case .application: "Apps"
      case .tool: "Extensions"
      case .file: "Files"
      case .clipboard: "Clipboard"
      case .web: "Web"
      }
    }
  }
  let group: Group
  let title: String
  var detail = "", icon = "", source = ""
  var highlight = false, danger = false
  let action: Action
  var identity: String {
    switch action {
    case .choose(let hit): return hit.owner + ":" + hit.identity
    case .enter(let tool, _, let screen, _):
      return group.rawValue + tool.id + (screen.map { "." + $0 } ?? "")
    default: return title
    }
  }
  var path: URL? {
    guard case .choose(let hit) = action, [Category.application, .file, .folder].contains(hit.kind)
    else {
      return nil
    }
    return URL(fileURLWithPath: hit.identity, isDirectory: hit.kind != .file)
  }
}

package func clipTime(_ time: Int64) -> String {
  let date = Date(timeIntervalSince1970: Double(time) / 1000)
  let parts = Calendar.current.dateComponents([.month, .day, .hour, .minute], from: date)
  let hm = String(format: "%02d:%02d", parts.hour ?? 0, parts.minute ?? 0)
  return Calendar.current.isDateInToday(date)
    ? hm : String(format: "%02d/%02d ", parts.month ?? 0, parts.day ?? 0) + hm
}
struct Catalog {
  private static let toolLimit = Int(globalToolLimit())
  private let tools: [String: Tool]
  var recent = [Result]()

  init(tools: [Tool]) {
    self.tools = Dictionary(uniqueKeysWithValues: tools.map { ($0.id, $0) })
  }
  subscript(_ id: String?) -> Tool? { id.flatMap { tools[$0] } }

  mutating func remember(
    _ tool: Tool, query: String, screen: Screen?, filter: String, summary: String
  ) {
    guard !tool.hidden else { return }
    let excerpt = summary.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ").prefix(
      80)
    let row = Result(
      group: .recent, title: tool.name + (screen.map { " · " + $0.title } ?? ""),
      detail: screen == nil ? (excerpt.isEmpty ? query : String(excerpt)) : filter, icon: tool.icon,
      action: .enter(tool, query, screen: screen?.id, filter: filter))
    recent.removeAll { $0.identity == row.identity }
    recent.insert(row, at: 0)
    if recent.count > 3 { recent.removeLast() }
  }
  @MainActor func display(_ rows: [Hit], input: String, tool: Tool?) -> [Result] {
    var result = rows.compactMap { hit -> Result? in
      let owner = self[hit.owner]
      var row = Result(
        group: .tool, title: hit.title, detail: hit.detail, icon: hit.icon, action: .choose(hit))
      switch hit.kind {
      case .application:
        return Result(
          group: .application, title: hit.title, detail: hit.detail, action: .choose(hit))
      case .file, .folder:
        let path = (hit.identity as NSString).deletingLastPathComponent
        return Result(
          group: .file, title: hit.title, detail: path, icon: hit.icon, action: .choose(hit))
      case .tool:
        guard let owner else { return nil }
        return Result(
          group: .tool, title: hit.title, detail: input.hasPrefix("/") ? "" : hit.detail,
          icon: owner.icon, action: .enter(owner, ""))
      case .instant, .answer, .problem, .retry:
        row.highlight = hit.kind == .instant
        row.danger = hit.kind == .problem || hit.kind == .retry
        if tool == nil { row.source = owner?.name ?? "" }
      case .clipboard:
        return Result(
          group: .clipboard, title: hit.title,
          detail: hit.detail + " • " + clipTime(Int64(hit.value) ?? 0), icon: hit.icon,
          action: .choose(hit))
      case .history: break
      }
      return row
    }
    if tool == nil && input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
      result =
        recent + result + [
          Result(
            group: .tool, title: localized("输入 / 浏览全部工具", "Type / to browse all tools"),
            icon: "apps-2-line", action: .tools)
        ]
    }
    return result
  }
  /// 全局补发只影响即时答案和它自己的入口，其他分组保留原序。
  static func merge(_ rows: [Hit], _ extra: [Hit]) -> [Hit] {
    if rows.isEmpty { return extra }
    if extra.isEmpty { return rows }
    var merged = rows.filter { row in row.kind != .tool || !extra.contains { $0.owner == row.owner }
    }
    func answer(_ hit: Hit) -> Bool {
      [.instant, .answer, .problem, .retry].contains(hit.kind)
    }
    let i = merged.firstIndex { $0.kind != .application && !answer($0) } ?? merged.count
    merged.insert(contentsOf: extra, at: i)
    var tools = 0
    return merged.filter {
      guard $0.kind == .tool || answer($0) else { return true }
      tools += 1
      return tools <= toolLimit
    }
  }
  @MainActor static func web(_ input: String) -> Result {
    let bing = input == "//b" || input.hasPrefix("//b ")
    let term = input.dropFirst(bing ? 3 : 2).trimmingCharacters(in: .whitespacesAndNewlines)
    let direct = term.hasPrefix("https://") || term.hasPrefix("http://")
    let domain = term.contains(
      /^(?:[A-Za-z0-9_.-]+\.[A-Za-z]{2,}|(?:[0-9]{1,3}\.){3}[0-9]{1,3}(?::[0-9]+)?)(?:\/.*)?$/)
    if direct || domain {
      let path = direct ? term : "https://" + term
      return Result(
        group: .web, title: localized("打开链接", "Open URL"), detail: path, icon: "links-line",
        action: .web(URL(string: path)))
    }
    let base = bing ? "https://www.bing.com/search?q=" : "https://www.google.com/search?q="
    let allowed = CharacterSet(
      charactersIn: "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'()")
    let encoded = term.addingPercentEncoding(withAllowedCharacters: allowed)
    let url = encoded.flatMap { URL(string: base + $0) }
    return Result(
      group: .web,
      title: bing ? localized("Bing 搜索", "Bing Search") : localized("Google 搜索", "Google Search"),
      detail: bing
        ? localized("在默认浏览器中打开", "Open in default browser")
        : localized("在默认浏览器中打开，//b 可使用 Bing 搜索", "Open in default browser (//b for Bing)"),
      icon: "earth-line", action: .web(term.isEmpty ? nil : url))
  }
}
