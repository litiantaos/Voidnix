import AppKit
import Bindings
import Launcher

/// 只缓存编码后的预览。窗口收起后，绘制时解码的图像及每个应用的图标随网格一起销毁。
@MainActor final class FrameCache {
  private var data = [UInt32: Data]()
  private var order = [UInt32]()
  private(set) var bytes = 0
  private let limit = 4 * 1024 * 1024
  var identifiers: [UInt32] { order }
  subscript(_ key: UInt32) -> Data? { data[key] }
  func insert(_ image: Data, for id: UInt32) {
    guard !image.isEmpty, image.count <= limit else { return }
    remove(id)
    while bytes + image.count > limit, let old = order.first { remove(old) }
    data[id] = image
    order.append(id)
    bytes += image.count
  }
  func remove(_ id: UInt32) {
    guard let image = data.removeValue(forKey: id) else { return }
    bytes -= image.count
    order.removeAll { $0 == id }
  }
  func retain(_ ids: Set<UInt32>) {
    for id in order where !ids.contains(id) { remove(id) }
  }
  func clear() {
    data = [:]
    order = []
    bytes = 0
  }
}

/// 面板最多五列，最后一行居中。上下按键以画面里最近的一列为目标。
struct GridLayout {
  let size: NSSize
  let page: NSRect
  let content: NSSize
  let tiles: [NSRect]
  let columns: Int
  init(screen: NSSize, count: Int, warning: Bool) {
    let maxWidth = min(screen.width * 0.92, 1600)
    let w = max(160, (maxWidth - 88) / 5)
    let h = (w - 4) * 0.625 + 4
    let n = max(1, min(count, 5, Int((maxWidth - 16) / (w + 14))))
    let rows = max(1, (count + n - 1) / n)
    let rowWidth = CGFloat(n) * (w + 14) - 14
    let usableWidth =
      count > n ? maxWidth - 30 : min(maxWidth - 30, max(rowWidth, warning ? 230 : 0))
    let full = CGFloat(rows) * (h + 24) - 24
    let extra: CGFloat = warning ? 26 : 0
    let visible = min(full, max(1, screen.height - 96 - 30 - extra))
    columns = n
    content = NSSize(width: usableWidth, height: full)
    page = NSRect(x: 15, y: 15, width: usableWidth, height: visible)
    size = NSSize(width: usableWidth + 30, height: visible + 30 + extra)
    tiles = (0..<count).map { i in
      let row = i / n
      let k = min(n, count - row * n)
      let l = (usableWidth - (w + 14) * CGFloat(k) + 14) / 2
      return NSRect(
        x: l + CGFloat(i % n) * (w + 14), y: CGFloat(row) * (h + 24), width: w, height: h)
    }
  }
  func next(_ index: Int, by delta: Int, vertical: Bool = false) -> Int {
    let count = tiles.count
    guard count > 0, tiles.indices.contains(index) else { return 0 }
    let rows = (count + columns - 1) / columns
    if !vertical || rows == 1 { return ((index + delta) % count + count) % count }
    let start = ((index / columns + delta + rows) % rows) * columns
    let x = tiles[index].minX
    return (start..<min(start + columns, count)).min {
      abs(tiles[$0].minX - x) < abs(tiles[$1].minX - x)
    } ?? index
  }
}

/// AppKit 只绘制滚动区与脏矩形相交的卡片。网格有多少行都只需要一份文档视图。
final class SwitchGrid: NSView {
  override var isFlipped: Bool { true }
  let screen: NSRect
  let thumbnails: Bool
  let cache: FrameCache
  private(set) var rows: [RawWindow]
  private(set) var geometry: GridLayout
  private(set) var selected: Int
  var select: ((RawWindow) -> Void)?
  var close: ((RawWindow) -> Void)?
  private var shown = ProcessInfo.processInfo.systemUptime
  private var apps = [pid_t: (String, NSImage?)]()
  private var pressed: UInt32?
  private var pressClose = false
  private var tiles = [UInt32: WindowTile]()
  private var resizing = false
  var current: RawWindow? { rows.indices.contains(selected) ? rows[selected] : nil }
  var panelRect: NSRect {
    let size = geometry.size
    return NSRect(
      x: screen.midX - size.width / 2, y: screen.midY - size.height / 2, width: size.width,
      height: size.height)
  }
  init(_ list: WindowList, screen: NSRect, thumbnails: Bool, cache: FrameCache, steps: Int) {
    rows = list.rows
    self.cache = cache
    self.screen = screen
    self.thumbnails = thumbnails
    geometry = GridLayout(screen: screen.size, count: rows.count, warning: !thumbnails)
    selected = geometry.next(max(0, min(rows.count - 1, Int(list.initialIndex))), by: steps)
    super.init(frame: NSRect(origin: .zero, size: geometry.content))
    wantsLayer = true
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  func makeRoot() -> NSView {
    let root = Canvas(frame: NSRect(origin: .zero, size: geometry.size))
    let scroll = NSScrollView.plain(self)
    scroll.frame = geometry.page
    root.addSubview(scroll)
    if !thumbnails {
      let message = localized(
        "开启「\(Privacy.screen.title)」后显示窗口缩略图", "Enable \(Privacy.screen.title) for previews")
      let label = NSTextField.caption(message, size: 12, color: Style.warning, alignment: .center)
      root.place(label, 12, geometry.page.maxY + 6, geometry.size.width - 24, 16)
      label.autoresizingMask = [.width, .minYMargin]
    }
    scrollToVisible(geometry.tiles[selected])
    NotificationCenter.default.addObserver(
      self, selector: #selector(visibleTiles), name: NSView.boundsDidChangeNotification,
      object: scroll.contentView)
    visibleTiles()
    return root
  }

  func move(_ delta: Int, vertical: Bool = false) {
    highlight(geometry.next(selected, by: delta, vertical: vertical))
  }
  private func highlight(_ i: Int) {
    guard rows.indices.contains(i), i != selected else { return }
    tiles[rows[selected].wid]?.select(false)
    selected = i
    scrollToVisible(geometry.tiles[i])
    tiles[rows[i].wid]?.select(true)
  }
  func hover(_ point: NSPoint, now: Double = ProcessInfo.processInfo.systemUptime) {
    guard now - shown >= 0.25 else { return }
    if let i = geometry.tiles.firstIndex(where: { $0.contains(point) }) { highlight(i) }
    if let row = current {
      tiles[row.wid]?.select(true, hover: closeRect(geometry.tiles[selected]).contains(point))
    }
  }
  func update(_ data: Data, id: UInt32) {
    guard rows.contains(where: { $0.wid == id }) else { return }
    cache.insert(data, for: id)
    tiles[id]?.show(data)
  }
  // 网格可无限滚动。只为可见窗口保留解码图层，离开视口立即降回有界的 JPEG 缓存。
  @objc private func visibleTiles() {
    guard !resizing, let clip = enclosingScrollView?.contentView else { return }
    let visible = clip.bounds
    var next = [UInt32: WindowTile]()
    for (i, row) in rows.enumerated() where visible.intersects(geometry.tiles[i]) {
      let frame = geometry.tiles[i]
      if let tile = tiles.removeValue(forKey: row.wid) {
        if tile.frame != frame { tile.frame = frame }
        next[row.wid] = tile
      } else {
        let (name, icon) = identity(row.pid)
        let tile = WindowTile(frame, name: row.title.isEmpty ? name : row.title, badge: icon)
        addSubview(tile)
        if let data = cache[row.wid] { tile.show(data) }
        tile.select(i == selected, animate: false)
        next[row.wid] = tile
      }
    }
    for tile in tiles.values { tile.removeFromSuperview() }
    tiles = next
  }
  func remove(_ id: UInt32) {
    guard let i = rows.firstIndex(where: { $0.wid == id }) else { return }
    let old = geometry
    let before = visibleRect.origin
    let leaving = tiles.removeValue(forKey: id)
    let animate = window?.isVisible == true && Style.motion
    let positions = animate ? tiles.mapValues(\.frame.origin) : [:]
    if let row = current { tiles[row.wid]?.select(false) }
    rows.remove(at: i)
    cache.remove(id)
    guard !rows.isEmpty else { return }
    selected = min(i, rows.count - 1)
    geometry = GridLayout(screen: screen.size, count: rows.count, warning: !thumbnails)
    resizing = true
    setFrameSize(geometry.content)
    window?.setFrame(panelRect, display: false)
    enclosingScrollView?.frame = geometry.page
    scrollToVisible(geometry.tiles[selected])
    resizing = false
    visibleTiles()
    tiles[rows[selected].wid]?.select(true)
    guard animate else {
      leaving?.removeFromSuperview()
      return
    }
    let dx = (geometry.size.width - old.size.width) / 2 + visibleRect.minX - before.x
    let dy = (geometry.size.height - old.size.height) / 2 + visibleRect.minY - before.y
    for (id, point) in positions {
      tiles[id]?.slide(from: NSPoint(x: point.x + dx, y: point.y + dy))
    }
    if let leaving {
      leaving.frame = leaving.frame.offsetBy(dx: dx, dy: dy)
      leaving.leave()
    }
  }
  func stop() {
    NotificationCenter.default.removeObserver(self)
  }
  private func closeRect(_ tile: NSRect) -> NSRect {
    NSRect(x: tile.minX + 6, y: tile.minY + 6, width: 20, height: 20)
  }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func mouseDown(with event: NSEvent) {
    let p = convert(event.locationInWindow, from: nil)
    guard let i = geometry.tiles.firstIndex(where: { $0.contains(p) }) else { return }
    pressed = rows[i].wid
    pressClose = i == selected && closeRect(geometry.tiles[i]).contains(p)
  }
  override func mouseUp(with event: NSEvent) {
    defer { pressed = nil }
    let p = convert(event.locationInWindow, from: nil)
    guard let i = geometry.tiles.firstIndex(where: { $0.contains(p) }), pressed == rows[i].wid
    else { return }
    if pressClose {
      if closeRect(geometry.tiles[i]).contains(p) { close?(rows[i]) }
    } else {
      select?(rows[i])
    }
  }
  private func identity(_ pid: pid_t) -> (String, NSImage?) {
    if let pair = apps[pid] { return pair }
    #if VERIFY
      let pair: (String, NSImage?) = ("App \(pid)", nil)
    #else
      let app = NSRunningApplication(processIdentifier: pid)
      let pair = (app?.localizedName ?? "", app?.icon)
    #endif
    apps[pid] = pair
    return pair
  }
}
