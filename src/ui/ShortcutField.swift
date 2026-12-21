import AppKit

/// 在设置行内录制。焦点就是录制状态，离开行、切屏和收窗均结束录制。
final class ShortcutField: NSView {
  private weak var panel: Panel?
  private let id: String
  private let changed: (() -> Void)?
  private var prompt: NSTextField?

  init(_ panel: Panel, _ id: String, changed: (() -> Void)?) {
    self.panel = panel
    self.id = id
    self.changed = changed
    super.init(frame: NSRect(x: 0, y: 0, width: 144, height: Style.controlHeight))
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override var acceptsFirstResponder: Bool { true }
  override var isFlipped: Bool { true }
  override func becomeFirstResponder() -> Bool {
    guard super.becomeFirstResponder() else { return false }
    if prompt == nil {
      let text = NSTextField.caption(
        localized("请按下快捷键", "Press a shortcut"), size: 12, color: Style.muted, alignment: .center)
      text.frame = bounds.centered(width: bounds.width, height: text.captionSize.height)
      prompt = text
      addSubview(text)
      if Style.motion && window?.isVisible == true {
        text.wantsLayer = true
        let pulse = CABasicAnimation(keyPath: "opacity")
        pulse.fromValue = 1
        pulse.toValue = 0.5
        pulse.autoreverses = true
        pulse.repeatCount = .infinity
        pulse.duration = 1
        pulse.timingFunction = CAMediaTimingFunction(name: .easeInEaseOut)
        text.layer?.add(pulse, forKey: "pulse")
      }
      needsDisplay = true
    }
    return true
  }
  override func resignFirstResponder() -> Bool {
    prompt?.layer?.removeAnimation(forKey: "pulse")
    prompt?.removeFromSuperview()
    prompt = nil
    needsDisplay = true
    return super.resignFirstResponder()
  }
  func record(_ event: NSEvent) {
    guard !event.isARepeat else { return }
    switch event.keyCode {
    case 53, 36, 76: panel?.focus()
    case 51, 117: accept(nil)
    default:
      var flags = event.modifierFlags
      if flags.isSuperset(of: [.command, .option, .shift, .control]) { flags.remove(.command) }
      if let key = KeyStroke(code: event.keyCode, flags: flags) { accept(key) }
    }
  }
  func accept(_ key: KeyStroke?) {
    guard let panel else { return }
    panel.focus()
    let success = panel.keys.assign(id, key)
    superview?.setAccessibilityLabel(panel.keys.label(id))
    needsDisplay = true
    changed?()
    if !success && changed == nil {
      panel.message(localized("快捷键已被占用，请更换快捷键", "Shortcut is in use. Choose another."), error: true)
    }
    panel.menuChanged?()
  }

  override func draw(_ rect: NSRect) {
    guard prompt == nil, let parts = panel?.keys.parts(id) else { return }
    guard !parts.isEmpty else {
      localized("未设置", "Not set").paint(in: bounds, size: 12, color: Style.muted, align: .center)
      return
    }
    let capHeight: CGFloat = 20
    let caps = parts.map { key -> (NSAttributedString, CGFloat) in
      let long = key.count > 3
      let label = NSAttributedString(
        string: key,
        attributes: [
          .font: Style.font(long ? 10 : 12, .medium),
          .foregroundColor: Style.primary,
        ])
      return (label, long ? ceil(label.size().width) + 2 * Style.spacing : capHeight)
    }
    let available = bounds.width - caps.reduce(0) { $0 + $1.1 }
    let count = CGFloat(caps.count - 1)
    let gap = count > 0 ? min(Style.gap, floor(available / count)) : 0
    var x = ((available - count * gap) / 2).rounded()
    for (key, w) in caps {
      let box = NSRect(x: x, y: bounds.midY - capHeight / 2, width: w, height: capHeight)
      box.rounded(4, fill: Style.mist.withAlphaComponent(0.07))
      key.draw(
        at: NSPoint(
          x: (box.midX - key.size().width / 2).rounded(),
          y: (box.midY - key.size().height / 2).rounded()))
      x += w + gap
    }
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
