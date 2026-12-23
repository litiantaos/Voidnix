import AppKit

extension Panel {
  private static let pasteDelay: DispatchTimeInterval = .milliseconds(200)

  package enum PasteContent {
    case text(String, concealed: Bool = false)
    case image(NSPasteboardItem)
    case files([URL])
  }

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
    _ content: PasteContent, to target: PasteTarget,
    marker: NSPasteboard.PasteboardType = .voidnixSource
  ) async -> Bool {
    let system = pasteboard.name == .general
    func current() -> Bool {
      generation == target.generation && pasteboard.changeCount == target.version
        && (!system
          || (isVisible && NSWorkspace.shared.frontmostApplication?.processIdentifier == target.pid))
    }
    guard current() else { return false }
    var send = system
    if system, case .text = content {
      let verdict = await ClipboardCommand.acceptsText(target.pid)
      guard current(), !Task.isCancelled else { return false }
      send = verdict ?? true
    }
    let written: Bool
    switch content {
    case .text(let text, let concealed):
      let item = NSPasteboardItem(text: text, concealed: concealed)
      written = pasteboard.writeItem(item, replacing: target.version, marker: marker)
    case .image(let item):
      written = pasteboard.writeItem(item, replacing: target.version, marker: marker)
    case .files(let urls):
      guard !urls.isEmpty else { return false }
      written = pasteboard.writeFiles(urls, replacing: target.version, marker: marker)
    }
    guard written else {
      message(localized("复制失败", "Copy failed"), error: true)
      return false
    }
    let version = pasteboard.changeCount
    dismiss()
    guard send else {
      if system { message(localized("已复制", "Copied")) }
      return true
    }
    // 等非激活面板退场，期间再次唤起、焦点变化或有新复制均取消按键。
    let closed = generation
    DispatchQueue.main.asyncAfter(deadline: .now() + Self.pasteDelay) { [weak self] in
      guard let self, !isVisible, generation == closed, pasteboard.changeCount == version,
        NSWorkspace.shared.frontmostApplication?.processIdentifier == target.pid
      else { return }
      ClipboardCommand.paste.send(to: target.pid)
      message(localized("已粘贴", "Pasted"))
    }
    return true
  }
}
