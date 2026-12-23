import AppKit
import Bindings
import Launcher

/// 一个滚动文档，按可见矩形绘制。图片只解码缩略图，选择顺序和列表序分开保存。
final class HistoryList: NSView {
  unowned let scroll: NSScrollView
  private let db: ClipboardStore
  private(set) var ids = [Int64]()
  private var previews = [Int64: Clip]()
  private var page: Task<Void, Never>?
  private var layingOut = false
  var failed: (() -> Void)?
  var loading: Bool { page != nil }
  private(set) var selected = [Int64]()
  private var rects = [NSRect](), focus = 0, anchor = 0
  private let selection = ListSelection()
  private let badge = NSView.returnBadge()
  private var cells = [Int: Cell]()
  private var empty: NSView?
  private let thumbnails = DispatchQueue(label: "voidnix.thumbnails", qos: .userInitiated)
  #if VERIFY
    var focusedRect: NSRect? { rects.indices.contains(focus) ? rects[focus] : nil }
    var rowHeights: [CGFloat] { rects.map(\.height) }
  #endif
  var click: ((Bool) -> Void)?
  var focusedID: Int64? { ids.indices.contains(focus) ? ids[focus] : nil }
  var current: Clip? { focusedID.flatMap { previews[$0] } }
  override var isFlipped: Bool { true }
  init(scroll: NSScrollView, db: ClipboardStore) {
    self.db = db
    self.scroll = scroll
    super.init(frame: .zero)
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = false
    scroll.automaticallyAdjustsContentInsets = false
    scroll.documentView = self
    addSubview(selection)
    addSubview(badge)
    NotificationCenter.default.addObserver(
      self, selector: #selector(syncRows), name: NSView.boundsDidChangeNotification,
      object: scroll.contentView)
    setAccessibilityElement(true)
    setAccessibilityRole(.list)
    setAccessibilityLabel(localized("剪贴板记录", "Clipboard history"))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    refreshRows()
  }
  private func text(_ item: Clip) -> String {
    item.kind == "file" ? (item.content as NSString).lastPathComponent : item.content
  }
  private static let textX = Style.inset + Style.textStart
  private static let width = Style.contentWidth - textX
  private static let line: CGFloat = 20
  private static let maxTextHeight = 5 * line
  private static let thumbnail = NSRect(x: textX, y: Style.inset, width: 192, height: 128)
  private static let detailHeight: CGFloat = 16
  private static let extra = 2 * Style.inset + 4 + detailHeight
  private static let textStyle: [NSAttributedString.Key: Any] = {
    let p = NSMutableParagraphStyle()
    p.lineBreakMode = .byWordWrapping
    p.minimumLineHeight = line
    p.maximumLineHeight = line
    return [
      .font: Style.font(14, .medium), .foregroundColor: Style.primary, .paragraphStyle: p.copy(),
    ]
  }()
  private static func height(_ item: Clip) -> CGFloat {
    if item.kind == "image" { return thumbnail.height + extra }
    guard item.kind == "text", item.content.utf16.count > 40 || item.content.contains("\n")
    else { return Style.rowHeight }
    let size = (item.content as NSString).boundingRect(
      with: NSSize(width: width, height: maxTextHeight), options: .usesLineFragmentOrigin,
      attributes: textStyle)
    return max(Style.rowHeight, min(maxTextHeight, ceil(size.height)) + extra)
  }

  private func resize() {
    frame = NSRect(
      x: 0, y: 0, width: Style.width,
      height: max(Style.height, (rects.last?.maxY ?? 0) + Style.inset))
  }

  /// nil 表示离开页面，空数组才显示空状态。
  func update(_ items: [Int64]?, reset: Bool, bookmark: (id: Int64?, offset: NSPoint)? = nil) {
    let old = bookmark?.id ?? focusedID
    page?.cancel()
    page = nil
    layingOut = true
    for cell in cells.values { cell.removeFromSuperview() }
    cells.removeAll(keepingCapacity: true)
    previews.removeAll(keepingCapacity: true)
    ids = items ?? []
    rects = ids.indices.map {
      Style.row(
        y: Style.chrome + CGFloat($0) * (Style.rowHeight + Style.gap), height: Style.rowHeight)
    }
    resize()
    if reset {
      selected = []
    } else if !selected.isEmpty {
      let valid = Set(ids)
      selected.removeAll { !valid.contains($0) }
    }
    focus =
      reset && bookmark == nil
      ? 0 : old.flatMap { ids.firstIndex(of: $0) } ?? min(focus, max(0, ids.count - 1))
    anchor = focus
    if let bookmark {
      scroll.contentView.scroll(to: bookmark.offset)
    } else if reset {
      scroll.contentView.scroll(to: .zero)
    }
    reveal(false)
    empty?.removeFromSuperview()
    empty = nil
    if items?.isEmpty == true {
      let state = setupState(localized("暂无剪贴板记录", "No clipboard records"), icon: "clipboard-line")
      cover(state)
      empty = state
    }
    layingOut = false
    syncRows()
  }
  func clearSelection() {
    selected = []
    reveal(false)
    refreshRows()
  }
  func all() {
    selected = ids
    reveal(false)
    refreshRows()
  }
  func move(_ delta: Int, extend: Bool) {
    guard !ids.isEmpty else { return }
    let next = focus + delta
    let target = extend ? max(0, min(ids.count - 1, next)) : (next + ids.count) % ids.count
    select(target, extend: extend, toggle: false, animated: ids.indices.contains(next))
  }
  private func select(_ target: Int, extend: Bool, toggle: Bool, animated: Bool = true) {
    let wasMulti = !selected.isEmpty
    if extend {
      selected = Array(ids[min(anchor, target)...max(anchor, target)])
    } else if toggle {
      if selected.isEmpty {
        selected = [ids[focus]]
        anchor = focus
      }
      if let i = selected.firstIndex(of: ids[target]) {
        selected.remove(at: i)
      } else {
        selected.append(ids[target])
      }
    } else {
      selected = []
      anchor = target
    }
    let smooth = animated && abs(target - focus) < 2
    focus = target
    reveal(smooth)
    if wasMulti || !selected.isEmpty { refreshRows() }
  }
  private func reveal(_ animated: Bool) {
    badge.isHidden = ids.isEmpty
    selection.isHidden = ids.isEmpty || !selected.isEmpty
    guard !ids.isEmpty else { return }
    selection.move(to: rects[focus], badge: badge, animated: animated)
  }
  override func hitTest(_ point: NSPoint) -> NSView? { super.hitTest(point) == nil ? nil : self }
  override func rightMouseDown(with event: NSEvent) { mouseDown(with: event) }
  override func mouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    guard let index = rects.firstIndex(where: { $0.contains(point) }) else { return }
    if event.type == .rightMouseDown {
      if selected.isEmpty { select(index, extend: false, toggle: false) }
      click?(true)
      return
    }
    select(
      index, extend: event.modifierFlags.contains(.shift),
      toggle: !event.modifierFlags.intersection([.command, .control]).isEmpty)
    if event.clickCount == 2 { click?(false) }
  }
  override func accessibilityChildren() -> [Any]? {
    if let empty { return NSAccessibility.unignoredChildrenForOnlyChild(from: empty) }
    return cells.keys.sorted().compactMap { cells[$0] }
  }
  private func refreshRows() {
    for cell in cells.values { cell.needsDisplay = true }
  }

  // 保留可见区前后各一段预览和键盘焦点。切换查询或离开页面后丢弃迟到的结果。
  private func loadPage(around visible: Range<Int>) {
    guard page == nil else { return }
    let margin = 32
    let range = max(0, visible.lowerBound - margin)..<min(ids.count, visible.upperBound + margin)
    var requested = Array(ids[range])
    if !range.contains(focus) { requested.append(ids[focus]) }
    page = Task { [weak self, db, requested] in
      let items = await Task.detached(priority: .userInitiated) {
        try? db.previews(ids: requested)
      }.value
      guard let self, !Task.isCancelled else { return }
      page = nil
      guard let items else {
        failed?()
        return
      }
      previews = Dictionary(uniqueKeysWithValues: items.map { ($0.id, $0) })
      measure(range, items)
      syncRows()
    }
  }

  // 屏外先按单行估算，实测时固定当前视口，避免上方行高变化推动正在阅读的内容。
  private func measure(_ range: Range<Int>, _ items: [Clip]) {
    let view = scroll.contentView
    let origin = view.bounds.origin
    let focused = rects[focus].intersects(view.bounds)
    var offset: CGFloat = 0
    var delta: CGFloat = 0
    for (i, item) in zip(range, items) {
      let old = rects[i]
      let h = Self.height(item)
      rects[i] = Style.row(y: old.minY + delta, height: h)
      delta += h - old.height
      if old.maxY <= origin.y { offset = delta }
    }
    guard delta != 0 || offset != 0 else { return }
    layingOut = true
    for i in range.upperBound..<rects.count { rects[i].origin.y += delta }
    resize()
    if offset != 0 { view.scroll(to: NSPoint(x: origin.x, y: origin.y + offset)) }
    selection.move(to: rects[focus], badge: badge, animated: false, reveal: focused)
    for (i, cell) in cells { cell.frame = rects[i].insetBy(dx: -Style.inset, dy: 0) }
    layingOut = false
  }

  @objc private func syncRows() {
    guard !layingOut else { return }
    let region = visibleRect.insetBy(dx: 0, dy: -Style.gap)
    for i in cells.keys where !rects[i].intersects(region) {
      cells.removeValue(forKey: i)?.removeFromSuperview()
    }
    var first = 0
    var end = rects.count
    while first < end {
      let mid = (first + end) / 2
      if rects[mid].maxY <= region.minY { first = mid + 1 } else { end = mid }
    }
    end = first
    while end < rects.count && rects[end].minY < region.maxY { end += 1 }
    let visible = first..<end
    guard !visible.isEmpty else { return }
    if current == nil || visible.contains(where: { previews[ids[$0]] == nil }) {
      loadPage(around: visible)
    }
    for i in visible where cells[i] == nil {
      guard let item = previews[ids[i]] else { continue }
      let cell = Cell(index: i, frame: rects[i].insetBy(dx: -Style.inset, dy: 0), item: item)
      cells[i] = cell
      addSubview(cell, positioned: .below, relativeTo: badge)
      if item.kind == "image" {
        let area = Self.thumbnail
        let box = Surface(area, radius: Style.controlRadius, fill: Style.mist, edge: Style.divider)
        let image = ClipImage(frame: box.bounds, cover: true)
        box.addSubview(image)
        cell.addSubview(box)
        let pixels = Int(area.width * (window?.backingScaleFactor ?? 2))
        thumbnails.async { [weak image] in
          guard image != nil else { return }
          let bitmap = item.bitmap(maxPixels: pixels)
          DispatchQueue.main.async { [weak image] in image?.bitmap = bitmap }
        }
      }
    }
  }

  private final class Cell: NSView {
    let index: Int
    override var isFlipped: Bool { true }
    init(index: Int, frame: NSRect, item: Clip) {
      self.index = index
      super.init(frame: frame)
      setAccessibilityElement(true)
      setAccessibilityRole(.row)
      wantsLayer = true
      let tile = Style.rowTile.offsetBy(dx: Style.inset, dy: 0)
      addSubview(Surface(tile, radius: Style.controlRadius, fill: Style.mist))
      if item.kind == "text", let swatch = Swatch.parse(item.content) {
        addSubview(Surface(tile.square(16), radius: 4, fill: swatch))
      } else {
        let icon = NSImageView(frame: tile.square(Style.iconSize))
        switch item.kind {
        case "text": icon.show("t-box-line", tint: Style.accent)
        case "image": icon.show("image-line", tint: Style.success)
        default: icon.show("folder-3-line", tint: Style.warning)
        }
        addSubview(icon)
      }
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    private var list: HistoryList? {
      guard let list = superview as? HistoryList, list.ids.indices.contains(index) else {
        return nil
      }
      return list
    }
    override func accessibilityLabel() -> String? {
      guard let list, let item = list.previews[list.ids[index]] else { return nil }
      if item.kind == "image" { return localized("图片", "Image") + " \(item.width)×\(item.height)" }
      return String(list.text(item).prefix(100))
    }
    override func isAccessibilitySelected() -> Bool {
      guard let list else { return false }
      return list.selected.isEmpty
        ? list.focus == index : list.selected.contains(list.ids[index])
    }
    override func accessibilityPerformPress() -> Bool {
      guard let list, let click = list.click else { return false }
      list.select(index, extend: false, toggle: false)
      click(false)
      return true
    }
    override func draw(_ dirtyRect: NSRect) { list?.paint(index, in: bounds) }
  }
  private func paint(_ i: Int, in bounds: NSRect) {
    guard ids.indices.contains(i), let item = previews[ids[i]] else { return }
    let rect = bounds.insetBy(dx: Style.inset, dy: 0)
    if selected.contains(item.id) { rect.rounded(Style.panelRadius, fill: Style.active) }
    let single = rect.height == Style.rowHeight
    let top = Style.inset - (single ? 0 : 1)
    let baseline = rect.maxY - Style.inset - Self.detailHeight - (single ? 1 : 0)
    if item.kind != "image" {
      (text(item) as NSString).draw(
        with: NSRect(x: Self.textX, y: top, width: Self.width, height: rect.height - Self.extra),
        options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], attributes: Self.textStyle)
    }
    var meta = [item.source, clipTime(item.time)]
    if item.size > 0 {
      meta.append(formatBytes(item.size))
    }
    if item.width > 0 { meta.append("\(item.width)×\(item.height)") }
    let subtitle = meta.joined(separator: " · ") + (item.favorite ? " · " : "")
    if item.favorite {
      let x = Self.textX + subtitle.textWidth()
      Icons.draw(
        "star-line", in: NSRect(x: x, y: baseline + 2, width: 12, height: 12),
        color: Style.muted)
    }
    subtitle.paint(
      in: NSRect(x: Self.textX, y: baseline, width: Self.width, height: Self.detailHeight),
      size: 12,
      color: Style.muted)
  }
}

/// 列表缩略图从顶部裁切，整窗预览始终铺满宽度，短图垂直居中。
final class ClipImage: NSView {
  private let photo = CALayer()
  private let cover: Bool
  var afterRemoval: (() -> Void)?
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    guard window == nil, let done = afterRemoval else { return }
    afterRemoval = nil
    bitmap = nil
    done()
  }
  var bitmap: CGImage? {
    didSet {
      photo.contents = bitmap
      needsLayout = true
    }
  }
  override var isFlipped: Bool { true }
  init(frame: NSRect, cover: Bool = false) {
    self.cover = cover
    super.init(frame: frame)
    wantsLayer = true
    photo.actions = ["position": NSNull(), "bounds": NSNull(), "contents": NSNull()]
    if !cover {
      photo.cornerRadius = Style.controlRadius
      photo.masksToBounds = true
    }
    layer?.addSublayer(photo)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func layout() {
    super.layout()
    guard let bitmap else { return }
    let w = CGFloat(bitmap.width)
    let h = CGFloat(bitmap.height)
    let x = bounds.width / w
    let scale = cover ? max(x, bounds.height / h) : x
    photo.frame = NSRect(
      x: (bounds.width - w * scale) / 2, y: cover ? 0 : (bounds.height - h * scale) / 2,
      width: w * scale, height: h * scale)
  }
}
