import AppKit
import Bindings
import Launcher

extension MenuSample {
  @MainActor package var menuLabel: String {
    var parts = ["CPU " + Display.percent(Double(cpuUsage))]
    if totalMemory > 0 {
      parts.append(Display.memory + " " + Display.percent(Display.pct(usedMemory, totalMemory)))
    }
    if let temperature { parts.append(Display.celsius(temperature)) }
    return parts.joined(separator: " · ")
  }
}

enum Display {
  @MainActor static var memory: String { localized("内存", "Memory") }
  static func percent(_ value: Double) -> String { String(format: "%.0f%%", value) }
  static func celsius(_ value: Float) -> String { String(format: "%.0f°C", value) }

  static func model(_ code: String) -> String {
    models.first { code.hasPrefix($0.0) }?.1 ?? (code.isEmpty ? "Mac" : code)
  }
  private static let models: [(String, String)] = [
    ("iMac21", "iMac 24\" (M1, 2021)"),
    ("iMac24", "iMac 24\" (M3, 2023)"),
    ("Macmini9", "Mac mini (M1, 2020)"),
    ("Macmini14", "Mac mini (M2, 2023)"),
    ("Macmini15", "Mac mini (M2 Pro, 2023)"),
    ("Macmini16", "Mac mini (M4, 2024)"),
    ("Macmini17", "Mac mini (M4 Pro, 2024)"),
    ("Mac13,1", "Mac Studio (M1 Max, 2022)"),
    ("Mac13,2", "Mac Studio (M1 Ultra, 2022)"),
    ("Mac14,13", "Mac Studio (M2 Max, 2023)"),
    ("Mac14,14", "Mac Studio (M2 Ultra, 2023)"),
    ("MacPro7", "Mac Pro (2019)"),
    ("Mac14,8", "Mac Pro (M2 Ultra, 2023)"),
    ("MacBookAir10", "MacBook Air (M1, 2020)"),
    ("MacBookAir8", "MacBook Air (Retina, 2018-2019)"),
    ("MacBookAir9", "MacBook Air (Retina, 2020)"),
    ("Mac14,2", "MacBook Air 13\" (M2, 2022)"),
    ("Mac15,12", "MacBook Air 15\" (M2, 2023)"),
    ("Mac14,15", "MacBook Air 13\" (M3, 2024)"),
    ("Mac15,13", "MacBook Air 15\" (M3, 2024)"),
    ("MacBookPro17", "MacBook Pro 13\" (M1, 2020)"),
    ("MacBookPro14", "MacBook Pro 13\" (Intel, 2016-2020)"),
    ("MacBookPro15", "MacBook Pro 15\"/16\" (Intel, 2018-2021)"),
    ("MacBookPro16", "MacBook Pro 16\" (Intel, 2019-2021)"),
    ("Mac14,4", "MacBook Pro 13\" (M2, 2022)"),
    ("Mac14,5", "MacBook Pro 14\" (M1 Pro/Max, 2021)"),
    ("Mac14,6", "MacBook Pro 16\" (M1 Pro/Max, 2021)"),
    ("Mac15,3", "MacBook Pro 14\" (M2 Pro/Max, 2023)"),
    ("Mac15,6", "MacBook Pro 16\" (M2 Pro/Max, 2023)"),
    ("Mac15,7", "MacBook Pro 14\" (M3, 2023)"),
    ("Mac15,8", "MacBook Pro 14\" (M3 Pro/Max, 2023)"),
    ("Mac15,9", "MacBook Pro 16\" (M3 Pro/Max, 2023)"),
    ("Mac15,10", "MacBook Pro 14\" (M3 Max, 2023)"),
    ("Mac15,11", "MacBook Pro 16\" (M3 Max, 2023)"),
    ("Mac16,1", "MacBook Pro 14\" (M4, 2024)"),
    ("Mac16,2", "MacBook Pro 14\" (M4 Pro, 2024)"),
    ("Mac16,3", "MacBook Pro 16\" (M4 Pro, 2024)"),
    ("Mac16,5", "MacBook Pro 16\" (M4 Max, 2024)"),
    ("Mac16,6", "MacBook Pro 14\" (M4 Max, 2024)"),
    ("Mac16,7", "MacBook Pro 16\" (M4 Max, 2024)"),
    ("Mac16,8", "MacBook Pro 14\" (M4 Max, 2024)"),
  ]

  static func uptime(_ time: UInt64) -> String {
    let days = time / 86400
    let hours = time / 3600 % 24
    let minutes = time / 60 % 60
    if days > 0 { return "\(days)d \(hours)h" }
    if hours > 0 { return "\(hours)h \(minutes)m" }
    return "\(minutes)m"
  }
  static func duration(_ minutes: Int32) -> String {
    minutes >= 60 ? String(format: "%d:%02d", minutes / 60, minutes % 60) : "\(minutes)m"
  }
  static func pct(_ used: UInt64, _ total: UInt64) -> Double {
    total == 0 ? 0 : Double(used) / Double(total) * 100
  }
  static func rate(_ speed: Double) -> String {
    guard speed.isFinite, speed >= 1, speed < Double(UInt64.max) else { return "0 KB/s" }
    return formatBytes(UInt64(speed)) + "/s"
  }
  @MainActor static func battery(_ battery: BatteryInfo) -> [String] {
    var parts = [String]()
    if let minutes = battery.timeToEmpty {
      parts.append(localized("剩余 ", "Remaining ") + duration(minutes))
    }
    if let minutes = battery.timeToFull {
      parts.append(localized("充满 ", "Full ") + duration(minutes))
    }
    if let watts = battery.adapterWatts { parts.append("\(watts)W") }
    if let cycles = battery.cycles { parts.append(localized("循环计数 \(cycles)", "\(cycles) cycles")) }
    if let t = battery.temperature { parts.append(String(format: "%.1f°C", t)) }
    return parts
  }
  static func usage(_ v: Double) -> NSColor {
    v >= 85 ? Style.danger : (v >= 60 ? Style.warning : Style.accent)
  }
}

/// 每个采样点只改变柱高，16 格流量历史和各核心占用均复用原有图层。
final class Series: NSView {
  private var bars = [CALayer]()
  private var values = [Double]()
  private var tone: NSColor?
  override var isFlipped: Bool { true }

  func update(_ values: [Double], tone: NSColor? = nil) {
    self.tone = tone
    self.values = values
    if bars.count != values.count {
      wantsLayer = true
      for item in bars { item.removeFromSuperlayer() }
      bars = values.map { _ in
        let clip = CALayer()
        let fill = CALayer()
        clip.cornerRadius = tone == nil ? 3 : 0
        clip.masksToBounds = true
        fill.anchorPoint = CGPoint(x: 0, y: 1)
        fill.cornerRadius = tone == nil ? 0 : 1.5
        clip.addSublayer(fill)
        layer?.addSublayer(clip)
        return clip
      }
      render(false)
    } else {
      render(Style.motion && window != nil)
    }
  }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    render(false)
  }
  private func render(_ animate: Bool) {
    effectiveAppearance.performAsCurrentDrawingAppearance { renderBars(animate) }
  }
  private func renderBars(_ animate: Bool) {
    guard !bars.isEmpty else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    let unit = (bounds.width + 2) / CGFloat(bars.count)
    for (i, clip) in bars.enumerated() {
      guard let fill = clip.sublayers?.first else { continue }
      let value = values[i]
      let height = bounds.height * min(1, max(0, CGFloat(value) / 100))
      let width = max(0, unit - 2)
      clip.frame = CGRect(x: CGFloat(i) * unit, y: 0, width: width, height: bounds.height)
      clip.backgroundColor = tone == nil ? Style.active.cgColor : nil
      fill.position = CGPoint(x: 0, y: bounds.height)
      fill.backgroundColor = (tone?.withAlphaComponent(0.7) ?? Display.usage(value)).cgColor
      if animate && height != fill.bounds.height {
        let change = CABasicAnimation(keyPath: "bounds.size.height")
        change.fromValue = fill.presentation()?.bounds.height ?? fill.bounds.height
        change.toValue = height
        change.duration = Style.slow
        change.timingFunction =
          tone == nil ? CAMediaTimingFunction(controlPoints: 0, 0, 0.58, 1) : Style.easeOut
        fill.add(change, forKey: "height")
      }
      fill.bounds = CGRect(x: 0, y: 0, width: width, height: height)
    }
  }
}
