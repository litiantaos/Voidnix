import AppKit

private final class ResultRow: View {
  private let icon = NSImageView()
  // 图标底色独立合成，连续检索时只重绘文字区域。
  private let tile = Surface(
    Style.rowTile, radius: Style.controlRadius, fill: Style.mist)
  private var row: Result?
  private var index = 0

  override func setup() {
    addSubview(tile)
    addSubview(icon)
    icon.setAccessibilityHidden(true)
    setAccessibilityElement(true)
    setAccessibilityRole(.row)
  }

  func recycle() {
    guard !isHidden else { return }
    isHidden = true
    row = nil
    icon.image = nil
    setAccessibilityLabel(nil)
    setAccessibilitySelected(false)
  }
  func display(_ row: Result, at index: Int) {
    self.index = index
    isHidden = false
    self.row = row
    tile.isHidden = row.group == .application
    setAccessibilityLabel([row.title, row.detail].filter { !$0.isEmpty }.joined(separator: "，"))
    if row.group == .application, let path = row.path {
      icon.frame = tile.frame.square(48)
      icon.contentTintColor = nil
      icon.imageScaling = .scaleProportionallyUpOrDown
      icon.image = Icons.app(path)
    } else {
      icon.frame = tile.frame.square(Style.iconSize)
      let (symbol, tint) = row.glyph
      icon.show(symbol, tint: tint)
    }
    needsDisplay = true
  }

  override func draw(_ dirtyRect: NSRect) {
    guard let row else { return }
    let sourceWidth = row.source.isEmpty ? 0 : min(ceil(row.source.textWidth()), bounds.width / 3)
    let right = bounds.maxX - Style.inset
    let width = right - Style.textStart - (sourceWidth > 0 ? sourceWidth + Style.inset : 0)
    let lines = NSRect(x: Style.textStart, y: 0, width: width, height: bounds.height)
      .rowLines(detail: !row.detail.isEmpty)
    row.title.paint(
      in: lines.title, size: 14,
      color: row.highlight ? Style.accent : Style.primary, weight: .medium)
    if !row.detail.isEmpty {
      if let parent = row.parent {
        let tailWidth = min(width, parent.tail.textWidth())
        let split = min(width - tailWidth, ceil(parent.head.textWidth()))
        let (head, tail) = lines.subtitle.divided(atDistance: split, from: .minXEdge)
        parent.head.paint(in: head, size: 12, color: Style.muted)
        parent.tail.paint(in: tail, size: 12, color: Style.muted)
      } else {
        row.detail.paint(
          in: lines.subtitle, size: 12, color: row.danger ? Style.danger : Style.muted)
      }
    }
    if sourceWidth > 0 {
      row.source.paint(
        in: NSRect(x: right - sourceWidth, y: 0, width: sourceWidth, height: bounds.height),
        size: 12, color: Style.muted, align: .right)
    }
  }
  override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : self }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  private func pick() -> Results? {
    guard row != nil, !isHiddenOrHasHiddenAncestor, let list = enclosingScrollView as? Results
    else { return nil }
    list.select(index, animated: true)
    return list
  }
  override func mouseDown(with event: NSEvent) {
    if event.modifierFlags.contains(.control) {
      rightMouseDown(with: event)
    } else if event.clickCount == 2 {
      _ = accessibilityPerformPress()
    } else {
      _ = pick()
    }
  }
  override func rightMouseDown(with event: NSEvent) { pick()?.context?() }
  override func accessibilityPerformPress() -> Bool {
    guard let execute = pick()?.execute else { return false }
    execute()
    return true
  }
}

private final class ResultsSheet: View {
  var groups: [(title: String, frame: NSRect)] = []
  override func draw(_ dirtyRect: NSRect) {
    for header in groups where header.frame.intersects(dirtyRect) {
      header.title.paint(in: header.frame, size: 12, color: Style.muted, weight: .medium)
    }

  }
}

/// 分组占位不进入键盘索引。行只做内容展示，色块和徽标共用一次位移事务。
final class Results: NSScrollView {
  private let sheet = ResultsSheet()
  private let selection = ListSelection()
  private let badge = NSView.returnBadge()
  private var empty: NSView?
  private var frames: [NSRect] = []
  private var rows: [Int: ResultRow] = [:]
  private var spare: [ResultRow] = []
  private(set) var entries: [Result] = []
  private(set) var index = 0
  private(set) var navigation: UInt64 = 0
  var execute: (() -> Void)?
  var context: (() -> Void)?
  var selected: Result? { entries.indices.contains(index) ? entries[index] : nil }
  var offset: CGFloat { contentView.bounds.minY }
  var selectedRect: NSRect { selection.frame }

  override init(frame: NSRect) {
    super.init(frame: frame)
    drawsBackground = false
    hasVerticalScroller = false
    hasHorizontalScroller = false
    horizontalScrollElasticity = .none
    automaticallyAdjustsContentInsets = false
    documentView = sheet
    sheet.addSubview(selection)
    sheet.addSubview(badge)
    setAccessibilityLabel(localized("搜索结果", "Search results"))
    contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(
      self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
      object: contentView)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  func update(
    _ items: [Result], tool: Tool? = nil, index: Int = 0, offset: CGFloat = 0,
    loading: Bool = false, reveal: Bool = false
  ) {
    entries = items
    frames.removeAll(keepingCapacity: true)
    sheet.groups.removeAll(keepingCapacity: true)
    var y = Style.chrome
    for (i, entry) in entries.enumerated() {
      if tool == nil && (i == 0 || entry.group != entries[i - 1].group) {
        sheet.groups.append(
          (
            entry.group.label,
            NSRect(
              x: Style.inset * 2, y: y, width: bounds.width - 4 * Style.inset,
              height: Style.controlHeight)
          ))
        y += Style.headingHeight
      }
      frames.append(
        Style.row(y: y, width: bounds.width)
      )
      y += Style.rowHeight + Style.gap
    }
    sheet.frame = NSRect(
      x: 0, y: 0, width: bounds.width, height: max(bounds.height, y - Style.gap + Style.inset))
    empty?.removeFromSuperview()
    empty = nil
    if items.isEmpty {
      let label = loading ? localized("加载中…", "Loading…") : localized("无结果", "No results")
      let state = setupState(label, icon: tool?.icon ?? "search-line")
      sheet.cover(state)
      empty = state
    }
    sheet.needsDisplay = true
    selection.isHidden = items.isEmpty
    badge.isHidden = tool != nil || items.isEmpty
    self.index = min(index, max(0, items.count - 1))
    contentView.scroll(to: NSPoint(x: 0, y: min(offset, sheet.frame.height - bounds.height)))
    if !items.isEmpty { select(self.index, animated: false, reveal: reveal, user: false) }
    syncRows(refresh: true)
  }

  // 列表几何参与全量导航。只有视口前后各一行以内需要图标、辅助功能与鼠标命中。
  @objc private func scrolled() { syncRows() }
  override func accessibilityChildren() -> [Any]? {
    if let empty { return NSAccessibility.unignoredChildrenForOnlyChild(from: empty) }
    return rows.keys.sorted().compactMap { rows[$0] }
  }

  private func syncRows(refresh: Bool = false) {
    let area = contentView.bounds.insetBy(dx: 0, dy: -Style.rowHeight)
    for (i, row) in rows where !frames.indices.contains(i) || !frames[i].intersects(area) {
      row.recycle()
      rows.removeValue(forKey: i)
      spare.append(row)
    }
    for i in frames.indices where frames[i].intersects(area) && (refresh || rows[i] == nil) {
      let row: ResultRow
      if let cell = rows[i] ?? spare.popLast() {
        row = cell
      } else {
        row = ResultRow()
        sheet.addSubview(row, positioned: .below, relativeTo: badge)
      }
      rows[i] = row
      row.frame = frames[i]
      row.display(entries[i], at: i)
      row.setAccessibilitySelected(i == index)
    }
  }

  #if VERIFY
    var mountedRows: [Int] { rows.keys.sorted() }
    var allocatedRows: Int { rows.count + spare.count }
  #endif

  func move(_ delta: Int) {
    guard !entries.isEmpty else { return }
    let next = index + delta
    select((next + entries.count) % entries.count, animated: entries.indices.contains(next))
  }

  fileprivate func select(_ target: Int, animated: Bool, reveal: Bool = true, user: Bool = true) {
    if user { navigation &+= 1 }
    rows[index]?.setAccessibilitySelected(false)
    index = target
    rows[index]?.setAccessibilitySelected(true)
    let rect = frames[index]
    let isFirst = index == 0 || entries[index - 1].group != entries[index].group
    let show: CGFloat = selected?.path == nil ? 0 : 1
    if badge.alphaValue != show {
      if animated && Style.motion {
        NSAnimationContext.runAnimationGroup { ctx in
          ctx.duration = Style.fast
          badge.animator().alphaValue = show
        }
      } else {
        badge.alphaValue = show
      }
    }
    selection.move(
      to: rect, badge: badge, animated: animated, reveal: reveal,
      heading: isFirst && !sheet.groups.isEmpty ? Style.headingHeight : 0)
  }
}
