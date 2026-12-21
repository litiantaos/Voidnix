import AppKit
import Launcher

final class ImageHeader: NSView {
  let preview = Preview()
  private let files: FilePanel
  private let feature: Feature
  override var isFlipped: Bool { true }
  init(_ feature: Feature) {
    self.feature = feature
    files = FilePanel(
      clear: { [weak feature] in feature?.reset() },
      append: { [weak feature] in feature?.page?.pick() },
      remove: { [weak feature] in feature?.remove($0) },
      removeHint: localized("移除图片", "Remove image"))
    super.init(frame: .zero)
    addSubview(preview)
    addSubview(files)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  func refresh(bottom: Bool) {
    let height = (((feature.panel?.screen ?? NSScreen.main)?.frame.height ?? 800) * 0.3).rounded()
    let width = Style.contentWidth
    preview.frame = NSRect(x: 0, y: 0, width: width, height: height)
    preview.needsLayout = true
    let check: (URL) -> Bool = { [weak feature] in feature?.results[$0] != nil }
    let move: (Int, Int) -> Void = { [weak feature] in feature?.move($0, by: $1) }
    files.update(
      feature.images, locked: feature.busy, bottom: bottom, widths: [80, 64, 48],
      columns: { [weak feature] file in
        guard let info = feature?.metadata[file] else { return ["—", "—", "—"] }
        return [info.dimensions, info.size, info.format]
      }, selected: feature.current, select: { [weak feature] in feature?.select($0) },
      marked: feature.stitch ? nil : check, move: feature.stitch ? move : nil)
    files.setFrameOrigin(NSPoint(x: 0, y: height + 12))
    frame.size = NSSize(width: width, height: files.frame.maxY)
    update()
  }
  func update() {
    let title: String
    switch feature.phase {
    case .idle, .exporting: title = localized("已选图片", "Selected Images")
    case .joining: title = localized("正在拼接长图", "Stitching images")
    case .removing: title = localized("正在移除背景", "Removing background")
    case .done: title = localized("处理完成", "Completed")
    }
    files.heading(title, detail: subtitle, selected: feature.current)
    preview.update(feature)
  }
  private var subtitle: String {
    switch feature.phase {
    case .done: return ""
    case .idle, .exporting: return String(feature.images.count)
    case .joining: return localized("正在拼接…", "Stitching…")
    case .removing:
      var words = [String]()
      if feature.total > 1 { words.append("\(feature.index+1)/\(feature.total)") }
      switch feature.detail {
      case "preparing": words.append(localized("准备图片…", "Preparing image…"))
      case "uploading": words.append(localized("上传并处理中…", "Uploading and processing…"))
      case "downloading": words.append(localized("下载结果…", "Downloading result…"))
      default: words.append(localized("正在抠图…", "Removing background…"))
      }
      return words.joined(separator: " · ")
    }
  }
}
