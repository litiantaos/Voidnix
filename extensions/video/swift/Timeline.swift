import Bindings
import Foundation

/// 交互只用整数微秒。素材边界是源帧区间，出点不属于这一段。
struct FrameGrid: Equatable {
  let numerator, denominator: Int64
  init(_ num: UInt32, _ den: UInt32) {
    numerator = num > 0 && den > 0 ? Int64(num) : 30
    denominator = num > 0 && den > 0 ? Int64(den) : 1
  }
  func frame(_ us: Int64) -> Int64 { scaled(us, numerator, 1_000_000 * denominator) }
  func time(_ frame: Int64) -> Int64 { scaled(frame, 1_000_000 * denominator, numerator) }
  func code(_ us: Int64) -> String {
    let f = frame(us)
    let seconds = time(f) / 1_000_000
    let fps = max(1, (numerator + denominator / 2) / denominator)
    return String(
      format: "%02lld:%02lld:%02lld:%02lld", seconds / 3600, seconds / 60 % 60, seconds % 60,
      f % fps)
  }
}
private func scaled(_ x: Int64, _ multiplier: Int64, _ divisor: Int64) -> Int64 {
  guard divisor > 0, x > 0 else { return 0 }
  return Int64(clamping: (Int128(x) * Int128(multiplier) + Int128(divisor / 2)) / Int128(divisor))
}
struct Segment: Equatable {
  let source: Int
  let grid: FrameGrid
  var frames: Range<Int64>
  // 现版八档速度都是 1/4 倍的整数倍。
  static let speeds: [Int64] = [1, 2, 3, 4, 6, 8, 12, 16]
  var rate: Int64 = 4
  var speed: Double { Double(rate) / 4 }
  var duration: Int64 { max(1, scaled(grid.time(frames.upperBound - frames.lowerBound), 4, rate)) }
  var start: Int64 { grid.time(frames.lowerBound) }
  var end: Int64 { grid.time(frames.upperBound) }
  init(_ index: Int, _ meta: ClipMeta) {
    source = index
    grid = FrameGrid(meta.fpsNum, meta.fpsDen)
    frames = 0..<max(1, grid.frame(meta.durationUs))
  }
  func frameAt(_ offset: Int64) -> Int64 {
    min(frames.upperBound, max(frames.lowerBound, grid.frame(start + scaled(offset, rate, 4))))
  }
  func part(_ lo: Int64, _ hi: Int64) -> Segment? {
    let a = max(lo, frames.lowerBound)
    let b = min(hi, frames.upperBound)
    guard b > a else { return nil }
    var copy = self
    copy.frames = a..<b
    return copy
  }
}

struct CutList {
  let sources: [ClipMeta]
  private(set) var segments: [Segment]
  private(set) var cursor: Int64 = 0
  private(set) var markIn: Int64?
  private(set) var markOut: Int64?
  private(set) var pending = [Range<Int64>]()
  private var silenceSource: Int?
  private(set) var offsets: [Int64] = [0]
  var duration: Int64 { offsets.last ?? 0 }
  var selected: Int? { locate(cursor) }
  var current: Segment? { selected.map { segments[$0] } }
  var sourceTime: Int64? {
    guard let i = selected else { return nil }
    let segment = segments[i]
    return segment.grid.time(
      min(segment.frames.upperBound - 1, segment.frameAt(cursor - offsets[i])))
  }
  /// 光标映射用 Double。给最慢的 1/4 倍速、末帧对齐和逐段取整留出空间。
  static func canRepresent(_ sources: [ClipMeta]) -> Bool {
    var total: Int128 = 0
    for meta in sources {
      let grid = FrameGrid(meta.fpsNum, meta.fpsDen)
      guard meta.durationUs > 0, grid.numerator <= 1_000_000 * grid.denominator else {
        return false
      }
      total += Int128(meta.durationUs) + Int128(grid.time(1)) + Int128(grid.frame(meta.durationUs))
      if total * 4 >= 1 << 53 { return false }
    }
    return !sources.isEmpty
  }
  init(_ sources: [ClipMeta]) {
    self.sources = sources
    segments = sources.enumerated().map { Segment($0.offset, $0.element) }
    recalculate(0)
  }
  private mutating func recalculate(_ time: Int64) {
    offsets = [0]
    for seg in segments { offsets.append(offsets.last! + seg.duration) }
    clear()
    discardSilence()
    seek(time)
  }
  func locate(_ time: Int64) -> Int? {
    guard !segments.isEmpty else { return nil }
    var low = 0
    var high = segments.count - 1
    while low < high {
      let mid = (low + high) / 2
      if offsets[mid + 1] <= time { low = mid + 1 } else { high = mid }
    }
    return low
  }
  mutating func seek(_ time: Int64) { cursor = min(duration, max(0, time)) }
  mutating func jump(_ index: Int) { if segments.indices.contains(index) { seek(offsets[index]) } }
  mutating func tab(_ direction: Int) {
    guard let i = selected else { return }
    jump((i + direction + segments.count) % segments.count)
  }
  mutating func step(_ direction: Int) {
    guard let s = current else { return }
    let dt = scaled(1_000_000 * s.grid.denominator, s.rate, 4 * s.grid.numerator)
    seek(cursor + Int64(direction) * dt)
  }
  mutating func mark(_ first: Bool) {
    if first {
      markIn = cursor
      if let markOut, markOut <= cursor { self.markOut = nil }
    } else {
      markOut = cursor
      if let markIn, markIn >= cursor { self.markIn = nil }
    }
  }
  mutating func clear() {
    markIn = nil
    markOut = nil
  }
  mutating func split() {
    guard let i = selected else { return }
    let s = segments[i]
    let f = s.frameAt(cursor - offsets[i])
    guard let a = s.part(s.frames.lowerBound, f), let b = s.part(f, s.frames.upperBound) else {
      return
    }
    segments.replaceSubrange(i...i, with: [a, b])
    recalculate(cursor)
  }
  mutating func remove(_ index: Int? = nil) {
    if index == nil, let markIn, let markOut {
      var next = [Segment]()
      for (i, s) in segments.enumerated() {
        let t = offsets[i]
        if offsets[i + 1] <= markIn || t >= markOut {
          next.append(s)
          continue
        }
        if t < markIn, let left = s.part(s.frames.lowerBound, s.frameAt(markIn - t)) {
          next.append(left)
        }
        if offsets[i + 1] > markOut, let right = s.part(s.frameAt(markOut - t), s.frames.upperBound)
        {
          next.append(right)
        }
      }
      segments = next
      recalculate(markIn)
    } else if let i = index ?? selected, segments.indices.contains(i) {
      let t = offsets[i]
      segments.remove(at: i)
      recalculate(t)
    }
  }
  mutating func move(_ from: Int, _ to: Int) {
    guard segments.indices.contains(from), segments.indices.contains(to), from != to else { return }
    let s = segments.remove(at: from)
    segments.insert(s, at: to)
    recalculate(cursor)
  }
  mutating func changeSpeed(_ delta: Int) {
    guard let index = selected, let i = Segment.speeds.firstIndex(of: segments[index].rate) else {
      return
    }
    speed(Segment.speeds[max(0, min(Segment.speeds.count - 1, i + delta))])
  }
  mutating func speed(_ rate: Int64) {
    guard let i = selected, Segment.speeds.contains(rate) else { return }
    segments[i].rate = rate
    recalculate(cursor)
  }
  mutating func silence(_ ranges: [SilenceRange], source: Int) {
    pending = ranges.compactMap {
      guard $0.startUs >= 0, $0.endUs > $0.startUs, $0.endUs - $0.startUs >= 420_000 else {
        return nil
      }
      let a = $0.startUs + 150_000
      let b = $0.endUs - 150_000
      return a..<b
    }
    silenceSource = source
  }
  func cuts(at index: Int) -> [Range<Int64>] {
    guard segments.indices.contains(index), segments[index].source == silenceSource else {
      return []
    }
    let s = segments[index]
    return pending.compactMap { cut in
      let a = max(cut.lowerBound, s.start)
      let b = min(cut.upperBound, s.end)
      guard b > a else { return nil }
      let lo = offsets[index] + scaled(a - s.start, 4, s.rate)
      return lo..<(offsets[index] + scaled(b - s.start, 4, s.rate))
    }
  }
  mutating func discardSilence() {
    pending = []
    silenceSource = nil
  }
  mutating func applySilence() {
    guard let source = silenceSource else { return }
    var next = [Segment]()
    for s in segments {
      guard s.source == source else {
        next.append(s)
        continue
      }
      var a = s.frames.lowerBound
      for cut in pending {
        if let keep = s.part(a, s.grid.frame(cut.lowerBound)) { next.append(keep) }
        a = max(a, s.grid.frame(cut.upperBound))
        if a >= s.frames.upperBound { break }
      }
      if let tail = s.part(a, s.frames.upperBound) { next.append(tail) }
    }
    segments = next
    recalculate(cursor)
  }
  func request(destination: URL?, mode: String = "precise", height: UInt32 = 0) -> ClipExportRequest
  {
    let clips = segments.map { s in
      ClipSegmentRequest(path: sources[s.source].path, inUs: s.start, outUs: s.end, speed: s.speed)
    }
    return ClipExportRequest(
      segments: clips, outputPath: destination?.path, mode: mode, targetHeight: height)
  }
}
