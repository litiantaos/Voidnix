import AppKit
import Bindings

package final class Panel: NSPanel, NSTextFieldDelegate {
  private let shell = Shell(frame: NSRect(origin: .zero, size: Style.size))
  let chrome = Chrome(frame: NSRect(x: 0, y: 0, width: Style.width, height: Style.chrome))
  let results = Results(frame: NSRect(origin: .zero, size: Style.size))
  private(set) var tool: Tool?
  // 主界面的结果有上限。进入扩展后借用同一数组，返回时保持原有顺序和滚动位置。
  private var home: (query: String, rows: [Result]?, index: Int, offset: CGFloat, mode: ListMode?)?
  private var provider: Provider
  private var catalog: Catalog
  private var ticket: Ticket?
  private var submitted = false, interactive = false
  private let queue = DispatchQueue(label: "voidnix.query", qos: .userInteractive)
  private var pages = PageHost()
  private var page: (any Page)?
  private var checkDocument = [String: () -> Void]()
  package private(set) var generation = 0
  private weak var settingsControl: Button?
  private var subview: Screen? {
    didSet { settingsControl?.symbol = Screen.settingsIcon(selected: isSettings) }
  }
  private var returnTo: Tool?
  // 仅从扩展内部进入子视图时才有上一级现场。外部直达和最近屏的 Esc 回主界面。
  private var parentFilter: String?
  private var placement = Placement()
  package var currentScreen: String? { subview?.id }
  package var isSettings: Bool { currentScreen == Screen.settingsID }
  private let onShow: ((Panel) -> Void)?
  package var onDismiss: (() -> Void)?
  private enum ListMode: Equatable {
    case home, tools, web
    case active(String)
  }
  private var lastMode: ListMode?
  package var trailingAction: Button? {
    get { chrome.trailing }
    set {
      chrome.trailing = newValue
      if tool == nil { chrome.configure(nil) } else { refreshAccessory() }
    }
  }
  package var menuChanged: (() -> Void)?
  package var recentText: (() -> String?)?
  package let keys = Shortcuts()
  var overlay: Overlay?
  package var modal: Bool { overlay != nil }
  override package func accessibilityChildren() -> [Any]? {
    guard let overlay else { return super.accessibilityChildren() }
    return NSAccessibility.unignoredChildrenForOnlyChild(from: overlay)
  }
  package private(set) var targetPID: pid_t = 0
  package var currentTool: String? { tool?.id }
  package var query: String { input.stringValue }
  package var selectedTitle: String? { results.selected?.title }
  package var selection: Int { results.index }
  package var offset: CGFloat { results.offset }
  package var titles: [String] { results.entries.map(\.title) }
  #if VERIFY
    package private(set) var listMilliseconds = 0.0
    package var mountedRows: [Int] { results.mountedRows }
    package var allocatedRows: Int { results.allocatedRows }
  #endif
  package var ready: Bool { ticket == nil || interactive }
  package var editing: Bool { input.currentEditor() != nil }
  package var activePage: (any Page)? { page }
  package var searchField: NSTextField { input }
  let notices = Notices()
  private var outside: Any?
  #if VERIFY
    package var watchesOutside: Bool { outside != nil }
  #endif
  private var presented = false
  var choosing = false
  private var systemInteractions = 0
  private var retainingFocus: Bool { choosing || systemInteractions > 0 }
  /// 系统授权会暂时取走键盘焦点。仅最后一次返回且用户仍在面板内时恢复。
  package func systemInteraction(_ run: @MainActor () async throws -> Void) async rethrows {
    systemInteractions += 1
    defer {
      systemInteractions -= 1
      if systemInteractions == 0 && presented && !isKeyWindow { makeKey() }
    }
    try await run()
  }
  private var input: NSTextField { chrome.input }
  override package var canBecomeKey: Bool { true }
  override package var canBecomeMain: Bool { false }

  package init(tools: [Tool], onShow: ((Panel) -> Void)? = nil, provider: @escaping Provider) {
    self.onShow = onShow
    self.provider = provider
    catalog = Catalog(tools: tools)
    super.init(
      contentRect: shell.bounds, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
      defer: false)
    title = "Voidnix Native"
    level = .floating
    collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
    isReleasedWhenClosed = false
    hidesOnDeactivate = false
    isOpaque = false
    // 面板使用 sRGB，避免宽色域屏上为滚动文字分配半精度浮点缓冲。
    colorSpace = .sRGB
    backgroundColor = .clear
    hasShadow = true
    animationBehavior = .none
    acceptsMouseMovedEvents = true
    contentView = shell
    results.autoresizingMask = [.width, .height]
    chrome.autoresizingMask = [.width, .maxYMargin]
    shell.addSubview(results)
    shell.addSubview(chrome)
    input.delegate = self
    initialFirstResponder = input
    results.execute = { [weak self] in self?.execute() }
    results.context = { [weak self] in self?.showActions() }
    chrome.onBack = { [weak self] in self?.showScreen(nil) }
    chrome.onClose = { [weak self] in
      guard let self else { return }
      if input.stringValue.isEmpty { exitTool(back: false) } else { replaceQuery("") }
    }
    refresh()
  }

  package func present(_ destination: String? = nil, fill: Bool = false) {
    if !presented { targetPID = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0 }
    if let destination, tool?.id != destination { closeOverlay() }
    if let target = catalog[destination] {
      if tool?.id != destination {
        unmount()
        returnTo = nil
        home = nil
        enter(target)
      } else if overlay == nil {
        checkDocument[target.id]?()
        refresh(keep: true)
      }
    } else if overlay == nil {
      let atHome = tool == nil
      if !atHome {
        unmount()
        returnTo = nil
        home = nil
        chrome.configure(nil)
        writeQuery("")
      }
      if fill, let recent = recentText?() { replaceQuery(recent) } else { refresh(keep: atHome) }
    }
    onShow?(self)
    if let screen = NSScreen.atPointer {
      let area = screen.visibleFrame
      // 以可见区域为基准，给面板留出向下展开的空间。
      placement = Placement()
      var base = NSRect(
        x: area.midX - min(area.width, Style.width) / 2,
        y: area.maxY - area.height * 0.18 - Style.height,
        width: min(area.width, Style.width), height: Style.height)
      #if VERIFY
        base = ReplaySurface.position(base)
      #endif
      setFrame(
        placement.target(base, area: area, mode: heightMode, content: page?.preferredHeight),
        display: false)
    }
    presented = true
    #if VERIFY
      if ReplaySurface.enabled {
        ReplaySurface.show(self)
        focus(select: true)
        shell.animateFog(true)
        return
      }
      if NSApp.activationPolicy() == .prohibited {
        focus(select: true)
        return
      }
    #endif
    orderFrontRegardless()
    makeKey()
    focus(select: true)
    shell.animateFog(true)
    if outside == nil {
      outside = NSEvent.addGlobalMonitorForEvents(matching: [
        .leftMouseDown, .rightMouseDown, .otherMouseDown,
      ]) { [weak self] _ in
        guard let self, !self.retainingFocus else { return }
        self.dismiss()
      }
    }
  }

  package func dismiss() {
    if recordingShortcut { makeFirstResponder(nil) }
    guard presented else { return }
    presented = false
    if let outside {
      NSEvent.removeMonitor(outside)
      self.outside = nil
    }
    if overlay?.cancel == nil { closeOverlay() }
    page?.deactivate()
    cancelQuery()
    onDismiss?()
    shell.animateFog(false)
    orderOut(nil)
    if pages.superview != nil { Icons.releaseBitmaps() }
    releasePageHost()
  }

  override package func resignKey() {
    super.resignKey()
    if !retainingFocus { dismiss() }
  }

  package func controlTextDidBeginEditing(_ obj: Notification) {
    guard let editor = input.currentEditor() as? NSTextView else { return }
    editor.insertionPointColor = Style.accent
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticTextReplacementEnabled = false
    editor.isAutomaticSpellingCorrectionEnabled = false
  }
  package func controlTextDidChange(_ obj: Notification) {
    guard !composing else { return }
    refresh()
  }
  package var composing: Bool { (firstResponder as? NSTextView)?.hasMarkedText() ?? false }

  package func replaceQuery(_ value: String) {
    writeQuery(value)
    refresh()
  }
  private func writeQuery(_ value: String) {
    input.stringValue = value
    if let editor = input.currentEditor() {
      editor.string = value
      editor.selectedRange = NSRange(location: value.utf16.count, length: 0)
    }
  }

  private func cancelQuery() {
    generation &+= 1
    ticket?.cancel()
    submitted = false
    interactive = false
    ticket = nil
  }
  /// 切换语言时替换轻量的查询入口，数据库和索引仍由原服务持有。
  package func updateTools(_ tools: [Tool], provider: @escaping Provider) {
    self.provider = provider
    var next = Catalog(tools: tools)
    for row in catalog.recent.reversed() {
      guard case .enter(let previous, let query, let screen, let filter) = row.action,
        let tool = next[previous.id]
      else { continue }
      next.remember(
        tool, query: query, screen: tool.screens.first { $0.id == screen },
        filter: filter, summary: row.detail)
    }
    catalog = next
    home?.rows = nil
    tool = catalog[tool?.id]
    returnTo = catalog[returnTo?.id]
    subview = tool?.screens.first { $0.id == subview?.id }
    if tool == nil { chrome.configure(nil) } else { refreshAccessory() }
    reload()
  }
  package func reload() {
    guard overlay == nil else { return }
    refresh(keep: true)
  }
  // 队列串行，已过期的请求在 Rust 入口或遍历索引时退出。只提交当前代次。
  private func refresh(keep: Bool = false) {
    if hasActions { closeOverlay() }
    cancelQuery()
    let text = query
    let mode: ListMode =
      tool.map { .active($0.id) }
      ?? (text.hasPrefix("//") ? .web : text.hasPrefix("/") ? .tools : .home)
    let same = lastMode == mode
    lastMode = mode
    if let page {
      page.input(text)
      return
    }
    if mode == .web {
      results.update([Catalog.web(text)])
      return
    }
    let current = generation
    // 逐字过滤保留行号。刷新和返回时优先还原用户选中的原条目。
    let retain =
      same
      && (keep || mode != .home || !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
    let previous =
      retain ? (keep ? results.selected?.identity : nil, results.index, results.offset) : nil
    let token = Ticket()
    ticket = token
    let run = tool?.search ?? provider
    let english = Language.english
    queue.async { [weak self] in
      do {
        let batch = try run(text, token, english)
        DispatchQueue.main.async { [weak self] in
          guard let self, generation == current else { return }
          guard let pending = batch.pending else {
            ticket = nil
            display(batch.hits, input: text, previous: previous)
            return
          }
          let rows = batch.hits
          let revision = results.navigation
          if !rows.isEmpty {
            display(rows, input: text, previous: previous)
          } else {
            results.update([], tool: tool, loading: true)
          }
          Task { [weak self] in
            let additional = await pending.complete(ticket: token)
            guard let self, self.generation == current else { return }
            self.ticket = nil
            guard !self.hasActions else { return }
            if self.overlay != nil { self.submitted = false }
            if additional.isEmpty && !rows.isEmpty && !self.submitted { return }
            // 晚到的答案不得把用户已选中或正在操作的项目换成另一项。
            if revision != self.results.navigation { self.submitted = false }
            let keep =
              revision == self.results.navigation
              ? previous
              : (self.results.selected?.identity, self.results.index, self.results.offset)
            self.display(Catalog.merge(rows, additional), input: text, previous: keep)
          }
        }
      } catch {
        DispatchQueue.main.async { [weak self] in
          guard let self, generation == current else { return }
          ticket = nil
          submitted = false
          results.update([])
          message(localized("搜索失败", "Search failed"))
        }
      }
    }
  }
  private func display(_ rows: [Hit], input: String, previous: (String?, Int, CGFloat)?) {
    #if VERIFY
      let begin = DispatchTime.now().uptimeNanoseconds
    #endif
    let items = catalog.display(rows, input: input, tool: tool)
    let i =
      previous.flatMap { saved in items.firstIndex { $0.identity == saved.0 } ?? saved.1 } ?? 0
    if items.indices.contains(i) {
      results.update(
        items, tool: tool, index: i, offset: previous?.2 ?? 0, reveal: previous?.0 == nil)
    } else {
      results.update(items, tool: tool)
    }
    #if VERIFY
      listMilliseconds = Double(DispatchTime.now().uptimeNanoseconds - begin) / 1_000_000
    #endif
    interactive = true
    if submitted && ticket == nil {
      submitted = false
      if overlay == nil && !composing && results.selected?.danger != true { execute() }
    }
  }
  package func focus(select: Bool = false) {
    if let overlay {
      overlay.focus()
      return
    }
    if input.isHidden {
      makeFirstResponder(page?.editor)
    } else {
      if input.currentEditor() == nil { makeFirstResponder(input) }
      if select { input.currentEditor()?.selectAll(nil) }
    }
  }

  // 右侧控件按挂载顺序循环。子屏内已经开始编辑的表单沿用自己的 Tab 规则。
  private func cycleAccessory(reverse: Bool) -> Bool {
    guard let root = chrome.accessory, !root.frame.isEmpty, let tool else { return false }
    let source: NSResponder?
    if let overlay {
      guard let trigger = overlay.trigger, trigger.isDescendant(of: root) else { return false }
      source = trigger
    } else if let editor = firstResponder as? NSTextView {
      if editor === input.currentEditor() {
        source = input
      } else if subview != nil {
        return false
      } else {
        source = editor
      }
    } else {
      source = firstResponder
    }
    var ring: [NSView] = []
    if tool.searchField != nil && !input.isHidden { ring.append(input) }
    for case let button as Button in (root is Button ? [root] : root.subviews)
    where button.enabled && !button.isHiddenOrHasHiddenAncestor {
      ring.append(button)
    }
    guard !ring.isEmpty else { return false }
    let i = ring.firstIndex { $0 === source } ?? (reverse ? 0 : -1)
    let next = (i + (reverse ? ring.count - 1 : 1)) % ring.count
    if overlay != nil { closeOverlay() }
    return makeFirstResponder(ring[next])
  }

  override package func sendEvent(_ event: NSEvent) {
    let mouse = event.type == .leftMouseDown || event.type == .rightMouseDown
    if let field = firstResponder as? ShortcutField {
      if event.type == .keyDown {
        field.record(event)
        return
      }
      if mouse && !field.bounds.contains(field.convert(event.locationInWindow, from: nil)) {
        focus()
      }
    }
    if event.type == .keyDown && event.keyCode == 49 && event.modifierFlags.contains(.shift)
      && !event.modifierFlags.intersection([.command, .control]).isEmpty
    {
      dismiss()
      return
    }
    if event.type == .keyDown && !composing {
      if event.keyCode == 48 && cycleAccessory(reverse: event.modifierFlags.contains(.shift)) {
        return
      }
      if let button = firstResponder as? Button,
        event.isReturn || event.keyCode == 49
          || (event.keyCode == 125 && button.isSelect)
      {
        _ = button.accessibilityPerformPress()
        return
      }
    }
    if let overlay {
      if mouse && overlay.outside(event) {
        closeOverlay()
        return
      }
      if event.type == .keyDown && !composing && overlay.handle(event) { return }
      super.sendEvent(event)
      return
    }
    if event.type == .keyDown && !composing {
      if let page, page.key(event) { return }
      if event.keyCode == 53 {
        if subview != nil {
          if parentFilter == nil { exitTool(back: false) } else { showScreen(nil) }
        } else if tool != nil {
          exitTool()
        } else {
          dismiss()
        }
        return
      }
      if page != nil {
        super.sendEvent(event)
        return
      }
      switch event.keyCode {
      case 125, 126:
        submitted = false
        results.move(event.keyCode == 125 ? 1 : -1)
        return
      case 36, 76:
        if event.modifierFlags.contains(.command) {
          showActions()
        } else {
          execute()
        }
        return
      default: break
      }
    }
    super.sendEvent(event)
  }

  override package func performKeyEquivalent(with event: NSEvent) -> Bool {
    if let field = firstResponder as? ShortcutField, event.type == .keyDown {
      field.record(event)
      return true
    }
    if event.modifierFlags.intersection([.command, .option, .control]) == .command,
      let editor = firstResponder as? NSTextView
    {
      switch event.charactersIgnoringModifiers?.lowercased() {
      case "a":
        if overlay == nil, !composing, page?.key(event) == true { return true }
        editor.selectAll(nil)
      case "c": editor.copy(nil)
      case "v":
        if overlay == nil, !composing, page?.key(event) == true { return true }
        editor.pasteAsPlainText(nil)
      case "x": editor.cut(nil)
      case "z":
        if event.modifierFlags.contains(.shift) {
          editor.undoManager?.redo()
        } else {
          editor.undoManager?.undo()
        }
      case "q": NSApp.terminate(nil)
      default: return super.performKeyEquivalent(with: event)
      }
      return true
    }
    return super.performKeyEquivalent(with: event)
  }

  private func execute() {
    guard ready else {
      submitted = true
      return
    }
    guard let entry = results.selected else { return }
    submitted = false
    switch entry.action {
    case .tools: replaceQuery("/")
    case .enter(let target, let text, let screen, let filter):
      enter(target, from: entry, query: text)
      if let screen { showScreen(screen, filter: filter, direct: true) }
    case .web(let url):
      guard let url, ["http", "https"].contains(url.scheme) else { return }
      if NSWorkspace.shared.open(url) {
        replaceQuery("")
        dismiss()
      } else {
        message(localized("无法打开链接", "Cannot open link"))
      }
    case .choose(let hit):
      if hit.kind == .retry {
        reload()
        return
      }
      guard hit.kind != .problem else { return }
      if let action = catalog[hit.owner]?.action {
        action(self, hit)
      } else if hit.kind == .instant || hit.kind == .answer {
        copyAnswer(hit.value.isEmpty ? hit.title : hit.value)
      }
    }
  }

  private func enter(
    _ target: Tool, from row: Result? = nil, query text: String = "", resume: Bool = false
  ) {
    if row != nil {
      home = (query, results.entries, results.index, results.offset, lastMode)
    }
    tool = target
    // 最近屏仅恢复扩展自己保存的状态，不持有窗口、控件和图层。
    page = target.factory?(self, resume || row?.group == .recent)
    checkDocument[target.id]?()
    results.isHidden = page != nil
    if let page {
      let view = page.body
      view.frame = shell.bounds
      view.autoresizingMask = [.width, .height]
      pages.attach(to: shell, below: chrome)
      pages.documentView = view
      chrome.accessory = page.accessory
    }
    chrome.configure(target)
    resizeForContent()
    replaceQuery(text)
    focus()
  }
  private var heightMode: WindowHeight { subview?.height ?? tool?.height ?? .standard }

  package func resizeForContent() {
    guard let area = (screen ?? NSScreen.main)?.visibleFrame else { return }
    let target = placement.target(
      frame, area: area, mode: heightMode, content: page?.preferredHeight)
    guard target != frame else { return }
    if isVisible && presented && Style.motion {
      NSAnimationContext.runAnimationGroup { context in
        context.duration = 0.26
        context.timingFunction = Style.easeOut
        animator().setFrame(target, display: true)
      }
    } else {
      setFrame(target, display: false)
    }
  }

  package func refreshAccessory() {
    guard let tool else { return }
    chrome.accessory = page?.accessory
    chrome.configure(tool, screen: subview)
  }
  package func settings(_ enabled: Bool) { showScreen(enabled ? Screen.settingsID : nil) }

  // 入口可以独立显示，也可以在工具自己排列的按钮组中。选中状态跟随实际导航。
  package func settingsButton(hint: String = Screen.settingsTitle) -> Button {
    let button = Button(Screen.settingsIcon(selected: isSettings), hint: hint) { [weak self] in
      guard let self else { return }
      settings(!isSettings)
    }
    settingsControl = button
    return button
  }

  package func showScreen(_ id: String?, filter: String = "", direct: Bool = false) {
    guard let page, let tool else { return }
    if currentScreen == id {
      if direct && id != nil { parentFilter = nil }
      return
    }
    let next = tool.screens.first { $0.id == id }
    guard id == nil || next != nil else { return }
    let previous = parentFilter ?? ""
    if direct || next == nil {
      parentFilter = nil
    } else if parentFilter == nil {
      parentFilter = subview == nil ? query : ""
    }
    subview = next
    checkDocument[tool.id]?()
    page.configure(id)
    chrome.accessory = page.accessory
    chrome.configure(tool, screen: next)
    resizeForContent()
    replaceQuery(next == nil ? previous : filter)
    focus()
  }

  package func hasTool(_ id: String) -> Bool { catalog[id] != nil }
  package func fileTypes(for id: String) -> FileTypes { catalog[id]?.fileTypes ?? .none }

  /// 先交付，再显示。外部窗口接手时不激活主窗，失败时原页面不动。
  @discardableResult package func open(
    _ id: String, screen: String? = nil, input: Transfer? = nil,
    remember: Bool = true
  ) -> Bool {
    guard overlay == nil, let target = catalog[id] else {
      return false
    }
    if let input {
      switch target.receive?(self, screen, input) ?? .reject {
      case .reject: return false
      case .external: return true
      case .show: break
      }
    }
    guard screen == nil || target.screens.contains(where: { $0.id == screen }) else { return false }
    if tool?.id != id || input != nil {
      if tool?.id != id { returnTo = remember ? tool : nil }
      unmount()
      enter(target)
    } else if screen == currentScreen {
      checkDocument[id]?()
    }
    showScreen(screen, direct: true)
    return true
  }

  private func unmount() {
    if recordingShortcut { makeFirstResponder(nil) }
    guard let tool else { return }
    cancelQuery()
    catalog.remember(
      tool, query: subview == nil ? query : (parentFilter ?? ""),
      screen: subview, filter: query, summary: page?.summary ?? "")
    page?.deactivate()
    pages.documentView = nil
    page = nil
    subview = nil
    parentFilter = nil
    self.tool = nil
    results.isHidden = false
    chrome.accessory = nil
    if !presented { releasePageHost() }
  }
  private func releasePageHost() {
    guard page == nil, pages.superview != nil else { return }
    pages.removeFromSuperview()
    pages = PageHost()
  }

  private func exitTool(back: Bool = true) {
    guard tool != nil else { return }
    let previous = home
    unmount()
    let source = returnTo
    returnTo = nil
    if back, let source {
      enter(source, resume: true)
      return
    }
    self.home = nil
    chrome.configure(nil)
    resizeForContent()
    if let previous, let rows = previous.rows {
      lastMode = previous.mode
      writeQuery(previous.query)
      results.update(rows, index: previous.index, offset: previous.offset)
    } else {
      replaceQuery(previous?.query ?? "")
    }
    focus(select: true)
  }
  @discardableResult package func copy(_ value: String, notice: String? = nil) -> Bool {
    let version = pasteboard.changeCount
    guard pasteboard.writeItem(NSPasteboardItem(text: value), replacing: version) else {
      message(localized("复制失败", "Copy failed"), error: true)
      return false
    }
    if let notice { message(notice) }
    return true
  }
  @discardableResult package func copyAnswer(_ value: String) -> Bool {
    guard copy(value, notice: localized("已复制", "Copied")) else { return false }
    dismiss()
    return true
  }
  package var pasteboard = NSPasteboard.general
}

extension Panel {
  /// 仅当前工具响应自己的写入失败。后台修改仍由退出前的保存检查兜底。
  package func watch<Value>(_ document: Document<Value>, reloaded: (() -> Void)? = nil) {
    checkDocument[document.owner] = { [weak self, weak document] in
      guard let self, let page else { return }
      document?.refresh { [weak self, weak page] in
        guard let self, let page else { return false }
        return self.page === page && presented && !modal && !recordingShortcut
      }
    }
    document.reloaded = reloaded
    document.canReload = { [weak self] in self?.composing != true }
    document.failure = { [weak self, weak document] reason in
      guard let self, let document else { return }
      if let conflict = document.conflict {
        resolve(conflict)
      } else {
        message(reason, error: true)
      }
    }
  }

  package func resolve(_ conflict: DocumentConflict) {
    guard currentTool == conflict.owner, presented, !modal, !retainingFocus,
      !recordingShortcut, !composing, attachedSheet == nil
    else { return message(conflict.title, error: true) }
    let choose: (DocumentConflict.Choice) -> Void = { [weak self] choice in
      Task { [weak self] in
        do { try await conflict.resolve(choice) } catch let newer as DocumentConflict {
          self?.resolve(newer)
        } catch { self?.message(error.localizedDescription, error: true) }
      }
    }
    let write = Button.action(conflict.overwriteTitle, danger: true) { [weak self] in
      self?.closeOverlay()
      choose(.overwrite)
    }
    dialog(
      conflict.title, conflict.detail, size: .medium, confirmTitle: conflict.reloadTitle,
      leading: write
    ) { _ in choose(.reload) }
  }
}
