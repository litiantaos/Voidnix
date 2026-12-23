import AppKit
import Launcher

extension TranslationPage {
  private var shortModels: String {
    let labels = feature.selected.map(\.label)
    if labels.isEmpty { return localized("未选择模型", "No model selected") }
    let summary = labels.prefix(labels.count > 3 ? 2 : 3).joined(separator: localized("、", ", "))
    return labels.count <= 3
      ? summary : summary + localized(" 等 \(labels.count) 个", " +\(labels.count) more")
  }
  func renderSettings() {
    let general = localized("通用", "General")
    let service = localized("翻译服务", "Translation Service")
    let languages = [
      ("zh", localized("中文", "Chinese")), ("en", localized("英文", "English")),
      ("ja", localized("日文", "Japanese")),
      ("ko", localized("韩文", "Korean")), ("fr", localized("法文", "French")),
      ("de", localized("德文", "German")),
      ("es", localized("西班牙文", "Spanish")),
    ]
    let option = feature.config.value
    let target = Button.select(panel, option.target, languages) { [weak self] code in
      self?.feature.config.value.target = code
      self?.renderSettings()
    }
    let status = option.youdao ? localized("已配置", "Configured") : localized("未配置", "Not Configured")
    preferences.update([
      Item(
        localized("快捷键", "Shortcut"), id: "translate-shortcut", group: general,
        control: Button.shortcut(panel, "translate")),
      Item(
        localized("目标语言", "Target Language"), id: "translate-target-lang", group: general,
        control: target),
      Item(localized("有道翻译", "Youdao Translate"), status, id: "service-youdao", group: service) {
        [weak self] in self?.youdao()
      },
      Item.models(
        feature.models, localized("AI 翻译", "AI Translation"), shortModels, id: "service-ai",
        group: service
      ) {
        [weak self] in
        if let self { ModelDialog(self).show() }
      },
    ])
  }
  private func youdao() {
    let options = feature.config.value
    panel.form(
      localized("有道翻译", "Youdao Translate"),
      fields: [
        Field("APP ID", options.appKey, placeholder: "App ID", secret: true),
        Field("APP SECRET", options.appSecret, placeholder: "App Secret", secret: true),
      ]
    ) { [weak self] values in
      guard let self else { return nil }
      var next = feature.config.value
      next.appKey = values[0].trimmingCharacters(in: .whitespacesAndNewlines)
      next.appSecret = values[1].trimmingCharacters(in: .whitespacesAndNewlines)
      feature.config.value = next
      renderSettings()
      return nil
    }
  }
}

@MainActor private final class ModelDialog {
  private unowned let page: TranslationPage
  private var panel: Panel { page.panel }
  private let choices: [ModelChoice]
  private var selected: [String]
  private let editor = TextArea(
    width: DialogSize.medium.contentWidth,
    placeholder: "Translate the following text from {fromLang} to {toLang}:\\n\\n{text}",
    rows: 5)
  private let list = Canvas()
  private var items = [ModelButton]()
  private var focus = 0

  init(_ page: TranslationPage) {
    self.page = page
    choices = page.feature.choices
    selected = page.feature.selected.map(\.id)
    editor.value = page.feature.config.value.prompt
  }
  func show() {
    let root = Canvas()
    let size = DialogSize.medium
    let x = DialogLayout.inset
    let width = size.contentWidth
    let field =
      choices.contains(where: { !$0.key.isEmpty })
      ? localized("模型与 Key", "Model & Key") : localized("模型", "Model")
    root.place(
      NSTextField.caption(field, size: 12, color: Style.muted), x, DialogLayout.top,
      width - Style.headingHeight, 18)
    var y = DialogLayout.top + 18 + Style.gap
    if choices.isEmpty {
      let button = Button.action(localized("打开 AI 提供商", "Open AI Providers"), icon: "key-2-line") {
        [weak self] in self?.openProviders()
      }
      root.place(button, x, y, button.frame.width, Style.controlHeight)
      y += Style.controlHeight
    } else {
      let manage = Button(Screen.settingsIcon(), hint: localized("管理提供商", "Manage Providers")) {
        [weak self] in
        self?.openProviders()
      }
      manage.plain = true
      root.place(
        manage, x + width - Style.controlHeight, y - Style.controlHeight, Style.controlHeight,
        Style.controlHeight)
      let h = CGFloat(choices.count) * Style.headingHeight - Style.gap
      list.frame = NSRect(x: 0, y: 0, width: width, height: h)
      list.setAccessibilityRole(.list)
      list.setAccessibilityLabel(localized("选择翻译模型", "Select Translation Models"))
      for (i, option) in choices.enumerated() {
        let button = ModelButton(option, checked: selected.contains(option.id)) { [weak self] in
          self?.toggle(i)
        }
        list.place(button, 0, CGFloat(i) * Style.headingHeight, width, Style.controlHeight)
        items.append(button)
      }
      let cap = min(h, 148)
      root.place(NSScrollView.plain(list), x, y, width, cap)
      y += cap
    }
    y += Style.inset
    root.place(
      NSTextField.caption(localized("提示词", "Prompt"), size: 12, color: Style.muted),
      x, y, width, 18)
    root.place(editor, x, y + 18 + Style.gap, width, editor.frame.height)
    let ok = Button.action(localized("保存", "Save"), primary: true) { [weak self] in self?.save() }
    let cancel = Button.action(localized("取消", "Cancel")) { [weak panel] in panel?.closeOverlay() }
    root.frame.size = NSSize(width: size.width, height: editor.frame.maxY + DialogLayout.bottom)
    let layout = DialogLayout(root.bounds)
    layout.heading(localized("AI 翻译", "AI Translation"), in: root)
    layout.buttons(in: root, confirm: ok, cancel: cancel)
    panel.sheet(root, focus: items.first, key: handle, submit: save)
  }
  private func openProviders() {
    let host = panel
    host.closeOverlay()
    host.open("ai-providers")
  }
  private func select(_ i: Int) {
    guard !items.isEmpty else { return }
    focus = (i + items.count) % items.count
    let row = items[focus]
    panel.makeFirstResponder(row)
    row.scrollToVisible(row.bounds)
  }
  private func toggle(_ i: Int) {
    guard choices.indices.contains(i) else { return }
    let id = choices[i].id
    if let n = selected.firstIndex(of: id) { selected.remove(at: n) } else { selected.append(id) }
    items[i].checked = selected.contains(id)
    select(i)
  }
  private func handle(_ e: NSEvent) -> Bool {
    if e.modifierFlags.contains(.command) && e.isReturn {
      save()
      return true
    }
    if e.keyCode == 48 {
      if panel.firstResponder === editor.editor && !items.isEmpty {
        select(focus)
      } else {
        panel.makeFirstResponder(editor.editor)
      }
      return true
    }
    if panel.firstResponder === editor.editor { return false }
    if items.isEmpty {
      if [36, 76, 49].contains(e.keyCode) {
        openProviders()
        return true
      }
      return false
    }
    switch e.keyCode {
    case 125: select(focus + 1)
    case 126: select(focus - 1)
    case 115: select(0)
    case 119: select(items.count - 1)
    case 36, 76, 49: toggle(focus)
    default: return false
    }
    return true
  }
  private func save() {
    let keys = Set(page.feature.choices.map(\.id))
    var next = page.feature.config.value
    next.selections = selected.filter(keys.contains)
    next.prompt = editor.value
    page.feature.config.value = next
    panel.closeOverlay()
    page.renderSettings()
  }
}

private final class ModelButton: NSView {
  let choice: ModelChoice
  var checked: Bool {
    didSet {
      needsDisplay = true
      setAccessibilitySelected(checked)
    }
  }
  private let click: () -> Void
  override var isFlipped: Bool { true }
  override var acceptsFirstResponder: Bool { true }
  init(_ item: ModelChoice, checked: Bool, click: @escaping () -> Void) {
    choice = item
    self.checked = checked
    self.click = click
    super.init(frame: .zero)
    setAccessibilityElement(true)
    setAccessibilityRole(.checkBox)
    setAccessibilityLabel(item.title)
    setAccessibilitySelected(checked)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func becomeFirstResponder() -> Bool {
    needsDisplay = true
    return true
  }
  override func resignFirstResponder() -> Bool {
    needsDisplay = true
    return true
  }
  override func mouseDown(with event: NSEvent) { click() }
  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(
      Style.controlRadius, fill: Style.control,
      edge: window?.firstResponder === self ? Style.focusRing : Style.controlEdge)
    Icons.draw(
      checked ? "checkbox-circle-fill" : "checkbox-blank-circle-line",
      in: NSRect(x: 10, y: 7, width: 14, height: 14), color: checked ? Style.accent : Style.muted)
    choice.label.paint(in: NSRect(x: 32, y: 0, width: 276, height: 28), size: 12)
    choice.provider.paint(
      in: NSRect(x: 310, y: 0, width: 112, height: 28), size: 12, color: Style.muted, align: .right)
  }
}
