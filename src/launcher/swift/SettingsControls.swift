import AppKit

extension SettingsView {
  package func update(
    panel: Panel, id: String, clearName: String, extra: (String, Button)? = nil,
    clear: @escaping () -> Void
  ) {
    let section = localized("通用", "General")
    var items = [
      Item(localized("快捷键", "Shortcut"), group: section, control: Button.shortcut(panel, id))
    ]
    if let extra { items.append(Item(extra.0, group: section, control: extra.1)) }
    items.append(
      Item(
        clearName, group: localized("数据", "Data"),
        control: Button.action(localized("清空", "Clear"), danger: true, perform: clear)))
    update(items)
  }

  package func key(_ event: NSEvent, editing field: InlineField?) -> Bool {
    if let field, field.editing {
      guard event.isReturn || event.keyCode == 53 else { return false }
      (field.window as? Panel)?.focus()
      return true
    }
    return key(event)
  }
}

extension Button {
  package static func shortcut(_ panel: Panel, _ id: String, changed: (() -> Void)? = nil) -> Button
  {
    let field = ShortcutField { [weak panel] in panel?.keys.parts(id) }
    field.cancel = { [weak panel] in panel?.focus() }
    field.accept = { [weak panel, weak field] key in
      guard let panel, let field else { return }
      panel.focus()
      let success = panel.keys.assign(id, key)
      field.superview?.setAccessibilityLabel(panel.keys.label(id))
      field.needsDisplay = true
      changed?()
      if !success && changed == nil {
        panel.message(
          localized("快捷键已被占用，请更换快捷键", "Shortcut is in use. Choose another."), error: true)
      }
      panel.menuChanged?()
    }
    let button = Button(width: field.frame.width)
    button.setAccessibilityLabel(panel.keys.label(id))
    button.addSubview(field)
    button.click = { [weak field] in
      guard let field else { return }
      field.window?.makeFirstResponder(field)
    }
    return button
  }
}

extension Panel {
  package var recordingShortcut: Bool { firstResponder is ShortcutField }
  package func shortcutConflict(_ id: String) -> [(String, NSColor)] {
    guard keys.conflicts.contains(id) else { return [] }
    return [
      (
        localized("注册失败，可能已被其他应用占用", "Registration failed — may be taken by another app"),
        Style.danger
      )
    ]
  }
}
