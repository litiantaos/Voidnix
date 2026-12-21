import AppKit
import Launcher

func compact(_ bytes: UInt64) -> String { formatBytes(bytes, empty: "0B", compact: true) }

final class Traffic: NSView {
  private(set) var history = [(up: UInt64, down: UInt64)]()
  override var isFlipped: Bool { true }
  init() {
    super.init(frame: NSRect(x: 0, y: 0, width: Style.contentWidth, height: 114))
    for (i, name) in ["arrow-down-line", "arrow-up-line"].enumerated() {
      let symbol = NSImageView()
      symbol.show(name, tint: i == 0 ? Style.accent : Style.warning)
      let label = i == 0 ? localized("下载", "Download") : localized("上传", "Upload")
      let w = ceil(label.textWidth())
      place(symbol, CGFloat(i) * 378 + 21 + w, 14, 14, 14)
    }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func clear() {
    history.removeAll()
    needsDisplay = true
  }
  func append(up: UInt64, down: UInt64) {
    if history.count == 60 { history.removeFirst() }
    history.append((up, down))
    needsDisplay = true
  }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(Style.panelRadius, fill: Style.fill, edge: Style.divider)
    Style.divider.setFill()
    NSRect(x: bounds.midX, y: 13, width: 1, height: bounds.height - 26).fill()
    column(localized("下载", "Download"), 13, Style.accent, history.map(\.down))
    column(localized("上传", "Upload"), 391, Style.warning, history.map(\.up))
  }
  private func column(_ title: String, _ x: CGFloat, _ color: NSColor, _ values: [UInt64]) {
    title.paint(in: NSRect(x: x, y: 13, width: 254, height: 16), size: 12, color: Style.muted)
    (compact(values.last ?? 0) + "/s").paint(
      in: NSRect(x: x, y: 33, width: 353, height: 28), size: 18, weight: .semibold)
    let maxValue = CGFloat(max(1, values.max() ?? 0))
    let line = NSBezierPath()
    for i in 0..<60 {
      let j = i + values.count - 60
      let value = values.count >= 2 && j >= 0 ? CGFloat(values[j]) / maxValue : 0
      let point = NSPoint(x: x + CGFloat(i) * 353 / 59, y: 99 - value * 20)
      if i == 0 { line.move(to: point) } else { line.line(to: point) }
    }
    color.setStroke()
    line.lineJoinStyle = .round
    line.lineWidth = 1.5
    line.stroke()
    if values.count >= 2 {
      line.line(to: NSPoint(x: x + 353, y: 101))
      line.line(to: NSPoint(x: x, y: 101))
      line.close()
      color.withAlphaComponent(0.12).setFill()
      line.fill()
    }
  }
}
