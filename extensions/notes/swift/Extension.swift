import AppKit
import Launcher

package typealias Feature = NotesBook
@MainActor package final class NotesBook: NativeExtension {
  private let draft: Document<String>
  private var selection: NSRange?
  private var offset = NSPoint.zero
  fileprivate var previewOffset: NSPoint?

  @concurrent nonisolated package init(directory: URL) async throws {
    draft = try Document(text: directory.appendingPathComponent("note.md"))
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    panel.watch(draft) { [weak self, weak panel] in
      guard let self else { return }
      selection = nil
      offset = .zero
      previewOffset = nil
      (panel?.activePage as? NotesPage)?.reload()
    }
  }
  package var tool: Tool {
    Tool(
      id: "notes", order: 105, name: localized("记事本", "Notes"),
      description: localized("随手记，自动保存", "Quick notes, auto-saved"), icon: "sticky-note-line",
      aliases: ["note", "notes", "memo", "pad", "记事本", "笔记", "备忘", "暂存"],
      screens: [.settings()],
      shortcut: Shortcut("notes", "Alt+N"),
      page: { [self] panel, _ in NotesPage(panel: panel, book: self) })
  }
  func restore(_ editor: NSTextView) {
    editor.string = draft.value
    editor.setSelectedRange(selection ?? NSRange(location: editor.string.utf16.count, length: 0))
    editor.enclosingScrollView?.contentView.scroll(to: offset)
  }
  func remember(_ editor: NSTextView) {
    selection = editor.selectedRange()
    offset = editor.enclosingScrollView?.contentView.bounds.origin ?? .zero
  }
  func change(_ editor: NSTextView) {
    remember(editor)
    draft.value = editor.string
  }

  func flush() { draft.save() }
}

@MainActor package final class NotesPage: NSObject, Page, NSTextViewDelegate {
  private unowned let panel: Panel
  private let book: NotesBook
  private let box = Surface(
    NSRect(
      x: Style.inset, y: Style.inset, width: Style.contentWidth,
      height: Style.height - Style.chrome - Style.inset), radius: Style.panelRadius,
    fill: Style.fill.withAlphaComponent(0.48),
    edge: Style.surfaceEdge)
  private let text = Editor(usingTextLayoutManager: true)
  private let placeholder = TextHint(localized("随手记点什么…", "Jot something down…"))
  private let preview = MarkdownView(usingTextLayoutManager: false)
  private let editScroll = NSScrollView(), previewScroll = NSScrollView()
  private let eye = Button("eye-line", hint: localized("预览 Markdown", "Preview Markdown"))
  private lazy var gear = panel.settingsButton()
  private var showingPreview = false
  private var settings: SettingsView?
  package let body = NSView()
  package lazy var accessory = NSView.toolbar(eye, gear)
  package var editor: NSView? { showingPreview ? preview : text }
  package var summary: String {
    String(text.string.prefix(500)).components(separatedBy: .newlines).map {
      $0.trimmingCharacters(in: .whitespaces)
    }.first { !$0.isEmpty } ?? ""
  }
  init(panel: Panel, book: NotesBook) {
    self.panel = panel
    self.book = book
    super.init()
    body.addSubview(box)
    // 提示置于透明滚动区背后，不参与命中测试或 TextKit 的局部重绘。
    box.place(placeholder, 11, box.bounds.maxY - 35, 260, 20)
    for (view, scroll) in [(text as NSTextView, editScroll), (preview, previewScroll)] {
      scroll.frame = box.bounds.insetBy(dx: 1, dy: 1)
      scroll.drawsBackground = false
      scroll.hasVerticalScroller = false
      scroll.automaticallyAdjustsContentInsets = false
      view.frame = scroll.bounds
      view.autoresizingMask = .width
      view.isVerticallyResizable = true
      view.isHorizontallyResizable = false
      view.maxSize = NSSize(
        width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
      view.textContainer?.widthTracksTextView = true
      view.textContainer?.lineFragmentPadding = 0
      view.textContainerInset = NSSize(width: 12, height: 9)
      view.drawsBackground = false
      view.insertionPointColor = Style.accent
      view.selectedTextAttributes = [.backgroundColor: Style.accent.withAlphaComponent(0.24)]
      view.isAutomaticQuoteSubstitutionEnabled = false
      view.isAutomaticDashSubstitutionEnabled = false
      view.isAutomaticTextReplacementEnabled = false
      view.isAutomaticSpellingCorrectionEnabled = false
      view.isContinuousSpellCheckingEnabled = false
      view.font = Style.font(14, .medium)
      view.textColor = Style.primary
      scroll.documentView = view
      box.addSubview(scroll)
    }
    preview.copyCode = { [weak panel] code in panel?.copy(code) ?? false }
    preview.isEditable = false
    previewScroll.isHidden = true
    preview.delegate = self
    text.attachMotion(to: editScroll)
    text.markedTextAttributes = [
      .underlineStyle: NSUnderlineStyle.single.union(.patternDot).rawValue,
      .underlineColor: Style.accent.withAlphaComponent(0.55),
    ]
    text.isRichText = false
    text.allowsUndo = true
    let line = NSMutableParagraphStyle()
    line.minimumLineHeight = 24
    line.maximumLineHeight = 24
    text.defaultParagraphStyle = line
    text.typingAttributes = [
      .font: Style.font(14, .medium), .paragraphStyle: line, .foregroundColor: Style.primary,
    ]
    book.restore(text)
    placeholder.follow(text)
    text.delegate = self
    if let offset = book.previewOffset { setPreview(true, offset: offset) }
    eye.click = { [weak self] in self?.togglePreview() }
  }
  package func textViewDidChangeSelection(_ notification: Notification) { text.updateCaret() }
  package func textDidChange(_ notification: Notification) {
    preview.clear()
    if !text.hasMarkedText() { book.change(text) }
  }

  fileprivate func reload() {
    text.stopMotion()
    book.restore(text)
    text.undoManager?.removeAllActions()
    placeholder.follow(text, hidden: showingPreview)
    if showingPreview { preview.display(text.string) }
  }
  package func textView(_ textView: NSTextView, clickedOnLink link: Any, at charIndex: Int) -> Bool
  {
    guard let url = link as? URL else { return true }
    if ["http", "https", "mailto"].contains(url.scheme?.lowercased() ?? "") {
      NSWorkspace.shared.open(url)
    }
    return true
  }

  package func togglePreview() {
    setPreview(!showingPreview)
    panel.focus()
  }
  private func setPreview(_ enabled: Bool, offset: NSPoint = .zero) {
    showingPreview = enabled
    editScroll.isHidden = showingPreview
    placeholder.follow(text, hidden: showingPreview)
    previewScroll.isHidden = !showingPreview
    eye.symbol = showingPreview ? "eye-fill" : "eye-line"
    eye.color = showingPreview ? Style.accent : Style.secondary
    eye.toolTip =
      showingPreview
      ? localized("返回编辑", "Back to Editing") : localized("预览 Markdown", "Preview Markdown")
    if showingPreview {
      text.stopMotion()
      preview.display(text.string, offset: offset)
    } else {
      preview.clear(keepingLayout: true)
    }
  }
  package func configure(_ screen: String?) {
    let enabled = screen == Screen.settingsID
    box.isHidden = enabled
    settings?.removeFromSuperview()
    settings = nil
    if enabled {
      let view = SettingsView()
      view.update(panel: panel, id: "notes", clearName: localized("清空内容", "Clear Content")) {
        [weak self] in
        self?.panel.dialog(
          localized("清空记事本", "Clear Notes"), localized("确定要清空全部内容吗？", "Clear all content?")
        ) {
          [weak self] _ in
          guard let self else { return }
          text.string = ""
          text.undoManager?.removeAllActions()
          book.change(text)
          book.flush()
          if showingPreview { preview.display("") } else { preview.clear() }
        }
      }
      body.addSubview(view)
      settings = view
    }
  }
  package func key(_ event: NSEvent) -> Bool { settings?.key(event) ?? false }
  private var suspended = false
  package func input(_ query: String) {
    settings?.filter(query)
    if suspended {
      suspended = false
      if showingPreview {
        preview.display(text.string, offset: book.previewOffset ?? .zero)
      } else {
        // 同一面板重新显示时，AppKit 可能沿用上一次的第一响应者。
        DispatchQueue.main.async { [weak text] in text?.updateCaret() }
      }
    }
  }
  package func deactivate() {
    guard !suspended else { return }
    text.stopMotion()
    book.remember(text)
    book.previewOffset = showingPreview ? previewScroll.contentView.bounds.origin : nil
    preview.clear()
    suspended = true
    book.flush()
  }
}
