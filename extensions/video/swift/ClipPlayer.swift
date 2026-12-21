@preconcurrency import AVFoundation
import AppKit
import Bindings
import Launcher

extension CMTime {
  init(us: Int64) { self.init(value: us, timescale: 1_000_000) }
  var us: Int64 { isNumeric ? convertScale(1_000_000, method: .roundHalfAwayFromZero).value : 0 }
}

// 有些 MP4 的首个视频样本晚于 AAC，0 时刻在 edit list 的空隙中。
// 仅在精确解码失败后按轨道首尾夹取，不放宽逐帧容差。
extension AVAssetImageGenerator {
  fileprivate func frame(at time: CMTime) async throws -> (image: CGImage, actualTime: CMTime) {
    do { return try await image(at: time) } catch {
      try Task.checkCancellation()
      guard let track = try await asset.loadTracks(withMediaType: .video).first else { throw error }
      let spans = try await track.load(.segments).filter { !$0.isEmpty }.map {
        $0.timeMapping.target
      }
      guard let range = spans.first(where: { time < $0.end }) ?? spans.last else { throw error }
      let frame = try await track.load(.minFrameDuration)
      let last = frame.isNumeric && frame > .zero ? range.end - frame : range.end
      let clamped = max(range.start, min(last, time))
      guard clamped != time else { throw error }
      return try await image(at: clamped)
    }
  }
}

/// AVPlayer 只承担正在播放的片段。停住、逐帧和快速拖动时，最后一次精确定位生效。
final class ClipPlayer: NSView {
  private static let canvas = NSColor(11, 12, 14)
  private let player = AVPlayer()
  private let video = AVPlayerLayer()
  private var timeToken: Any?
  private var endToken: NSObjectProtocol?
  private var epoch = 0
  private var path = ""
  private var current: Segment?
  private var sequence: CutList?
  private var assembling: Task<Void, Never>?
  private var start: Int64 = 0
  private var seeking = false
  private var pending: (Int64, Float)?
  private var poster: CGImage?
  private(set) var visibleTime: Int64?
  #if VERIFY
    var composed: Bool { player.currentItem?.asset is AVComposition }
    var transportTime: Int64 { player.currentTime().us }
  #endif
  private var preview: Task<Void, Never>?
  private var still: AVAssetImageGenerator?
  private(set) var playing = false
  var tick: ((Int64) -> Void)?
  var ended: ((Int64) -> Void)?
  var failure: ((String) -> Void)?

  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
    layer?.backgroundColor = Self.canvas.cgColor
    layer?.masksToBounds = true
    video.player = player
    video.videoGravity = .resizeAspect
    layer?.addSublayer(video)
    player.actionAtItemEnd = .pause
    #if VERIFY
      player.isMuted = true
    #endif
    timeToken = player.addPeriodicTimeObserver(
      forInterval: CMTime(value: 1, timescale: 60), queue: .main
    ) { [weak self] time in
      MainActor.assumeIsolated { [weak self] in
        guard let self, playing, !seeking, assembling == nil else { return }
        if let sequence {
          tick?(min(time.us, sequence.duration))
          return
        }
        guard let current else { return }
        let delta = max(0, min(current.end, time.us) - current.start)
        tick?(start + Int64((Double(delta) / current.speed).rounded()))
      }
    }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func layout() {
    super.layout()
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    video.frame = bounds
    CATransaction.commit()
  }
  private func open(_ asset: AVAsset, path: String) {
    if let endToken { NotificationCenter.default.removeObserver(endToken) }
    self.path = path
    epoch &+= 1
    let revision = epoch
    seeking = false
    pending = nil
    poster = nil
    let item = AVPlayerItem(asset: asset)
    item.preferredForwardBufferDuration = 1
    player.replaceCurrentItem(with: item)
    let generator = AVAssetImageGenerator(asset: item.asset)
    generator.appliesPreferredTrackTransform = true
    generator.maximumSize = CGSize(width: 1600, height: 1000)
    generator.requestedTimeToleranceBefore = .zero
    generator.requestedTimeToleranceAfter = .zero
    still = generator
    endToken = NotificationCenter.default.addObserver(
      forName: .AVPlayerItemDidPlayToEndTime, object: item, queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated { [weak self] in
        guard let self, revision == epoch, playing, !seeking else { return }
        guard assembling == nil else { return }
        playing = false
        ended?(sequence?.duration ?? (start + (current?.duration ?? 0)))
      }
    }
  }

  func seek(_ timeline: CutList, play: Bool = false) {
    preview?.cancel()
    assembling?.cancel()
    assembling = nil
    player.pause()
    visibleTime = nil
    playing = play
    guard let index = timeline.selected, let time = timeline.sourceTime else {
      path = ""
      playing = false
      sequence = nil
      current = nil
      epoch &+= 1
      player.replaceCurrentItem(with: nil)
      still = nil
      pending = nil
      poster = nil
      needsDisplay = true
      return
    }
    guard play, timeline.segments.count > 1 else {
      seekSource(timeline, index: index, time: time)
      return
    }
    if sequence?.segments == timeline.segments && sequence?.sources == timeline.sources {
      request(timeline.cursor, rate: 1)
      return
    }
    // 编辑后按下播放时才构建接续计划。拖动和关窗使迟到的装配结果失效。
    assembling = Task { [weak self] in
      let item: AVComposition?
      do { item = try await timeline.composition() } catch {
        #if VERIFY
          if !Task.isCancelled { print("时间线回退", error) }
        #endif
        item = nil
      }
      guard let self, !Task.isCancelled else { return }
      assembling = nil
      if let item {
        open(item, path: "")
        current = nil
        sequence = timeline
        player.currentItem?.forwardPlaybackEndTime = CMTime(us: timeline.duration)
        request(timeline.cursor, rate: 1)
      } else {
        seekSource(timeline, index: index, time: time)
      }
    }
  }
  private func seekSource(_ timeline: CutList, index: Int, time: Int64) {
    let segment = timeline.segments[index]
    let file = timeline.sources[segment.source].path
    if path != file { open(AVURLAsset(url: URL(fileURLWithPath: file)), path: file) }
    current = segment
    sequence = nil
    start = timeline.offsets[index]
    player.currentItem?.forwardPlaybackEndTime = CMTime(us: segment.end)
    request(time, rate: playing ? Float(segment.speed) : 0)
  }
  private func request(_ us: Int64, rate: Float) {
    pending = (us, rate)
    video.isHidden = false
    if !seeking { flushSeek() }
  }
  private func flushSeek() {
    guard let (us, rate) = pending else { return }
    pending = nil
    seeking = true
    let revision = epoch
    player.seek(to: CMTime(us: us), toleranceBefore: .zero, toleranceAfter: .zero) {
      [weak self] complete in
      Task { @MainActor [weak self] in
        guard let self, epoch == revision else { return }
        seeking = false
        if pending != nil {
          flushSeek()
          return
        }
        guard complete else {
          if let error = player.currentItem?.error { failure?(error.localizedDescription) }
          return
        }
        if rate > 0 && playing {
          player.playImmediately(atRate: rate)
        }
      }
    }
    // 缩略图和定格帧都只在原生层解码，不经 Swift/Rust 字节复制或本地 HTTP。
    if rate == 0 {
      preview = Task { [weak self, weak generator = still] in
        do {
          try await Task.sleep(for: .milliseconds(55))
          guard let generator else { return }
          let image = try await generator.frame(at: CMTime(us: us))
          guard let self, epoch == revision, !Task.isCancelled, !playing else { return }
          poster = image.image
          visibleTime = image.actualTime.us
          video.isHidden = true
          needsDisplay = true
        } catch {
          if let self, epoch == revision, !Task.isCancelled {
            failure?((player.currentItem?.error ?? error).localizedDescription)
          }
        }
      }
    } else {
      poster = nil
      needsDisplay = true
    }
  }
  override func draw(_ dirtyRect: NSRect) {
    Self.canvas.setFill()
    bounds.fill()
    guard let poster, let ctx = NSGraphicsContext.current?.cgContext else { return }
    let w = CGFloat(poster.width)
    let h = CGFloat(poster.height)
    let k = min(bounds.width / w, bounds.height / h)
    ctx.draw(
      poster,
      in: NSRect(
        x: bounds.midX - w * k / 2, y: bounds.midY - h * k / 2, width: w * k, height: h * k))
  }
  var hasFrame: Bool { poster != nil && visibleTime != nil && !seeking && pending == nil }
  func stop() {
    assembling?.cancel()
    assembling = nil
    playing = false
    pending = nil
    player.pause()
    preview?.cancel()
  }
  func finish() {
    stop()
    epoch &+= 1
    if let timeToken {
      player.removeTimeObserver(timeToken)
      self.timeToken = nil
    }
    if let endToken {
      NotificationCenter.default.removeObserver(endToken)
      self.endToken = nil
    }
    player.replaceCurrentItem(with: nil)
    video.player = nil
    still?.cancelAllCGImageGeneration()
    still = nil
    poster = nil
  }
}

/// 限制的是整个时间轴的缩略图数量。每次只向系统请求一张缩小的图。
func filmstrip(_ meta: ClipMeta, count: Int) async -> [CGImage] {
  let asset = AVURLAsset(url: URL(fileURLWithPath: meta.path))
  let generator = AVAssetImageGenerator(asset: asset)
  generator.appliesPreferredTrackTransform = true
  generator.maximumSize = CGSize(width: 160, height: 100)
  let interval = max(1, meta.durationUs / Int64(count))
  generator.requestedTimeToleranceBefore = CMTime(us: interval / 2)
  generator.requestedTimeToleranceAfter = CMTime(us: interval / 2)
  var frames: [CGImage] = []
  for i in 0..<count {
    if Task.isCancelled { break }
    let t = CMTime(us: Int64(i) * interval)
    if let (image, _) = try? await generator.image(at: t) { frames.append(image) }
  }
  return frames
}
