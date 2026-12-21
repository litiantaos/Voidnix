import AppKit

/// 动作与信息都绑定打开时的文件。下拉菜单负责焦点、键鼠、辅助功能和退场。
extension Panel {
  package var hasActions: Bool { overlay?.dropdown?.header is FileInfo }
  #if VERIFY
    package var metadataReady: Bool { (overlay?.dropdown?.header as? FileInfo)?.loaded == true }
  #endif
  func showActions() {
    guard overlay == nil, currentTool == nil, ready, let row = results.selected, let url = row.path,
      let contentView
    else { return }
    let header = FileInfo(title: row.title, url: url, app: row.group == .application)
    let items = [
      Choice(localized("在访达中打开", "Reveal in Finder"), "folder-open-line") { [weak self] in
        self?.fileAction(url, copyPath: false)
      },
      Choice(localized("复制路径", "Copy Path"), "file-copy-line") { [weak self] in
        self?.fileAction(url, copyPath: true)
      },
    ]
    let layer = Overlay(frame: contentView.bounds)
    layer.dropdown = Dropdown(items, selected: 0, popup: layer, header: header)
    mount(layer)
  }
  private func fileAction(_ url: URL, copyPath: Bool) {
    guard FileManager.default.fileExists(atPath: url.path) else {
      message(localized("文件已移走或删除", "File moved or deleted"), error: true)
      return
    }
    if copyPath {
      copy(url.path, notice: localized("已复制路径", "Path copied"))
    } else {
      dismiss()
      NSWorkspace.shared.activateFileViewerSelecting([url])
    }
  }
}

private final class FileInfo: View {
  private static let inset = Style.menuInset + Style.inset
  private static let line: CGFloat = 24
  private let heading: ParagraphLabel
  private var rows: [(String, String)] = []
  var loaded: Bool { !rows.isEmpty }

  @concurrent private static func metadata(_ url: URL, app: Bool) async -> [String] {
    let values = try? url.resourceValues(forKeys: [
      .fileSizeKey, .creationDateKey, .contentModificationDateKey,
    ])
    let date = DateFormatter()
    date.locale = Locale(identifier: "en_US_POSIX")
    date.dateFormat = "yyyy-MM-dd HH:mm"
    func formatted(_ d: Date?) -> String { d.map(date.string(from:)) ?? "—" }
    let item = NSMetadataItem(url: url)
    let lastOpened = item?.value(forAttribute: NSMetadataItemLastUsedDateKey) as? Date
    let bytes =
      (item?.value(forAttribute: NSMetadataItemFSSizeKey) as? NSNumber)?.int64Value
      ?? values?.fileSize.map(Int64.init)
    var info = [formatBytes(bytes ?? 0, empty: "—")]
    if app {
      let version =
        Bundle(url: url)?.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
      info.append(version ?? "—")
    }
    info += [
      formatted(values?.creationDate), formatted(values?.contentModificationDate),
      formatted(lastOpened),
    ]
    return info
  }

  init(title: String, url: URL, app: Bool) {
    var fields = [localized("大小", "Size")]
    if app { fields.append(localized("版本", "Version")) }
    fields += [
      localized("创建时间", "Created"), localized("修改时间", "Modified"), localized("上次打开", "Last Opened"),
    ]
    let pad = Self.inset
    let width = min(384, max(256, ceil(title.textWidth(14, .medium)) + 2 * pad))
    heading = ParagraphLabel(
      title, width: width - 2 * pad, size: 14, color: Style.primary,
      line: 20, weight: .medium, alignment: .left)
    heading.frame.size.height = min(heading.frame.height, 160)
    heading.setFrameOrigin(NSPoint(x: pad, y: pad))
    let height = heading.frame.maxY + 3 * Style.inset + 2 + CGFloat(fields.count) * Self.line
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: height))
    addSubview(heading)
    setAccessibilityElement(true)
    setAccessibilityRole(.staticText)
    setAccessibilityValue(title)
    Task { [weak self] in
      let values = await Self.metadata(url, app: app)
      guard let self else { return }
      rows = Array(zip(fields, values))
      setAccessibilityValue(([title] + rows.map { $0.0 + " " + $0.1 }).joined(separator: "\n"))
      needsDisplay = true
    }
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func draw(_ dirtyRect: NSRect) {
    let x = heading.frame.minX
    let width = heading.frame.width
    let top = heading.frame.maxY + Style.inset
    Style.divider.setFill()
    NSRect(x: x, y: top, width: width, height: 1).fill()
    NSRect(x: x, y: bounds.maxY - 1, width: width, height: 1).fill()
    var rect = NSRect(x: x, y: top + 1 + Style.inset, width: width, height: Self.line)
    for (key, value) in rows {
      key.paint(in: rect, size: 12, color: Style.muted)
      var detail = rect
      detail.origin.x += ceil(key.textWidth()) + Style.spacing
      detail.size.width = rect.maxX - detail.minX
      value.paint(in: detail, size: 12, weight: .medium, align: .right)
      rect.origin.y += Self.line
    }
  }
}
