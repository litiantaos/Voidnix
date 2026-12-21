import AppKit
import Launcher

/// 弹窗内的说明和错误详情可换行。沿用正文 1.625 倍行高与四行更新摘要。
@MainActor enum UpdateCard {
  static let width = DialogSize.small.contentWidth

  static func version(_ view: Canvas, _ current: String, _ next: String) -> CGFloat {
    let heading = NSTextField.caption(
      localized("发现新版本", "New version available"), size: 12, color: Style.secondary)
    let from = NSTextField.caption("v" + current, size: 12, color: Style.secondary)
    let to = NSTextField.caption("v" + next, size: 12, weight: .medium, color: Style.accent)
    let arrow = NSImageView()
    arrow.show("arrow-right-line", tint: Style.muted)
    let head = ceil(heading.attributedStringValue.size().width)
    let before = ceil(from.attributedStringValue.size().width)
    let split = head + before + ceil(to.attributedStringValue.size().width) + 40 > width
    for label in [heading, from, to] { label.lineBreakMode = .byClipping }
    let start = DialogLayout.inset
    view.place(heading, start - 2, DialogLayout.top, head + 6, 16)
    let x = split ? start : start + Style.spacing + head
    let y = split ? DialogLayout.top + 16 + Style.gap : DialogLayout.top
    view.place(from, x - 2, y, before + 6, 16)
    view.place(arrow, x + before + Style.spacing, y + 2, 12, 12)
    let nextX = x + before + 2 * Style.spacing + 12
    view.place(to, nextX - 2, y, max(1, start + width - nextX + 4), 16)
    return y + 16
  }

  static func text(
    _ text: String, width: CGFloat = width, size: CGFloat = 12, lines: Int = 4,
    color: NSColor = Style.secondary
  ) -> NSTextField {
    let label = NSTextField(wrappingLabelWithString: text)
    let style = NSMutableParagraphStyle()
    let lineHeight = size * 1.625
    style.minimumLineHeight = lineHeight
    style.maximumLineHeight = lineHeight
    style.lineBreakMode = .byWordWrapping
    label.attributedStringValue = NSAttributedString(
      string: text,
      attributes: [
        .font: Style.font(size), .foregroundColor: color, .paragraphStyle: style,
        .baselineOffset: (lineHeight - size - 2) / 2,
      ])
    label.maximumNumberOfLines = lines
    let rect = label.attributedStringValue.boundingRect(
      with: NSSize(width: width, height: 1e5),
      options: [.usesLineFragmentOrigin, .usesFontLeading])
    let rows = min(CGFloat(lines), max(1, (rect.height / lineHeight).rounded()))
    label.frame.size = NSSize(width: width, height: rows * lineHeight)
    return label
  }

  static func error(_ reason: String) -> Canvas {
    let raw = reason.lowercased()
    let summary: String
    var details = false
    if raw.contains("http status") || raw.contains("request failed with status") {
      if let range = raw.range(of: "\\b[45][0-9]{2}\\b", options: .regularExpression) {
        let status = raw[range]
        summary = localized(
          "更新服务器返回 \(status)，请稍后重试。", "The update server returned \(status). Try again later.")
      } else {
        summary = localized(
          "更新服务器响应异常，请稍后重试。", "Unexpected response from the update server. Try again later.")
      }
    } else if [
      "error sending request", "error trying to connect", "dns error", "failed to fetch",
      "network is unreachable", "connection refused", "connection reset", "connection closed",
      "connection aborted", "timed out",
    ].contains(where: raw.contains) {
      summary = localized(
        "网络连接失败，请检查网络后重试。", "Network connection failed. Check your network and try again.")
    } else {
      summary = localized("更新失败，请稍后重试。", "Update failed. Try again later.")
      details = true
    }
    let box = Canvas()
    let icon = NSImageView()
    icon.show("error-warning-line", tint: Style.danger)
    let message = text(summary, width: width - 40, color: Style.danger)
    let detail =
      details
      ? text(
        String(reason.prefix(8192)), width: width - 20, size: 10, lines: 512, color: Style.muted)
      : nil
    let height = detail.map { min(96, $0.frame.height) + 4 } ?? 0
    box.frame.size = NSSize(width: width, height: 20 + message.frame.height + height)
    box.addSubview(
      Surface(box.bounds, radius: Style.controlRadius, fill: Style.danger.withAlphaComponent(0.12)))
    box.place(icon, 10, 12, 14, 14)
    message.setFrameOrigin(NSPoint(x: 30, y: 10))
    box.addSubview(message)
    if let detail {
      let scroll = NSScrollView.plain(detail)
      box.place(scroll, 10, message.frame.maxY + 4, width - 20, height - 4)
    }
    return box
  }
}
