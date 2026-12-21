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

extension Panel {
  /// 界面在同一张卡片上更新时沿用已有焦点、关闭动作和遮罩。
  package func sheet(
    _ content: NSView, focus: NSView? = nil, key: ((NSEvent) -> Bool)? = nil,
    submit: @escaping () -> Void, onCancel: (() -> Void)? = nil
  ) {
    guard let root = contentView else { return }
    let existing = overlay.flatMap { content.superview === $0 ? $0 : nil }
    let modal = existing ?? Overlay(frame: root.bounds)
    let previous = modal.card
    let size = content.frame.size
    let box = root.bounds.centered(width: size.width, height: size.height)
    modal.card = box
    let margin = DialogCard.margin
    let background = box.insetBy(dx: -margin, dy: -margin)
    if let card = modal.subviews.first as? DialogCard {
      if isVisible && Style.motion && previous.size != box.size {
        content.wantsLayer = true
        content.layer?.masksToBounds = true
        content.frame = previous
        NSAnimationContext.runAnimationGroup { ctx in
          ctx.duration = Style.normal
          ctx.timingFunction = Style.easeOut
          card.animator().frame = background
          content.animator().frame = box
        }
      } else {
        card.frame = background
        content.frame = box
      }
    } else {
      modal.addSubview(DialogCard(frame: background))
      modal.addSubview(content)
      content.frame = box
    }
    modal.initialFocus = focus
    modal.contentKey = key
    modal.submitForm = submit
    modal.cancel = onCancel
    if existing == nil { mount(modal) }
  }
  package func dialog(
    _ title: String, _ detail: String, edit: String? = nil,
    size: DialogSize = .small, markdown: Bool = false,
    confirmTitle: String? = nil, cancelTitle: String? = nil, showCancel: Bool = true,
    onCancel: (() -> Void)? = nil,
    save: @escaping (String) -> Void
  ) {
    let modal = Overlay(frame: contentView!.bounds)
    let w = (edit == nil ? size : .medium).width
    let body = edit == nil ? DialogBody(detail, width: w, markdown: markdown, panel: self) : nil
    let cap = floor(modal.bounds.height * (size == .large ? 0.9 : 0.8))
    let h = min(cap, body.map { $0.height + DialogLayout.chrome } ?? 384)
    let layout = modal.layoutDialog(title, width: w, height: h)
    if let body {
      body.scroll.frame = layout.body.insetBy(dx: -Style.inset, dy: -Style.inset)
      modal.addSubview(body.scroll)
    }
    if let edit {
      let field = TextArea(width: layout.body.width, placeholder: "", rows: 1)
      field.frame = layout.body
      field.value = edit
      modal.addSubview(field)
      modal.editor = field.editor
    }
    modal.select = save
    modal.cancel = onCancel
    let cancel = Button.action(cancelTitle ?? localized("取消", "Cancel")) { [weak self] in
      self?.closeOverlay()
    }
    let confirm = Button.action(
      confirmTitle ?? (edit == nil ? localized("确定", "Confirm") : localized("保存", "Save")),
      primary: true
    ) { [weak modal] in modal?.commit() }
    layout.buttons(in: modal, confirm: confirm, cancel: showCancel ? cancel : nil)
    if edit == nil {
      modal.contentKey = { [weak modal, weak cancel] event in
        switch event.keyCode {
        case 123, 124, 48:
          if showCancel {
            cancel?.active = event.keyCode == 48 ? cancel?.active != true : event.keyCode == 123
          }
        case 36, 76:
          if cancel?.active == true { modal?.close() } else { modal?.commit() }
        default: break
        }
        return true
      }
    }
    mount(modal)
  }
}
