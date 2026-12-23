import AppKit
import Bindings
import Launcher

@MainActor package final class Feature: NativeExtension {
  // .ts 也可能是 TypeScript 源码，访达不主动推荐视频处理。
  static let fileTypes = FileTypes([
    "mp4", "m4v", "mov", "avi", "mkv", "wmv", "flv", "webm", "ts", "mts", "m2ts", "3gp", "mpg",
    "mpeg",
  ]) { _, ext in ext != "ts" }
  let options: Document<VideoOptions>
  let service: VideoService
  weak var panel: Panel?
  weak var page: VideoPage?
  var editor: ClipWindow?
  private var closingEditor: Task<Void, Never>?
  private(set) var inputs = [URL]()
  private(set) var metadata = [URL: VideoMeta]()
  private(set) var status: VideoCoreStatus?
  private var received = false
  private var probing: Task<Void, Never>?
  private var checking: Task<Void, Never>?
  private var opening: Task<Void, Never>?
  var selected = "mode"
  enum Phase: Equatable {
    case idle, installing
    case running(VideoMode, Int)
    case done
  }
  var phase = Phase.idle
  var state: WorkProgress?
  var task: WorkTask?
  var runner: Task<Void, Never>?
  var cancelled = false
  var busy: Bool { phase != .idle && phase != .installing }
  var ready: Bool { status?.available == true && phase != .installing }

  package init(directory: URL) async throws {
    options = try await Document(preferences: directory, initial: VideoOptions())
    var config = options.value
    config.normalize()
    if config != options.value { options.value = config }
    service = VideoService(directory: directory.path)
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    panel.watch(options) { [weak self] in
      self?.options.value.normalize()
      self?.page?.refresh()
    }
  }
  package var tool: Tool {
    Tool(
      id: "video", order: 115, name: localized("视频处理", "Video Tools"),
      description: localized("压缩、转格式、提取音频", "Compress, convert, extract audio"), icon: "video-line",
      aliases: [
        "video", "视频", "压缩", "转码", "转换", "ffmpeg", "gif", "mp4", "webm", "音频", "提取", "compress",
        "convert",
      ],
      height: .fit,
      fileTypes: Self.fileTypes,
      receive: { [self] panel, screen, transfer in
        guard case .files(let files) = transfer, !files.isEmpty else { return .reject }
        if screen == "clip" {
          opening?.cancel()
          opening = Task { [weak self, service] in
            let value = try? await service.status()
            guard let self, !Task.isCancelled else { return }
            guard value?.available == true else {
              panel.message(
                localized(
                  "剪辑需要 FFmpeg，请先在视频处理中下载核心",
                  "Clipping needs FFmpeg — download the core in Video Tools first"),
                error: true, seconds: 5)
              return
            }
            openEditor(files)
          }
          return .external
        }
        guard !busy else {
          panel.message(localized("已有转码任务进行中", "Video processing is in progress"))
          return .reject
        }
        received = true
        clear()
        append(files)
        return .show
      },
      page: { [self] panel, resume in
        if !received && !resume && !busy { clear() }
        received = false
        let page = VideoPage(panel: panel, feature: self)
        self.page = page
        loadStatus()
        return page
      })
  }
  func loadStatus() {
    checking?.cancel()
    checking = Task { [weak self, service] in
      let value = try? await service.status()
      guard let self, !Task.isCancelled else { return }
      status =
        value ?? VideoCoreStatus(available: false, source: "none", version: "", downloading: false)
      page?.refresh()
      if ready, probing == nil { probe() }
    }
  }
  func clear() {
    guard !busy else { return }
    probing?.cancel()
    probing = nil
    metadata.removeAll()
    inputs.removeAll()
    selected = "mode"
    if !received { page?.refresh() }
  }
  @discardableResult func append(_ urls: [URL]) -> Bool {
    guard !busy else { return false }
    var seen = Set(inputs)
    let added = urls.filter { $0.isFileURL && seen.insert($0).inserted }
    guard !added.isEmpty else { return false }
    let more = !inputs.isEmpty
    inputs += added
    selected = "source"
    if !received { page?.refresh(bottom: more) }
    if ready { probe() }
    return true
  }
  func remove(_ index: Int) {
    guard !busy, inputs.indices.contains(index) else { return }
    metadata[inputs.remove(at: index)] = nil
    if inputs.isEmpty { clear() } else { page?.refresh() }
  }
  /// 探测与批处理属于扩展。页面销毁时不丢队列，也不持有文件行。
  private func probe() {
    probing?.cancel()
    let pending = inputs.filter { metadata[$0] == nil }
    guard !pending.isEmpty else {
      probing = nil
      return
    }
    probing = Task { [weak self, service] in
      for url in pending {
        if Task.isCancelled { return }
        guard self?.inputs.contains(url) == true else { continue }
        do {
          let meta = try await service.inspect(path: url.path)
          guard !Task.isCancelled, let self, inputs.contains(url) else { continue }
          metadata[url] = meta
          page?.refreshMetadata()
        } catch {
          if !Task.isCancelled, self?.inputs == [url] {
            self?.panel?.message(
              localized("无法读取视频：", "Cannot read video: ") + error.localizedDescription,
              error: true, seconds: 4)
          }
        }
      }
      if !Task.isCancelled { self?.probing = nil }
    }
  }
  func openEditor(_ files: [URL]) {
    guard !files.isEmpty else { return }
    let editor =
      editor
      ?? ClipWindow(service: service) { [weak panel] message, error in
        panel?.message(message, error: error, seconds: error ? 4 : 2)
      }
    self.editor = editor
    editor.closed = { [weak self] job in
      self?.editor = nil
      guard let job else { return }
      self?.closingEditor = Task { [previous = self?.closingEditor] in
        await job.shutdown()
        await previous?.value
      }
    }
    panel?.dismiss()
    editor.load(files)
  }
  package func finish() -> Task<Void, Never>? {
    opening?.cancel()
    checking?.cancel()
    probing?.cancel()
    runner?.cancel()
    editor?.finish()
    guard let task else { return closingEditor }
    return Task { [closingEditor] in
      await task.shutdown()
      await closingEditor?.value
    }
  }
}
