import AppKit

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
    leading: Button? = nil, onCancel: (() -> Void)? = nil,
    save: @escaping (String) -> Void
  ) {
    let modal = Overlay(frame: contentView!.bounds)
    let w = (edit == nil ? size : .medium).width
    let body =
      edit == nil
      ? DialogBody(detail, width: w, markdown: markdown) { [weak self] in self?.copy($0) ?? false }
      : nil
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
      primary: leading == nil
    ) { [weak modal] in modal?.commit() }
    layout.buttons(in: modal, confirm: confirm, cancel: showCancel ? cancel : nil, leading: leading)
    if edit == nil {
      let actions = [leading, showCancel ? cancel : nil, confirm].compactMap { $0 }
      // 文件冲突的两种解决方式都会放弃一方的修改。默认回车应安全取消。
      if leading != nil { cancel.active = true }
      modal.contentKey = { event in
        let last = actions.count - 1
        let current = actions.firstIndex(where: { $0.active }) ?? last
        let next: Int
        switch event.keyCode {
        case 123: next = max(0, current - 1)
        case 124: next = min(last, current + 1)
        case 48: next = (current + 1) % actions.count
        case 36, 76:
          actions[current].click?()
          return true
        default: return true
        }
        for (i, action) in actions.enumerated() { action.active = i == next }
        return true
      }
    }
    mount(modal)
  }

  package func guide(_ title: String, _ markdown: String) {
    dialog(title, markdown, size: .large, markdown: true, showCancel: false) { _ in }
  }

  /// 校验通过后才移除草稿。失败保持编辑位置与焦点。
  package func form(
    _ title: String, fields: [Field], size: DialogSize = .medium, confirm: String? = nil,
    delete: (() -> Void)? = nil, footnote: String? = nil,
    onCancel: (() -> Void)? = nil, submit: @escaping ([String]) -> String?
  ) {
    form(
      title, fields: fields, size: size, confirm: confirm,
      remove: delete.map { action in
        { @MainActor [weak self] in
          self?.closeOverlay()
          action()
          return nil
        }
      }, footnote: footnote, onCancel: onCancel, submit: { submit($0) })
  }

  package func form(
    _ title: String, fields: [Field], size: DialogSize = .medium, confirm: String? = nil,
    remove: (@MainActor () async -> String?)?, footnote: String? = nil,
    onCancel: (() -> Void)? = nil, submit: @escaping @MainActor ([String]) async -> String?
  ) {
    guard !fields.isEmpty, let root = contentView else { return }
    let card = Canvas(frame: .zero)
    let limit = floor(root.bounds.height * 0.8)
    let content = FormFields(fields, width: size.contentWidth)
    let hint = NSTextField(wrappingLabelWithString: footnote ?? "")
    hint.font = Style.font(12)
    hint.textColor = Style.muted
    func hintHeight() -> CGFloat {
      guard !hint.stringValue.isEmpty, let cell = hint.cell else { return 0 }
      let measure = NSRect(
        x: 0, y: 0, width: size.contentWidth + 4, height: .greatestFiniteMagnitude)
      return ceil(cell.cellSize(forBounds: measure).height) + Style.gap
    }
    let scroll = NSScrollView.plain(content)
    card.addSubview(scroll)
    card.addSubview(hint)
    func arrange(_ card: Canvas) {
      let desired = hintHeight()
      card.frame.size = NSSize(
        width: size.width, height: min(limit, content.frame.height + DialogLayout.chrome + desired))
      let area = DialogLayout(card.bounds).body
      let height = min(max(0, area.height - Style.controlHeight), desired)
      hint.isHidden = height == 0
      hint.frame = NSRect(
        x: area.minX - 2, y: area.maxY - height + Style.gap, width: area.width + 4,
        height: max(0, height - Style.gap))
      scroll.frame = NSRect(
        x: area.minX, y: area.minY, width: area.width, height: area.height - height)
    }
    arrange(card)
    let perform = { [weak self, weak card] (action: @escaping @MainActor () async -> String?) in
      guard let self, let card, let view = self.overlay, card.superview === view,
        !content.submitting
      else { return }
      content.submitting = true
      view.contentKey = { _ in true }
      Task.immediate { @MainActor [weak self, weak view] in
        let issue = await action()
        content.submitting = false
        guard let self, let view, self.overlay === view, let save = view.submitForm else { return }
        view.contentKey = nil
        if let issue {
          hint.stringValue = issue
          hint.toolTip = issue
          hint.textColor = Style.danger
          arrange(card)
          self.sheet(card, focus: content.first, submit: save, onCancel: view.cancel)
        } else {
          view.cancel = nil
          self.closeOverlay()
        }
      }
    }
    let save = { perform { await submit(content.values) } }
    let deletion = remove.map { action in
      Button.action(localized("删除", "Delete"), danger: true) { perform(action) }
    }
    let ok = Button.action(confirm ?? localized("保存", "Save"), primary: true, perform: save)
    let cancel = Button.action(localized("取消", "Cancel")) { [weak self] in self?.closeOverlay() }
    for button: Button? in [ok, cancel, deletion] { button?.autoresizingMask = .minYMargin }
    let layout = DialogLayout(card.bounds)
    layout.heading(title, in: card)
    layout.buttons(in: card, confirm: ok, cancel: cancel, leading: deletion)
    sheet(card, focus: content.first, submit: save, onCancel: onCancel)
  }
}
