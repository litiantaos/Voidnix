import AppKit
import Bindings
import Launcher

private final class EditorWindow: NSWindow {
  var command: ((NSEvent) -> Bool)?
  override func sendEvent(_ event: NSEvent) {
    if handleMenuEvent(event) { return }
    if event.type == .keyDown, command?(event) == true { return }
    super.sendEvent(event)
  }
}

@MainActor final class ClipWindow: NSObject, NSWindowDelegate {
  private static let initialFrame = NSRect(x: 0, y: 0, width: 1180, height: 780)
  private let headerHeight: CGFloat = 32
  private let service: VideoService
  private let shell = EditorWindow(
    contentRect: ClipWindow.initialFrame,
    styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
    backing: .buffered, defer: true)
  var window: NSWindow { shell }
  private let root = Canvas(frame: ClipWindow.initialFrame)
  let player = ClipPlayer(frame: .zero)
  lazy var track = ClipTrack(self)
  lazy var rows = ClipRows(self)
  private lazy var scroll = NSScrollView.plain(rows)
  private let panel = Canvas()
  private let media = Canvas()
  private let footer = Canvas()
  private let clock = NSTextField.caption("", size: 12, weight: .medium)
  private let duration = NSTextField.caption("", size: 12, color: Style.muted)
  private let start = ClipMark("I")
  private let end = ClipMark("O")
  private let timeline = Surface(
    .zero, radius: Style.cardRadius, fill: Style.fill, edge: Style.divider)
  private let tabLine = Surface(.zero, radius: 0, fill: Style.divider)
  private let editLine = Surface(.zero, radius: 0, fill: Style.divider)
  private let mediaLine = Surface(.zero, radius: 0, fill: Style.divider)
  private let empty = NSImageView()
  private let previewHint = NSTextField.caption("", size: 14, color: .white, alignment: .center)
  private let loadingIndicator = NSProgressIndicator()
  private let loadingCount = NSTextField.caption(
    "", size: 12, color: Style.muted, alignment: .center)
  private let stage = NSTextField.caption("", size: 12, color: Style.muted)
  private let resultIcon = NSImageView()
  private var restoreAccessory = false
  private let notify: (String, Bool) -> Void
  private let info = NSTextField.caption("", size: 12, color: Style.muted)
  private let message = NSTextField.caption(
    "", size: 14, color: Style.secondary, alignment: .center)
  private let prev = Button("skip-left-line", hint: localized("上一帧", "Previous frame"))
  private let play = Button("play-fill", hint: localized("播放", "Play"))
  private let next = Button("skip-right-line", hint: localized("下一帧", "Next frame"))
  private let silence = Button("pulse-line", hint: localized("去停顿", "Cut pauses"))
  private lazy var segments = ClipTab(localized("片段", "Clips")) { [weak self] in self?.tab(false) }
  private lazy var sources = ClipTab(localized("素材", "Sources")) { [weak self] in self?.tab(true) }
  let speed = Button("speed-line", hint: localized("倍速", "Speed"))
  private let remove = Button("delete-bin-line", hint: localized("删除片段", "Delete clip"))
  private let progress = ProgressGroup()
  private lazy var exportButton = Button.action(localized("导出", "Export"), icon: "export-line") {
    [weak self] in self?.export()
  }
  private lazy var cancel = Button.action(localized("取消", "Cancel")) { [weak self] in
    self?.job?.cancel()
  }
  private lazy var reveal = Button.action(localized("在 Finder 显示", "Show in Finder")) {
    [weak self] in
    if let url = self?.output { NSWorkspace.shared.activateFileViewerSelecting([url]) }
  }
  private var loading: Task<Void, Never>?
  private var analysis: Task<Void, Never>?
  private var observer: Task<Void, Never>?
  private var job: WorkTask?
  private var generation = 0
  private var failure: String?
  private(set) var output: URL?
  private(set) var model = CutList([])
  private(set) var ready = false
  var closed: (() -> Void)?
  var hasFilm: Bool { track.film[0]?.isEmpty == false }
  var exporting: Bool { job != nil }
  var analyzing: Bool { analysis != nil }

  init(service: VideoService, notify: @escaping (String, Bool) -> Void) {
    self.notify = notify
    self.service = service
    super.init()
    shell.title = localized("剪辑", "Editor")
    shell.titlebarAppearsTransparent = true
    shell.titleVisibility = .hidden
    shell.isReleasedWhenClosed = false
    shell.minSize = NSSize(width: 900, height: 600)
    shell.backgroundColor = Style.surface
    root.cover(Surface(root.bounds, radius: 0, fill: Style.surface))
    shell.contentView = root
    shell.delegate = self
    shell.command = { [weak self] event in self?.command(event) ?? false }
    shell.center()
    shell.acceptsMouseMovedEvents = true
    let header = ClipHeader(
      frame: NSRect(x: 0, y: 0, width: root.bounds.width, height: headerHeight))
    header.autoresizingMask = [.width]
    root.addSubview(header)
    root.arrange = { [weak self] bounds in self?.arrange(bounds) }
    for c in [media, panel, footer] {
      root.addSubview(c)
      let base = Surface(
        c.bounds, radius: c === footer ? 0 : Style.cardRadius, fill: Style.fill, edge: Style.divider
      )
      c.cover(base)
    }
    root.addSubview(timeline)
    root.addSubview(track)
    loadingIndicator.style = .spinning
    loadingIndicator.controlSize = .small
    loadingIndicator.isDisplayedWhenStopped = false
    root.addSubview(loadingIndicator)
    root.addSubview(loadingCount)
    panel.addSubview(tabLine)
    panel.addSubview(editLine)
    media.addSubview(mediaLine)
    empty.show("scissors-cut-line", tint: Style.muted)
    panel.addSubview(empty)
    root.addSubview(message)
    media.addSubview(player)
    media.addSubview(previewHint)
    media.wantsLayer = true
    media.layer?.masksToBounds = true
    media.layer?.cornerRadius = Style.cardRadius
    media.addSubview(clock)
    media.addSubview(duration)
    for b in [prev, play, next, silence] {
      media.addSubview(b)
      b.plain = true
    }
    play.color = Style.accent
    media.addSubview(start)
    media.addSubview(end)
    prev.click = { [weak self] in self?.step(-1) }
    next.click = { [weak self] in self?.step(1) }
    play.click = { [weak self] in self?.toggle() }
    silence.click = { [weak self] in self?.analyze() }
    for b in [segments, sources, speed, remove] as [NSView] { panel.addSubview(b) }
    panel.addSubview(scroll)
    speed.click = { [weak self] in self?.selectRate() }
    remove.click = { [weak self] in
      guard let self, let i = model.selected else { return }
      edit { $0.remove(i) }
    }
    player.failure = { [weak self] reason in
      self?.previewHint.stringValue = localized("预览加载失败：", "Preview failed to load: ") + reason
      self?.previewHint.isHidden = false
    }
    player.tick = { [weak self] time in
      guard let self else { return }
      model.seek(time)
      tick()
    }
    player.ended = { [weak self] time in
      guard let self else { return }
      seek(time, play: time < model.duration)
    }
    for v in [info, progress, reveal, cancel, exportButton, stage, resultIcon] as [NSView] {
      footer.addSubview(v)
    }
  }

  private func arrange(_ r: NSRect) {
    arrangeFooter(r)
    let timelineHeight: CGFloat = 120
    timeline.frame = Style.row(
      y: footer.frame.minY - Style.inset - timelineHeight, height: timelineHeight, width: r.width)
    track.frame = timeline.frame.insetBy(dx: Style.inset + 1, dy: Style.inset + 1)
    let column = ClipRows.column
    let w = timeline.frame.width - column - Style.inset
    let h = timeline.frame.minY - Style.inset - headerHeight
    media.frame = NSRect(x: Style.inset, y: headerHeight, width: w, height: h)
    panel.frame = NSRect(
      x: media.frame.maxX + Style.inset, y: headerHeight, width: column, height: h)
    arrangePlayer()
    arrangeInspector()
    message.frame = NSRect(x: 36, y: r.midY - 8, width: r.width - 72, height: 24)
    loadingIndicator.frame = NSRect(x: r.midX - 9, y: r.midY - 36, width: 18, height: 18)
    loadingCount.frame = NSRect(x: 36, y: r.midY + 22, width: r.width - 72, height: 18)
  }
  private func arrangePlayer() {
    let area = media.bounds.insetBy(dx: 1, dy: 1)
    let bar = area.divided(atDistance: Style.compactHeight, from: .maxYEdge)
    player.frame = bar.remainder
    previewHint.frame = player.frame.centered(
      width: player.frame.width - 2 * Style.inset, height: 24)
    mediaLine.frame = NSRect(x: area.minX, y: bar.slice.minY, width: area.width, height: 1)
    let y = bar.slice.midY
    let side = start.frame.height
    end.frame.origin = NSPoint(x: area.maxX - Style.inset - end.frame.width, y: y - side / 2)
    start.frame.origin = NSPoint(
      x: end.frame.minX - Style.spacing - start.frame.width, y: end.frame.minY)
    silence.frame = NSRect(
      x: start.frame.minX - Style.spacing - side, y: start.frame.minY, width: side, height: side)
    // 小窗的双打点区优先保留。时间码以实际字宽分配，传输键整组居中。
    let step = side + Style.gap
    let center = min(area.midX, silence.frame.minX - step - side / 2 - Style.gap)
    for (i, button) in [prev, play, next].enumerated() {
      button.frame = bar.slice.square(side).offsetBy(
        dx: center - area.midX + CGFloat(i - 1) * step, dy: 0)
    }
    var x = area.minX + Style.inset
    for label in [clock, duration] {
      let size = label.captionSize
      label.frame = NSRect(
        x: x, y: y - size.height / 2,
        width: min(size.width, max(0, prev.frame.minX - Style.gap - x)), height: size.height)
      x = label.frame.maxX + Style.gap
    }
  }
  private func arrangeInspector() {
    let area = panel.bounds.insetBy(dx: 1, dy: 1)
    let height = Style.compactHeight - 1
    let top = area.divided(atDistance: height, from: .minYEdge).slice
    let bottom = area.divided(atDistance: height, from: .maxYEdge).slice
    let inset = Style.inset
    segments.frame.origin = NSPoint(x: area.minX + inset, y: top.midY - segments.frame.height / 2)
    sources.frame.origin = NSPoint(x: segments.frame.maxX + Style.gap, y: segments.frame.minY)
    tabLine.frame = NSRect(x: area.minX, y: top.maxY, width: area.width, height: 1)
    editLine.frame = NSRect(x: area.minX, y: bottom.minY - 1, width: area.width, height: 1)
    let end = rows.sources ? area.maxY : editLine.frame.minY
    scroll.frame = NSRect(
      x: area.minX, y: tabLine.frame.maxY, width: area.width, height: end - tabLine.frame.maxY)
    empty.frame = scroll.frame.square(24)
    remove.frame.origin = NSPoint(
      x: area.maxX - inset - remove.frame.width, y: bottom.midY - remove.frame.height / 2)
    speed.frame.origin = NSPoint(
      x: remove.frame.minX - Style.gap - speed.frame.width, y: remove.frame.minY)
  }
  private func arrangeFooter(_ r: NSRect) {
    footer.frame = NSRect(
      x: 0, y: r.height - Style.compactHeight, width: r.width, height: Style.compactHeight)
    let middle = footer.bounds.midY
    func center(_ view: NSView, x: CGFloat) {
      view.frame.origin = NSPoint(x: x, y: middle - view.frame.height / 2)
    }
    resultIcon.frame.size = NSSize(width: Style.iconSize, height: Style.iconSize)
    center(resultIcon, x: Style.inset)
    let left = resultIcon.isHidden ? Style.inset : resultIcon.frame.maxX + Style.gap
    info.frame = NSRect(
      x: left, y: middle - 11,
      width: min(r.width - 336, ceil(info.intrinsicContentSize.width) + Style.spacing), height: 22)
    for button in [cancel, exportButton] {
      center(button, x: r.width - Style.inset - button.frame.width)
    }
    center(progress, x: info.frame.maxX + Style.spacing)
    let stageX = progress.frame.maxX + Style.spacing
    stage.frame = NSRect(
      x: stageX, y: info.frame.minY, width: max(0, cancel.frame.minX - stageX - Style.inset),
      height: info.frame.height)
    center(reveal, x: info.frame.maxX + Style.spacing)
  }
  func load(_ files: [URL]) {
    guard !exporting else {
      NSSound.beep()
      return
    }
    generation &+= 1
    let id = generation
    shell.dismissMenu()
    track.reset()
    rows.reset()
    loading?.cancel()
    analysis?.cancel()
    analysis = nil
    player.stop()
    output = nil
    failure = nil
    track.film.removeAll()
    model = CutList([])
    ready = false
    loadingIndicator.startAnimation(nil)
    message.textColor = Style.secondary
    loadingCount.stringValue =
      files.count > 1 ? localized("\(files.count) 个素材", "\(files.count) sources") : ""
    message.stringValue = localized("正在分析素材…", "Analyzing media…")
    refresh()
    #if !VERIFY
      if NSApp.activationPolicy() == .accessory {
        restoreAccessory = NSApp.setActivationPolicy(.regular)
      }
      NSApp.activate()
      shell.makeKeyAndOrderFront(nil)
    #endif
    loading = Task { [weak self, service] in
      do {
        let values = try await service.clips(paths: files.map(\.path))
        guard let self, id == generation, !Task.isCancelled else { return }
        guard CutList.canRepresent(values) else { throw CocoaError(.fileReadCorruptFile) }
        loadingIndicator.stopAnimation(nil)
        model = CutList(values)
        ready = true
        tab(false)
        seek(0)
        let count = min(40, max(1, 80 / values.count))
        for (i, meta) in values.enumerated() {
          if Task.isCancelled || i >= 80 { break }
          let images = await filmstrip(meta, count: count)
          guard id == generation, !Task.isCancelled else { return }
          track.film[i] = images
          track.needsDisplay = true
        }
      } catch {
        guard let self, id == generation else { return }
        loadingIndicator.stopAnimation(nil)
        loadingCount.stringValue = ""
        message.textColor = Style.danger
        message.stringValue =
          localized("无法打开剪辑素材：", "Cannot open media: ") + error.localizedDescription
      }
    }
  }
  #if VERIFY
    var previewFailed: Bool { !previewHint.isHidden && !previewHint.stringValue.isEmpty }
    var controlsClear: Bool {
      let controls: [NSView] = [clock, duration, prev, play, next, silence, start, end]
      func aligned(_ group: [NSView]) -> Bool {
        zip(group, group.dropFirst()).allSatisfy { left, right in
          left.frame.maxX < right.frame.minX && abs(left.frame.midY - right.frame.midY) < 0.5
        }
      }
      return aligned(controls) && aligned([segments, sources]) && aligned([speed, remove])
        && ([clock, duration]
          + [segments, sources, start, end].flatMap {
            $0.subviews.compactMap { $0 as? NSTextField }
          }).allSatisfy { !$0.clipsCaption }
        && scroll.frame.width == rows.frame.width
    }
  #endif
  func tab(_ values: Bool) {
    rows.sources = values
    scroll.contentView.scroll(to: .zero)
    refresh()
  }
  private func tick() {
    let grid = model.current?.grid ?? FrameGrid(30, 1)
    clock.stringValue = grid.code(model.cursor)
    duration.stringValue = "/ " + grid.code(model.duration)
    track.tick()
    rows.tick()
  }
  private func refresh() {
    for view in [media, panel, footer, timeline, track] as [NSView] { view.isHidden = !ready }
    message.isHidden = ready
    loadingCount.isHidden = ready
    segments.show(model.segments.count, active: !rows.sources)
    sources.show(model.sources.count, active: rows.sources)
    for view in [speed, remove, editLine] { view.isHidden = rows.sources }
    speed.enabled = model.selected != nil
    remove.enabled = model.selected != nil
    empty.isHidden = rows.sources || !model.segments.isEmpty
    silence.enabled = !analyzing && model.selected != nil
    let grid = model.current?.grid ?? FrameGrid(30, 1)
    start.show(model.markIn.map { grid.code($0) })
    end.show(model.markOut.map { grid.code($0) })
    play.symbol = player.playing ? "pause-fill" : "play-fill"
    play.toolTip = player.playing ? localized("暂停", "Pause") : localized("播放", "Play")
    progress.isHidden = !exporting
    stage.isHidden = !exporting
    cancel.isHidden = !exporting
    reveal.isHidden = output == nil || exporting
    exportButton.isHidden = exporting
    exportButton.enabled = !model.segments.isEmpty
    resultIcon.isHidden = true
    if let failure {
      info.stringValue = failure
      info.textColor = Style.danger
    } else if exporting {
      info.stringValue = localized("正在导出", "Exporting")
      info.textColor = Style.secondary
    } else if analyzing {
      info.stringValue = localized("正在分析停顿…", "Analyzing pauses…")
      info.textColor = Style.secondary
    } else if !model.pending.isEmpty {
      resultIcon.show("pulse-line", tint: Style.warning)
      resultIcon.isHidden = false
      let total = model.pending.reduce(Int64(0)) { $0 + $1.upperBound - $1.lowerBound }
      info.stringValue = String(
        format: localized(
          "将删除 %d 段 · %.2fs（保留气口 150ms）  Enter 应用 · Esc 取消",
          "Remove %d pauses · %.2fs   Enter apply · Esc cancel"), model.pending.count,
        Double(total) / 1e6)
      info.textColor = Style.warning
    } else if let output {
      resultIcon.show("checkbox-circle-line", tint: Style.success)
      resultIcon.isHidden = false
      info.stringValue = localized("已导出  ", "Exported  ") + output.lastPathComponent
      info.textColor = Style.success
    } else {
      info.stringValue = localized(
        "Space 播放 · I/O 打点 · ⌫ 删除 · S 切分 · ⌘↑↓ 排序",
        "Space play · I/O mark · ⌫ delete · S split · ⌘↑↓ reorder")
      info.textColor = Style.muted
    }
    root.needsLayout = true
    track.needsDisplay = true
    rows.reload()
    tick()
  }
  func seek(_ time: Int64, play: Bool = false) {
    let old = model.selected
    model.seek(time)
    display(play: play)
    if old == model.selected, play == (self.play.symbol == "pause-fill") {
      tick()
    } else {
      refresh()
    }
  }
  private func display(play: Bool) {
    previewHint.isHidden = true
    player.seek(model, play: play)
  }
  func edit(_ update: (inout CutList) -> Void) {
    guard ready, !exporting else { return }
    output = nil
    failure = nil
    track.reset()
    rows.reset()
    update(&model)
    display(play: false)
    refresh()
  }
  private func step(_ n: Int) {
    model.step(n)
    seek(model.cursor, play: player.playing)
  }
  private func toggle() {
    if player.playing {
      player.stop()
      refresh()
    } else {
      seek(model.cursor >= model.duration ? 0 : model.cursor, play: true)
    }
  }
  private func selectRate() {
    guard let s = model.current, let selected = Segment.speeds.firstIndex(of: s.rate) else {
      return
    }
    let choices = Segment.speeds.map { rate in
      Choice(String(format: "%g×", Double(rate) / 4)) { [weak self] in self?.edit { $0.speed(rate) }
      }
    }
    shell.menu(choices, from: speed, selected: selected, size: NSSize(width: 96, height: 270))
  }
  private func analyze() {
    guard !analyzing, !exporting, let selected = model.current else { return }
    let id = generation
    guard model.sources[selected.source].hasAudio else {
      notify(localized("该素材没有音轨", "No audio track"), true)
      return
    }
    let path = model.sources[selected.source].path
    model.discardSilence()
    failure = nil
    analysis = Task { [weak self, service] in
      do {
        let ranges = try await service.silence(path: path, noiseDb: nil, minSilenceMs: nil)
        guard let self, id == generation, !Task.isCancelled else { return }
        model.silence(ranges, source: selected.source)
        if model.pending.isEmpty { notify(localized("未检测到停顿", "No pauses found"), false) }
      } catch { if self?.generation == id { self?.failure = error.localizedDescription } }
      guard let self, id == generation else { return }
      analysis = nil
      refresh()
    }
    refresh()
  }
  func export(to destination: URL? = nil) {
    guard !model.segments.isEmpty, !exporting else { return }
    failure = nil
    output = nil
    stage.stringValue = ""
    progress.fraction = nil
    let task = service.export(request: model.request(destination: destination))
    job = task
    refresh()
    observer = Task { [weak self] in
      while let event = await task.next(), let self, !Task.isCancelled {
        progress.fraction = event.fraction
        if event.state == .running {
          stage.stringValue = event.fraction == 0 ? "" : event.detail
          continue
        }
        if event.state == .cancelled { notify(localized("已取消导出", "Export canceled"), false) }
        if event.state == .failed {
          notify(localized("导出失败：", "Export failed: ") + event.detail, true)
        }
        if event.state == .completed, let first = event.outputs.first {
          output = URL(fileURLWithPath: first)
          notify(localized("已导出", "Exported"), false)
        }
        job = nil
        observer = nil
        refresh()
        break
      }
    }
  }
  func command(_ event: NSEvent) -> Bool {
    let modified = !event.modifierFlags.intersection([.command, .control]).isEmpty
    if modified && event.keyCode == 13 {
      shell.performClose(nil)
      return true
    }
    guard ready else { return false }
    switch event.keyCode {
    case 36, 76:
      if modified {
        export()
      } else if !model.pending.isEmpty {
        let count = model.pending.count
        edit { $0.applySilence() }
        notify(localized("已剪掉 \(count) 处停顿", "\(count) pauses cut"), false)
      } else {
        return false
      }
    case 53:
      model.discardSilence()
      refresh()
    case 2 where modified: analyze()
    case 125, 126:
      guard modified, let i = model.selected else { return false }
      edit { $0.move(i, i + (event.keyCode == 125 ? 1 : -1)) }
    case 49, 37: toggle()
    case 40:
      player.stop()
      refresh()
    case 38: seek(model.cursor - 500_000)
    case 34, 31:
      model.mark(event.keyCode == 34)
      refresh()
    case 7:
      model.clear()
      refresh()
    case 1: edit { $0.split() }
    case 24, 27: edit { $0.changeSpeed(event.keyCode == 24 ? 1 : -1) }
    case 51, 117: edit { $0.remove() }
    case 123, 124:
      let n = event.keyCode == 124 ? 1 : -1
      if event.modifierFlags.contains(.shift) || modified {
        seek(
          model.cursor + Int64(n) * (event.modifierFlags.contains(.shift) ? 1_000_000 : 5_000_000),
          play: player.playing)
      } else {
        step(n)
      }
    case 48:
      model.tab(event.modifierFlags.contains(.shift) ? -1 : 1)
      seek(model.cursor)
    default: return false
    }
    return true
  }
  func windowDidResignKey(_ notification: Notification) { shell.dismissMenu() }
  func windowWillClose(_ notification: Notification) { finish() }
  func finish() {
    generation &+= 1
    loading?.cancel()
    analysis?.cancel()
    observer?.cancel()
    shell.dismissMenu()
    track.reset()
    rows.reset()
    loadingIndicator.stopAnimation(nil)
    player.finish()
    job?.shutdown()
    job = nil
    shell.delegate = nil
    shell.orderOut(nil)
    #if !VERIFY
      if restoreAccessory {
        NSApp.setActivationPolicy(.accessory)
        restoreAccessory = false
      }
    #endif
    track.film.removeAll()
    closed?()
    closed = nil
  }
}
