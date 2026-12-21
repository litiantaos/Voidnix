import AppKit
import Bindings
import UniformTypeIdentifiers

extension NSPasteboard.PasteboardType {
  package static let voidnixSource = Self("com.litiantao.voidnix.source")
  package static let sensitive: Set<Self> = [
    Self("org.nspasteboard.TransientType"), Self("org.nspasteboard.ConcealedType"),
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
  @MainActor package convenience init?(png bytes: Data?) {
    self.init()
    guard let bytes, !bytes.isEmpty, setData(bytes, forType: .png) else { return nil }
  }
}

extension NSPasteboard {
  /// 先备好内容。等待拼接或编码期间发生了其他复制时，保留更新的内容。
  @MainActor package func writePNG(_ bytes: Data?, replacing version: Int) -> Bool {
    guard let item = NSPasteboardItem(png: bytes) else { return false }
    return writeItem(item, replacing: version)
  }
  @MainActor package func writeItem(_ item: NSPasteboardItem, replacing version: Int) -> Bool {
    guard item.setString("", forType: .voidnixSource), changeCount == version else { return false }
    clearContents()
    return writeObjects([item])
  }
}

extension Panel {
  /// 异步读取前记录目标及剪贴板代次。用户切换页面或另有复制时，旧动作不能接管粘贴板。
  package struct PasteTarget {
    let generation: Int
    let pid: pid_t
    let version: Int
  }

  package func pasteTarget() -> PasteTarget? {
    if pasteboard.name == .general {
      guard Privacy.accessibility.granted else {
        message(Privacy.accessibility.prompt, error: true)
        return nil
      }
      guard isVisible, targetPID > 0, targetPID != getpid(),
        targetPID == NSWorkspace.shared.frontmostApplication?.processIdentifier
      else { return nil }
    }
    return PasteTarget(generation: generation, pid: targetPID, version: pasteboard.changeCount)
  }

  @discardableResult package func paste(
    _ items: [NSPasteboardWriting], to target: PasteTarget,
    text: Bool, marker: NSPasteboard.PasteboardType = .voidnixSource
  ) async -> Bool {
    let system = pasteboard.name == .general
    func current() -> Bool {
      generation == target.generation && pasteboard.changeCount == target.version
        && (!system
          || (isVisible && NSWorkspace.shared.frontmostApplication?.processIdentifier == target.pid))
    }
    guard current(), !items.isEmpty else { return false }
    var send = system
    if system && text {
      let pid = target.pid
      let verdict = await Task.detached(priority: .userInitiated) { focusedTextInput(pid: pid) }
        .value
      guard current(), !Task.isCancelled else { return false }
      send = verdict ?? true
    }
    pasteboard.clearContents()
    guard pasteboard.writeObjects(items) else {
      message(localized("复制失败", "Copy failed"), error: true)
      return false
    }
    pasteboard.setString("", forType: marker)
    let version = pasteboard.changeCount
    dismiss()
    guard send else {
      if system { message(localized("已复制", "Copied")) }
      return true
    }
    // 等非激活面板退场，期间再次唤起、焦点变化或有新复制均取消按键。
    let closed = generation
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { [weak self] in
      guard let self, !isVisible, generation == closed, pasteboard.changeCount == version,
        NSWorkspace.shared.frontmostApplication?.processIdentifier == target.pid
      else { return }
      for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: 9, keyDown: down)
        event?.flags = .maskCommand
        event?.postToPid(target.pid)
      }
      message(localized("已粘贴", "Pasted"))
    }
    return true
  }
}
