import AppKit
import Launcher

@MainActor final class TranslationPage: Page {
  unowned let panel: Panel
  let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  private let results = SettingsView()
  let preferences = SettingsView()
  private let gear = Button("settings-3-line", hint: localized("设置", "Settings"))
  private let field = TextArea(
    width: Style.contentWidth, placeholder: localized("输入文本", "Enter text"),
    radius: Style.panelRadius)
  private var rows = [TranslationRow]()
  private var lastHeight: CGFloat = 0
  private var inSettings = false
  private var typing = true
  private var configured = false
  var body: NSView { root }
  var accessory: NSView { gear }
  var editor: NSView? { !inSettings && configured && typing ? field.editor : nil }
  var summary: String {
    feature.text.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
  }
  var preferredHeight: CGFloat { configured ? results.preferredHeight : Style.height }
  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    gear.click = { [weak panel] in if let panel { panel.settings(!panel.isSettings) } }
    field.value = feature.text
    field.change = { [weak self] text in
      guard let self else { return }
      typing = true
      feature.edit(text)
      if field.frame.height != lastHeight { adjust() }
    }
    results.actionHint = { [weak self] id in Int(id).flatMap { self?.complete($0) } != nil }
    results.context = { [weak self] id in if let index = Int(id) { self?.menu(index) } }
    typing = !feature.running
    configure(nil)
  }
  func configure(_ screen: String?) {
    feature.stopSpeaking()
    let returning = inSettings
    inSettings = screen == "config"
    gear.symbol = inSettings ? "settings-3-fill" : "settings-3-line"
    for child in root.subviews { child.removeFromSuperview() }
    if inSettings {
      root.cover(preferences)
      renderSettings()
    } else if feature.configured {
      configured = true
      root.cover(results)
      render(reset: false)
      if returning { feature.consume() }
    } else {
      configured = false
      let setup = Button.action(localized("去配置", "Configure"), primary: true) { [weak panel] in
        panel?.settings(true)
      }
      root.cover(
        setupState(
          localized("请先配置翻译服务", "Please configure translation service first"), action: setup))
    }
  }
  func fill(_ text: String) {
    field.value = text
    typing = false
  }
  func input(_ query: String) {
    if inSettings { preferences.filter(query) }
  }
  func render(reset: Bool) {
    guard !inSettings, configured else { return }
    rows = feature.answers.enumerated().map { index, result in
      let row = TranslationRow { [weak feature] in feature?.speak(index) }
      row.update(result, speaking: feature.speaking == index)
      return row
    }
    adjust(reset: reset)
    if reset { results.contentView.scroll(to: .zero) }
  }
  private func adjust(reset: Bool = false) {
    guard !inSettings, configured else { return }
    lastHeight = field.frame.height
    results.setHeader(field)
    let items = rows.enumerated().map { index, row in
      Item("", id: String(index), control: row) { [weak self] in self?.copy(index, hide: true) }
    }
    results.update(items, selected: reset ? "0" : nil)
    if panel.activePage === self { panel.resizeForContent() }
  }
  func update(_ index: Int) {
    guard !inSettings, configured, rows.indices.contains(index),
      feature.answers.indices.contains(index)
    else { return }
    let row = rows[index]
    let before = row.frame.height
    row.update(feature.answers[index], speaking: feature.speaking == index)
    if before != row.frame.height {
      adjust()
    } else if results.selection == String(index) {
      results.refreshHint()
    }
  }
  private func complete(_ index: Int) -> String? {
    guard feature.answers.indices.contains(index) else { return nil }
    let answer = feature.answers[index]
    return answer.loading || answer.text.isEmpty || answer.failed ? nil : answer.text
  }
  private func copy(_ index: Int, hide: Bool) {
    guard let text = complete(index), panel.copy(text) else { return }
    if hide { panel.dismiss() } else { panel.message(localized("已复制", "Copied")) }
  }
  private func menu(_ index: Int) {
    guard complete(index) != nil else { return }
    let speaking = feature.speaking == index
    typing = true
    panel.menu([
      Choice(
        speaking ? localized("停止朗读", "Stop Speaking") : localized("朗读译文", "Speak Translation"),
        speaking ? "volume-up-fill" : "volume-up-line"
      ) { [weak self] in self?.feature.speak(index) },
      Choice(localized("复制译文", "Copy Translation"), "file-copy-line") { [weak self] in
        self?.copy(index, hide: false)
      },
    ])
  }
  func speechFailed() { panel.message(localized("朗读失败", "Speech failed"), error: true) }
  func key(_ event: NSEvent) -> Bool {
    if inSettings { return preferences.key(event) }
    guard configured else { return false }
    let editing = panel.firstResponder === field.editor
    let enter = event.isReturn
    if enter && event.modifierFlags.contains(.command) {
      if let id = results.selection, let i = Int(id) { menu(i) }
      return true
    }
    if enter && editing {
      if event.modifierFlags.contains(.shift) {
        field.editor.insertNewline(nil)
        return true
      }
      guard !field.value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
        return true
      }
      typing = false
      panel.makeFirstResponder(nil)
      feature.start()
      return true
    }
    if [125, 126].contains(event.keyCode) || enter {
      return results.key(event)
    }
    if !editing && event.keyCode != 53
      && event.modifierFlags.intersection([.command, .control, .option]).isEmpty
    {
      typing = true
      panel.makeFirstResponder(field.editor)
    }
    return false
  }
  func deactivate() {
    feature.stopSpeaking()
    typing = !feature.running
  }
}

private final class TranslationRow: NSView {
  private let speaker = Button("volume-up-line", hint: localized("朗读", "Speak"))
  private let spinner = NSView.spinner()
  private let label = NSTextField.caption("", size: 12, color: Style.muted)
  private var body = NSAttributedString()
  override var isFlipped: Bool { true }
  init(tap: @escaping () -> Void) {
    super.init(frame: NSRect(x: 0, y: 0, width: Style.rowWidth, height: 46))
    speaker.plain = true
    speaker.click = tap
    addSubview(speaker)
    addSubview(label)
    place(spinner, 0, 4, 16, 16)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func update(_ answer: Answer, speaking: Bool) {
    let style = NSMutableParagraphStyle()
    style.minimumLineHeight = 22
    style.maximumLineHeight = 22
    style.lineBreakMode = .byWordWrapping
    body = NSAttributedString(
      string: answer.text,
      attributes: [
        .font: Style.font(14), .paragraphStyle: style,
        .foregroundColor: answer.failed ? Style.danger : Style.primary,
      ])
    let size = NSSize(width: bounds.width, height: CGFloat.greatestFiniteMagnitude)
    let lines = max(
      22,
      ceil(
        body.boundingRect(with: size, options: [.usesLineFragmentOrigin, .usesFontLeading]).height))
    frame.size.height = lines + 24
    let canSpeak = !answer.failed && !answer.loading && !answer.text.isEmpty
    label.stringValue = answer.engine + (canSpeak ? " ·" : "")
    let width = min(bounds.width - speaker.frame.width, label.captionSize.width)
    label.frame = NSRect(x: 0, y: lines + 4, width: width, height: 18)
    speaker.isHidden = !canSpeak
    speaker.frame.origin = NSPoint(
      x: label.frame.maxX, y: label.frame.midY - speaker.frame.height / 2)
    speaker.color = speaking ? Style.accent : Style.muted
    speaker.symbol = speaking ? "volume-up-fill" : "volume-up-line"
    speaker.toolTip = speaking ? localized("停止朗读", "Stop Speaking") : localized("朗读", "Speak")
    speaker.setAccessibilityLabel(speaker.toolTip)
    spinner.isHidden = !answer.loading || !answer.text.isEmpty
    setAccessibilityRole(.row)
    setAccessibilityLabel(answer.engine + " " + answer.text)
    needsDisplay = true
  }
  override func hitTest(_ point: NSPoint) -> NSView? {
    guard !speaker.isHidden, speaker.frame.contains(convert(point, from: superview)) else {
      return nil
    }
    return speaker
  }
  override func draw(_ dirtyRect: NSRect) {
    body.draw(
      with: bounds.insetBy(dx: 0, dy: 2), options: [.usesLineFragmentOrigin, .usesFontLeading])
  }
}
