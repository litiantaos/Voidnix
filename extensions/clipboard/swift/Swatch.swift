import AppKit

/// 只检查第一行。限制输入长度，避免在滚动绘制时解析整条剪贴板记录。
package enum Swatch {
  package static func parse(_ content: String) -> NSColor? {
    let line = content.prefix(128).drop(while: \.isWhitespace).prefix(while: { !$0.isNewline })
    guard let first = line.first, first == "#" || first == "r" || first == "h" else { return nil }
    let s = String(line).trimmingCharacters(in: .whitespaces)
    if first == "#" {
      let hex = s.dropFirst()
      guard [3, 4, 6, 8].contains(hex.count), hex.allSatisfy(\.isHexDigit) else { return nil }
      let digits = hex.count <= 4 ? hex.map { "\($0)\($0)" }.joined() : String(hex)
      guard let rgba = UInt32(digits.count == 6 ? digits + "ff" : digits, radix: 16) else {
        return nil
      }
      func byte(_ shift: Int) -> CGFloat { CGFloat((rgba >> shift) & 255) / 255 }
      return NSColor(srgbRed: byte(24), green: byte(16), blue: byte(8), alpha: byte(0))
    }
    guard let split = s.firstIndex(of: "("), s.last == ")" else { return nil }
    let name = s[..<split].trimmingCharacters(in: .whitespaces)
    guard ["rgb", "rgba", "hsl", "hsla"].contains(name) else { return nil }
    let hsl = first == "h"
    let parts = s[split...].dropFirst().dropLast().split {
      $0 == "," || $0 == "/" || $0.isWhitespace
    }
    guard (3...4).contains(parts.count) else { return nil }
    var units = [CGFloat]()
    for (i, part) in parts.enumerated() {
      let percent = part.hasSuffix("%")
      if hsl && i < 3 && percent != (i > 0) { return nil }
      guard let x = Double(percent ? part.dropLast() : part), x.isFinite, x >= 0 else { return nil }
      let divisor: Double = percent ? 100 : i == 3 ? 1 : hsl ? 360 : 255
      units.append(
        hsl && i == 0 ? (x / divisor).truncatingRemainder(dividingBy: 1) : min(1, x / divisor))
    }
    let alpha = units.count == 4 ? units[3] : 1
    if !hsl { return NSColor(srgbRed: units[0], green: units[1], blue: units[2], alpha: alpha) }
    let light = units[2]
    let brightness = light + units[1] * min(light, 1 - light)
    return NSColor(
      hue: units[0], saturation: brightness == 0 ? 0 : 2 * (1 - light / brightness),
      brightness: brightness, alpha: alpha)
  }
}
