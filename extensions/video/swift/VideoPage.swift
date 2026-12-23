import AppKit
import Bindings
import Launcher

extension VideoOptions.Mode {
  fileprivate var title: String {
    switch value {
    case .compress: localized("压缩体积", "Compress Size")
    case .convert: localized("转换格式", "Convert Format")
    case .extractAudio: localized("提取音频", "Extract Audio")
    }
  }
}

extension Quality {
  fileprivate func title(audio: Bool) -> String {
    let label =
      switch self {
      case .high: localized("高", "High")
      case .balanced: localized("标准", "Standard")
      case .small: localized("小体积", "Small")
      }
    guard audio else { return label }
    let rate = videoAudioKbps(quality: self, compress: false)
    return label + localized("（\(rate)k）", " (\(rate)k)")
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
    return feature.append(urls.filter(Feature.fileTypes.contains))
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
    panel.chooseFiles(types: Feature.fileTypes) { [weak self] urls in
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

    let mode = o.mode
    var items = [
      setting(
        "mode", localized("模式", "Mode"), \.defaultMode,
        VideoOptions.modes.map { ($0.id, $0.title) }, group: general),
      source(mode.title, general),
    ]
    let audio = mode.value == .extractAudio
    let quality = setting(
      "quality",
      o.format.value == .gif ? localized("帧率", "Frame rate") : localized("质量", "Quality"),
      \.defaultQuality, VideoOptions.qualities.map { ($0.id, $0.value.title(audio: audio)) })
    let resolution = setting(
      "scale", localized("分辨率", "Resolution"), \.defaultScale,
      VideoOptions.scales.map {
        ($0.id, $0.value == .original ? localized("原始", "Original") : $0.id + "p")
      })
    let format = setting(
      "format", localized("格式", "Format"), \.defaultFormat,
      mode.formats.map { ($0.id, $0.id.uppercased()) })
    switch mode.value {
    case .extractAudio: items += [format, quality]
    case .compress: items += [quality, resolution, format]
    case .convert: items += [format, quality, resolution]
    }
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
