import AppKit
import Launcher
import UniformTypeIdentifiers

@MainActor final class ImagePage: Page {
  unowned let panel: Panel
  let feature: Feature
  let header: ImageHeader
  let list = SettingsView()
  private var visible = false
  private var suspended = false
  private weak var field: InlineField?
  private let progress = ProgressTrack(width: 160)
  private(set) var config = false
  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    header = ImageHeader(feature)
    list.changed = { [weak self] name in
      guard let self, !config else { return }
      self.feature.selected = name
    }
    refresh(select: feature.selected)
  }
  var summary: String {
    let names = feature.images.map(\.lastPathComponent)
    return names.prefix(2).joined(separator: " / ") + (names.count > 2 ? " +\(names.count-2)" : "")
  }
  var body: NSView { list }
  var preferredHeight: CGFloat { list.preferredHeight }
  var accessory: NSView {
    .toolbar(
      Button(
        config ? "settings-3-fill" : "settings-3-line",
        hint: config ? localized("关闭设置", "Close Settings") : localized("设置", "Settings")
      ) { [weak self] in
        if let self { panel.settings(!config) }
      })
  }
  func configure(_ screen: String?) {
    let next = screen == "config"
    guard next != config else { return }
    visible = false
    config = next
    list.filter("")
    list.contentView.scroll(to: .zero)
    refresh(select: config ? "engine" : feature.selected)
  }
  func input(_ query: String) {
    if suspended {
      suspended = false
      refresh()
    }
    if config { list.filter(query) }
  }
  func key(_ event: NSEvent) -> Bool {
    return list.key(event, editing: field)
  }
  func deactivate() {
    suspended = true
    header.preview.clear()
  }
  func updateMedia() { if !suspended && !config && !feature.images.isEmpty { header.update() } }
  func refresh(select: String? = nil, bottom: Bool = false) {
    guard !suspended else { return }
    let media = !config && !feature.images.isEmpty
    if media { header.refresh(bottom: bottom) } else { header.preview.clear() }
    list.setHeader(media ? header : nil)
    list.update(config ? settings() : main(), selected: select)
    if panel.activePage === self { panel.resizeForContent() }
  }
  func pick() {
    guard !feature.busy else { return }
    let types = ["png", "jpg", "jpeg", "heic", "heif", "webp", "tiff", "tif", "bmp", "gif"]
      .compactMap { UTType(filenameExtension: $0) }
    panel.chooseFiles(types: types) { [weak self] files in
      guard let self else { return }
      let urls =
        feature.images.isEmpty
        ? files.sorted {
          $0.lastPathComponent.localizedCompare($1.lastPathComponent) == .orderedAscending
        } : files
      feature.append(urls)
      if let first = urls.first, !feature.stitch { feature.select(first) }
      panel.focus()
    }
  }
  private var vision: String { localized("系统 Vision（本地）", "System Vision (local)") }
  private var bria: String { localized("Bria RMBG-2.0（云端）", "Bria RMBG-2.0 (cloud)") }
  private var sourceSubtitle: String {
    if feature.stitch {
      return feature.images.count < 2 ? localized("至少需要两张图片", "At least two images required") : ""
    }
    if feature.engine == "bria"
      && feature.options.value.briaToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    {
      return localized("使用前需配置 Bria API Token", "Configure a Bria API token first")
    }
    return localized("移除背景引擎：", "Background engine: ") + (feature.engine == "bria" ? bria : vision)
  }
  private func locked(_ button: Button) -> Button {
    button.enabled = !feature.busy
    return button
  }
  private func main() -> [Item] {
    let general = localized("通用", "General")
    let remove = localized("移除背景", "Remove Background")
    let join = localized("拼接长图", "Stitch Images")
    let settings = feature.options
    let mode = Button.select(panel, feature.stitch, [(false, remove), (true, join)]) {
      [weak self] yes in
      guard let self, !feature.busy else { return }
      feature.stitch = yes
      settings.value.defaultTool = yes ? "stitch" : "removeBg"
      refresh()
    }
    var items = [
      Item(localized("模式", "Mode"), id: "tool", group: general, control: locked(mode)),
      Item(
        feature.stitch ? join : remove, sourceSubtitle, id: "source", group: general,
        control: actions()
      ) { [weak self] in self?.execute() },
    ]
    if feature.stitch {
      let group = localized("参数", "Parameters")
      let direction = Button.select(
        panel, feature.vertical,
        [(true, localized("纵向", "Vertical")), (false, localized("横向", "Horizontal"))]
      ) { [weak self] vertical in
        guard let self, !feature.busy else { return }
        feature.vertical = vertical
        refresh()
      }
      items.append(
        Item(
          localized("方向", "Direction"), id: "direction", group: group, control: locked(direction)))
      let size = Button.select(
        panel, feature.edge, [UInt32(500), 1000, 2000].map { ($0, String($0)) }
      ) {
        [weak self] edge in
        guard let self, !feature.busy else { return }
        feature.edge = edge
        refresh()
      }
      items.append(
        Item(
          feature.vertical ? localized("宽度", "Width") : localized("高度", "Height"), id: "resize",
          group: group,
          control: locked(size)))
      let gap = InlineField(String(feature.gap), width: 64) { String(Int32($0) ?? 0) }
      gap.field.isEnabled = !feature.busy
      gap.change = { [weak self] value in
        guard let self, !feature.busy else { return }
        feature.gap = Int32(value) ?? 0
        updateMedia()
      }
      field = gap
      items.append(
        Item(localized("间距", "Gap"), id: "gap", group: group, control: gap) { [weak gap] in
          gap?.focus()
        })
    }
    items.append(
      panel.outputRow(
        settings.value.outputDir, group: localized("输出", "Output"), locked: feature.busy
      ) {
        [weak self] path in
        settings.value.outputDir = path
        self?.refresh()
      })
    return items
  }
  private func execute() {
    guard !feature.busy else { return }
    if feature.images.isEmpty {
      pick()
    } else if !feature.stitch && !feature.pending.isEmpty {
      feature.start()
    } else {
      feature.export(copy: false)
    }
  }
  private func actions() -> NSView {
    switch feature.phase {
    case .joining, .removing, .done:
      progress.fraction = feature.phase == .done ? 1 : nil
      return progress
    default: break
    }
    if feature.images.isEmpty {
      return Button.action(localized("选择文件", "Select File")) { [weak self] in self?.pick() }
    }
    var buttons = [Button]()
    if !feature.stitch && !feature.pending.isEmpty {
      buttons.append(
        locked(
          Button.action(localized("开始", "Start"), primary: true) { [weak feature] in
            feature?.start()
          }))
    }
    if feature.stitch ? feature.images.count >= 2 : !feature.results.isEmpty {
      let copy = locked(
        Button.action(localized("复制", "Copy")) { [weak feature] in feature?.export(copy: true) })
      if !feature.stitch && feature.current.flatMap({ feature.results[$0] }) == nil {
        copy.enabled = false
      }
      let save = locked(
        Button.action(localized("保存", "Save"), primary: buttons.isEmpty) { [weak feature] in
          feature?.export(copy: false)
        })
      buttons += [copy, save]
    }
    return .toolbar(buttons)
  }

  private func settings() -> [Item] {
    let group = localized("移除背景", "Background Removal")
    let doc = feature.options
    let select = Button.select(panel, feature.engine, [("vision", vision), ("bria", bria)]) {
      [weak self] engine in
      guard let self, feature.engine != engine else { return }
      doc.value.removeBgEngine = engine
      visible = false
      feature.engineChanged()
    }
    var items = [
      Item(
        localized("引擎", "Engine"),
        localized(
          "系统模型本地免费；云端模型毛发与复杂边缘更准（图片会上传 Bria）",
          "Local model is free; cloud model handles hair and complex edges better (uploads to Bria)"
        ),
        id: "engine", group: group, control: select)
    ]
    guard feature.engine == "bria" else { return items }
    let edge = Button.select(
      panel, doc.value.briaMaxEdge,
      [(UInt32(0), localized("原始", "Original")), (4096, "4096"), (2048, "2048"), (1024, "1024")]
    ) { [weak feature] edge in
      if doc.value.briaMaxEdge != edge {
        doc.value.briaMaxEdge = edge
        feature?.engineChanged()
      }
    }
    items.append(
      Item(
        localized("云端最长边", "Cloud Max Edge"),
        localized(
          "越小上传/下载越快；2048 对一般抠图足够，要原图选「原始」",
          "Smaller is faster; 2048 is enough for most cutouts, choose Original for full resolution"),
        id: "maxEdge", group: group,
        control: edge))
    let token = InlineField(
      doc.value.briaToken, width: 256, alignment: .left, secure: !visible, trailing: 28
    ) { $0 }
    token.field.placeholderString = localized("粘贴 Token", "Paste token")
    token.change = { doc.value.briaToken = $0 }
    let eye = Button(
      visible ? "eye-off-line" : "eye-line",
      hint: visible ? localized("隐藏", "Hide") : localized("显示", "Show")
    ) { [weak self] in
      self?.visible.toggle()
      self?.refresh(select: "token")
    }
    eye.plain = true
    eye.color = Style.muted
    token.place(eye, 222, 0, 28, 28)
    field = token
    items.append(
      Item(
        "Bria API Token",
        localized("明文保存在本地扩展配置", "Stored in plain text in local extension config"),
        id: "token", group: group, control: token
      ) { [weak token] in token?.focus() })
    items.append(
      Item(
        localized("Bria 控制台", "Bria Console"),
        localized("查看 API 密钥和当前额度", "View API keys and usage"),
        id: "console", group: group,
        control: Button.action(localized("打开", "Open")) {
          NSWorkspace.shared.open(
            URL(string: "https://platform.bria.ai/organization-management/api-keys")!)
        }))
    return items
  }
}
