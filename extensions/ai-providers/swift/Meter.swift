import AppKit
import Bindings
import Launcher

enum Usage {
  case plain, loading
  case failure(String)
  case balance(DeepseekBalanceResult)
  case quota(ZhipuQuotaResult)

  var level: String {
    if case .quota(let data) = self, data.level != "unknown" { return data.level.uppercased() }
    return ""
  }
  var windows: [(String, ZhipuQuotaSlice)] {
    guard case .quota(let data) = self else { return [] }
    return [("5h", data.fiveHour), ("7d", data.weekly)].compactMap { label, slice in
      slice.map { (label, $0) }
    }
  }
  var summary: ZhipuQuotaResult? {
    if case .quota(let data) = self, data.totalTokens > 0 || data.totalCalls > 0 { return data }
    return nil
  }
  var loading: Bool {
    if case .loading = self { return true }
    return false
  }
  #if !VERIFY
    static func read(_ store: ProviderStore, kind: String, key: String, endpoint: String)
      async throws -> Usage
    {
      if kind == "deepseek-balance" {
        let data = try await store.balance(apiKey: key, endpoint: endpoint)
        return data.error.map(Usage.failure) ?? .balance(data)
      }
      let data = try await store.quota(apiKey: key)
      return data.error.map(Usage.failure) ?? .quota(data)
    }
  #endif
}

/// 普通行只绘制两行字。额度窗口与 30d 用量按实际返回的项目均分空间。
final class Meter: NSView {
  private let name: String, masked: String
  private var cards = [NSRect]()
  private var hints = [NSView.ToolTipTag: String]()
  let usage: Usage
  override var isFlipped: Bool { true }
  init(_ key: ProviderKey, _ usage: Usage) {
    name = key.label.isEmpty ? "Key" : key.label
    let token = key.apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
    masked =
      token.isEmpty
      ? localized("无 Key", "No Key")
      : token.count <= 10
        ? "\(token.prefix(2))…\(token.suffix(2))" : "\(token.prefix(6))…\(token.suffix(4))"
    self.usage = usage
    let n = usage.windows.count
    let total = usage.summary != nil
    let count = n + (total ? 1 : 0)
    super.init(frame: NSRect(x: 0, y: 0, width: Style.rowWidth, height: count > 0 ? 124 : 44))
    if count > 0 {
      let w = (bounds.width - 12 * CGFloat(count - 1)) / (CGFloat(n) + (total ? 1.35 : 0))
      for i in 0..<count {
        let x = CGFloat(i) * (w + 12)
        cards.append(NSRect(x: x, y: 46, width: i == count - 1 ? bounds.width - x : w, height: 76))
      }
    }
    if usage.loading {
      place(NSView.spinner(), width(masked) + 21, 27, 12, 12)
    }
    setAccessibilityRole(.row)
    setAccessibilityLabel(name + " " + usage.level + " " + masked)
    update()
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  private func hint(_ box: NSRect, _ value: String) {
    hints[addToolTip(box, owner: self, userData: nil)] = value
  }
  @objc func view(
    _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
    userData: UnsafeMutableRawPointer?
  ) -> String { hints[tag] ?? "" }
  static func percent(_ slice: ZhipuQuotaSlice) -> Int {
    slice.percentage.isFinite ? Int(min(100, max(0, slice.percentage.rounded()))) : 0
  }
  private static func short(_ value: Double) -> String {
    let s = String(format: "%.1f", value)
    return s.hasSuffix(".0") ? String(s.dropLast(2)) : s
  }
  static func compact(_ n: Double) -> String {
    guard n.isFinite, n > 0 else { return "0" }
    for (factor, suffix) in [(1.0e9, "B"), (1.0e6, "M"), (1.0e3, "K")] where n >= factor {
      return short(n / factor) + suffix
    }
    return String(Int(n.rounded()))
  }
  static func remaining(
    _ ms: Int64, _ label: String,
    now: Double = Date.timeIntervalSinceReferenceDate + Date.timeIntervalBetween1970AndReferenceDate
  ) -> String {
    guard ms > 0 else { return "—" }
    let h = (Double(ms) / 1000 - now) / 3600
    let hours = label == "5h"
    if h <= 0 { return hours ? "0h" : "0d" }
    if hours && h < 0.1 { return String(Int(max(1, (h * 60).rounded()))) + "m" }
    if !hours && h < 2.4 { return short(max(0.1, h)) + "h" }
    let n = hours ? h : h / 24
    return (n >= 10 ? String(Int(n.rounded())) : short(n)) + (hours ? "h" : "d")
  }
  private static func symbol(_ value: String) -> String {
    switch value {
    case "CNY": "¥"
    case "USD": "$"
    case "": ""
    default: value + " "
    }
  }
  private var balanceDetails: (String, String) {
    guard case .balance(let data) = usage else { return ("", "") }
    let totals = data.balanceInfos.map { Self.symbol($0.currency) + $0.totalBalance }
    var details = data.isAvailable ? [String]() : [localized("余额不足", "Insufficient balance")]
    for slot in data.balanceInfos {
      let symbol = Self.symbol(slot.currency)
      details.append(
        localized("充值 ", "Topped up ") + symbol + slot.toppedUpBalance + " · "
          + localized("赠送 ", "Granted ")
          + symbol + slot.grantedBalance)
    }
    return (
      totals.joined(separator: "  "),
      details.isEmpty ? localized("可用", "Available") : details.joined(separator: " · ")
    )
  }

  func update() {
    removeAllToolTips()
    hints.removeAll(keepingCapacity: true)
    for (i, (label, slot)) in usage.windows.enumerated() {
      let p = Self.percent(slot)
      var text = localized("\(label) 窗口已用 \(p)%", "\(label) window: \(p)% used")
      if slot.nextResetTime > 0 {
        let t = Self.remaining(slot.nextResetTime, label)
        text += localized(" · \(t) 后重置", " · resets in \(t)")
      }
      hint(cards[i], text)
    }
    if let summary = usage.summary, let rect = cards.last {
      let intro = localized("近 30 天 Token 用量", "Tokens over the last 30 days")
      var totals = [intro]
      if summary.totalCalls > 0 {
        totals.append(Self.compact(Double(summary.totalCalls)) + localized(" 次", " calls"))
      }
      if summary.totalTokens > 0 {
        totals.append(Self.compact(Double(summary.totalTokens)) + " tokens")
      }
      let (top, chart) = rect.divided(atDistance: 36, from: .minYEdge)
      hint(top, totals.joined(separator: " · "))
      hint(
        chart,
        intro + localized(" · 单日峰值 ", " · daily peak ")
          + Self.compact(summary.tokensSeries.max() ?? 0))
    }
    if case .failure(let reason) = usage { hint(bounds, reason) }
    if case .balance = usage { hint(bounds, balanceDetails.1) }
    needsDisplay = true
  }
  private func width(_ text: String, _ size: CGFloat = 12, _ weight: NSFont.Weight = .regular)
    -> CGFloat
  {
    ceil(text.textWidth(size, weight)) + 1
  }
  override func draw(_ dirtyRect: NSRect) {
    let level = usage.level
    let tagWidth = level.isEmpty ? 0 : min(112, width(level, 12, .medium) + 10)
    let w = min(width(name, 14, .medium), bounds.width - 12 - tagWidth)
    name.paint(in: NSRect(x: 0, y: 1, width: w, height: 22), size: 14, weight: .medium)
    if !level.isEmpty {
      let box = NSRect(x: w + 8, y: 4, width: tagWidth, height: 16)
      box.rounded(3, fill: Style.accent.withAlphaComponent(0.1))
      level.paint(in: box, size: 12, color: Style.accent, weight: .medium, align: .center)
    }
    var x: CGFloat = 0
    func segment(_ text: String, _ color: NSColor, _ weight: NSFont.Weight = .regular) {
      let w = min(bounds.width - x, width(text, 12, weight))
      if w <= 0 { return }
      text.paint(
        in: NSRect(x: x, y: 24, width: w, height: 18), size: 12, color: color, weight: weight)
      x += w
    }
    segment(masked, Style.muted)
    func dot() { segment(" · ", Style.muted) }
    switch usage {
    case .plain: break
    case .loading:
      dot()
      x += 18
      segment(localized("获取中…", "Loading…"), Style.muted)
    case .balance(let data):
      if !data.isAvailable {
        dot()
        segment(localized("余额不足", "Insufficient balance"), Style.danger)
      }
      let amount = balanceDetails.0
      if !amount.isEmpty {
        dot()
        segment(amount, Style.primary, .semibold)
      }
    case .failure(let reason):
      dot()
      Icons.draw(
        "error-warning-line", in: NSRect(x: x, y: 27, width: 12, height: 12), color: Style.danger)
      x += 16
      let brief =
        reason.hasPrefix("请求失败") || reason.hasPrefix("读取响应失败")
        ? localized("网络请求失败", "Network request failed")
        : reason.hasPrefix("解析响应失败") ? localized("响应解析失败", "Failed to parse response") : reason
      segment(brief, Style.danger)
    case .quota: drawQuota()
    }
  }

  private func drawQuota() {
    func row(_ box: NSRect, _ label: String, _ value: String, _ color: NSColor) {
      box.rounded(7, fill: .clear, edge: Style.divider)
      let line = NSRect(x: box.minX + 12, y: box.minY + 9, width: box.width - 24, height: 20)
      label.paint(in: line, size: 12, color: Style.secondary)
      value.paint(in: line, size: 12, color: color, weight: .semibold, align: .right)
    }
    for (i, (label, slot)) in usage.windows.enumerated() {
      let box = cards[i]
      let p = Self.percent(slot)
      let color = p >= 90 ? Style.danger : p >= 70 ? Style.warning : Style.accent
      row(box, label, "\(p)%", color)
      let bar = NSRect(x: box.minX + 12, y: box.minY + 35, width: box.width - 24, height: 6)
      bar.rounded(3, fill: Style.mist)
      if p > 0 {
        bar.divided(atDistance: bar.width * CGFloat(p) / 100, from: .minXEdge).slice.rounded(
          3, fill: color)
      }
      let t = Self.remaining(slot.nextResetTime, label)
      let w = width(t)
      Icons.draw(
        "time-line", in: NSRect(x: box.maxX - w - 27, y: box.maxY - 24, width: 12, height: 12),
        color: Style.muted)
      t.paint(
        in: NSRect(x: box.maxX - w - 12, y: box.maxY - 27, width: w, height: 18), size: 12,
        color: Style.muted, align: .right)
    }
    if let usage = usage.summary, let box = cards.last {
      let text =
        usage.totalTokens > 0
        ? Self.compact(Double(usage.totalTokens)) + " tokens"
        : Self.compact(Double(usage.totalCalls)) + localized(" 次", " calls")
      row(box, "30d", text, Style.primary)
      sparkline(
        usage.tokensSeries,
        NSRect(x: box.minX + 12, y: box.minY + 36, width: box.width - 24, height: 26))
    }
  }
  private func sparkline(_ data: [Double], _ box: NSRect) {
    guard data.count > 1, let peak = data.max(), peak.isFinite else { return }
    Style.divider.setFill()
    box.divided(atDistance: 1, from: .maxYEdge).slice.fill()
    let line = NSBezierPath()
    for (i, value) in data.enumerated() {
      let t = value.isFinite ? max(0, value) / max(1, peak) : 0
      let point = NSPoint(
        x: box.minX + box.width * CGFloat(i) / CGFloat(data.count - 1),
        y: box.maxY - 4 - (box.height - 8) * t)
      if i == 0 {
        line.move(to: point)
        continue
      }
      let a = line.currentPoint
      let mid = (a.x + point.x) / 2
      line.curve(
        to: point, controlPoint1: NSPoint(x: mid, y: a.y),
        controlPoint2: NSPoint(x: mid, y: point.y))
    }
    let accent = Style.accent
    accent.setStroke()
    line.lineWidth = 1.5
    line.lineJoinStyle = .round
    line.stroke()
    line.line(to: NSPoint(x: box.maxX, y: box.maxY))
    line.line(to: NSPoint(x: box.minX, y: box.maxY))
    line.close()
    NSGradient(starting: accent.withAlphaComponent(0.26), ending: accent.withAlphaComponent(0))?
      .draw(in: line, angle: 90)
  }
}
