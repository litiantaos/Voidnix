import AppKit

/// 小型设置、操作列表。文字由同一文档按可见区域绘制，行自带的控件单独命中。
@MainActor package struct Item {
  package let id, title, detail, group, icon: String
  let control, heading: NSView?
  let perform: (() -> Void)?
  let color: NSColor
  let trailing: String
  let trailingColor: NSColor
  let hint: String?
  let metadata: [(String, NSColor)]
  var hasDetail: Bool { !detail.isEmpty || !metadata.isEmpty }
  fileprivate func hasSameText(as other: Item) -> Bool {
    title == other.title && detail == other.detail && icon == other.icon && color == other.color
      && trailing == other.trailing && trailingColor == other.trailingColor
      && metadata.elementsEqual(other.metadata, by: ==)
      && control?.frame.width == other.control?.frame.width
  }
  package init(
    _ title: String, _ detail: String = "", id: String? = nil, group: String = "",
    icon: String = "", control: NSView? = nil, heading: NSView? = nil,
    color: NSColor = Style.primary, trailing: String = "", trailingColor: NSColor = Style.secondary,
    metadata: [(String, NSColor)] = [], hint: String? = nil, action: (() -> Void)? = nil
  ) {
    self.title = title
    self.metadata = metadata.filter { !$0.0.isEmpty }
    self.hint = hint
    self.id = id ?? title
    self.detail = detail
    self.group = group
    self.icon = icon
    self.control = control
    self.heading = heading
    self.color = color
    self.trailing = trailing
    self.trailingColor = trailingColor
    self.perform = action ?? (control as? Button)?.click
  }
}

package final class SettingsView: NSScrollView {
  private let list = Rows()
  private var entries: [Item] = []
  private var query = ""
  private weak var headerView: NSView?
  package func setHeader(_ header: NSView?) {
    if headerView !== header {
      headerView?.removeFromSuperview()
      headerView = header
    }
    list.top = Style.chrome
    if let header {
      header.frame = NSRect(
        x: Style.inset, y: Style.chrome, width: Style.contentWidth, height: header.frame.height)
      if header.superview !== list { list.addSubview(header) }
      list.top += header.frame.height + Style.inset
    }
  }
  // 复用的行标签按内容顺序读出，同行的按钮紧随其后。
  override package func accessibilityChildren() -> [Any]? {
    let children = [headerView].compactMap { $0 } + list.accessibleRows
    return NSAccessibility.unignoredChildren(from: children)
  }
  package var selection: String? {
    list.entries.indices.contains(list.index) ? list.entries[list.index].id : nil
  }
  #if VERIFY
    var indicator: NSView? { list.selection.isHidden ? nil : list.selection }
    package var labelsCoverViewport: Bool { list.covers(contentView.bounds) }
  #endif
  package var preferredHeight: CGFloat { list.frame.height }
  package var context: ((String) -> Void)? {
    get { list.context }
    set { list.context = newValue }
  }
  package var actionHint: ((String) -> Bool)? {
    get { list.actionHint }
    set { list.actionHint = newValue }
  }
  package func refreshHint() { list.hint() }
  func selectControl(_ button: Button) {
    if let i = list.entries.firstIndex(where: { row in
      row.control.map { button.isDescendant(of: $0) } ?? false
    }), i != list.index {
      list.select(i)
    }
  }
  package func reveal(_ id: String, centered: Bool = false) {
    if let i = list.entries.firstIndex(where: { $0.id == id }) {
      list.select(i, centered: centered)
    }
  }
  package var changed: ((String) -> Void)? {
    get { list.changed }
    set { list.changed = newValue }
  }
  package init(_ items: [Item] = [], header: NSView? = nil) {
    super.init(frame: NSRect(origin: .zero, size: Style.size))
    drawsBackground = false
    automaticallyAdjustsContentInsets = false
    autoresizingMask = [.width, .height]
    documentView = list
    // 滚动改变 bounds，窗口自适应增高只改变 frame。两种变化都要补齐可见文字。
    for event in [NSView.boundsDidChangeNotification, NSView.frameDidChangeNotification] {
      NotificationCenter.default.addObserver(
        list, selector: #selector(Rows.syncLabels), name: event, object: contentView)
    }
    setHeader(header)
    update(items)
  }
  package func update(
    panel: Panel, id: String, clearName: String, extra: (String, Button)? = nil,
    clear: @escaping () -> Void
  ) {
    let section = localized("通用", "General")
    var items = [
      Item(localized("快捷键", "Shortcut"), group: section, control: Button.shortcut(panel, id))
    ]
    if let extra { items.append(Item(extra.0, group: section, control: extra.1)) }
    items.append(
      Item(
        clearName, group: localized("数据", "Data"),
        control: Button.action(localized("清空", "Clear"), danger: true, perform: clear)))
    update(items)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  package func update(_ items: [Item], selected: String? = nil) {
    let keep = selected ?? selection
    entries = items
    refresh(keep)
  }
  package func filter(_ q: String) {
    guard q != query else { return }
    query = q
    refresh(nil)
    contentView.scroll(to: .zero)
  }
  private func refresh(_ keep: String?) {
    let items =
      query.isEmpty
      ? entries
      : entries.filter { row in
        [row.title, row.detail, row.group].contains { $0.localizedCaseInsensitiveContains(query) }
      }
    list.update(items, index: items.firstIndex { $0.id == keep } ?? 0)
    needsLayout = true
  }
  package func key(_ event: NSEvent, editing field: InlineField? = nil) -> Bool {
    if let field, field.editing {
      guard event.isReturn || event.keyCode == 53 else { return false }
      (field.window as? Panel)?.focus()
      return true
    }
    let n = list.entries.count
    guard n > 0 else { return false }
    switch event.keyCode {
    case 125, 126:
      let next = list.index + (event.keyCode == 125 ? 1 : -1)
      list.select((next + n) % n, animated: list.entries.indices.contains(next))
    case 36, 76:
      if event.modifierFlags.contains(.command), let context = list.context {
        context(list.entries[list.index].id)
      } else {
        list.entries[list.index].perform?()
      }
    default: return false
    }
    return true
  }
}

private final class Rows: View {
  let selection = ListSelection()
  var entries: [Item] = []
  var changed: ((String) -> Void)?
  var context: ((String) -> Void)?
  var actionHint: ((String) -> Bool)?
  private var badge: NSView?
  func hint() {
    guard frames.indices.contains(index), context != nil, actionHint?(entries[index].id) != false
    else {
      badge?.isHidden = true
      return
    }
    let view = badge ?? .returnBadge()
    badge = view
    view.isHidden = false
    if view.superview == nil {
      view.setFrameOrigin(selection.badgeOrigin(view, in: frames[index]))
      addSubview(view, positioned: .above, relativeTo: nil)
    }
  }
  var index = 0
  var top = Style.chrome
  private var frames: [NSRect] = []
  private var labels = [Int: RowLabel]()
  private var headers = IndexSet()
  var accessibleRows: [NSView] {
    labels.keys.sorted().filter(entries.indices.contains).flatMap { i in
      [entries[i].heading, labels[i], entries[i].control].compactMap { $0 }
    }
  }

  override func setup() { addSubview(selection) }
  func update(_ items: [Item], index: Int) {
    let controls = Set(items.compactMap { $0.control.map(ObjectIdentifier.init) })
    for item in entries {
      if let control = item.control, !controls.contains(ObjectIdentifier(control)) {
        control.removeFromSuperview()
      }
      item.heading?.removeFromSuperview()
    }
    entries = items
    self.index = index
    frames.removeAll(keepingCapacity: true)
    headers.removeAll()
    removeAllToolTips()
    var y = top
    var group = ""
    for (index, item) in items.enumerated() {
      if let heading = item.heading {
        place(heading, 2 * Style.inset, y, Style.rowWidth, heading.frame.height)
        y += heading.frame.height + Style.gap
      } else if item.group != group && !item.group.isEmpty {
        headers.insert(index)
        y += Style.headingHeight
      }
      group = item.group
      let rect = Style.row(y: y, height: item.height)
      frames.append(rect)
      if let hint = item.hint, !hint.isEmpty { addToolTip(rect, owner: self, userData: nil) }
      if let control = item.control {
        control.setFrameOrigin(
          NSPoint(
            x: rect.maxX - Style.inset - control.frame.width,
            y: rect.midY - control.frame.height / 2))
        if control.superview !== self {
          if let badge {
            addSubview(control, positioned: .below, relativeTo: badge)
          } else {
            addSubview(control)
          }
        }
      }
      y = rect.maxY + Style.gap
    }
    frame.size = NSSize(width: Style.width, height: y + Style.inset - Style.gap)
    selection.isHidden = items.isEmpty
    hint()
    // 更新下拉选项等行内内容时，几何不变就保留现有选中层。
    if frames.indices.contains(index), selection.frame != frames[index] {
      selection.move(to: frames[index], badge: badge, animated: false, reveal: false)
    }
    syncLabels()
  }

  // 长列表只挂载视口前后各一行。标签和控件各自重绘，无需为整页分配绘图缓冲。
  @objc func syncLabels() {
    let area = (superview?.bounds ?? visibleRect).insetBy(dx: 0, dy: -Style.rowHeight)
    var spare = [RowLabel]()
    for (i, label) in labels where !frames.indices.contains(i) || !frames[i].intersects(area) {
      spare.append(label)
      labels.removeValue(forKey: i)
    }
    for i in frames.indices where frames[i].intersects(area) {
      let row = labels[i] ?? spare.popLast() ?? RowLabel()
      let rect = frames[i]
      let top: CGFloat = headers.contains(i) ? Style.headingHeight : 0
      row.frame = NSRect(x: 0, y: rect.minY - top, width: Style.width, height: rect.height + top)
      row.update(entries[i], top: top)
      row.setAccessibilitySelected(i == index)
      if row.superview == nil { addSubview(row, positioned: .above, relativeTo: selection) }
      labels[i] = row
    }
    for row in spare { row.removeFromSuperview() }
  }
  #if VERIFY
    func covers(_ viewport: NSRect) -> Bool {
      frames.indices.allSatisfy { i in
        guard frames[i].intersects(viewport) else { return true }
        guard let label = labels[i], label.superview === self else { return false }
        return label.frame.contains(frames[i])
      }
    }
  #endif
  func select(_ i: Int, centered: Bool = false, animated: Bool = true) {
    guard entries.indices.contains(i) else { return }
    labels[index]?.setAccessibilitySelected(false)
    index = i
    labels[i]?.setAccessibilitySelected(true)
    hint()
    selection.move(
      to: frames[i], badge: badge, animated: animated,
      heading: headers.contains(i) ? Style.headingHeight : 0,
      centered: centered)
    changed?(entries[i].id)
  }
  override func rightMouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    guard let context, let i = frames.firstIndex(where: { $0.contains(point) }) else { return }
    let id = entries[i].id
    select(i)
    context(id)
  }
  override func mouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    guard let i = frames.firstIndex(where: { $0.contains(point) }) else { return }
    let action = entries[i].perform
    select(i)
    if event.clickCount == 2 { action?() }
  }
  @objc func view(
    _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
    userData: UnsafeMutableRawPointer?
  ) -> String {
    guard let i = frames.firstIndex(where: { $0.contains(point) }) else { return "" }
    return entries[i].hint ?? ""
  }
}
private final class RowLabel: View {
  private var item: Item?
  private var top: CGFloat = 0
  override func setup() {
    setAccessibilityElement(true)
    setAccessibilityRole(.row)
  }
  override func accessibilityLabel() -> String? {
    guard let item else { return nil }
    let fields =
      [top > 0 ? item.group : "", item.title, item.detail, item.trailing]
      + item.metadata.map { $0.0 }
    return fields.filter { !$0.isEmpty }.joined(separator: "，")
  }
  override func accessibilityPerformPress() -> Bool {
    guard let item, let action = item.perform, (item.control as? Button)?.enabled != false,
      let list = superview as? Rows,
      let index = list.entries.firstIndex(where: { $0.id == item.id })
    else { return false }
    list.select(index)
    action()
    return true
  }
  func update(_ item: Item, top: CGFloat) {
    if self.top != top || self.item?.group != item.group || self.item?.hasSameText(as: item) != true
    {
      needsDisplay = true
    }
    self.top = top
    self.item = item
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
  override func draw(_ dirtyRect: NSRect) {
    if top > 0 {
      item?.group.paint(
        in: NSRect(x: 2 * Style.inset, y: 0, width: Style.rowWidth, height: Style.controlHeight),
        size: 12, color: Style.muted)
    }
    item?.paint(NSRect(x: 0, y: top, width: bounds.width, height: bounds.height - top))
  }
}

extension Item {
  fileprivate var height: CGFloat {
    let minimum: CGFloat
    if !icon.isEmpty {
      minimum = Style.rowHeight
    } else if hasDetail {
      minimum = 64
    } else if control != nil {
      minimum = Style.controlHeight + 2 * Style.inset
    } else {
      minimum = trailing.isEmpty ? 44 : 48
    }
    return max(minimum, (control?.frame.height ?? 0) + 20)
  }

  private static let dividerWidth: CGFloat = 22
  private func divider(_ rect: inout NSRect) {
    let gap = Self.dividerWidth
    "·".paint(
      in: NSRect(x: rect.minX, y: rect.minY, width: gap, height: rect.height), size: 12,
      color: Style.muted, align: .center)
    rect.origin.x += gap
    rect.size.width -= gap
  }
  fileprivate func paint(_ rect: NSRect) {
    var x = 2 * Style.inset
    if !icon.isEmpty {
      let box = Style.rowTile.offsetBy(dx: Style.inset, dy: rect.minY)
      if icon.hasPrefix("/") {
        Icons.app(URL(fileURLWithPath: icon, isDirectory: true)).draw(
          in: box, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true,
          hints: nil)
      } else {
        box.rounded(Style.controlRadius, fill: Style.mist)
        Icons.draw(
          icon, in: box.square(Style.iconSize),
          color: Style.primary)
      }
      x = box.maxX + Style.inset
    }
    if title.isEmpty && !hasDetail && trailing.isEmpty { return }
    let right = (control?.frame.minX ?? rect.maxX - Style.inset) - Style.inset
    let trailingWidth =
      trailing.isEmpty ? 0 : min(ceil(trailing.textWidth(12, .medium)), max(0, (right - x) / 2))
    if trailingWidth > 0 {
      trailing.paint(
        in: NSRect(
          x: right - trailingWidth, y: rect.minY, width: trailingWidth, height: rect.height),
        size: 12,
        color: trailingColor, weight: .medium, align: .right)
    }
    let width = right - x - (trailingWidth > 0 ? trailingWidth + Style.inset : 0)
    guard width > 0 else { return }
    let lines = NSRect(x: x, y: rect.minY, width: width, height: rect.height).rowLines(
      detail: hasDetail)
    title.paint(in: lines.title, size: 14, color: color, weight: .medium)
    if hasDetail {
      var line = lines.subtitle
      let widths = metadata.map {
        ceil($0.0.textWidth()) + 1
      }
      var rest = widths.reduce(0, +) + CGFloat(widths.count) * Self.dividerWidth
      for (i, field) in metadata.enumerated() where line.width > 0 {
        if i != 0 { divider(&line) }
        // 长地址让出空间给其后的状态标记。
        rest -= widths[i] + Self.dividerWidth
        let width = min(widths[i], max(min(line.width, 48), line.width - rest))
        if width <= 0 { break }
        field.0.paint(
          in: NSRect(x: line.minX, y: line.minY, width: width, height: line.height), size: 12,
          color: field.1)
        line.origin.x += width
        line.size.width -= width
      }
      if !detail.isEmpty {
        if !metadata.isEmpty { divider(&line) }
        if line.width > 0 { detail.paint(in: line, size: 12, color: Style.muted) }
      }
    }
  }
}
