import AppKit
import Launcher

/// 主窗不参与取色或鼠标跟踪。选区确认之前只持有屏幕快照，结束时清掉整个图层树。
final class CaptureOverlay: NSPanel {
  private enum Drag {
    case pending, selecting
    case area(NSRect, [Mark], Int?)
    case shape(Int, Mark, Int?)
    case drawing(Int)
    case text(NSRect, Bool)
  }
  unowned let feature: Feature
  let frameData: CaptureFrame
  private let chrome: SelectionChrome
  var root: Canvas { chrome.root }
  private(set) lazy var palette = CapturePalette(self)
  private let hint = NSTextField.caption("", size: 14, color: .white, alignment: .center)
  private let countdown = Countdown()
  var lensFrame: NSRect? { chrome.lensFrame }
  private var toast: Task<Void, Never>?
  private(set) var selection: NSRect?
  private var preview: NSRect?
  private var pointer = NSPoint.zero
  private var tracking: CADisplayLink?
  #if VERIFY
    var sample: (() -> NSPoint)?
  #endif
  private var origin = NSPoint.zero
  private var drag: Drag?
  private(set) var marks = [Mark]()
  private(set) var selected: Int?
  private(set) var tool: Brush?
  var pen = Pen()
  private(set) var input: AnnotationEditor?
  private var analyzing: Task<Void, Never>?
  private(set) var scroll: Scrolling?
  var scrolling: Bool { scroll != nil }
  private var finished = false
  private(set) var copying = false
  private var routing = false
  override var canBecomeKey: Bool { true }

  init(_ source: CaptureFrame, feature: Feature) {
    frameData = source
    self.feature = feature
    chrome = SelectionChrome(source, restore: feature.config.value.lastSelection != nil)
    super.init(
      contentRect: source.screen, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
      defer: true)
    isOpaque = false
    animationBehavior = .none
    backgroundColor = .clear
    isReleasedWhenClosed = false
    level = .statusBar
    collectionBehavior = [.canJoinAllSpaces, .stationary, .fullScreenAuxiliary, .ignoresCycle]
    hasShadow = false
    hidesOnDeactivate = false
    acceptsMouseMovedEvents = true
    contentView = chrome.root
    hint.drawsBackground = true
    hint.backgroundColor = NSColor.black.withAlphaComponent(0.62)
    hint.wantsLayer = true
    hint.layer?.cornerRadius = Style.panelRadius
    hint.layer?.masksToBounds = true
    hint.isHidden = true
    root.addSubview(hint)
    root.addSubview(countdown.view)
    let pos = NSEvent.mouseLocation
    pointer = NSPoint(x: pos.x - source.screen.minX, y: source.screen.maxY - pos.y).limited(
      to: root.bounds)
    refresh()
  }
  func present() {
    #if !VERIFY
      NotificationCenter.default.addObserver(
        self, selector: #selector(displayChanged),
        name: NSApplication.didChangeScreenParametersNotification, object: nil)
      setFrame(frameData.screen, display: true)
      orderFrontRegardless()
      makeKey()
      makeFirstResponder(nil)
      cursor.set()
      chrome.appear()
      if let screen { trackPointer(on: screen) }
    #endif
  }
  @objc func displayChanged() {
    guard !finished, !frameData.hasDisplay else { return }
    orderOut(nil)
    feature.cancel()
    feature.panel?.message(CaptureFailure.display.localizedDescription, error: true)
  }
  // 非激活面板的 mouseMoved 可能被合并。只在等待框选期间按本屏刷新率读取最新位置。
  func trackPointer(on screen: NSScreen) {
    let link = screen.displayLink(target: self, selector: #selector(samplePointer(_:)))
    tracking = link
    acceptsMouseMovedEvents = false
    link.add(to: .main, forMode: .common)
  }
  @objc private func samplePointer(_ link: CADisplayLink?) {
    guard drag == nil, !finished, selection == nil else { return }
    #if VERIFY
      guard let point = sample?() else { return }
    #else
      let point = root.convert(mouseLocationOutsideOfEventStream, from: nil)
    #endif
    follow(point.limited(to: root.bounds))
  }
  private func follow(_ p: NSPoint) {
    guard p != pointer else { return }
    pointer = p
    chrome.track(p)
  }
  private func stopTrackingPointer() {
    tracking?.invalidate()
    tracking = nil
    acceptsMouseMovedEvents = true
  }
  override func constrainFrameRect(_ frameRect: NSRect, to screen: NSScreen?) -> NSRect {
    frameRect
  }
  func finish(animated: Bool = true) {
    guard !finished else { return }
    finished = true
    NotificationCenter.default.removeObserver(
      self, name: NSApplication.didChangeScreenParametersNotification, object: nil)
    stopTrackingPointer()
    analyzing?.cancel()
    toast?.cancel()
    scroll?.stop()
    scroll = nil
    if animated, Style.motion, isVisible, let layer = root.layer {
      ignoresMouseEvents = true
      if isKeyWindow { resignKey() }
      let fade = CABasicAnimation(keyPath: "opacity")
      fade.fromValue = layer.presentation()?.opacity ?? 1
      fade.toValue = 0
      fade.duration = Style.fast
      layer.opacity = 0
      layer.add(fade, forKey: "exit")
      DispatchQueue.main.asyncAfter(deadline: .now() + fade.duration) { [self] in dispose() }
    } else {
      dispose()
    }
  }
  private func dispose() {
    orderOut(nil)
    ignoresMouseEvents = false
    chrome.dispose()
    contentView = nil
    close()
  }
  func show(_ text: String) {
    hint.stringValue = text
    let w = min(root.bounds.width - 32, hint.intrinsicContentSize.width + 32)
    hint.frame = NSRect(x: root.bounds.midX - w / 2, y: 30, width: w, height: 40)
    hint.isHidden = false
    toast?.cancel()
    toast = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(3)) } catch { return }
      self?.hint.isHidden = true
    }
  }
  func refresh() {
    guard !finished else { return }
    let active = selection != nil
    if active, tracking != nil { stopTrackingPointer() }
    let candidate = selection ?? preview ?? frameData.windows.first(where: { $0.contains(pointer) })
    let show = active && !feature.recorder.busy
    var chosen = input == nil ? selected.map { marks[$0] } : nil
    if case .drawing(let i) = drag, marks[i].tool == .blur { chosen = marks[i] }
    let resizing: Bool
    if case .area(_, _, .some) = drag { resizing = true } else { resizing = false }
    palette.place(selection, visible: show)
    chrome.update(
      box: candidate, active: active, pointer: pointer, chosen: chosen, tools: show,
      scrolling: scrolling, grip: grip, resizing: resizing, avoiding: show ? palette.occupied : nil)
    if case .countdown(let n) = feature.recorder.phase, let box = selection {
      countdown.set(n, in: box)
    } else {
      countdown.view.isHidden = true
    }
  }

  func choose(_ value: Brush?) {
    commitText()
    tool = value
    selected = nil
    palette.rebuild()
    refresh()
  }
  func changedPen() {
    if let input {
      input.update(pen)
    } else if let selected {
      marks[selected].pen = pen
      detectTextMask()
      redraw(selected)
    }
    refresh()
  }
  // 每张快照只检测一次。所有标注共享屏幕坐标，移动或撤销标注不改变检测结果。
  private func detectTextMask() {
    guard let i = selected, marks[i].tool == .blur, marks[i].pen.textOnly,
      frameData.textLines == nil, analyzing == nil
    else { return }
    analyzing = Task { [weak self, frameData] in
      let hits = await textRegions(frameData.image, within: frameData.bounds)
      guard let self, !Task.isCancelled else { return }
      frameData.textLines = hits
      analyzing = nil
      redraw()
      if hits.isEmpty { show(localized("未识别到内容", "No content recognized")) }
    }
  }
  private func redraw(_ i: Int? = nil) {
    chrome.render(marks, clip: selection, changing: i, editing: input == nil ? nil : selected)
  }
  private func editText(at p: NSPoint) {
    guard let box = selection else { return }
    let editor = AnnotationEditor(at: p, in: box, pen: pen, original: selected.map { marks[$0] })
    input = editor
    root.addSubview(editor, positioned: .below, relativeTo: palette.bar)
    makeFirstResponder(editor.field)
    redraw()
  }

  private func commitText(cancel: Bool = false) {
    guard let editor = input else { return }
    if !cancel {
      if !editor.field.string.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
        if let selected {
          marks[selected] = editor.mark
        } else {
          marks.append(editor.mark)
        }
      } else if let selected {
        marks.remove(at: selected)
      }
    }
    input = nil
    selected = nil
    makeFirstResponder(nil)
    editor.removeFromSuperview()
    redraw()
    refresh()
  }

  private func hit(_ points: [NSPoint], _ p: NSPoint) -> Int? {
    points.firstIndex { hypot(p.x - $0.x, p.y - $0.y) <= 6 }
  }
  private var grip: Int? {
    if case .area(_, _, let resizing) = drag { return resizing }
    guard let selection, drag == nil, input == nil, !palette.contains(pointer) else { return nil }
    return hit(selection.grips, pointer)
  }

  private var cursor: NSCursor {
    guard let box = selection else { return .crosshair }
    if palette.contains(pointer) { return .arrow }
    func resize(_ i: Int, _ angle: CGFloat = 0) -> NSCursor {
      if i == 9 { return drag == nil ? .openHand : .closedHand }
      if i == 8 { return .frameResize(position: .top, directions: .all) }
      let directions: [NSCursor.FrameResizePosition] = [.left, .topLeft, .top, .topRight]
      let indices = [1, 2, 3, 0, 0, 3, 2, 1]
      let index = (indices[i] + Int((angle * 4 / .pi).rounded())) & 3
      return .frameResize(position: directions[index], directions: .all)
    }
    if let input {
      if hit([input.handle], pointer) != nil { return resize(4) }
      if case .text(_, let sizing) = drag { return sizing ? resize(4) : .closedHand }
      if input.field.convert(input.field.bounds, to: root).contains(pointer) { return .iBeam }
      return input.frame.contains(pointer) ? .openHand : .arrow
    }
    if let selected {
      let mark = marks[selected]
      if case .shape(_, _, let handle) = drag {
        return handle.map { resize($0, mark.rotation) } ?? .closedHand
      }
      if let i = hit(mark.handles, pointer) {
        return mark.tool == .arrow || mark.tool == .line ? .openHand : resize(i, mark.rotation)
      }
      if mark.contains(pointer) { return .openHand }
    }
    if let grip { return resize(grip) }
    if case .area = drag { return .closedHand }
    if tool == nil, box.contains(pointer), !marks.contains(where: { $0.contains(pointer) }) {
      return box.width < 16 || box.height < 16 ? resize(0) : .openHand
    }
    return .arrow
  }

  private func down(_ p: NSPoint) {
    palette.close()
    origin = p
    if let input {
      let sizing = hit([input.handle], p) != nil
      if sizing || input.frame.contains(p) {
        drag = .text(input.mark.box, sizing)
      } else {
        commitText()
      }
      return
    }
    guard let box = selection else {
      drag = .pending
      return
    }
    if let i = selected, let handle = hit(marks[i].handles, p) {
      drag = .shape(i, marks[i], handle)
    } else if let handle = hit(box.grips, p) {
      drag = .area(box, marks, handle)
    } else if box.contains(p) {
      if let i = marks.indices.reversed().first(where: { marks[$0].contains(p) }) {
        selected = i
        tool = marks[i].tool
        pen = marks[i].pen
        palette.rebuild()
        if tool == .text { editText(at: marks[i].a) } else { drag = .shape(i, marks[i], nil) }
      } else {
        selected = nil
        if let tool {
          if tool == .text {
            editText(at: p)
          } else {
            drag = .drawing(marks.count)
            marks.append(Mark(tool: tool, a: p, b: p, pen: pen))
          }
        } else {
          drag = .area(box, marks, nil)
        }
      }
    }
    refresh()
  }
  private func updateDrag(_ p: NSPoint, square: Bool) {
    guard let drag else { return }
    let dx = p.x - origin.x
    let dy = p.y - origin.y
    switch drag {
    case .text(let start, let sizing):
      input?.drag(from: start, dx: dx, dy: dy, resize: sizing)
    case .pending, .selecting:
      if max(abs(dx), abs(dy)) >= 4 || preview != nil {
        self.drag = .selecting
        let n = min(abs(dx), abs(dy))
        let end = square ? origin.offset(dx < 0 ? -n : n, dy < 0 ? -n : n) : p
        preview = NSRect(origin, end)
      }
    case .area(let base, let shapes, let handle):
      if let handle {
        let proposed = base.resized(handle, to: p)
        if !proposed.isEmpty { selection = proposed }
      } else {
        let next = base.clampedOrigin(in: root.bounds, dx: dx, dy: dy)
        marks = shapes.map { $0.moved(next.minX - base.minX, next.minY - base.minY) }
        selection = next
      }
      redraw()
    case .shape(let i, let initial, let handle):
      if let handle {
        marks[i] = initial.adjusted(handle, to: p, from: origin, shift: square)
      } else {
        marks[i] = initial.moved(dx, dy)
      }
      redraw(i)
    case .drawing(let i):
      let line = tool == .line || tool == .arrow
      marks[i].b =
        square && (line || tool == .rectangle) ? p.constrained(from: origin, line: line) : p
      redraw(i)
    }
    refresh()
  }
  private func up() {
    switch drag {
    case .pending: selection = frameData.windows.first(where: { $0.contains(pointer) })
    case .selecting:
      if let preview, preview.width >= 1, preview.height >= 1 { selection = preview }
    case .drawing(let i):
      let r = marks[i].box
      if max(r.width, r.height) <= 2 {
        marks.remove(at: i)
        tool = nil
        palette.rebuild()
        redraw()
      } else {
        selected = i
        detectTextMask()
      }
    case .shape: detectTextMask()
    default: break
    }
    drag = nil
    preview = nil
    refresh()
  }
  func record() {
    guard let selection else { return }
    commitText()
    feature.recorder.begin(
      RecordingRequest(
        display: frameData.display, selection: selection, scale: frameData.scale,
        options: feature.config.value))
  }
  func endScroll(_ message: String) {
    scroll = nil
    palette.rebuild()
    refresh()
    show(message)
  }
  func beginScroll() {
    guard let box = selection, !scrolling else { return }
    commitText()
    palette.close()
    scroll = Scrolling(self, box)
    palette.rebuild()
    refresh()
    scroll?.start()
  }
  func copy(_ image: CGImage, size: NSSize) {
    guard let board = feature.panel?.pasteboard, !copying else { return }
    copying = true
    let version = board.changeCount
    Task { [weak self] in
      let bytes = await Task.detached(priority: .userInitiated) {
        pngData { addScreenshot(image, size: size, to: $0) }
      }.value
      guard let self, !finished else { return }
      copying = false
      feature.copied(board.writePNG(bytes, replacing: version))
    }
  }
  func commit(_ action: CaptureAction) {
    guard let box = selection, !copying, !feature.recorder.busy else { return }
    if let scroll {
      scroll.complete(action)
      return
    }
    guard drag == nil else { return }
    let masks = marks.filter { $0.tool == .blur && $0.pen.textOnly }
    if !masks.isEmpty && analyzing != nil {
      show(localized("正在识别文字，请稍候", "Recognizing text…"))
      return
    }
    if masks.contains(where: { mark in
      frameData.textLines?.contains { $0.intersects(mark.box) } != true
    }) {
      show(
        localized(
          "该区域未识别到文字，请调整选区或改用区域模糊",
          "No text found here. Adjust the selection or blur the entire area."))
      return
    }
    commitText()
    guard let image = frameData.render(box, marks: marks) else {
      show(localized("截图失败", "Capture failed"))
      return
    }
    feature.deliver(image, as: action, at: frameData.global(box))
  }
  private func keyboard(_ e: NSEvent) -> Bool {
    let code = e.keyCode
    if feature.recorder.busy || copying {
      if code == 53 { feature.cancel() }
      return true
    }
    if let input {
      if input.field.hasMarkedText() { return false }
      if code == 53 {
        commitText(cancel: true)
        return true
      }
      if [36, 76].contains(code) && !e.modifierFlags.intersection([.command, .control]).isEmpty {
        commitText()
        return true
      }
      return false
    }
    if code == 53 {
      if selected != nil && !scrolling {
        selected = nil
        refresh()
      } else {
        feature.cancel()
      }
      return true
    }
    if [36, 76].contains(code), selection != nil {
      if !e.isARepeat { commit(.copy) }
      return true
    }
    if scrolling || drag != nil { return true }
    let undo = code == 6 && !e.modifierFlags.intersection([.command, .control]).isEmpty
    if undo || ([51, 117].contains(code) && selected != nil) {
      if let i = selected ?? marks.indices.last {
        marks.remove(at: i)
        selected = nil
        redraw()
        refresh()
      }
    }
    guard selection == nil, e.modifierFlags.intersection([.command, .control, .option]).isEmpty
    else { return true }
    switch code {
    case 3: selection = root.bounds
    case 15:
      if let last = feature.config.value.lastSelection {
        let r = last.intersection(root.bounds)
        if !r.isEmpty { selection = r }
      }
    case 8:
      guard !e.isARepeat, let panel = feature.panel else { return true }
      if tracking != nil { samplePointer(nil) }
      let color = frameData.color(pointer)
      panel.pasteboard.clearContents()
      guard panel.pasteboard.setString(color, forType: .string) else { return true }
      feature.closeOverlay()
      panel.message(localized("已复制 ", "Copied ") + color)
      return true
    default: return true
    }
    refresh()
    return true
  }
  override func sendEvent(_ e: NSEvent) {
    guard !finished else { return }
    if e.type == .keyDown {
      if !keyboard(e) { super.sendEvent(e) }
      return
    }
    guard !feature.recorder.busy, !copying else { return }
    switch e.type {
    case .mouseMoved, .leftMouseDown, .leftMouseDragged, .leftMouseUp:
      let p = root.convert(e.locationInWindow, from: nil).limited(to: root.bounds)
      if e.type == .mouseMoved, selection == nil {
        if tracking == nil { follow(p) }
        return
      }
      if e.type == .leftMouseDown {
        let field = input.map { $0.field.convert($0.field.bounds, to: root) }
        routing = palette.contains(p) || field?.contains(p) == true
      }
      if (routing && e.type != .mouseMoved) || scrolling {
        if e.type == .leftMouseUp { routing = false }
        super.sendEvent(e)
        return
      }
      let previous = grip
      pointer = p
      switch e.type {
      case .leftMouseDown: down(p)
      case .leftMouseDragged: updateDrag(p, square: e.modifierFlags.contains(.shift))
      case .leftMouseUp:
        if case .pending = drag, !frameData.windows.contains(where: { $0.contains(pointer) }) {
          updateDrag(p, square: e.modifierFlags.contains(.shift))
        }
        up()
      default:
        if previous != grip { refresh() }
        super.sendEvent(e)
      }
      if isVisible { cursor.set() }
    default: super.sendEvent(e)
    }
  }
}
