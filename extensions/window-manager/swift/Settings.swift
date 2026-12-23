import AppKit
import Launcher

@MainActor final class WindowSettings: Page {
  private let list = SettingsView()
  private unowned let panel: Panel
  private let feature: Feature
  private let size = Canvas(frame: NSRect(x: 0, y: 0, width: 148, height: 28))
  private let dimensions = [\Options.customWidth, \.customHeight]
  private var fields = [InlineField]()
  var body: NSView { list }

  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    for (i, key) in dimensions.enumerated() {
      let input = InlineField("", width: 64) { value in
        if let n = Int(
          value.trimmingCharacters(in: .whitespacesAndNewlines).split(
            separator: ".", omittingEmptySubsequences: false
          ).first ?? ""), n > 0
        {
          feature.document.value[keyPath: key] = min(4096, max(200, n))
          feature.update()
        }
        return String(feature.document.value[keyPath: key])
      }
      input.setFrameOrigin(NSPoint(x: CGFloat(i * 84), y: 0))
      input.field.setAccessibilityLabel(
        i == 0 ? localized("宽度", "Width") : localized("高度", "Height"))
      fields.append(input)
      size.addSubview(input)
    }
    size.place(
      NSTextField.caption("×", size: 12, color: Style.secondary, alignment: .center), 64, 6, 20, 16)
    render()
  }
  func render() {
    let layout = localized("窗口布局", "Window Layout")
    let switcher = localized("窗口切换", "Window Switcher")
    let options = feature.document.value
    for (field, key) in zip(fields, dimensions) where !field.editing {
      field.field.stringValue = String(options[keyPath: key])
    }
    list.update(
      [
        Item(
          localized("布局面板", "Layout Panel"),
          localized(
            "鼠标移到屏幕顶部中央时显示，移出面板后自动收起",
            "Show when the mouse reaches the top center of the screen, hide when it leaves the panel"
          ),
          group: layout,
          control: Button.toggle(options.layoutEnabled) { [weak self] in
            self?.feature.document.value.layoutEnabled = $0
            self?.feature.update()
            self?.render()
          }),
        Item(localized("自定义尺寸", "Custom Size"), group: layout, control: size) { [weak self] in
          self?.fields.first?.focus()
        },
        Item(
          localized("切换面板", "Switcher Panel"),
          localized(
            "按快捷键在屏幕中心唤出窗口切换面板", "Summon the window switcher at screen center via shortcut"),
          group: switcher,
          control: Button.toggle(options.switcherEnabled) { [weak self] in
            self?.feature.toggleSwitcher($0)
            self?.render()
          }),
        Item(
          localized("快捷键", "Shortcut"), group: switcher,
          control: Button.shortcut(panel, Feature.shortcutID) { [weak self] in self?.render() },
          metadata: panel.shortcutConflict(Feature.shortcutID)
        ),
      ], selected: list.selection)
  }
  func deactivate() {
    if fields.contains(where: \.editing) { panel.makeFirstResponder(nil) }
  }
  func key(_ event: NSEvent) -> Bool {
    guard let i = fields.firstIndex(where: \.editing) else { return list.key(event) }
    switch event.keyCode {
    case 48: fields[1 - i].focus()
    case 36, 76, 53: panel.focus()
    default: return false
    }
    return true
  }
}
