import AppKit
import ExtScreenshotObjC
import Launcher
import ScreenCaptureKit

struct CaptureOptions: Codable, Sendable {
  var savePath = ""
  var recordFps = 30
  var recordSystemAudio = true
  var recordMicrophone = false
  var openClipAfterRecord = true
  var lastSelection: NSRect?

  func outputDirectory() throws -> URL {
    let path = savePath.trimmingCharacters(in: .whitespacesAndNewlines)
    let url =
      path.isEmpty
      ? URL.downloadsDirectory
      : URL(fileURLWithPath: (path as NSString).expandingTildeInPath, isDirectory: true)
    // 用户选择的输出目录可以是链接或外置卷。
    try FileManager.default.createDirectory(
      at: url, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    return url
  }
}

struct RecordingRequest: Sendable {
  let display: CGDirectDisplayID
  let selection: NSRect
  let scale: CGFloat
  let options: CaptureOptions
}

private struct RecordingError: LocalizedError {
  let reason: String
  var errorDescription: String? { reason }
}

/// 倒计时、调用系统和文件收尾共用一个状态。停止只发一次，收尾结果只消费一次。
@MainActor final class Recording {
  enum Phase: Equatable {
    case idle
    case countdown(Int)
    case starting, cancelling, recording, stopping
  }
  struct End {
    let success: Bool
    let duration: Int64
    let detail: String
  }
  private static weak var owner: Recording?
  private static let bridge: Void = voidnix_record_set_finish_callback { ok, ms, error in
    let result = End(
      success: ok != 0, duration: ms, detail: error.map { String(cString: $0) } ?? "")
    Task { @MainActor in Recording.owner?.completed(result) }
  }

  private(set) var phase = Phase.idle { didSet { changed?() } }
  private(set) var started: Date?
  private var startup: Task<Void, Never>?
  private var pending: End?
  private var staging: URL?
  private var options = CaptureOptions()
  var changed: (() -> Void)?
  var failed: ((String) -> Void)?
  var saved: ((URL, End, Bool) -> Void)?
  var busy: Bool { phase != .idle }
  private var stopped: CheckedContinuation<Void, Never>?
  func waitUntilIdle() async {
    guard busy else { return }
    await withCheckedContinuation { stopped = $0 }
  }
  #if VERIFY
    var sample: ((URL) async throws -> Void)?
    var delay: Duration = .milliseconds(10)
  #endif

  func begin(_ request: RecordingRequest) {
    guard !busy, Self.owner == nil else { return }
    guard request.selection.width >= 8, request.selection.height >= 8 else {
      failed?(localized("录制区域过小", "Region is too small"))
      return
    }
    options = request.options
    Self.owner = self
    phase = .countdown(3)
    startup = Task { [self] in
      defer { startup = nil }
      do {
        for n in [2, 1, 0] {
          #if VERIFY
            try await Task.sleep(for: delay)
          #else
            try await Task.sleep(for: .seconds(1))
          #endif
          try Task.checkCancellation()
          if n > 0 { phase = .countdown(n) }
        }
        phase = .starting
        let url = try options.outputDirectory().appendingPathComponent(
          ".voidnix-native-\(UUID().uuidString).mp4")
        #if VERIFY
          guard let sample else { throw RecordingError(reason: "验证环境禁止采集真实屏幕") }
          try await sample(url)
        #else
          _ = Self.bridge
          try await Task.detached(priority: .userInitiated) {
            var error = [CChar](repeating: 0, count: 2048)
            let r = request.selection
            let opts = request.options
            let ok = voidnix_record_start(
              request.display, r.minX, r.minY, r.width, r.height, request.scale,
              Int32(clamping: max(1, min(120, opts.recordFps))), opts.recordSystemAudio,
              opts.recordMicrophone, url.path, &error, 2048)
            if !ok {
              let message = error.withUnsafeBufferPointer { String(cString: $0.baseAddress!) }
              throw RecordingError(reason: message)
            }
          }.value
        #endif
        // 录屏桥只在启动成功时交付文件，失败时不能删除已有的同名文件。
        staging = url
        if phase == .cancelling {
          #if !VERIFY
            voidnix_record_abort()
          #endif
          reset(discard: true)
          return
        }
        started = Date()
        phase = .recording
        if let pending { completed(pending) }
      } catch {
        let cancelled = Task.isCancelled || phase == .cancelling
        reset(discard: true)
        if !cancelled { failed?(error.localizedDescription) }
      }
    }
  }
  func stop() {
    switch phase {
    case .countdown:
      startup?.cancel()
    case .starting:
      phase = .cancelling
    case .recording:
      phase = .stopping
      #if !VERIFY
        voidnix_record_stop()
      #endif
    case .idle, .cancelling, .stopping: break
    }
  }
  func completed(_ result: End) {
    if phase == .starting {
      pending = result
      return
    }
    guard phase == .recording || phase == .stopping, let staging else { return }
    let sendToClip = options.openClipAfterRecord
    guard (try? staging.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0) ?? 0 > 0 else {
      reset(discard: true)
      failed?(result.detail.isEmpty ? localized("录屏失败", "Recording failed") : result.detail)
      return
    }
    // SCK 已经停止写入。即使报错也保留非空文件，不覆盖已有录屏。
    let prefix = "recording_\(Int64(Date().timeIntervalSince1970 * 1000))"
    do {
      let folder = staging.deletingLastPathComponent()
      var target = folder.appendingPathComponent(prefix + ".mp4")
      var suffix = 0
      while FileManager.default.fileExists(atPath: target.path) {
        suffix += 1
        target = folder.appendingPathComponent("\(prefix)-\(suffix).mp4")
      }
      try FileManager.default.moveItem(at: staging, to: target)
      reset(discard: false)
      saved?(target, result, sendToClip)
    } catch {
      reset(discard: false)
      failed?("\(error.localizedDescription) · \(staging.path)")
    }
  }
  private func reset(discard: Bool) {
    if discard, let staging { try? FileManager.default.removeItem(at: staging) }
    staging = nil
    pending = nil
    started = nil
    Self.owner = nil
    phase = .idle
    stopped?.resume()
    stopped = nil
  }
}
