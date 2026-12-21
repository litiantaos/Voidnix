@preconcurrency import AVFoundation
import Foundation

/// 把一组切点映射到同一个 AVPlayerItem，每一刀只切换媒体区间，不重启声音时钟。
/// 相机方向不同时保留源文件逐段播放，避免把第一条轨道的旋转应用到别的素材。
extension CutList {
  @MainActor func composition() async throws -> AVComposition {
    let result = AVMutableComposition()
    guard
      let video = result.addMutableTrack(
        withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid)
    else { throw CocoaError(.fileReadUnknown) }
    video.naturalTimeScale = 1_000_000
    let audio = result.addMutableTrack(
      withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid)
    audio?.naturalTimeScale = 1_000_000
    // AVAssetTrack 不持有父资源，合成完成前要同时保留源 AVURLAsset。
    var tracks = [Int: (AVURLAsset, AVAssetTrack, AVAssetTrack?)]()
    for (i, segment) in segments.enumerated() {
      try Task.checkCancellation()
      let source = segment.source
      if tracks[source] == nil {
        let meta = sources[source]
        let asset = AVURLAsset(url: URL(fileURLWithPath: meta.path))
        guard let track = try await asset.loadTracks(withMediaType: .video).first else {
          throw CocoaError(.fileReadCorruptFile)
        }
        let transform = try await track.load(.preferredTransform)
        if tracks.isEmpty {
          video.preferredTransform = transform
        } else if video.preferredTransform != transform {
          throw CocoaError(.fileReadUnsupportedScheme)
        }
        let sound = try await asset.loadTracks(withMediaType: .audio).first
        tracks[source] = (asset, track, sound)
      }
      guard let (_, picture, sound) = tracks[source] else { throw CocoaError(.fileReadUnknown) }
      let range = CMTimeRange(start: CMTime(us: segment.start), end: CMTime(us: segment.end))
      let at = CMTime(us: offsets[i])
      try video.insertTimeRange(range, of: picture, at: at)
      if let sound, let audio { try audio.insertTimeRange(range, of: sound, at: at) }
      if segment.rate != 4 || range.duration.us != segment.duration {
        result.scaleTimeRange(
          CMTimeRange(start: at, duration: range.duration), toDuration: CMTime(us: segment.duration)
        )
      }
      if i % 32 == 31 { await Task.yield() }
    }
    return result
  }
}
