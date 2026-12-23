import AppKit

package enum DialogSize: CGFloat {
  case small = 0.4
  case medium = 0.6
  case large = 0.9
  package var width: CGFloat { round(Style.width * rawValue) }
  package var contentWidth: CGFloat { width - 2 * DialogLayout.inset }
}

/// 普通确认框、表单和自定义弹窗使用相同的标题、工作区与底栏。
package struct DialogLayout {
  package static let inset: CGFloat = 18
  static let titleHeight: CGFloat = 22
  package static let top = inset + titleHeight + Style.inset
  package static let bottom = inset + Style.controlHeight + Style.inset
  static let chrome = top + bottom
  let frame: NSRect

  package init(_ frame: NSRect) { self.frame = frame }

  package var body: NSRect {
    NSRect(
      x: frame.minX + Self.inset, y: frame.minY + Self.top,
      width: frame.width - 2 * Self.inset, height: max(0, frame.height - Self.chrome))
  }

  @MainActor package func heading(_ title: String, in view: NSView) {
    let label = NSTextField.caption(title, weight: .semibold)
    label.center(
      in: NSRect(
        x: body.minX - 2, y: frame.minY + Self.inset, width: body.width + 4,
        height: Self.titleHeight))
    view.addSubview(label)
  }

  @MainActor package func buttons(
    in view: NSView, confirm: Button, cancel: Button? = nil,
    leading: Button? = nil
  ) {
    let y = frame.maxY - Self.inset - Style.controlHeight
    func place(_ button: Button, x: CGFloat) {
      button.setFrameOrigin(NSPoint(x: x, y: y))
      view.addSubview(button)
    }
    place(confirm, x: body.maxX - confirm.frame.width)
    if let cancel { place(cancel, x: confirm.frame.minX - Style.spacing - cancel.frame.width) }
    if let leading { place(leading, x: body.minX) }
  }
}

// 弹窗的两层阴影和圆角固定，卡片中部为纯色，横纵方向都能复用同一片边缘。
final class DialogCard: View {
  static let margin: CGFloat = 64
  override func setup() { wantsLayer = true }
  override var wantsUpdateLayer: Bool { true }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    needsDisplay = true
  }
  override func updateLayer() {
    let cap = Self.margin + 64
    let size = NSSize(width: 2 * cap + 1, height: 2 * cap + 1)
    stretch(size, center: NSRect(x: cap, y: cap, width: 1, height: 1)) {
      let box = NSRect(origin: .zero, size: size).insetBy(dx: Self.margin, dy: Self.margin)
      shadow(box, .dialog)
      box.rounded(
        Style.panelRadius, fill: .pair(NSColor(255, 255, 255, 0.97), NSColor(40, 40, 44, 0.97)),
        edge: .pair(NSColor(215, 215, 222, 0.65), NSColor(90, 90, 100, 0.5)))
    }
  }
  override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

extension Overlay {
  func layoutDialog(_ title: String, width: CGFloat, height: CGFloat) -> DialogLayout {
    card = bounds.centered(width: width, height: height)
    addSubview(DialogCard(frame: card.insetBy(dx: -DialogCard.margin, dy: -DialogCard.margin)))
    let layout = DialogLayout(card)
    layout.heading(title, in: self)
    return layout
  }
}

/// 固定标题与按钮，正文按实际字形排版决定高度。超过窗口上限后只滚动正文。
@MainActor struct DialogBody {
  let scroll: NSScrollView
  let height: CGFloat
  init(_ detail: String, width: CGFloat, markdown: Bool, copyCode: @escaping (String) -> Bool) {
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
      preview.copyCode = copyCode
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
