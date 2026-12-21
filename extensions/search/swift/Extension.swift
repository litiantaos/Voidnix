import AppKit
import Bindings
import Launcher

package typealias Feature = SearchService
@MainActor package final class SearchService: NativeExtension {
  package convenience init(directory: URL) throws {
    try self.init(
      FileIndex(path: directory.privateDirectory().appendingPathComponent("usage.db").path))
  }
  package var tool: Tool {
    Tool(
      id: "search", order: 999, name: localized("搜索", "Search"),
      description: localized("找应用、找文件", "Find apps and files"), icon: "search-line", aliases: [],
      searchField: .standard, hidden: true,
      search: { [index] input, token, _ in
        SearchBatch(hits: index.lookup(input: input, ticket: token), pending: nil)
      })
  }
  package let index: FileIndex
  private var refreshed = Date.distantPast
  private var refreshing = false
  private var fullDisk: Bool?
  package init(_ index: FileIndex) { self.index = index }
  package func connect(_ panel: Panel, desktop: Desktop) {
    panel.action["search"] = { [weak panel, index] hit in
      guard let panel else { return }
      let url = URL(fileURLWithPath: hit.identity, isDirectory: hit.kind != .file)
      guard FileManager.default.fileExists(atPath: hit.identity), NSWorkspace.shared.open(url)
      else {
        panel.message(localized("无法打开「" + hit.title + "」", "Cannot open “" + hit.title + "”"))
        return
      }
      panel.dismiss()
      DispatchQueue.global(qos: .utility).async { try? index.opened(path: hit.identity) }
    }
    guard desktop.live else { return }
    panel.onShow = { [weak self, weak panel] in if let panel { self?.refresh(panel) } }
    Task { [weak panel, index] in
      let _ = await Task.detached(priority: .userInitiated) { index.discoverApps() }.value
      if panel?.currentTool == nil { panel?.reload() }
    }
  }
  private func refresh(_ panel: Panel) {
    guard !refreshing else { return }
    let allow = Privacy.files.granted
    let first = fullDisk != allow
    guard first || Date().timeIntervalSince(refreshed) > 60 else { return }
    refreshed = Date()
    refreshing = true
    Task { [weak panel, index] in
      fullDisk = await Task.detached(priority: .utility) { () -> Bool? in
        if first {
          do { _ = try index.watch(fullDisk: allow) } catch {
            NSLog("文件索引监听不可用，将在下次唤起时重试")
            return nil
          }
        }
        index.refreshUsage(fullDisk: allow)
        return allow
      }.value
      refreshing = false
      if panel?.currentTool == nil { panel?.reload() }
    }
  }
}
