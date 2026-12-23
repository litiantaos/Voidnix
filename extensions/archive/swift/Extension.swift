import AppKit
import Bindings
import Launcher

private struct Options: Codable, Sendable { var level: UInt8 = 6 }

@MainActor package final class Feature: NativeExtension {
  private let preferences: Document<Options>
  weak var panel: Panel?
  weak var page: ArchivePage?
  private var received = false

  var inputs = [URL]()
  var inventory = [URL: CatalogEntry]()
  var contents: ArchiveInfo?
  var selected = "mode"
  var packing = false
  var name = "", manual = false
  var format = CompressFormat.zip
  var password = "", unlock = ""
  var filterJunk = true, filterHidden = false
  var folder = "", extractFolder = ""
  var destination: String {
    get { packing ? folder : extractFolder }
    set { if packing { folder = newValue } else { extractFolder = newValue } }
  }
  var phase = Phase.idle
  var index = 0
  var fraction: Double?
  var inspection: Task<Void, Never>?
  var runner: Task<Void, Never>?
  var job: WorkTask?
  var waiting = false
  var cancelled = false
  enum Phase { case idle, running, done }
  var busy: Bool { phase != .idle }
  var canRun: Bool {
    guard !busy, !inputs.isEmpty, inspection == nil else { return false }
    if packing { return !name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
    return inputs.allSatisfy { inventory[$0] != nil }
  }
  package func finish() -> Task<Void, Never>? {
    inspection?.cancel()
    runner?.cancel()
    if waiting { panel?.closeOverlay() }
    guard let job else { return nil }
    return Task { await job.shutdown() }
  }
  #if VERIFY
    package var lastOutput: URL?
    package var saved = [URL]()
  #endif

  var level: UInt8 {
    get { preferences.value.level }
    set { preferences.value.level = newValue }
  }
  package init(directory: URL) async throws {
    preferences = try await Document(preferences: directory, initial: Options())
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    panel.watch(preferences) { [weak self] in self?.page?.refresh() }
  }
  package var tool: Tool {
    Tool(
      id: "archive", order: 117, name: localized("解压缩", "Archive"),
      description: localized(
        "zip / 7z 压缩与多格式解压，支持包内预览",
        "Compress zip/7z and extract many formats with in-archive preview"), icon: "file-zip-line",
      aliases: ["archive", "zip", "unzip", "rar", "7z", "tar", "压缩", "解压", "解压缩", "归档", "打包"],
      height: .fit,
      screens: [
        Screen(
          "entries", localized("压缩包文件", "Archive Files"),
          height: .fit)
      ],
      fileTypes: Self.fileTypes,
      receive: { [self] _, _, input in
        guard case .files(let files) = input, !files.isEmpty, !busy else { return .reject }
        received = true
        append(files, replace: true)
        return .show
      },
      page: { [self] panel, resume in
        if !received && !resume && !busy { clear() }
        received = false
        let page = ArchivePage(panel: panel, feature: self)
        self.page = page
        return page
      })
  }
}
