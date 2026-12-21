import AppKit

/// 以目标顶边为锚，避免动画中途接收新高度时累积误差。拖动后重新取实际位置。
struct Placement {
  private var original: CGFloat?
  private var last: NSRect?
  mutating func target(_ frame: NSRect, area: NSRect, mode: WindowHeight, content: CGFloat?)
    -> NSRect
  {
    let moved =
      last.map { abs($0.minX - frame.minX) >= 80 || abs($0.maxY - frame.maxY) >= 80 } ?? true
    if moved { original = nil }
    var top = moved ? frame.maxY : last?.maxY ?? frame.maxY
    let height: CGFloat
    if case .fit = mode {
      if original == nil { original = top }
      height = min(area.height * 0.9, max(Style.height, content ?? Style.height))
      top = max(top, area.minY + height + 40)
    } else {
      if let original { top = original }
      original = nil
      if case .fixed(let requested) = mode {
        height = min(area.height, max(360, min(820, requested)))
      } else {
        height = min(area.height, Style.height)
      }
    }
    let result = NSRect(
      x: frame.minX, y: max(area.minY, min(top, area.maxY) - height),
      width: frame.width, height: height)
    last = result
    return result
  }
}
