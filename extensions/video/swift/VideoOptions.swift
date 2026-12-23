import Bindings

/// 磁盘保留原有字段和字符串。菜单与编码参数共用对应的枚举值。
struct VideoOptions: Codable, Sendable, Equatable {
  struct Mode: Sendable {
    let id: String
    let value: VideoMode
    let formats: [VideoFormat]

    init(_ id: String, _ value: VideoMode) {
      self.id = id
      self.value = value
      formats = videoFormats(mode: value)
    }
  }

  static let modes = [
    Mode("compress", .compress), Mode("convert", .convert), Mode("extract-audio", .extractAudio),
  ]
  typealias Choice<Value> = (id: String, value: Value)
  private static let balanced: Choice<Quality> = ("balanced", .balanced)
  static let qualities: [Choice<Quality>] = [("high", .high), balanced, ("small", .small)]
  static let scales: [Choice<Bindings.Scale>] = [
    ("original", .original), ("1080", .p1080), ("720", .p720), ("480", .p480),
  ]

  var defaultMode = modes[0].id
  var defaultQuality = balanced.id
  var defaultFormat = modes[0].formats[0].id
  var defaultScale = scales[0].id
  var outputDir = ""
  var preferHardware = true

  var mode: Mode { Self.modes.first { $0.id == defaultMode } ?? Self.modes[0] }
  var format: VideoFormat {
    let formats = mode.formats
    return formats.first { $0.id == defaultFormat } ?? formats[0]
  }
  private var quality: Choice<Quality> {
    Self.qualities.first { $0.id == defaultQuality } ?? Self.balanced
  }
  private var scale: Choice<Bindings.Scale> {
    Self.scales.first { $0.id == defaultScale } ?? Self.scales[0]
  }

  mutating func normalize() {
    defaultMode = mode.id
    defaultFormat = format.id
    defaultQuality = quality.id
    defaultScale = scale.id
  }

  var params: EncodeParams {
    EncodeParams(
      mode: mode.value, format: format.value, quality: quality.value,
      scale: mode.value == .extractAudio ? .original : scale.value, preferHardware: preferHardware)
  }
}
