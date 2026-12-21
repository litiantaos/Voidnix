import AppKit
import Bindings
import ImageIO
import Launcher

final class ArchivePreview: NSView {
  private var job: Task<Void, Never>?
  private(set) var kind = "none"
  private var content: NSRect { bounds.insetBy(dx: Style.inset, dy: Style.inset) }
  override var isFlipped: Bool { true }
  override func draw(_ rect: NSRect) {
    Style.surface.setFill()
    rect.fill()
    if kind == "binary" {
      Icons.draw("file-unknow-line", in: bounds.square(24), color: Style.muted)
    }
  }
  func clear() {
    job?.cancel()
    job = nil
    subviews.removeAll()
    kind = "none"
    needsDisplay = true
  }
  func show(path: String, entry: String, password: String?) {
    clear()
    kind = "loading"
    let spinner = NSView.spinner()
    spinner.frame = bounds.square(24)
    addSubview(spinner)
    job = Task { [weak self] in
      let value = try? await archivePreview(path: path, entry: entry, password: password)
      guard !Task.isCancelled, let self else { return }
      defer { spinner.removeFromSuperview() }
      switch value?.payload {
      case .text(let text):
        kind = "text"
        addSubview(NSScrollView.textPreview(text, in: content))
      case .image(_, let data):
        let scale = window?.backingScaleFactor ?? 2
        let image = await Self.thumbnail(
          data, limit: Int(ceil(max(content.width, content.height) * scale)))
        if Task.isCancelled { return }
        if let image { picture(image) } else { kind = "binary" }
      default: kind = "binary"
      }
      needsDisplay = true
    }
  }
  private nonisolated static func thumbnail(_ data: Data, limit: Int) async -> CGImage? {
    autoreleasepool {
      guard
        let src = CGImageSourceCreateWithData(
          data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary)
      else { return nil }
      return CGImageSourceCreateThumbnailAtIndex(
        src, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceCreateThumbnailWithTransform: true,
          kCGImageSourceThumbnailMaxPixelSize: limit, kCGImageSourceShouldCacheImmediately: true,
        ] as CFDictionary)
    }
  }
  private func picture(_ pixels: CGImage) {
    kind = "image"
    let original = NSSize(width: pixels.width, height: pixels.height)
    let ratio = min(1, content.width / original.width, content.height / original.height)
    let w = original.width * ratio
    let h = original.height * ratio
    let image = NSImageView(frame: bounds.centered(width: w, height: h))
    image.image = NSImage(cgImage: pixels, size: original)
    image.imageScaling = .scaleProportionallyDown
    image.wantsLayer = true
    image.layer?.cornerRadius = Style.controlRadius
    image.layer?.masksToBounds = true
    addSubview(image)
  }
}
