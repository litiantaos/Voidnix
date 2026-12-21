import AppKit
import Launcher

/// 离开会话立即卸下排版器。流式期间只更新最后一张卡片，不重排之前的消息。
@MainActor final class Transcript: NSObject {
  private let document = Canvas()
  lazy var scroll = NSScrollView.plain(document)
  private struct Row {
    let message: Message
    let frame: NSRect
    var cell: Bubble?
  }
  private var rows = [Row]()
  private var footer: CGFloat = 68
  private var stick = true
  var savedOffset: CGFloat? { stick ? nil : max(0, scroll.documentVisibleRect.minY) }
  func restore(_ value: CGFloat) {
    stick = false
    scroll.contentView.scroll(
      to: NSPoint(x: 0, y: min(value, max(0, document.frame.height - scroll.bounds.height))))
    moved()
  }
  private var editing = false
  private let heading = NSTextField.caption(
    localized("问我点什么吧", "Ask me anything"), size: 20, weight: .bold, alignment: .center)
  private let hint = NSTextField.caption(
    localized("日常问题、查资料、跑命令…", "Questions, research, running commands…"),
    size: 12, color: Style.muted, alignment: .center)
  var changed: ((Bool) -> Void)?

  override init() {
    super.init()
    scroll.frame = NSRect(origin: .zero, size: Style.size)
    document.addSubview(heading)
    document.addSubview(hint)
    NotificationCenter.default.addObserver(
      self, selector: #selector(moved),
      name: NSView.boundsDidChangeNotification, object: scroll.contentView)
  }
  func update(_ values: [Message], measured: inout [UUID: NSSize]) {
    editing = true
    defer { editing = false }
    heading.isHidden = !values.isEmpty
    hint.isHidden = !values.isEmpty

    // 达到会话上限只移除过期的前缀。还在阅读的气泡、选中文字和滚动位置一起保留。
    var start = rows.count
    if values.first?.id != rows.first?.message.id || values.count < rows.count {
      if let first = values.first, let cut = rows.firstIndex(where: { $0.message.id == first.id }),
        cut > 0, rows.count - cut <= values.count
      {
        if let top = savedOffset {
          move(top - (rows[cut].frame.minY - Style.chrome), animated: false)
        }
        for row in rows.prefix(cut) { row.cell?.removeFromSuperview() }
        rows.removeFirst(cut)
      } else {
        clear()
      }
      start = 0
    } else if rows.last?.message.streaming == true {
      // 流式只更新末条。完成后旧工具输出可能被截短，对应尺寸已经失效。
      start =
        values.last?.streaming == true
        ? rows.count - 1 : rows.firstIndex { measured[$0.message.id] == nil } ?? rows.count
    }

    var y: CGFloat = start == 0 ? Style.chrome : rows[start - 1].frame.maxY + 12
    var ruler: Bubble?
    for i in start..<values.count {
      let item = values[i]
      var cell = rows.indices.contains(i) ? rows[i].cell : nil
      let size: NSSize
      if let saved = measured[item.id], !item.streaming {
        size = saved
      } else {
        // 离屏消息共用一个临时测量器，会话只留已完成消息的尺寸。
        let bubble = cell ?? ruler ?? Bubble()
        if cell == nil {
          if i == values.count - 1 {
            document.addSubview(bubble)
            cell = bubble
          } else {
            ruler = bubble
          }
        }
        size = autoreleasepool { bubble.display(item) }
        if !item.streaming { measured[item.id] = size }
      }
      let frame = NSRect(
        x: item.user ? Style.width - 12 - size.width : 12, y: y, width: size.width,
        height: size.height)
      cell?.frame = frame
      let row = Row(message: item, frame: frame, cell: cell)
      if rows.indices.contains(i) { rows[i] = row } else { rows.append(row) }
      y = frame.maxY + 12
    }
    resize()
  }
  func layout(in bounds: NSRect, footer: CGFloat) {
    if scroll.frame == bounds && self.footer == footer { return }
    editing = true
    defer { editing = false }
    self.footer = footer
    scroll.frame = bounds
    resize()
  }
  private func resize() {
    let h = max(scroll.bounds.height, (rows.last?.frame.maxY ?? 0) + footer + 12)
    document.frame = NSRect(x: 0, y: 0, width: scroll.bounds.width, height: h)
    let middle = (h + Style.chrome - footer) / 2
    heading.frame = NSRect(x: 0, y: middle - 28, width: Style.width, height: 28)
    hint.frame = NSRect(x: 0, y: middle + 8, width: Style.width, height: 18)
    if stick { scrollToEnd() }
    sync()
  }
  @objc private func moved() {
    guard !editing else { return }
    stick = document.frame.height - scroll.documentVisibleRect.maxY < 24
    changed?(!stick)
    sync()
  }
  private func move(_ y: CGFloat, animated: Bool) {
    let point = NSPoint(
      x: 0, y: min(max(0, document.frame.height - scroll.bounds.height), max(0, y)))
    if animated && Style.motion && scroll.window?.isVisible == true {
      NSAnimationContext.runAnimationGroup { context in
        context.duration = Style.normal
        context.timingFunction = Style.easeOut
        scroll.contentView.animator().setBoundsOrigin(point)
      }
    } else {
      scroll.contentView.scroll(to: point)
    }
  }
  func scrollToEnd(animated: Bool = false) {
    stick = true
    move(document.frame.height, animated: animated)
    changed?(false)
  }
  func jump(_ index: Int) {
    guard rows.indices.contains(index) else { return }
    move(rows[index].frame.minY - Style.chrome, animated: true)
  }
  private func sync() {
    let visible = scroll.documentVisibleRect.insetBy(dx: 0, dy: -60)
    for i in rows.indices {
      let row = rows[i]
      if row.frame.intersects(visible) {
        if let cell = row.cell {
          cell.isHidden = false
        } else {
          let cell = Bubble()
          _ = cell.display(row.message)
          cell.frame = row.frame
          document.addSubview(cell)
          rows[i].cell = cell
        }
      } else if let cell = row.cell {
        if row.message.streaming {
          cell.isHidden = true
        } else {
          cell.removeFromSuperview()
          rows[i].cell = nil
        }
      }
    }
  }
  func clear() {
    for row in rows { row.cell?.removeFromSuperview() }
    rows.removeAll()
    stick = true
  }
}

private final class Bubble: NSView {
  private var user = false
  private var identity: UUID?
  private var parts = [NSView]()
  private var prior = [Message.Part]()
  private var lastStreaming: Int?
  private var wasActive = false
  override var isFlipped: Bool { true }
  func display(_ message: Message) -> NSSize {
    if identity != message.id {
      for view in parts { view.removeFromSuperview() }
      parts.removeAll(keepingCapacity: true)
      prior.removeAll(keepingCapacity: true)
      lastStreaming = nil
      identity = message.id
    }
    user = message.user
    if user {
      let value = message.text
      let prompt = parts.first as? Readout ?? Readout()
      if parts.isEmpty {
        addSubview(prompt)
        parts = [prompt]
      }
      let width =
        ceil(
          min(616, max(1, value.textWidth(14))))
        + 1
      let height = prompt.show(value, width: width, y: 11, x: 13)
      return NSSize(width: width + 26, height: height + 22)
    }
    let content: [Message.Part] =
      message.parts.isEmpty && message.streaming ? [.init(kind: .reasoning)] : message.parts
    let current = message.streaming ? content.indices.last : nil
    let lastText = message.streaming ? content.lastIndex(where: { $0.kind == .text }) : nil
    let width: CGFloat = 730
    var y: CGFloat = 13
    for (i, part) in content.enumerated() {
      if i > 0 { y += 12 }
      let text = part.kind == .text
      if parts.indices.contains(i) && (parts[i] is Reply) != text {
        while parts.count > i { parts.removeLast().removeFromSuperview() }
      }
      let fresh = i >= parts.count
      if fresh {
        let initial = NSRect(x: 13, y: y, width: width, height: 18)
        let view: NSView = text ? Reply(frame: initial) : Step(frame: initial)
        addSubview(view)
        parts.append(view)
      }
      let cell = parts[i]
      if cell.frame.minY != y { cell.setFrameOrigin(NSPoint(x: 13, y: y)) }
      if fresh || (wasActive && i == prior.count - 1) || i == lastStreaming
        || !prior.indices.contains(i) || prior[i] != part
      {
        if let reply = cell as? Reply {
          _ = reply.update(part.text, streaming: i == lastText)
          if fresh { reply.enter() }
        } else if let step = cell as? Step {
          step.update(part, streaming: i == current, index: i)
        }
      }
      y += cell.frame.height
    }
    while parts.count > content.count { parts.removeLast().removeFromSuperview() }
    prior = content
    wasActive = message.streaming
    lastStreaming = lastText
    needsDisplay = true
    return NSSize(width: Style.contentWidth, height: y + 13)
  }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(
      Style.panelRadius, fill: user ? Style.accent.withAlphaComponent(0.08) : Style.fill,
      edge: user ? Style.accent.withAlphaComponent(0.16) : Style.divider)
  }
}
