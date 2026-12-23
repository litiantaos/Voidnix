import AppKit
import Bindings
import Launcher

struct ImageOptions: Codable, Sendable {
  var defaultTool = "removeBg"
  var outputDir = ""
  var removeBgEngine = "vision"
  var briaToken = ""
  var briaMaxEdge: UInt32 = 2048
}

@MainActor package final class Feature: NativeExtension {
  static let fileTypes = FileTypes([
    "png", "jpg", "jpeg", "heic", "heif", "webp", "tiff", "tif", "bmp", "gif",
  ])
  let options: Document<ImageOptions>
  weak var panel: Panel?
  weak var page: ImagePage?
  private var received = false

  let cache = FileManager.default.temporaryDirectory.appendingPathComponent(
    "voidnix-native-images-" + UUID().uuidString, isDirectory: true)
  var images = [URL]()
  var metadata = [URL: Metadata]()
  var current: URL?
  var results = [URL: URL]()
  var combined: URL?
  var stitch = false
  var vertical = true { didSet { if vertical != oldValue { invalidate() } } }
  var gap: Int32 = 0 { didSet { if gap != oldValue { invalidate() } } }
  var edge: UInt32 = 500 { didSet { if edge != oldValue { invalidate() } } }
  var phase = Phase.idle
  var busy: Bool { phase != .idle }
  var pending: [URL] { images.filter { results[$0] == nil } }
  var engine: String { options.value.removeBgEngine }
  var probe: Task<Void, Never>?
  var runner: Task<Void, Never>?
  var transfer: WorkTask?
  var selected: String = "tool"
  var index = 0, total = 0
  var detail = ""
  enum Phase { case idle, removing, joining, done, exporting }
  package init(directory: URL) async throws {
    options = try await Document(
      preferences: directory, initial: ImageOptions(), credentials: ["briaToken": \.briaToken])
    stitch = options.value.defaultTool == "stitch"
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    options.failure = { [weak panel] reason in panel?.message(reason, error: true) }
  }
  package var tool: Tool {
    Tool(
      id: "image", order: 116, name: localized("图片处理", "Image Tools"),
      description: localized("移除背景、拼接长图", "Remove background and stitch images"),
      icon: "image-edit-line",
      aliases: [
        "image", "图片", "抠图", "背景", "去背景", "remove", "bg", "nobg", "透明", "matting", "segmentation",
        "拼接", "长图", "stitch", "合并", "拼图",
      ],
      height: .fit, screens: [.settings()],
      fileTypes: Self.fileTypes,
      receive: { [self] panel, _, input in
        guard case .files(let files) = input, !files.isEmpty, !busy else { return .reject }
        accept(files)
        received = true
        return .show
      },
      page: { [self] panel, resume in
        if !received && !resume && !busy { reset() }
        received = false
        let page = ImagePage(panel: panel, feature: self)
        self.page = page
        return page
      })
  }

  func accept(_ urls: [URL]) {
    guard !busy, !urls.isEmpty else { return }
    if urls.count > 1 { reset() }
    stitch = urls.count > 1
    append(urls)
    current = urls.first
  }

  func append(_ urls: [URL]) {
    guard !busy else { return }
    var unique = Set(images)
    let added = urls.filter { $0.isFileURL && unique.insert($0).inserted }
    guard !added.isEmpty else { return }
    let bottom = !images.isEmpty
    invalidate()
    images += added
    if !stitch || current == nil { current = added[0] }
    selected = "source"
    page?.refresh(select: "source", bottom: bottom)
    readMetadata()
  }

  private func readMetadata() {
    probe?.cancel()
    let inputs = images.filter { metadata[$0] == nil }
    probe = Task { [weak self] in
      for url in inputs {
        let info = await Metadata.probe(url)
        guard let self, !Task.isCancelled else { return }
        metadata[url] = info
        if info == nil && images.count == 1 {
          panel?.message(localized("无法读取图片", "Cannot read image"), error: true)
        }
        if page?.config == false { page?.updateMedia() }
      }
      if !Task.isCancelled { self?.probe = nil }
    }
  }

  func select(_ url: URL) {
    guard phase != .joining && phase != .removing, images.contains(url), current != url else {
      return
    }
    current = url
    page?.updateMedia()
  }

  func move(_ i: Int, by amount: Int) {
    guard !busy, images.indices.contains(i), images.indices.contains(i + amount) else { return }
    images.swapAt(i, i + amount)
    invalidate()
    page?.refresh()
  }
  func remove(_ i: Int) {
    guard !busy, images.indices.contains(i) else { return }
    let file = images.remove(at: i)
    invalidate()
    if let old = results.removeValue(forKey: file) { discard(old) }
    metadata[file] = nil
    if current == file { current = images.isEmpty ? nil : images[min(i, images.count - 1)] }
    if probe != nil { readMetadata() }
    page?.refresh()
  }

  func invalidate() {
    if let combined { discard(combined) }
    combined = nil
  }
  func discard(_ target: URL) {
    guard
      target.deletingLastPathComponent().standardizedFileURL.path == cache.standardizedFileURL.path
    else { return }
    try? FileManager.default.removeItem(at: target)
  }
  func clearResults() {
    for result in results.values { discard(result) }
    results.removeAll()
  }
  func engineChanged() {
    if phase != .removing && phase != .exporting { clearResults() }
    page?.refresh()
  }
  func reset() {
    guard !busy else { return }
    probe?.cancel()
    probe = nil
    current = nil
    images.removeAll()
    metadata.removeAll()
    invalidate()
    clearResults()
    selected = "tool"
    page?.refresh(select: selected)
  }
  package func finish() -> Task<Void, Never>? {
    runner?.cancel()
    probe?.cancel()
    return Task { [transfer, runner, cache] in
      await transfer?.shutdown()
      await runner?.value
      await Task.detached { try? FileManager.default.removeItem(at: cache) }.value
    }
  }
}
