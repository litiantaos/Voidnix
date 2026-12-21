import Bindings
import Foundation
import ImageIO
import Launcher

struct Metadata: Sendable {
  let width, height: UInt32
  let bytes: Int
  let format: String

  var dimensions: String { "\(width)×\(height)" }
  var size: String { formatBytes(bytes, empty: "—") }
  func photo(_ file: URL) -> Photo { Photo(path: file.path, width: width, height: height) }

  static func probe(_ file: URL) async -> Metadata? {
    autoreleasepool {
      let noCache = [kCGImageSourceShouldCache: false] as CFDictionary
      guard let source = CGImageSourceCreateWithURL(file as CFURL, noCache),
        let props = CGImageSourceCopyPropertiesAtIndex(source, 0, noCache) as? [CFString: Any],
        let w = props[kCGImagePropertyPixelWidth] as? UInt32,
        let h = props[kCGImagePropertyPixelHeight] as? UInt32, w > 0, h > 0
      else { return nil }
      let rotated = (props[kCGImagePropertyOrientation] as? Int ?? 1) >= 5
      let bytes = (try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
      let ext = file.pathExtension.uppercased()
      return Metadata(width: rotated ? h : w, height: rotated ? w : h, bytes: bytes, format: ext)
    }
  }
  static func thumbnail(_ url: URL, edge: Int) async -> CGImage? {
    autoreleasepool {
      guard
        let src = CGImageSourceCreateWithURL(
          url as CFURL, [kCGImageSourceShouldCache: false] as CFDictionary)
      else { return nil }
      return CGImageSourceCreateThumbnailAtIndex(
        src, 0,
        [
          kCGImageSourceCreateThumbnailFromImageAlways: true,
          kCGImageSourceCreateThumbnailWithTransform: true,
          kCGImageSourceShouldCacheImmediately: true,
          kCGImageSourceThumbnailMaxPixelSize: edge,
        ] as CFDictionary)
    }
  }
}

extension URL {
  func exported(in path: String, stitch: Bool) -> URL {
    let parent =
      path.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      ? deletingLastPathComponent() : URL(fileURLWithPath: path, isDirectory: true)
    let name = deletingPathExtension().lastPathComponent.unicodeScalars.map {
      $0.value < 32 || $0.value == 127 || $0 == "\\" || $0 == "/" ? "_" : String($0)
    }.joined().trimmingCharacters(in: .whitespacesAndNewlines)
    return parent.appendingPathComponent(
      (name.isEmpty ? "image" : name) + (stitch ? ".stitch.png" : ".nobg.png"))
  }
}
