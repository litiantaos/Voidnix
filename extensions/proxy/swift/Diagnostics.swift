import AppKit
import Bindings
import Launcher

/// 连接与规则固定行高，日志按内容折行。仅绘制滚动区域内的文字，不为每行创建视图。
extension ProxyConnection {
  fileprivate var displayHost: String {
    !host.isEmpty ? host : address.isEmpty ? "—" : address + ":" + port
  }
  fileprivate var chain: String { node.isEmpty ? "—" : node }
}

final class Diagnostics: NSView {
  private let document = DiagnosticRows()
  private lazy var scroll = NSScrollView.plain(document)
  private var empty: NSView?
  private var entries = [DiagnosticRows.Entry]()
  private var oldest = 0
  private var scheduled: Task<Void, Never>?
  private var screen: String?
  private var query = ""
  override var isFlipped: Bool { true }
  init() {
    super.init(frame: NSRect(origin: .zero, size: Style.size))
    cover(scroll)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  #if VERIFY
    var displayed: Int { scheduled == nil ? document.count : -1 }
    var offset: CGFloat { document.visibleRect.minY }
  #endif
  var atEnd: Bool { document.frame.height - document.visibleRect.maxY < 24 }
  var summary: String {
    guard !entries.isEmpty else { return "" }
    switch screen {
    case "connections": return localized("\(entries.count) 个连接", "\(entries.count) connections")
    case "rules": return localized("\(entries.count) 条规则", "\(entries.count) rules")
    default: return ""
    }
  }
  func reset(_ screen: String?, loading: Bool = false) {
    self.screen = screen
    scheduled?.cancel()
    scheduled = nil
    entries.removeAll()
    oldest = 0
    document.update([])
    scroll.contentView.scroll(to: .zero)
    query = ""
    empty?.removeFromSuperview()
    empty = nil
    let descriptor: (String, String)
    switch screen {
    case "connections": descriptor = (localized("无活动连接", "No active connections"), "links-line")
    case "rules" where loading: descriptor = (localized("加载中", "Loading"), "loader-4-line")
    case "rules": descriptor = (localized("无规则", "No rules"), "ruler-line")
    case "logs": descriptor = (localized("无日志", "No logs"), "file-list-3-line")
    default: return
    }
    placeholder(descriptor.0, descriptor.1)
  }
  private func placeholder(_ title: String, _ icon: String) {
    empty?.removeFromSuperview()
    let placeholder = setupState(title, icon: icon, offset: (Style.chrome + Style.inset) / 2)
    cover(placeholder)
    empty = placeholder
    reload()
  }
  func filter(_ query: String) {
    guard self.query != query else { return }
    self.query = query
    document.index = 0
    scroll.contentView.scroll(to: .zero)
    reload()
  }
  func connections(_ rows: [ProxyConnection]) {
    entries = rows.map { .connection($0) }
    reload()
  }
  func rules(_ rows: [ProxyRule]) {
    entries = rows.map { .rule($0) }
    placeholder(localized("无规则", "No rules"), "ruler-line")
  }
  func log(_ level: String, _ text: String) {
    let payload = String(text.prefix(4096))
    let line = DiagnosticRows.Entry.log(level, payload, DiagnosticRows.height(of: payload))
    if entries.count == 500 {
      entries[oldest] = line
      oldest = (oldest + 1) % entries.count
    } else {
      entries.append(line)
    }
    guard scheduled == nil else { return }
    scheduled = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(32)) } catch { return }
      self?.scheduled = nil
      self?.reload()
    }
  }
  private func reload() {
    let follow = screen == "logs" && (document.count == 0 || atEnd)
    let ordered = oldest == 0 ? entries : Array(entries[oldest...] + entries[..<oldest])
    let rows = query.isEmpty ? ordered : ordered.filter { $0.matches(query) }
    document.update(rows)
    empty?.isHidden = !rows.isEmpty
    if follow {
      document.scroll(NSPoint(x: 0, y: max(0, document.frame.height - scroll.contentSize.height)))
    }
  }
  func key(_ event: NSEvent) -> Bool { document.key(event.keyCode) }
}

private final class DiagnosticRows: NSView {
  enum Entry {
    case rule(ProxyRule)
    case connection(ProxyConnection)
    case log(String, String, CGFloat)
    func matches(_ query: String) -> Bool {
      let fields: [String]
      switch self {
      case .rule(let r): fields = [r.kind, r.proxy, r.payload]
      case .connection(let c): fields = [c.address, c.process, c.displayHost, c.chain]
      case .log(let level, let text, _): fields = [level, text]
      }
      return fields.contains { $0.localizedCaseInsensitiveContains(query) }
    }
  }
  // 规则、连接的绘制与悬停共用列边界，日志的测量和换行也使用同一宽度。
  private enum Columns {
    static let left = Style.inset * 2
    static let right = left + Style.rowWidth
    static let tag: CGFloat = 112
    static let policy = left + tag + Style.inset
    static let payload = policy + tag + Style.inset
    static let log = left + 60
    static let logWidth = right - log
    static let network: CGFloat = 40
    static let host = left + network + Style.inset
    static let chain = right - 2 * tag - Style.inset
    static let hostEnd = chain - Style.inset
    static func width(_ text: String) -> CGFloat { ceil(text.textWidth()) + 1 }
    static func traffic(_ c: ProxyConnection) -> (
      up: String, down: String, start: CGFloat, end: CGFloat, chainEnd: CGFloat
    ) {
      let up = "↑ " + compact(c.upload)
      let down = "↓ " + compact(c.download)
      let end = right - width(down)
      let start = end - Style.inset - width(up)
      let chainEnd = max(chain, min(chain + tag, start - Style.inset))
      return (up, down, start, end, chainEnd)
    }
  }
  static func height(of text: String) -> CGFloat {
    // 12 pt 等宽字体。短的可打印行直接按 16 pt 排版，长行才交给 TextKit 换行。
    if text.utf8.count <= 84 && text.utf8.allSatisfy({ $0 >= 32 && $0 <= 126 }) { return 16 }
    return autoreleasepool {
      let rect = (text as NSString).boundingRect(
        with: NSSize(width: Columns.logWidth, height: .greatestFiniteMagnitude),
        options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: logStyle)
      return max(16, ceil(rect.height))
    }
  }
  static let logStyle: [NSAttributedString.Key: Any] = {
    let p = NSMutableParagraphStyle()
    p.lineBreakMode = .byCharWrapping
    p.minimumLineHeight = 16
    return [
      .font: NSFont.monospacedSystemFont(ofSize: 12, weight: .regular),
      .foregroundColor: Style.secondary, .paragraphStyle: p,
    ]
  }()
  override var isFlipped: Bool { true }
  private let selection = ListSelection()
  var count: Int { entries.count }
  var index = 0
  private var entries = [Entry]()
  private var frames = [NSRect]()
  func update(_ entries: [Entry]) {
    self.entries = entries
    index = min(index, max(0, entries.count - 1))
    frames.removeAll(keepingCapacity: true)
    var y = Style.chrome
    for item in entries {
      var h = Style.compactHeight
      if case .log(_, _, let measured) = item { h = measured + 2 * Style.inset }
      frames.append(Style.row(y: y, height: h))
      y += h + Style.gap
    }
    frame.size = NSSize(width: Style.width, height: y + Style.gap)
    if selection.superview == nil { addSubview(selection) }
    selection.isHidden = entries.isEmpty
    if entries.isEmpty { layer?.contents = nil }
    removeAllToolTips()
    if let first = entries.first {
      selection.move(to: frames[index], animated: false, reveal: false)
      switch first {
      case .rule, .connection: addToolTip(bounds, owner: self, userData: nil)
      case .log: break
      }
    }
    needsDisplay = true
  }
  @objc func view(
    _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
    userData: UnsafeMutableRawPointer?
  ) -> String {
    guard point.y >= Style.chrome else { return "" }
    let row = Int((point.y - Style.chrome) / (Style.compactHeight + Style.gap))
    guard frames.indices.contains(row), frames[row].contains(point) else { return "" }
    switch entries[row] {
    case .connection(let c):
      if (Columns.host..<Columns.hostEnd).contains(point.x) { return c.displayHost }
      if (Columns.chain..<Columns.traffic(c).chainEnd).contains(point.x) { return c.chain }
    case .rule(let r) where (Columns.payload..<Columns.right).contains(point.x): return r.payload
    default: break
    }
    return ""
  }
  func key(_ code: UInt16) -> Bool {
    guard !entries.isEmpty && (code == 125 || code == 126) else { return false }
    let next = index + (code == 125 ? 1 : -1)
    select((next + entries.count) % entries.count, animated: entries.indices.contains(next))
    return true
  }
  override func mouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    if let i = frames.firstIndex(where: { $0.contains(point) }) { select(i) }
  }
  private func select(_ i: Int, animated: Bool = true) {
    setNeedsDisplay(frames[index])
    index = i
    let rect = frames[index]
    selection.move(to: rect, animated: animated)
    setNeedsDisplay(rect)
  }
  override func draw(_ dirtyRect: NSRect) {
    var lo = 0
    var hi = frames.count
    while lo < hi {
      let mid = (lo + hi) / 2
      if frames[mid].maxY < dirtyRect.minY { lo = mid + 1 } else { hi = mid }
    }
    for i in lo..<frames.count {
      let frame = frames[i]
      if frame.minY > dirtyRect.maxY { break }
      let ink = i == index ? Style.accent : Style.primary
      let y = frame.minY + Style.inset
      func cell(
        _ text: String, _ x: CGFloat, _ w: CGFloat, _ color: NSColor = Style.primary,
        _ align: NSTextAlignment = .left
      ) {
        text.paint(
          in: NSRect(x: x, y: y, width: w, height: 16), size: 12, color: color, align: align)
      }
      switch entries[i] {
      case .rule(let rule):
        cell(rule.kind, Columns.left, Columns.tag, Style.muted)
        cell(
          rule.proxy, Columns.policy, Columns.tag,
          rule.proxy == "DIRECT" ? Style.success : Style.accent)
        cell(
          rule.payload.isEmpty ? "—" : rule.payload, Columns.payload,
          Columns.right - Columns.payload, ink)
      case .connection(let c):
        let badge = min(Columns.network, Columns.width(c.network) + 11)
        NSRect(x: Columns.left, y: y, width: badge, height: 16).rounded(
          Style.controlRadius, fill: Style.control)
        cell(c.network, Columns.left, badge, Style.muted, .center)
        cell(c.displayHost, Columns.host, Columns.hostEnd - Columns.host, ink)
        let rate = Columns.traffic(c)
        cell(c.chain, Columns.chain, rate.chainEnd - Columns.chain, Style.secondary)
        cell(rate.up, rate.start, rate.end - Style.inset - rate.start, Style.muted, .right)
        cell(rate.down, rate.end, Columns.right - rate.end, Style.muted, .right)
      case .log(let level, let payload, let h):
        let color: NSColor
        switch level {
        case "error": color = Style.danger
        case "warning": color = Style.warning
        case "info": color = Style.accent
        default: color = Style.muted
        }
        var label = Self.logStyle
        label[.foregroundColor] = color
        ("[" + level + "]" as NSString).draw(
          at: NSPoint(x: Columns.left, y: y), withAttributes: label)
        (payload as NSString).draw(
          with: NSRect(x: Columns.log, y: y, width: Columns.logWidth, height: h),
          options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: Self.logStyle)
      }
    }
  }
}
