import AppKit
import Bindings
import Launcher

/// 只消费末尾的独立命令，正文、文件路径、行内除号都不是触发器。
final class Slash: NSView {
  private var commands = [AgentCommand]()
  private var index = 0 { didSet { needsDisplay = true } }
  private var pressed: Int?
  private var prefix = ""
  var select: ((AgentCommand, String) -> Void)?
  var height: CGFloat { 2 * Style.menuInset + CGFloat(commands.count) * Style.menuRowHeight }
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    isHidden = true
    addTrackingArea(
      NSTrackingArea(
        rect: .zero, options: [.inVisibleRect, .activeAlways, .mouseMoved], owner: self))
    setAccessibilityElement(true)
    setAccessibilityRole(.list)
    setAccessibilityLabel(localized("斜杠命令", "Slash commands"))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  static func token(_ text: String) -> (String, String)? {
    guard let start = text.lastIndex(of: "/"),
      start == text.startIndex || text[text.index(before: start)].isWhitespace,
      !text[start...].contains(where: \.isWhitespace)
    else { return nil }
    let end =
      text[..<start].lastIndex { !$0.isWhitespace }.map { text.index(after: $0) } ?? text.startIndex
    return (String(text[..<end]), String(text[text.index(after: start)...]))
  }
  func update(_ text: String) {
    guard let (draft, query) = Self.token(text) else {
      hide()
      return
    }
    pressed = nil
    prefix = draft
    commands = agentCommands(query: query)
    index = 0
    isHidden = commands.isEmpty
  }
  func hide() {
    pressed = nil
    isHidden = true
    prefix = ""
    commands.removeAll(keepingCapacity: true)
  }
  func key(_ event: NSEvent) -> Bool {
    guard !isHidden, !commands.isEmpty else { return false }
    switch event.keyCode {
    case 125, 126:
      index = (index + commands.count + (event.keyCode == 125 ? 1 : -1)) % commands.count
    case 36, 76:
      if event.modifierFlags.contains(.shift) { return false }
      return choose(index)
    case 53: hide()
    case 123, 124, 115, 119, 116, 121:
      hide()
      return false
    default: return false
    }
    return true
  }
  private func row(_ i: Int) -> NSRect {
    let inset = Style.menuInset
    return NSRect(
      x: inset, y: inset + CGFloat(i) * Style.menuRowHeight,
      width: bounds.width - 2 * inset, height: Style.menuRowHeight)
  }
  private func hit(_ event: NSEvent) -> Int? {
    let point = convert(event.locationInWindow, from: nil)
    return commands.indices.first { row($0).contains(point) }
  }
  override func mouseMoved(with event: NSEvent) {
    if let i = hit(event), i != index { index = i }
  }
  override func mouseDown(with event: NSEvent) {
    pressed = hit(event)
    if let pressed { index = pressed }
  }
  override func mouseDragged(with event: NSEvent) { mouseMoved(with: event) }
  override func mouseUp(with event: NSEvent) {
    defer { pressed = nil }
    if let pressed, hit(event) == pressed { _ = choose(pressed) }
  }
  private func choose(_ i: Int) -> Bool {
    guard window != nil, !isHiddenOrHasHiddenAncestor, commands.indices.contains(i), let select
    else { return false }
    select(commands[i], prefix)
    return true
  }
  override func accessibilityPerformPress() -> Bool { choose(index) }
  override func accessibilityValue() -> Any? {
    guard commands.indices.contains(index) else { return nil }
    let (_, zh, en, _) = labels(commands[index])
    return localized(zh, en)
  }
  override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
    commands.enumerated().map { i, command in
      let (_, zh, en, _) = labels(command)
      return NSAccessibilityCustomAction(name: localized(zh, en)) { [weak self] in
        guard let self, commands.indices.contains(i), commands[i] == command else { return false }
        return choose(i)
      }
    }
  }
  private func labels(_ command: AgentCommand) -> (String, String, String, String) {
    switch command {
    case .newChat: ("add-line", "新会话", "New chat", localized("清空当前对话", "Clear the conversation"))
    case .model:
      ("brain-line", "切换模型", "Switch model", localized("选择提供商与模型", "Pick a provider and model"))
    case .history:
      ("chat-history-line", "历史消息", "History", localized("跳到某条历史消息", "Jump to a past message"))
    }
  }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(Style.panelRadius, fill: Style.surface, edge: Style.divider)
    for (i, command) in commands.enumerated() {
      let row = row(i)
      let active = i == index
      if active { row.rounded(Style.controlRadius, fill: Style.active) }
      let (icon, zh, en, hint) = labels(command)
      let title = localized(zh, en)
      let content = row.insetBy(dx: Style.inset, dy: 0)
      let glyph = NSRect(
        x: content.minX, y: row.midY - Style.iconSize / 2,
        width: Style.iconSize, height: Style.iconSize)
      Icons.draw(icon, in: glyph, color: active ? Style.accent : Style.muted)
      let caption = NSRect(
        x: glyph.maxX + Style.spacing, y: row.minY,
        width: ceil(title.textWidth(13, .medium)) + 1, height: row.height)
      title.paint(
        in: caption, size: 13, color: active ? Style.accent : Style.secondary, weight: .medium)
      if !Language.english {
        let x = caption.maxX + Style.spacing
        let end = content.maxX - ceil(hint.textWidth(11)) - Style.spacing
        ("· " + en).paint(
          in: NSRect(x: x, y: row.minY, width: end - x, height: row.height), size: 11,
          color: Style.muted)
      }
      hint.paint(in: content, size: 11, color: Style.muted, align: .right)
    }
  }
}
