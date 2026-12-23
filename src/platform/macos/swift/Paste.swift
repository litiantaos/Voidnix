import AppKit
import Bindings
import Carbon.HIToolbox
import UniformTypeIdentifiers

extension NSPasteboard.PasteboardType {
  package static let voidnixSource = Self(AppID.release + ".source")
  package static let concealed = Self("org.nspasteboard.ConcealedType")
  package static let sensitive: Set<Self> = [
    Self("org.nspasteboard.TransientType"), .concealed,
  ]
}

/// 贴图采用 PNG。NSImage 默认先写整张未压缩的 TIFF，4K 截图会超过历史采集上限。
package func pngData(_ add: (CGImageDestination) -> Void) -> Data? {
  let bytes = NSMutableData()
  guard
    let writer = CGImageDestinationCreateWithData(
      bytes, UTType.png.identifier as CFString, 1, nil)
  else { return nil }
  add(writer)
  return CGImageDestinationFinalize(writer) ? bytes as Data : nil
}

extension NSPasteboardItem {
  @MainActor package convenience init?(text: String, concealed: Bool = false) {
    self.init()
    guard setString(text, forType: .string),
      !concealed || setString("", forType: .concealed)
    else { return nil }
  }

  @MainActor package convenience init?(png bytes: Data?) {
    self.init()
    guard let bytes, !bytes.isEmpty, setData(bytes, forType: .png) else { return nil }
  }
}

extension NSPasteboard {
  /// 先备好内容。等待拼接或编码期间发生了其他复制时，保留更新的内容。
  @MainActor package func writePNG(_ bytes: Data?, replacing version: Int) -> Bool {
    writeItem(NSPasteboardItem(png: bytes), replacing: version)
  }
  @MainActor package func writeItem(
    _ item: NSPasteboardItem?, replacing version: Int, marker: PasteboardType = .voidnixSource
  ) -> Bool {
    guard let item, item.setString("", forType: marker), changeCount == version else {
      return false
    }
    clearContents()
    return writeObjects([item])
  }
  /// 保留 NSURL 提供的全部文件表示和多选顺序。
  @MainActor func writeFiles(_ urls: [URL], replacing version: Int, marker: PasteboardType) -> Bool
  {
    guard !urls.isEmpty, changeCount == version else { return false }
    clearContents()
    guard writeObjects(urls as [NSURL]) else { return false }
    setString("", forType: marker)
    return true
  }
}

enum ClipboardCommand {
  case copy, paste

  func send(to pid: pid_t) {
    let key = CGKeyCode(self == .copy ? kVK_ANSI_C : kVK_ANSI_V)
    for down in [true, false] {
      let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)
      event?.flags = .maskCommand
      event?.postToPid(pid)
    }
  }

  static func acceptsText(_ pid: pid_t) async -> Bool? {
    await Task.detached(priority: .userInitiated) { focusedTextInput(pid: pid) }.value
  }
}
