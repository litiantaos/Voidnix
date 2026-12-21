import AppKit
import Bindings
import Launcher
import UniformTypeIdentifiers

@MainActor final class ArchivePage: Page {
  unowned let panel: Panel
  let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  let list = SettingsView()
  let progress = ProgressGroup()
  private weak var field: InlineField?
  private weak var startButton: Button?
  private lazy var files = FilePanel(
    clear: { [weak feature] in feature?.clear() },
    append: { [weak self] in self?.pick() },
    remove: { [weak feature] in feature?.remove($0) })
  private(set) var tree: ArchiveTree?
  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    list.changed = { [weak feature] id in feature?.selected = id }
    root.cover(list)
    refresh()
  }
  var body: NSView { root }
  var summary: String {
    if let tree { return tree.summary }
    let names = feature.inputs.map(\.lastPathComponent)
    return names.prefix(2).joined(separator: " / ") + (names.count > 2 ? " +\(names.count-2)" : "")
  }
  var preferredHeight: CGFloat {
    tree?.preferredHeight ?? (list.isHidden ? Style.chrome : list.preferredHeight)
  }
  func configure(_ screen: String?) {
    tree?.deactivate()
    tree?.removeFromSuperview()
    tree = nil
    list.isHidden = screen == "entries"
    guard list.isHidden else {
      refresh()
      return
    }
    guard let info = feature.contents, !feature.packing else { return }
    let node = ArchiveTree(panel: panel, info: info, feature: feature)
    tree = node
    root.cover(node)
  }
  func input(_ query: String) { tree?.filter(query) }
  func deactivate() { tree?.deactivate() }
  func key(_ event: NSEvent) -> Bool {
    if let tree { return tree.key(event) }
    guard !list.isHidden else { return false }
    return list.key(event, editing: field)
  }
  private func pick() {
    guard !feature.busy else { return }
    let types = (URL.archiveExtensions + ["gz", "xz", "bz2", "zst"]).compactMap {
      UTType(filenameExtension: $0)
    }
    panel.chooseFiles(types: feature.packing ? [] : types, includeDirectories: feature.packing) {
      [weak self] urls in
      self?.feature.append(urls)
      self?.panel.focus()
    }
  }
  func refresh(bottom: Bool = false) {
    let inputs = feature.inputs
    if inputs.isEmpty {
      list.setHeader(nil)
    } else {
      files.update(
        inputs, locked: feature.busy, bottom: bottom,
        columns: { [weak feature] file in
          guard let feature, !feature.packing, let value = feature.inventory[file] else {
            return []
          }
          return [value.label]
        })
      heading()
      list.setHeader(files)
    }
    list.update(items(), selected: feature.selected)
    if panel.activePage === self { panel.resizeForContent() }
  }
  func heading() {
    let packing = feature.packing
    let n = feature.inputs.count
    switch feature.phase {
    case .idle: files.heading(localized("已选文件", "Selected Files"), detail: String(n))
    case .running:
      files.heading(
        packing ? localized("正在压缩", "Compressing") : localized("正在解压", "Extracting"),
        detail: !packing && n > 1 ? "\(feature.index+1)/\(n)" : "")
    case .done:
      files.heading(
        packing ? localized("压缩完成", "Compressed") : localized("解压完成", "Extracted"), detail: "")
    }
  }
  private func sourceAction() {
    if feature.phase == .running {
      feature.cancel()
      return
    }
    if feature.inputs.isEmpty { pick() } else { feature.start() }
  }
  private func source() -> NSView {
    if feature.busy {
      progress.fraction = feature.fraction
      if feature.phase == .done { return progress }
      return progress.cancelling { [weak feature] in feature?.cancel() }
    }
    if feature.inputs.isEmpty {
      return Button.action(localized("选择文件", "Select File")) { [weak self] in self?.pick() }
    }
    let button = Button.action(localized("开始", "Start"), primary: true) { [weak feature] in
      feature?.start()
    }
    button.enabled = feature.canRun
    startButton = button
    return button
  }
  private func idle(_ button: Button) -> Button {
    button.enabled = !feature.busy
    return button
  }
  private func items() -> [Item] {
    let common = localized("通用", "General")
    let compress = localized("压缩", "Compress")
    let extract = localized("解压", "Extract")
    let packing = feature.packing
    let mode = Button.select(panel, packing, [(false, extract), (true, compress)]) {
      [weak feature] in
      feature?.switchMode($0)
    }
    var items = [
      Item(
        localized("模式", "Mode"), id: "mode", group: common,
        icon: packing ? "inbox-archive-line" : "inbox-unarchive-line", control: idle(mode))
    ]
    if packing && !feature.inputs.isEmpty {
      let edit = InlineField(feature.name, width: 480, alignment: .left) { $0 }
      edit.change = { [weak self] value in
        guard let self else { return }
        feature.name = value
        feature.manual = true
        startButton?.enabled = feature.canRun
      }
      edit.field.isEnabled = !feature.busy
      field = edit
      items.append(
        Item(
          localized("归档名称", "Archive Name"), id: "name", group: common, icon: "price-tag-3-line",
          control: edit
        ) { [weak edit] in edit?.focus() })
    }
    items.append(
      Item(
        packing ? compress : extract, id: "source", group: common,
        icon: packing ? "archive-line" : "folder-zip-line", control: source()
      ) { [weak self] in self?.sourceAction() })
    if feature.inputs.isEmpty { return items }
    items.append(
      panel.outputRow(
        feature.destination, id: "destDir", group: common, icon: "folder-line", locked: feature.busy
      ) { [weak self] value in
        self?.feature.destination = value
        self?.refresh()
      })
    if packing {
      items += parameters()
    } else if feature.inputs.count == 1 && feature.contents != nil {
      items.append(
        Item(
          localized("查看压缩包", "Browse Archive"), id: "browse", group: localized("高级", "Advanced"),
          icon: "folder-open-line"
        ) { [weak self] in
          if self?.feature.phase != .done { self?.panel.showScreen("entries") }
        })
    }
    return items
  }

  private func parameters() -> [Item] {
    let group = localized("参数", "Parameters")
    let filters = localized("过滤", "Filters")
    let format = Button.select(panel, feature.format, [(.zip, "ZIP"), (.sevenZ, "7Z")]) {
      [weak feature] in
      feature?.setFormat($0)
    }
    let levels: [(UInt8, String)] = [
      (1, localized("最快", "Fastest")), (6, localized("标准", "Standard")),
      (9, localized("最小", "Smallest")),
    ]
    let level = Button.select(panel, feature.level, levels) { [weak self] v in
      self?.feature.level = v
      self?.refresh()
    }
    let password = Button.action(
      feature.password.isEmpty ? localized("未加密", "Not Set") : localized("已设置", "Set")
    ) {
      [weak self] in self?.passphrase()
    }
    let junk = Button.toggle(feature.filterJunk) { [weak self] v in
      self?.feature.filterJunk = v
      self?.refresh()
    }
    let hidden = Button.toggle(feature.filterHidden) { [weak self] v in
      self?.feature.filterHidden = v
      self?.refresh()
    }
    return [
      Item(
        localized("格式", "Format"), id: "format", group: group, icon: "file-zip-line",
        control: idle(format)),
      Item(
        localized("压缩级别", "Compression Level"), id: "level", group: group, icon: "dashboard-3-line",
        control: idle(level)),
      Item(
        localized("密码", "Password"), localized("AES-256 加密，留空不加密", "AES-256, empty = none"),
        id: "password",
        group: group, icon: "lock-line", control: idle(password)),
      Item(
        localized("过滤系统垃圾文件", "Filter System Junk"),
        localized(".DS_Store、__MACOSX、._ 资源分叉等", ".DS_Store, __MACOSX, AppleDouble, etc."),
        id: "junkFilter", group: filters, icon: "delete-bin-line", control: idle(junk)),
      Item(
        localized("过滤隐藏文件", "Filter Hidden Files"),
        localized("点开头的文件/文件夹（含 .git 等）", "Dot-prefixed files/folders (incl. .git)"),
        id: "hiddenFilter", group: filters, icon: "eye-off-line", control: idle(hidden)),
    ]
  }
  private func passphrase() {
    let title = localized("密码", "Password")
    panel.form(
      title,
      fields: [
        Field(title, secret: true, revealable: false),
        Field(localized("确认密码", "Confirm Password"), secret: true, revealable: false),
      ],
      size: .small, confirm: localized("确定", "Confirm"),
      footnote: localized(
        "两次输入一致后确定；均留空确定则清除密码", "Enter twice to confirm; leave both empty to clear"),
      submit: { [weak self] values in
        guard values[0] == values[1] else { return localized("两次输入不一致", "Passwords do not match") }
        self?.feature.password = values[0]
        self?.refresh()
        return nil
      })
  }
}
