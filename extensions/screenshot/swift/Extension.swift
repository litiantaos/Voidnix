import AppKit
import Launcher

@MainActor package final class Feature: NativeExtension {
  let config: Document<CaptureOptions>
  let recorder = Recording()
  let pins = ImagePins()
  let recognition = Recognition()
  private var acquiring: Task<Void, Never>?
  private var saving: Task<Void, Never>?
  private(set) var overlay: CaptureOverlay?
  private weak var fading: CaptureOverlay?
  weak var panel: Panel?
  private var leaving = false

  package init(directory: URL) async throws {
    config = try await Document(preferences: directory, initial: CaptureOptions())
  }

  private var menu: MenuSection {
    MenuSection(localized("录屏", "Recording"), order: 110) { [weak self] in
      guard let self else { return [] }
      if recorder.phase == .stopping {
        return [MenuAction(localized("正在保存录屏…", "Saving recording…"))]
      }
      guard let start = recordingSince else { return [] }
      let title: () -> String = {
        let seconds = Int(max(0, Date().timeIntervalSince(start)))
        return localized("停止录屏  ", "Stop recording  ")
          + String(format: "%02d:%02d", seconds / 60, seconds % 60)
      }
      return [MenuAction(title(), update: title, perform: { [weak self] in self?.recorder.stop() })]
    }
  }

  package var tool: Tool {
    Tool(
      id: "screenshot", order: 110, name: localized("截屏", "Screenshot"),
      description: localized("截屏、录屏、标注、识别文字", "Screenshot, record, annotate, recognize text"),
      icon: "screenshot-line",
      aliases: [
        "screenshot", "截屏", "截图", "jietu", "录屏", "录制", "screen record", "recording", "luping",
        "ocr", "识别", "文字识别", "shibie", "qr", "二维码", "erweima", "barcode",
      ],
      screens: [Screen("ocr", localized("文字识别", "Text Recognition"), height: .fit)],
      shortcut: Shortcut("screenshot", "Alt+S", invoke: { [weak self] _ in self?.invoke() }),
      menu: menu,
      page: { [self] panel, _ in CapturePage(panel: panel, feature: self) })
  }

  package func connect(_ panel: Panel, desktop: Desktop) {
    panel.watch(config) { [weak panel] in
      guard let panel, panel.currentScreen == nil else { return }
      (panel.activePage as? CapturePage)?.configure(nil)
    }
    self.panel = panel
    recorder.changed = { [weak self] in
      guard let self else { return }
      self.panel?.menuChanged?()
      if recorder.phase == .recording {
        completeSelection()
        self.panel?.message(
          localized(
            "开始录屏 · 再按截屏快捷键或点菜单栏停止",
            "Recording started — press the screenshot shortcut or use the menu bar to stop"))
      } else {
        overlay?.refresh()
      }
    }
    recorder.failed = { [weak self] reason in
      guard let self, !leaving else { return }
      if let overlay {
        overlay.show(reason)
      } else {
        self.panel?.message(reason, error: true, seconds: 5)
      }
    }
    recorder.saved = { [weak self] url, result, edit in
      guard let self, !leaving else { return }
      let seconds = Int((Double(max(0, result.duration)) / 1000).rounded())
      let time =
        seconds < 60 ? "\(seconds)s" : String(format: "%d:%02d", seconds / 60, seconds % 60)
      let note =
        result.success
        ? localized("录屏已保存 · ", "Recording saved · ") + time
        : localized("录屏已保存，但收尾异常：", "Recording saved with a finalize warning: ") + result.detail
      self.panel?.message(note, error: !result.success, seconds: result.success ? 3 : 5)
      if edit { self.panel?.open("video", screen: "clip", input: .files([url]), remember: false) }
    }
  }

  package var recordingSince: Date? { recorder.phase == .recording ? recorder.started : nil }
  package var busy: Bool { recorder.busy }

  package func invoke() {
    if recorder.busy {
      if recorder.phase == .stopping {
        panel?.message(localized("正在保存录屏，请稍候", "Saving recording, please wait…"))
      } else {
        recorder.stop()
        closeOverlay()
      }
      return
    }
    if let acquiring {
      acquiring.cancel()
      return
    }
    if overlay != nil {
      closeOverlay()
      return
    }
    // 再次快捷唤起时上一帧仍可能在淡出，避免把它拍进新图。
    fading?.orderOut(nil)
    #if !VERIFY
      acquiring = Task { [weak self] in
        defer { self?.acquiring = nil }
        do {
          let frame = try await CaptureFrame.take()
          guard !Task.isCancelled else { return }
          self?.display(frame)
        } catch {
          if !Task.isCancelled {
            self?.panel?.message(error.localizedDescription, error: true, seconds: 5)
          }
        }
      }
    #endif
  }

  func display(_ capture: CaptureFrame) {
    closeOverlay()
    panel?.dismiss()
    overlay = CaptureOverlay(capture, feature: self)
    overlay?.present()
  }

  func closeOverlay() {
    guard let overlay else { return }
    self.overlay = nil
    fading = overlay
    overlay.finish(animated: !leaving && recorder.phase != .recording)
  }
  private func completeSelection() {
    if let box = overlay?.selection, !box.isEmpty { config.value.lastSelection = box }
    closeOverlay()
  }
  func cancel() {
    recorder.stop()
    closeOverlay()
  }
  func copied(_ ok: Bool) {
    if ok { completeSelection() } else { overlay?.show(localized("复制失败", "Copy failed")) }
  }
  func save(_ write: @escaping @Sendable (URL) throws -> Void) {
    guard saving == nil else { return }
    let options = config.value
    saving = Task { [weak self, weak overlay] in
      defer { self?.saving = nil }
      do {
        let url = try await Task.detached(priority: .userInitiated) {
          try saveScreenshot(options, write: write)
        }.value
        if let overlay, self?.overlay === overlay { self?.completeSelection() }
        self?.panel?.message(localized("已保存 · ", "Saved · ") + url.lastPathComponent)
      } catch {
        if let overlay, self?.overlay === overlay {
          overlay.show(error.localizedDescription)
        } else {
          self?.panel?.message(error.localizedDescription, error: true, seconds: 5)
        }
      }
    }
  }
  func deliver(_ image: CGImage, as operation: CaptureAction, at target: NSRect) {
    guard let panel else { return }
    switch operation {
    case .copy:
      overlay?.copy(image, size: target.size)
    case .save:
      save { try writePNG(image, size: target.size, to: $0) }
    case .pin:
      completeSelection()
      pins.show(image, at: target)
    case .ocr:
      completeSelection()
      recognition.start(image)
      panel.open("screenshot", screen: "ocr")
      #if !VERIFY
        panel.present("screenshot")
      #endif
    }
  }
  package func prepareToQuit() {
    leaving = true
    acquiring?.cancel()
    cancel()
  }
  package var finishing: Bool { recorder.busy || saving != nil }
  package func finish() -> Task<Void, Never>? {
    prepareToQuit()
    recognition.finish()
    pins.finish()
    return Task { [recorder, saving] in
      await ImageReader.shared.finish()
      await recorder.waitUntilIdle()
      await saving?.value
    }
  }
}

enum CaptureAction { case copy, save, pin, ocr }
