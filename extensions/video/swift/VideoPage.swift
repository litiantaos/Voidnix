import AppKit
import Bindings
import Launcher
import UniformTypeIdentifiers

struct VideoOptions: Codable, Sendable, Equatable {
  var defaultMode = "compress"
  var defaultQuality = "balanced"
  var defaultFormat = "mp4"
  var defaultScale = "original"
  var outputDir = ""
  var preferHardware = true
  var formats: [String] {
    switch defaultMode {
    case "extract-audio": ["m4a", "mp3"]
    case "convert": ["mp4", "mov", "mkv", "webm", "gif"]
    default: ["mp4", "mov", "mkv"]
    }
  }
  mutating func normalize() {
    if !["compress", "convert", "extract-audio"].contains(defaultMode) { defaultMode = "compress" }
    if !formats.contains(defaultFormat) { defaultFormat = formats[0] }
    if !["high", "balanced", "small"].contains(defaultQuality) { defaultQuality = "balanced" }
    if !["original", "1080", "720", "480"].contains(defaultScale) { defaultScale = "original" }
  }
  var params: EncodeParams {
    let format: OutputFormat =
      switch defaultFormat {
      case "mp3": .mp3
      case "m4a": .m4a
      case "mov": .mov
      case "mkv": .mkv
      case "webm": .webm
      case "gif": .gif
      default: .mp4
      }
    let scale: Bindings.Scale =
      switch defaultScale {
      case "1080": .p1080
      case "720": .p720
      case "480": .p480
      default: .original
      }
    return EncodeParams(
      mode: defaultMode == "compress"
        ? .compress : defaultMode == "convert" ? .convert : .extractAudio,
      format: format,
      quality: defaultQuality == "high" ? .high : defaultQuality == "small" ? .small : .balanced,
      scale: defaultMode == "extract-audio" ? .original : scale, preferHardware: preferHardware)
  }
}

extension VideoMeta {
  var columns: [String] {
    let time: String
    if durationSecs > 0, durationSecs.isFinite, durationSecs < Double(Int32.max) {
      let s = Int(durationSecs.rounded())
      time =
        s >= 3600
        ? String(format: "%d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
        : String(format: "%d:%02d", s / 60, s % 60)
    } else {
      time = "—"
    }
    return [
      width > 0 && height > 0 ? "\(width)×\(height)" : "—", time,
      videoCodec.isEmpty ? "—" : videoCodec, formatBytes(sizeBytes, empty: "—"),
    ]
  }
}

@MainActor final class VideoPage: Page {
  private unowned let panel: Panel
  private let feature: Feature
  let list = SettingsView()
  private let root: DropArea
  private let progress = ProgressGroup()
  private weak var installStatus: Button?
  private lazy var files = FilePanel(
    clear: { [weak feature] in feature?.clear() },
    append: { [weak self] in self?.choose() },
    remove: { [weak feature] in feature?.remove($0) },
    removeHint: localized("移除视频", "Remove video"))
  private var options: VideoOptions { feature.options.value }
  var body: NSView { root }
  var preferredHeight: CGFloat { list.preferredHeight }
  var summary: String {
    let n = feature.inputs.count
    return feature.inputs.prefix(2).map(\.lastPathComponent).joined(separator: " / ")
      + (n > 2 ? " +\(n-2)" : "")
  }
  private static let extensions = [
    "mp4", "m4v", "mov", "avi", "mkv", "wmv", "flv", "webm", "ts", "mts", "m2ts", "3gp", "mpg",
    "mpeg",
  ]

  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    root = DropArea(list)
    root.receive = { [weak self] in self?.add($0) ?? false }
    list.changed = { [weak feature] in feature?.selected = $0 }
    refresh()
  }
  func key(_ event: NSEvent) -> Bool {
    if event.modifierFlags.contains(.command) && event.keyCode == 9,
      let urls = panel.pasteboard.readObjects(
        forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
    {
      return add(urls)
    }
    return list.key(event)
  }
  private func add(_ urls: [URL]) -> Bool {
    guard feature.ready else { return false }
    return feature.append(urls.filter { Self.extensions.contains($0.pathExtension.lowercased()) })
  }
  private func choose(_ edit: Bool = false) {
    guard feature.ready else {
      feature.install()
      return
    }
    if edit && !feature.inputs.isEmpty {
      feature.openEditor(feature.inputs)
      return
    }
    guard edit || !feature.busy else { return }
    panel.chooseFiles(types: Self.extensions.compactMap { UTType(filenameExtension: $0) }) {
      [weak self] urls in
      guard let self else { return }
      if edit {
        feature.openEditor(urls)
      } else {
        feature.append(urls)
        panel.focus()
      }
    }
  }

  func refreshMetadata() { files.reloadColumns() }
  func updateProgress() {
    let fraction = feature.state?.fraction
    switch feature.phase {
    case .idle, .installing:
      if feature.phase == .installing {
        let label: String
        if let fraction {
          label = fraction >= 1 ? localized("解压中", "Extracting") : "\(Int(fraction * 100))%"
        } else {
          label = feature.state?.detail ?? localized("下载中…", "Downloading…")
        }
        installStatus?.label = label
      }
      if !feature.inputs.isEmpty {
        files.heading(localized("已选视频", "Selected Videos"), detail: String(feature.inputs.count))
      }
    case .running(let mode, let index):
      let title =
        switch mode {
        case .compress: localized("正在压缩", "Compressing")
        case .convert: localized("正在转换格式", "Converting")
        case .extractAudio: localized("正在提取音频", "Extracting audio")
        }
      let total = feature.inputs.count
      var detail = total > 1 ? ["\(index + 1)/\(total)"] : []
      progress.fraction = (fraction ?? 0) > 0 ? fraction : nil
      if progress.fraction == nil { detail.append(localized("准备中…", "Preparing…")) }
      files.heading(title, detail: detail.joined(separator: " · "))
    case .done:
      progress.fraction = 1
      files.heading(localized("处理完成", "Completed"), detail: "")
    }
  }
  private func sourceAction() {
    switch feature.phase {
    case .running: feature.cancel()
    case .done, .installing: break
    case .idle:
      if !feature.ready || feature.inputs.isEmpty { choose() } else { feature.begin() }
    }
  }
  private func source(_ name: String, _ group: String) -> Item {
    let text: String
    let button: NSView?
    if feature.phase == .installing {
      text = localized("正在下载 FFmpeg…", "Downloading FFmpeg…")
      let label = Button(label: "", width: 100)
      label.enabled = false
      installStatus = label
      button = NSView.toolbar(
        label,
        Button("close-line", hint: localized("取消", "Cancel")) { [weak feature] in feature?.cancel()
        }
      )
    } else if let status = feature.status {
      text =
        feature.ready
        ? localized("核心版本：FFmpeg ", "Core version: FFmpeg ")
          + (status.version.isEmpty ? "—" : status.version)
        : localized("使用前需先下载 FFmpeg", "Download FFmpeg first")
      if feature.busy {
        button =
          feature.phase == .done
          ? progress : progress.cancelling { [weak feature] in feature?.cancel() }
      } else {
        let choose = feature.ready && feature.inputs.isEmpty
        let title =
          !feature.ready
          ? localized("下载 FFmpeg", "Download FFmpeg")
          : choose ? localized("选择文件", "Select File") : localized("开始", "Start")
        button = Button.action(title, primary: !choose) { [weak self] in self?.sourceAction() }
      }
    } else {
      text = ""
      button = nil
    }
    return Item(name, text, id: "source", group: group, control: button) { [weak self] in
      self?.sourceAction()
    }
  }
  func refresh(bottom: Bool = false) {
    if feature.inputs.isEmpty {
      list.setHeader(nil)
    } else {
      files.update(
        feature.inputs, locked: feature.busy, appendable: feature.ready, bottom: bottom,
        widths: [80, 56, 48, 72],
        columns: { [weak feature] in feature?.metadata[$0]?.columns ?? ["—", "—", "—", "—"] })
      list.setHeader(files)
    }
    let o = options
    let general = localized("通用", "General")
    let params = localized("参数", "Parameters")
    let modes = [
      ("compress", localized("压缩体积", "Compress Size")),
      ("convert", localized("转换格式", "Convert Format")),
      ("extract-audio", localized("提取音频", "Extract Audio")),
    ]
    func setting(
      _ id: String, _ title: String, _ path: WritableKeyPath<VideoOptions, String>,
      _ values: [(String, String)],
      group: String? = nil
    ) -> Item {
      let button = Button.select(panel, o[keyPath: path], values) { [weak self] next in
        guard let self else { return }
        var new = options
        new[keyPath: path] = next
        new.normalize()
        feature.options.value = new
        refresh()
      }
      return Item(title, id: id, group: group ?? params, control: button)
    }

    var items = [
      setting("mode", localized("模式", "Mode"), \.defaultMode, modes, group: general),
      source(modes.first(where: { $0.0 == o.defaultMode })?.1 ?? modes[0].1, general),
    ]
    let audio = o.defaultMode == "extract-audio"
    let quality = setting(
      "quality",
      o.defaultFormat == "gif" ? localized("帧率", "Frame rate") : localized("质量", "Quality"),
      \.defaultQuality,
      [
        ("high", audio ? localized("高（192k）", "High (192k)") : localized("高", "High")),
        (
          "balanced", audio ? localized("标准（128k）", "Standard (128k)") : localized("标准", "Standard")
        ),
        ("small", audio ? localized("小体积（96k）", "Small (96k)") : localized("小体积", "Small")),
      ])
    let resolution = setting(
      "scale",
      localized("分辨率", "Resolution"), \.defaultScale,
      [
        ("original", localized("原始", "Original")), ("1080", "1080p"), ("720", "720p"),
        ("480", "480p"),
      ])
    let format = setting(
      "format",
      localized("格式", "Format"), \.defaultFormat, o.formats.map { ($0, $0.uppercased()) })
    items +=
      audio
      ? [format, quality]
      : o.defaultMode == "compress"
        ? [quality, resolution, format] : [format, quality, resolution]
    items.append(
      panel.outputRow(o.outputDir, group: localized("输出", "Output"), locked: feature.busy) {
        [weak self] path in
        self?.feature.options.value.outputDir = path
        self?.refresh()
      })
    items.append(
      Item(
        localized("剪辑", "Edit"), id: "clip", group: localized("高级", "Advanced"),
        control: Button.action(localized("打开", "Open")) { [weak self] in self?.choose(true) }))
    updateProgress()
    list.update(items, selected: feature.selected)
    if panel.activePage === self { panel.resizeForContent() }
  }
}
