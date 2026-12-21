import AppKit
import Bindings
import Launcher

/// 滚动期间只让选区透传鼠标。取帧和拼接串行执行，调用者消费完一帧才会请求下一帧。
@MainActor final class Scrolling {
  unowned let owner: CaptureOverlay
  private let region: NSRect
  private let session = ScrollCapture()
  private let preview = NSImageView()
  private var loop: Task<Void, Never>?
  private var output: Task<Void, Never>?
  private var monitor: Timer?
  private(set) var ready = false
  var exporting: Bool { output != nil }
  init(_ owner: CaptureOverlay, _ box: NSRect) {
    self.owner = owner
    region = owner.root.backingAlignedRect(box, options: .alignAllEdgesNearest)
    preview.imageScaling = .scaleProportionallyUpOrDown
    preview.wantsLayer = true
    preview.layer?.cornerRadius = Style.controlRadius
    preview.layer?.masksToBounds = true
    owner.root.addSubview(preview, positioned: .below, relativeTo: owner.palette.bar)
  }
  func start() {
    #if !VERIFY
      guard owner.frameData.hasDisplay else {
        owner.displayChanged()
        return
      }
      let bounds = CGDisplayBounds(owner.frameData.display)
      let id = UInt32(clamping: owner.windowNumber)
      let area = region.offsetBy(dx: bounds.minX, dy: bounds.minY)
      let timer = Timer(timeInterval: 0.024, repeats: true) { [weak self] _ in
        MainActor.assumeIsolated { [weak self] in
          guard let self else { return }
          let p = self.owner.root.convert(
            self.owner.convertPoint(fromScreen: NSEvent.mouseLocation), from: nil)
          let ignore = self.region.contains(p) && !self.owner.palette.contains(p)
          if ignore != self.owner.ignoresMouseEvents { self.owner.ignoresMouseEvents = ignore }
        }
      }
      monitor = timer
      RunLoop.main.add(timer, forMode: .common)
      loop = Task { [weak self, session] in
        var next: TimeInterval = 0
        do {
          while !Task.isCancelled {
            let now = ProcessInfo.processInfo.systemUptime
            let frame = try await session.sample(
              x: area.minX, y: area.minY, width: area.width, height: area.height, below: id,
              preview: now >= next)
            guard !Task.isCancelled, let self else { return }
            if display(frame) { next = now + 0.033 }
            try await Task.sleep(for: .milliseconds(frame.stopped ? 40 : 12))
          }
        } catch { if !Task.isCancelled { self?.fail(error.localizedDescription) } }
      }
    #endif
  }
  #if VERIFY
    func sample() {
      loop = Task { [weak self, session] in
        do {
          for i in 0...6 {
            let frame = try await session.sample(
              x: 0, y: Double(i * 80), width: 480, height: 320,
              below: 0, preview: i == 6)
            guard !Task.isCancelled else { return }
            if i == 6 { _ = self?.display(frame) }
          }
        } catch { if !Task.isCancelled { self?.fail(error.localizedDescription) } }
      }
    }
  #endif
  private func display(_ frame: CaptureProgress) -> Bool {
    ready = true
    guard let data = frame.preview, let image = NSImage(data: data) else { return false }
    let width = CGFloat(frame.width)
    let height = CGFloat(frame.height)
    let area = owner.root.bounds
    let k = min(1, 360 / max(1, width), (area.height - 48) / max(1, height))
    let w = width * k
    let h = height * k
    let left: CGFloat = region.midX > area.midX ? 24 : area.maxX - w - 24
    preview.frame = owner.root.backingAlignedRect(
      NSRect(x: left, y: (area.height - h) / 2, width: w, height: h), options: .alignAllEdgesNearest
    )
    preview.image = image
    return true
  }
  func complete(_ action: CaptureAction) {
    guard ready, output == nil else { return }
    loop?.cancel()
    monitor?.invalidate()
    owner.ignoresMouseEvents = false
    let version = action == .copy ? owner.feature.panel?.pasteboard.changeCount : nil
    output = Task { [weak self, session] in
      do {
        let path = try await session.finish()
        guard let self, !Task.isCancelled else { return }
        output = nil
        deliver(URL(fileURLWithPath: path), as: action, version: version)
      } catch { if !Task.isCancelled { self?.fail(error.localizedDescription) } }
    }
  }
  private func deliver(_ png: URL, as action: CaptureAction, version: Int?) {
    switch action {
    case .copy:
      guard let board = owner.feature.panel?.pasteboard, let version,
        let bytes = try? Data(contentsOf: png, options: .alwaysMapped)
      else {
        owner.feature.copied(false)
        return
      }
      owner.feature.copied(board.writePNG(bytes, replacing: version))
    case .save:
      owner.feature.save { [session] target in
        try withExtendedLifetime(session) { try FileManager.default.copyItem(at: png, to: target) }
      }
    case .pin, .ocr: break
    }
  }
  private func fail(_ message: String) {
    stop()
    owner.endScroll(message)
  }
  func stop() {
    loop?.cancel()
    output?.cancel()
    monitor?.invalidate()
    monitor = nil
    owner.ignoresMouseEvents = false
    preview.removeFromSuperview()
  }
}
