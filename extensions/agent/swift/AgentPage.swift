import AppKit
import Bindings
import Launcher

@MainActor final class AgentPage: NSObject, Page, NSTextViewDelegate {
  private unowned let panel: Panel
  private let session: Conversation
  private let root = Canvas()
  private let main = Canvas()
  private let transcript = Transcript()
  #if VERIFY
    var offset: CGFloat? { transcript.savedOffset }
  #endif
  private let settings = SettingsView()
  private let composer = Composer(usingTextLayoutManager: false)
  private let placeholder = TextHint(localized("聊点什么…", "Chat about anything…"), weight: .regular)
  private let field = Footer()
  private let inputScroll = NSScrollView()
  private let stop = FloatingAction(
    "stop-mini-fill", hint: localized("停止（Ctrl+C）", "Stop (Ctrl+C)"), width: 48)
  private let bottom = FloatingAction(
    "arrow-down-s-line", hint: localized("滚到底部", "Scroll to bottom"), width: 30)
  private lazy var gear = panel.settingsButton()
  private let history = Button("chat-history-line", hint: localized("历史消息", "History"))
  private let add = Button("add-line", hint: localized("新会话", "New chat"))
  private let slash = Slash()
  private var bar = NSView()
  private var toolbarKey = ""
  private var mode = ""
  private static let line: CGFloat = 23
  private static let singleLine = line + 2 * (Style.inset - 1)
  private var draftHeight = singleLine
  private var scrollButton = false
  private var isConfig = false
  private var users: [(Int, String)] {
    session.messages.enumerated().compactMap { $1.user ? ($0, $1.text) : nil }
  }
  var body: NSView { root }
  var editor: NSView? { !isConfig && mode == "chat" ? composer : nil }
  private func label(_ text: String, _ ordinal: Int) -> String {
    let line = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    if line.isEmpty { return "#\(ordinal)" }
    guard line.utf16.count > 60 else { return line }
    var end = line.utf16.index(line.startIndex, offsetBy: 60)
    while !line.indices.contains(end) { end = line.utf16.index(before: end) }
    return String(line[..<end]) + "…"
  }
  var summary: String { users.last.map { label($0.1, 1) } ?? "" }
  var accessory: NSView { bar }

  init(panel: Panel, session: Conversation) {
    self.panel = panel
    self.session = session
    super.init()
    root.frame.size = panel.frame.size
    root.cover(main)
    root.cover(settings)
    settings.isHidden = true
    inputScroll.drawsBackground = false
    inputScroll.automaticallyAdjustsContentInsets = false
    composer.isRichText = false
    composer.isAutomaticQuoteSubstitutionEnabled = false
    composer.isAutomaticDashSubstitutionEnabled = false
    composer.isAutomaticTextReplacementEnabled = false
    composer.isAutomaticSpellingCorrectionEnabled = false
    composer.isContinuousSpellCheckingEnabled = false
    composer.allowsUndo = true
    composer.textColor = Style.primary
    composer.insertionPointColor = Style.accent
    composer.drawsBackground = false
    let font = Style.font(14)
    composer.font = font
    // 让光标和字形共用自然行高。额外间距只加在两行之间。
    let height = composer.layoutManager!.defaultLineHeight(for: font)
    composer.textContainerInset = NSSize(
      width: Style.inset, height: (Self.singleLine - height) / 2 - 1)
    composer.textContainer?.lineFragmentPadding = 0
    composer.textContainer?.widthTracksTextView = true
    composer.isVerticallyResizable = true
    composer.isHorizontallyResizable = false
    composer.autoresizingMask = .width
    composer.frame = NSRect(x: 0, y: 0, width: Style.contentWidth - 2, height: Self.singleLine - 2)
    let paragraph = NSMutableParagraphStyle()
    paragraph.lineSpacing = max(0, Self.line - height)
    paragraph.lineBreakMode = .byWordWrapping
    composer.defaultParagraphStyle = paragraph
    composer.typingAttributes = [
      .font: font, .foregroundColor: Style.primary, .paragraphStyle: paragraph,
    ]
    composer.setAccessibilityLabel(localized("聊点什么…", "Chat about anything…"))
    composer.string = session.draft
    placeholder.follow(composer)
    composer.setSelectedRange(NSRange(location: composer.string.utf16.count, length: 0))
    composer.delegate = self
    inputScroll.documentView = composer
    composer.focusChanged = { [weak self] focused in
      guard let self else { return }
      field.focused = focused
      if focused && composer.selectedRange().location == composer.string.utf16.count {
        slash.update(composer.string)
        main.needsLayout = true
      }
      if !focused { slash.hide() }
    }
    stop.click = { [weak session] in session?.cancel() }
    bottom.click = { [weak self] in self?.transcript.scrollToEnd(animated: true) }
    history.click = { [weak self] in self?.showHistory() }
    add.click = { [weak self] in
      self?.session.clear()
      self?.panel.focus()
    }
    main.arrange = { [weak self] bounds in self?.arrange(bounds) }
    transcript.changed = { [weak self] visible in
      guard let self, visible != scrollButton else { return }
      scrollButton = visible
      main.needsLayout = true
    }
    slash.select = { [weak self] command, prefix in self?.command(command, prefix) }
    updateDraft()
    session.page = self
    render()
  }

  func configure(_ screen: String?) {
    isConfig = screen == Screen.settingsID
    settings.isHidden = !isConfig
    main.isHidden = isConfig
    if isConfig {
      session.savedOffset = transcript.savedOffset
      transcript.clear()
      slash.hide()
      buildSettings()
    } else {
      render()
    }
  }

  private func providers() {
    if !panel.open("ai-providers") {
      panel.message(modelSourceUnavailable)
    }
  }
  private func buildSettings() {
    let state = session.document.value
    let provider = localized("提供商", "Provider")
    let advanced = localized("高级", "Advanced")
    let prompt = state.systemPrompt.split(whereSeparator: \.isWhitespace).joined(separator: " ")
    settings.update([
      Item(
        localized("快捷键", "Shortcut"), group: localized("通用", "General"),
        control: Button.shortcut(panel, "agent")),
      Item.models(
        session.models, "AI", localized("在「AI 提供商」中配置", "Configure in \"AI Providers\""),
        group: provider
      ) {
        [weak self] in
        self?.providers()
      },
      Item(
        "Tavily",
        state.searchKey.isEmpty
          ? localized("未配置", "Not configured") : localized("已配置", "Configured"),
        group: provider
      ) { [weak self] in
        guard let self else { return }
        panel.form(
          localized("编辑搜索提供商", "Edit Search Provider"),
          fields: [Field("Tavily API Key", state.searchKey, placeholder: "tvly-...", secret: true)]
        ) { [weak self] values in
          self?.session.document.value.searchKey = values[0].trimmingCharacters(
            in: .whitespacesAndNewlines)
          self?.buildSettings()
          return nil
        }
      },
      Item(
        localized("系统提示词", "System Prompt"), prompt.isEmpty ? localized("未设置", "Not set") : prompt,
        group: advanced
      ) { [weak self] in
        self?.editPrompt(state)
      },
      Item(
        localized("命令执行审批", "Command approval"),
        localized("执行命令前先征求你的同意，关闭后直接执行", "Ask before running commands; when off, run directly"),
        group: advanced,
        control: Button.toggle(state.requireApproval) { [weak self] value in
          self?.session.document.value.requireApproval = value
          self?.buildSettings()
        }),
    ])
  }

  private func editPrompt(_ state: Chat) {
    let input = TextArea(
      width: DialogSize.medium.contentWidth,
      placeholder: localized("设定它的角色和做事规则", "Define its role and how it should work"),
      rows: 12)
    input.value = state.systemPrompt
    let h = floor(panel.frame.height * 0.8)
    let body = Canvas(frame: NSRect(x: 0, y: 0, width: DialogSize.medium.width, height: h))
    let layout = DialogLayout(body.bounds)
    let save: () -> Void = { [weak self, weak input] in
      guard let self, let input else { return }
      session.document.value.systemPrompt = input.value.trimmingCharacters(
        in: .whitespacesAndNewlines)
      panel.closeOverlay()
      buildSettings()
    }
    layout.heading(localized("系统提示词", "System Prompt"), in: body)
    input.frame = layout.body
    body.addSubview(input)
    let ok = Button.action(localized("保存", "Save"), primary: true, perform: save)
    let cancel = Button.action(localized("取消", "Cancel")) { [weak panel] in panel?.closeOverlay() }
    let reset = Button.action(localized("重置", "Reset")) { [weak input] in
      input?.value = state.defaultPrompt
    }
    layout.buttons(in: body, confirm: ok, cancel: cancel, leading: reset)
    panel.sheet(
      body, focus: input.editor,
      key: { event in
        guard event.isReturn, event.modifierFlags.contains(.command) else {
          return false
        }
        save()
        return true
      }, submit: save)
  }
  private func buildToolbar(_ selected: ModelChoice?) {
    let hasMessages = !session.messages.isEmpty
    let key = (selected?.title ?? "") + (hasMessages ? "1" : "0")
    guard toolbarKey != key else { return }
    toolbarKey = key
    var buttons = [Button]()
    if session.models != nil && (selected != nil || hasMessages) {
      let button = Button.menuTrigger(
        selected?.label ?? localized("选择模型", "Select model"), maximum: 256)
      button.click = { [weak self, weak button] in self?.showModels(button) }
      buttons.append(button)
    }
    if hasMessages { buttons += [history, add] }
    buttons.append(gear)
    bar = .toolbar(buttons)
    if panel.activePage === self { panel.refreshAccessory() }
  }

  private func showModels(_ button: Button?) {
    guard let choices = session.models?.choices, !choices.isEmpty else {
      providers()
      return
    }
    let selected = session.selectedModel
    panel.menu(choices, from: button, selected: selected, group: \.provider, label: \.label) {
      [weak self] model in
      self?.session.document.value.model = model.id
      self?.buildToolbar(model)
    }
  }
  private func showHistory() {
    let previous = users
    if previous.isEmpty {
      panel.message(localized("暂无历史消息", "No history yet"))
      return
    }
    panel.menu(
      previous.enumerated().map { ordinal, entry in
        let (index, text) = entry
        return Choice(label(text, ordinal + 1)) { [weak self] in
          guard let self else { return }
          panel.settings(false)
          transcript.jump(index)
        }
      }, from: history, selected: previous.count - 1,
      size: NSSize(width: 420, height: min(340, panel.frame.height * 0.6)))
  }

  func render() {
    let selected = session.selectedModel
    buildToolbar(selected)
    guard !isConfig else { return }
    let target = selected == nil && session.messages.isEmpty ? "setup" : "chat"
    if mode != target {
      mode = target
      for child in main.subviews { child.removeFromSuperview() }
      if target == "setup" {
        guard session.models != nil else {
          main.cover(setupState(modelSourceUnavailable, offset: 70))
          return
        }
        let go = Button.action(localized("去配置", "Configure"), primary: true) { [weak self] in
          self?.providers()
        }
        main.cover(
          setupState(
            localized("请先配置 AI 提供商", "Please configure an AI provider first"), offset: 70,
            action: go))
      } else {
        for view in [transcript.scroll, field, inputScroll, placeholder, stop, bottom, slash] {
          main.addSubview(view)
        }
      }
    }
    guard mode == "chat" else { return }
    transcript.update(session.messages, measured: &session.measured)
    if let position = session.savedOffset {
      transcript.restore(position)
      session.savedOffset = nil
    }
    main.needsLayout = true
  }
  private func arrange(_ bounds: NSRect) {
    guard mode == "chat" else { return }
    let margin = Style.inset
    let rect = NSRect(
      x: margin, y: bounds.maxY - draftHeight - margin,
      width: bounds.width - 2 * margin, height: draftHeight)
    transcript.layout(in: bounds, footer: draftHeight + 2 * margin)
    field.frame = rect.insetBy(dx: -margin, dy: -margin)
    inputScroll.frame = rect.insetBy(dx: 1, dy: 1)
    let size = placeholder.captionSize
    placeholder.frame = NSRect(
      x: inputScroll.frame.minX + composer.textContainerInset.width - 2,
      y: rect.midY - size.height / 2,
      width: size.width, height: size.height)
    // 单颗居中，并排时与网页版一样让两个按钮的间隙对准中线。
    let center = bounds.midX
    let halfGap = Style.spacing / 2
    let y = rect.minY - margin - bottom.frame.height
    bottom.place(
      visible: scrollButton,
      x: center - (session.busy ? bottom.frame.width + halfGap : bottom.frame.width / 2), y: y)
    stop.place(
      visible: session.busy,
      x: center + (scrollButton ? halfGap : -stop.frame.width / 2), y: y)
    let edge = session.busy || scrollButton ? y - Style.spacing : rect.minY - margin
    slash.frame = NSRect(
      x: rect.minX, y: edge - slash.height, width: rect.width, height: slash.height)
  }
  func textDidChange(_ notification: Notification) {
    guard !composer.hasMarkedText() else { return }
    if session.draft != composer.string { updateDraft() }
  }
  private func updateDraft() {
    let text = composer.string
    session.draft = text
    if let container = composer.textContainer, let layout = composer.layoutManager {
      layout.ensureLayout(for: container)
      draftHeight = min(
        144,
        max(
          Self.singleLine,
          ceil(max(layout.usedRect(for: container).height, layout.extraLineFragmentUsedRect.maxY))
            + 2 * (composer.textContainerInset.height + 1)))
    }
    slash.update(text)
    main.needsLayout = true
  }
  func textViewDidChangeSelection(_ notification: Notification) {
    let selected = composer.selectedRange()
    if composer.hasMarkedText() || selected.length > 0
      || selected.location != composer.string.utf16.count
    {
      slash.hide()
    }
  }
  func textDidBeginEditing(_ notification: Notification) { field.needsDisplay = true }
  func textDidEndEditing(_ notification: Notification) {
    slash.hide()
    field.needsDisplay = true
  }
  private func command(_ command: AgentCommand, _ draft: String) {
    composer.string = draft
    composer.setSelectedRange(NSRange(location: draft.utf16.count, length: 0))
    updateDraft()
    slash.hide()
    switch command {
    case .newChat:
      session.clear()
      panel.focus()
    case .model: showModels(bar.subviews.first as? Button)
    case .history: showHistory()
    }
  }
  func input(_ query: String) {
    session.page = self
    composer.delegate = self
    if isConfig { settings.filter(query) } else { render() }
  }
  func key(_ event: NSEvent) -> Bool {
    if event.modifierFlags.contains(.control) && event.keyCode == 8 && session.busy {
      session.cancel()
      return true
    }
    if isConfig { return settings.key(event) }
    guard mode == "chat", !composer.hasMarkedText() else { return false }
    if !slash.isHidden && slash.key(event) { return true }
    if event.modifierFlags.contains(.command) && event.keyCode == 9,
      let files = panel.pasteboard.readObjects(
        forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL],
      !files.isEmpty
    {
      let selected = composer.selectedRange()
      let prefix = (composer.string as NSString).substring(to: selected.location)
      let gap = prefix.last?.isWhitespace == false ? " " : ""
      let refs = files.map { "`\($0.path)`" }.joined(separator: " ")
      composer.insertText(gap + refs + " ", replacementRange: selected)
      return true
    }
    guard event.isReturn && !event.modifierFlags.contains(.shift) else {
      return false
    }
    let text = composer.string.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !session.busy, !text.isEmpty else { return true }
    guard session.send(text) else {
      showModels(bar.subviews.first as? Button)
      return true
    }
    composer.string = ""
    composer.undoManager?.removeAllActions()
    updateDraft()
    transcript.scrollToEnd()
    return true
  }
  func deactivate() {
    if session.page === self {
      session.page = nil
      if !isConfig { session.savedOffset = transcript.savedOffset }
    }
    stop.place(visible: false, x: 0, y: 0)
    slash.hide()
    composer.delegate = nil
    transcript.clear()
  }
}

// 拼音组字会先改变文本存储，提交或撤销候选后才收到文本变更通知。
