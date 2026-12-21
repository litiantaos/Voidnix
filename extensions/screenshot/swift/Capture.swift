import AppKit
import Launcher
import ScreenCaptureKit
import UniformTypeIdentifiers

/// 所有交互都在屏内左上角原点的点坐标中完成。只有裁剪/录制和钉图出口换算。
final class CaptureFrame: Sendable {
  let image: CGImage
  let display: CGDirectDisplayID
  let screen: NSRect
  let windows: [NSRect]
  @MainActor var textLines: [NSRect]?

  init(image: CGImage, display: CGDirectDisplayID, screen: NSRect, windows: [NSRect]) {
    self.image = image
    self.display = display
    self.screen = screen
    self.windows = windows
  }
  var bounds: NSRect { NSRect(origin: .zero, size: screen.size) }
  var scale: CGFloat { CGFloat(image.width) / screen.width }
  func pixels(_ r: NSRect) -> CGRect {
    let x = CGFloat(image.width) / screen.width
    let y = CGFloat(image.height) / screen.height
    return CGRect(
      x: (r.minX * x).rounded(), y: (r.minY * y).rounded(), width: (r.width * x).rounded(),
      height: (r.height * y).rounded()
    )
    .intersection(CGRect(x: 0, y: 0, width: image.width, height: image.height))
  }
  func global(_ r: NSRect) -> NSRect {
    NSRect(x: screen.minX + r.minX, y: screen.maxY - r.maxY, width: r.width, height: r.height)
  }
  func color(_ point: NSPoint) -> String {
    let x = min(image.width - 1, max(0, Int(point.x * scale)))
    let y = min(image.height - 1, max(0, Int(point.y * CGFloat(image.height) / screen.height)))
    guard let sample = image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)),
      let buffer = bitmap(1, 1), let p = buffer.data?.assumingMemoryBound(to: UInt8.self)
    else { return "#000000" }
    buffer.draw(sample, in: CGRect(x: 0, y: 0, width: 1, height: 1))
    return String(format: "#%02X%02X%02X", p[0], p[1], p[2])
  }

  @MainActor static func take() async throws -> CaptureFrame {
    guard CGPreflightScreenCaptureAccess() else { throw CaptureFailure.permission }
    let point = NSEvent.mouseLocation
    guard let screen = NSScreen.screens.first(where: { $0.frame.contains(point) }),
      let display = screen.cgDirectDisplayID
    else { throw CaptureFailure.display }
    let bounds = CGDisplayBounds(display)
    let windows = windowFrames(
      in: bounds, front: NSWorkspace.shared.frontmostApplication?.processIdentifier)
    let frame = screen.frame
    let image = try await SCScreenshotManager.captureImage(in: bounds)
    try Task.checkCancellation()
    let capture = CaptureFrame(image: image, display: display, screen: frame, windows: windows)
    guard capture.hasDisplay else { throw CaptureFailure.display }
    return capture
  }
  @MainActor var hasDisplay: Bool {
    NSScreen.screens.contains { $0.cgDirectDisplayID == display && $0.frame == screen }
  }
  static func windowFrames(in area: CGRect, front: pid_t?) -> [NSRect] {
    let info =
      CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
      as? [[String: Any]] ?? []
    var windows = [NSRect]()
    var deferred = [NSRect]()
    for row in info {
      guard let layer = row[kCGWindowLayer as String] as? Int, (0..<24).contains(layer),
        (row[kCGWindowSharingState as String] as? Int) != 0,
        let owner = row[kCGWindowOwnerName as String] as? String, owner != "WindowManager",
        owner != "Window Server",
        let dict = row[kCGWindowBounds as String] as? [String: Any],
        let global = CGRect(dictionaryRepresentation: dict as CFDictionary)
      else { continue }
      let box = global.intersection(area)
      guard !box.isNull, box.width >= 4, box.height >= 4 else { continue }
      let local = box.offsetBy(dx: -area.minX, dy: -area.minY)
      let pid = row[kCGWindowOwnerPID as String] as? pid_t
      if box.width >= area.width - 1 && box.height >= area.height - 1 {
        if pid == getpid() { continue }
        if layer >= 3 && front != pid {
          deferred.append(local)
          continue
        }
      }
      windows.append(local)
    }
    return windows + deferred
  }

  /// 输出与屏幕快照断开引用，钉一小块图不会持有整屏像素。
  @MainActor func render(_ rect: NSRect, marks: [Mark]) -> CGImage? {
    let region = pixels(rect)
    if marks.isEmpty && region == CGRect(x: 0, y: 0, width: image.width, height: image.height) {
      return image
    }
    guard !region.isEmpty, let portion = image.cropping(to: region),
      let ctx = bitmap(portion.width, portion.height)
    else { return nil }
    ctx.draw(portion, in: CGRect(x: 0, y: 0, width: portion.width, height: portion.height))
    if !marks.isEmpty {
      ctx.translateBy(x: 0, y: CGFloat(portion.height))
      ctx.scaleBy(x: CGFloat(portion.width) / rect.width, y: -CGFloat(portion.height) / rect.height)
      ctx.translateBy(x: -rect.minX, y: -rect.minY)
      NSGraphicsContext.saveGraphicsState()
      NSGraphicsContext.current = NSGraphicsContext(cgContext: ctx, flipped: true)
      for mark in marks { mark.draw(in: self) }
      NSGraphicsContext.restoreGraphicsState()
    }
    return ctx.makeImage()
  }
}

func bitmap(_ width: Int, _ height: Int) -> CGContext? {
  guard width > 0, height > 0, width <= 65536, height <= 65536, width * height <= 100_000_000 else {
    return nil
  }
  return CGContext(
    data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
    space: CGColorSpace(name: CGColorSpace.sRGB)!,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
}

struct CaptureFailure: LocalizedError {
  let errorDescription: String?
  @MainActor static var permission: Self {
    Self(errorDescription: Privacy.screen.prompt)
  }
  @MainActor static var display: Self {
    Self(
      errorDescription: localized("目标显示器已变化，请重新截屏", "The selected display changed. Capture again."))
  }
  static let save = Self(errorDescription: "无法保存截图")
}

func saveScreenshot(_ options: CaptureOptions, write: (URL) throws -> Void) throws -> URL {
  let dir = try options.outputDirectory()
  let temporary = dir.appendingPathComponent(".voidnix-native-\(UUID().uuidString).png")
  defer { try? FileManager.default.removeItem(at: temporary) }
  try write(temporary)
  let path = dir.appendingPathComponent(
    "screenshot_\(Int64(Date().timeIntervalSince1970*1000)).png")
  try FileManager.default.moveItem(at: temporary, to: path)
  return path
}

/// 普通截图与滚动截图一样保留原始像素，并按实际选区标注每英寸像素数。
func addScreenshot(_ image: CGImage, size: NSSize, to writer: CGImageDestination) {
  let pointsPerInch: CGFloat = 72
  let dpi = [
    kCGImagePropertyDPIWidth: pointsPerInch * CGFloat(image.width) / size.width,
    kCGImagePropertyDPIHeight: pointsPerInch * CGFloat(image.height) / size.height,
  ]
  CGImageDestinationAddImage(writer, image, dpi as CFDictionary)
}

func writePNG(_ image: CGImage, size: NSSize, to temporary: URL) throws {
  guard
    let writer = CGImageDestinationCreateWithURL(
      temporary as CFURL, UTType.png.identifier as CFString, 1, nil)
  else { throw CaptureFailure.save }
  addScreenshot(image, size: size, to: writer)
  guard CGImageDestinationFinalize(writer) else { throw CaptureFailure.save }
}
