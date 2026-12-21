import AppKit
import Bindings
import Launcher

/// 只保留条目索引，单个文档绘制可见行。归档可以省略父目录，按路径补齐。
private final class Node {
  let id: String
  let name: String
  var directory: Bool
  var size: UInt64?
  var children = [Node]()
  init(_ id: String, _ name: String, directory: Bool, size: UInt64? = nil) {
    self.id = id
    self.name = name
    self.directory = directory
    self.size = size
  }
  static func build(_ entries: [EntryMeta]) -> Node {
    let root = Node("", "", directory: true)
    var nodes = ["": root]
    for entry in entries {
      let parts = entry.path.split(separator: "/")
      var parent = root
      for (index, component) in parts.enumerated() {
        let last = index == parts.count - 1
        let path = parent.id.isEmpty ? String(component) : parent.id + "/" + component
        let dir = !last || entry.kind == .dir || entry.path.hasSuffix("/")
        if let known = nodes[path] {
          if dir { known.directory = true } else if known.size == nil { known.size = entry.size }
          parent = known
        } else {
          let node = Node(path, String(component), directory: dir, size: dir ? nil : entry.size)
          nodes[path] = node
          parent.children.append(node)
          parent = node
        }
      }
    }
    for node in nodes.values where node.children.count > 1 {
      node.children.sort { a, b in
        a.directory == b.directory
          ? a.name.localizedCompare(b.name) == .orderedAscending : a.directory
      }
    }
    return root
  }
}

final class ArchiveTree: NSView {
  private unowned let panel: Panel
  private let feature: Feature
  private let root: Node
  private var expanded: Set<String>
  private let content = EntryRows()
  private lazy var scroll = NSScrollView.plain(content)
  private let path: String
  private var query = ""
  private let top: CGFloat
  private let reader = ArchivePreview()
  let summary: String
  private(set) var showing = false
  var names: [String] { content.items.map { $0.node.id } }
  var selected: String? { content.active?.id }
  var kind: String { reader.kind }
  private let maxHeight: CGFloat = 600
  var preferredHeight: CGFloat { top + min(maxHeight, content.frame.height) }
  override var isFlipped: Bool { true }
  init(panel: Panel, info: ArchiveInfo, feature: Feature) {
    self.panel = panel
    self.feature = feature
    self.path = info.path
    top = Style.chrome + (info.truncated ? 24 : 0)
    summary =
      URL(fileURLWithPath: info.path).lastPathComponent + " · \(info.entries.count) "
      + localized("个条目", "entries")
    root = Node.build(info.entries)
    expanded = Set(root.children.filter(\.directory).map(\.id))
    super.init(frame: NSRect(origin: .zero, size: Style.size))
    if info.truncated {
      let label = NSTextField.caption(
        localized(
          "条目过多，仅显示前 \(info.entries.count) 项",
          "Too many entries, showing first \(info.entries.count)"), size: 12, color: Style.muted)
      place(label, Style.inset, Style.chrome, Style.contentWidth, top - Style.chrome)
    }
    addSubview(scroll)
    content.activate = { [weak self] in self?.activate() }
    content.changed = { [weak self] in self?.preview() }
    rebuild()
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func layout() {
    super.layout()
    scroll.frame = NSRect(
      x: 0, y: top, width: bounds.width, height: min(maxHeight, max(0, bounds.height - top)))
  }
  func filter(_ term: String) {
    let normalized = term.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    guard normalized != query else { return }
    query = normalized
    rebuild()
    panel.resizeForContent()
  }
  private func rebuild(keep: String? = nil) {
    var work = root.children.reversed().map { ($0, 0) }
    var rows = [EntryRows.Entry]()
    while let (node, depth) = work.popLast() {
      if !query.isEmpty {
        var remaining = [node]
        var match = false
        while let child = remaining.popLast() {
          if child.id.lowercased().contains(query) {
            match = true
            break
          }
          remaining.append(contentsOf: child.children)
        }
        if match { rows.append(.init(node: node, depth: 0, expanded: expanded.contains(node.id))) }
        continue
      }
      let open = expanded.contains(node.id)
      rows.append(.init(node: node, depth: depth, expanded: open))
      if open {
        for child in node.children.reversed() { work.append((child, depth + 1)) }
      }
    }
    content.items = rows
    content.frame.size = NSSize(
      width: bounds.width, height: CGFloat(rows.count) * EntryRows.step + Style.gap)
    content.select(rows.firstIndex { $0.node.id == keep } ?? 0, animate: false)
    content.needsDisplay = true
  }
  private func toggle(_ node: Node) {
    guard !node.children.isEmpty else { return }
    if !expanded.insert(node.id).inserted { expanded.remove(node.id) }
    rebuild(keep: node.id)
    panel.resizeForContent()
  }
  private func activate() {
    guard let item = content.active else { return }
    if item.directory {
      toggle(item)
      return
    }
    if showing {
      panel.closeOverlay()
      return
    }
    showing = true
    panel.cover(
      reader,
      key: { [weak self] event in
        guard let self else { return true }
        if event.keyCode == 53 {
          panel.closeOverlay()
          return true
        }
        return key(event)
      },
      finished: { [weak self] in
        self?.showing = false
        self?.reader.clear()
      })
    preview()
  }
  func key(_ event: NSEvent) -> Bool {
    guard let entry = content.active else { return false }
    switch event.keyCode {
    case 125, 126:
      let n = content.items.count
      let next = content.index + (event.keyCode == 125 ? 1 : -1)
      content.select((next + n) % n, animate: content.items.indices.contains(next))
    case 123, 124:
      guard entry.directory, !entry.children.isEmpty else { return false }
      if expanded.contains(entry.id) != (event.keyCode == 124) { toggle(entry) }
    case 36, 76: activate()
    default: return false
    }
    return true
  }
  private func preview() {
    guard showing else { return }
    guard let entry = content.active, !entry.directory else {
      reader.clear()
      return
    }
    reader.show(
      path: path, entry: entry.id, password: feature.unlock.isEmpty ? nil : feature.unlock)
  }
  func deactivate() {
    if showing { panel.closeOverlay() }
    reader.clear()
  }
}

private final class EntryRows: NSView {
  struct Entry {
    let node: Node
    let depth: Int
    let expanded: Bool
  }
  var items = [Entry]()
  var index = 0
  var activate: (() -> Void)?
  var changed: (() -> Void)?
  var active: Node? { items.indices.contains(index) ? items[index].node : nil }
  static let step = Style.compactHeight + Style.gap
  private let highlight = ListSelection(topInset: 0)
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    addSubview(highlight)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private func row(_ i: Int) -> NSRect {
    Style.row(y: CGFloat(i) * Self.step, height: Style.compactHeight, width: bounds.width)
  }
  func select(_ i: Int, animate: Bool = true) {
    let old = index
    index = i
    highlight.isHidden = active == nil
    guard active != nil else {
      changed?()
      return
    }
    let rect = row(i)
    highlight.move(to: rect, animated: animate)
    setNeedsDisplay(row(old))
    setNeedsDisplay(rect)
    changed?()
  }
  override func mouseDown(with event: NSEvent) {
    let p = convert(event.locationInWindow, from: nil)
    let i = Int(p.y / Self.step)
    guard items.indices.contains(i), row(i).contains(p) else { return }
    select(i)
    if event.clickCount == 2 { activate?() }
  }
  override func draw(_ rect: NSRect) {
    let lo = max(0, Int(floor(rect.minY / Self.step)))
    let hi = min(items.count, Int(ceil(rect.maxY / Self.step)))
    guard lo < hi else { return }
    for i in lo..<hi {
      let item = items[i]
      let node = item.node
      let box = row(i)
      let inner = box.insetBy(dx: Style.inset, dy: 0)
      let x = inner.minX + CGFloat(min(34, item.depth)) * Style.iconSize
      let details = inner.maxX - 120
      let indent = Style.compactIcon + Style.spacing
      func icon(_ x: CGFloat) -> NSRect {
        NSRect(
          x: x, y: box.midY - Style.compactIcon / 2, width: Style.compactIcon,
          height: Style.compactIcon)
      }
      let color = i == index ? Style.accent : Style.primary
      Icons.draw(
        node.directory ? "folder-line" : "file-line",
        in: icon(x), color: color)
      node.name.paint(
        in: NSRect(
          x: x + indent, y: box.minY, width: max(0, details - x - indent), height: box.height),
        size: 12, color: color)
      let folder = !node.children.isEmpty
      let text =
        folder ? String(node.children.count) : (node.directory ? "" : archiveBytes(node.size))
      text.paint(
        in: NSRect(
          x: details, y: box.minY, width: inner.maxX - details - (folder ? indent : 0),
          height: box.height), size: 12,
        color: Style.muted, align: .right)
      if folder {
        Icons.draw(
          item.expanded ? "arrow-down-s-line" : "arrow-right-s-line",
          in: icon(inner.maxX - Style.compactIcon), color: Style.muted)
      }
    }
  }
}
