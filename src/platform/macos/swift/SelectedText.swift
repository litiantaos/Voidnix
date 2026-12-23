import AppKit
import Bindings

/// 优先取辅助功能选区。目标不提供文本接口时，只在焦点进程未变的前提下尝试一次复制。
@MainActor package enum SelectedText {
  private static var copying: NSPasteboard.Name?
  private static var restored: (NSPasteboard.Name, Int)?
  package static func transient(_ board: NSPasteboard) -> Bool {
    board.name == copying || (board.name == restored?.0 && board.changeCount == restored?.1)
  }

  package static func read(_ board: NSPasteboard) async -> String? {
    #if VERIFY
      guard board.name != .general else { return nil }
      return board.string(forType: .string)
    #else
      guard board.name == .general, Privacy.accessibility.granted,
        let pid = NSWorkspace.shared.frontmostApplication?.processIdentifier, pid > 0,
        pid != getpid()
      else { return nil }
      let selection = await Task.detached(priority: .userInitiated) { focusedSelection(pid: pid) }
        .value
      return await read(
        board, selection: selection,
        focused: { NSWorkspace.shared.frontmostApplication?.processIdentifier == pid },
        send: { ClipboardCommand.copy.send(to: pid) })
    #endif
  }

  package static func read(
    _ board: NSPasteboard, selection: AxSelection? = nil, focused: () -> Bool = { true },
    send: () -> Void
  ) async -> String? {
    guard !Task.isCancelled, focused() else { return nil }
    switch selection {
    case .secure: return nil
    case .text(let value) where !value.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty:
      return value
    default: break
    }

    // 限量快照，保留每一项的所有表示。若变化期间还有新写入，禁止覆盖新值。
    guard copying == nil else { return nil }
    let version = board.changeCount
    let blocked = NSPasteboard.PasteboardType.sensitive
    var saved = [NSPasteboardItem]()
    var remaining = 16 * 1024 * 1024
    let items = board.pasteboardItems ?? []
    guard !items.isEmpty || board.types?.isEmpty != false else { return nil }
    for item in items {
      let backup = NSPasteboardItem()
      guard blocked.isDisjoint(with: item.types) else { return nil }
      for type in item.types {
        guard let data = item.data(forType: type), data.count <= remaining,
          backup.setData(data, forType: type)
        else { return nil }
        remaining -= data.count
      }
      saved.append(backup)
    }
    guard board.changeCount == version, !Task.isCancelled, focused() else { return nil }
    copying = board.name
    defer { copying = nil }
    send()
    for _ in 0..<50 {
      // 焦点转移后，新值可能属于另一应用。既不能翻译，也不能用之前的快照覆盖。
      guard focused() else { return nil }
      // 已派发的复制须完成回收，调用者取消只抛弃返回文本。
      if board.changeCount != version {
        let copied = board.changeCount
        await pause(30)
        guard board.changeCount == copied, focused() else { return nil }
        let types = board.types ?? []
        let text =
          types.contains(.fileURL) || !blocked.isDisjoint(with: types)
          ? nil : board.string(forType: .string)
        guard board.changeCount == copied, focused() else { return nil }
        board.clearContents()
        if !saved.isEmpty { board.writeObjects(saved) }
        restored = (board.name, board.changeCount)
        return Task.isCancelled ? nil : text
      }
      await pause(10)
    }
    return nil
  }
  private static func pause(_ ms: Int) async {
    await withCheckedContinuation { done in
      DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(ms)) { done.resume() }
    }
  }
}
