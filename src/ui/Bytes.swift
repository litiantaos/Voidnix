import Foundation

/// 按 1024 进位。常规文案去掉小数尾零，紧凑示数保留固定位数。
package func formatBytes<T: BinaryInteger>(_ bytes: T, empty: String = "0 B", compact: Bool = false)
  -> String
{
  guard bytes > 0 else { return empty }
  let units = compact ? ["B", "K", "M", "G", "T", "P"] : ["B", "KB", "MB", "GB", "TB", "PB"]
  var value = Double(bytes)
  var i = 0
  while value >= 1024 && i < units.count - 1 {
    value /= 1024
    i += 1
  }
  var number = String(format: i == 0 ? "%.0f" : (compact && i >= 3 ? "%.2f" : "%.1f"), value)
  if !compact && number.hasSuffix(".0") { number.removeLast(2) }
  return number + (compact ? "" : " ") + units[i]
}

/// 下载量与总量始终使用同一单位。
package func formatBytesPair(_ done: Int64, _ total: Int64) -> String {
  guard total > 0 else { return formatBytes(done) }
  var scale: Double = 1
  while Double(total) / scale >= 1024 { scale *= 1024 }
  var value = String(format: "%.1f", Double(min(total, max(0, done))) / scale)
  if value.hasSuffix(".0") { value.removeLast(2) }
  return value + "/" + formatBytes(total)
}
