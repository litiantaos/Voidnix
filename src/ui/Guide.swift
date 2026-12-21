import AppKit

/// 固定标题与按钮，正文按实际字形排版决定高度。超过窗口上限后只滚动正文。
@MainActor struct DialogBody {
  let scroll: NSScrollView
  let height: CGFloat
  init(_ detail: String, width: CGFloat, markdown: Bool, panel: Panel) {
    let text =
      markdown
      ? MarkdownView(usingTextLayoutManager: false) : NSTextView(usingTextLayoutManager: false)
    text.drawsBackground = false
    text.isEditable = false
    text.isVerticallyResizable = true
    text.isHorizontallyResizable = false
    text.textContainer?.lineFragmentPadding = 0
    text.textContainer?.widthTracksTextView = true
    text.textContainerInset = NSSize(width: Style.inset, height: Style.inset)
    let scroll = NSScrollView.plain(text)
    scroll.frame = NSRect(
      x: 0, y: 0, width: width - 2 * (DialogLayout.inset - Style.inset), height: 1)
    text.frame = scroll.bounds
    if let preview = text as? MarkdownView {
      preview.copyCode = { [weak panel] code in panel?.copy(code) ?? false }
      preview.display(detail)
    } else {
      let style = NSMutableParagraphStyle()
      style.minimumLineHeight = 19.5
      style.maximumLineHeight = 19.5
      text.textStorage?.setAttributedString(
        NSAttributedString(
          string: detail,
          attributes: [
            .paragraphStyle: style, .font: Style.font(12), .foregroundColor: Style.secondary,
          ]))
    }
    if let layout = text.layoutManager, let container = text.textContainer {
      layout.ensureLayout(for: container)
      height = ceil(layout.usedRect(for: container).height)
    } else {
      height = 20
    }
    text.frame.size.height = height + 2 * Style.inset
    self.scroll = scroll
  }
}

extension Panel {
  package func guide(_ title: String, _ markdown: String) {
    dialog(title, markdown, size: .large, markdown: true, showCancel: false) { _ in }
  }
}
