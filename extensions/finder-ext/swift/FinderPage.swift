import AppKit
import Bindings
import Launcher

/// 手动搜索只浏览目录。快捷键带入访达选区，返回目录时沿用那一次快照。
@MainActor final class FinderPage: Page {
  private unowned let panel: Panel
  private let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  private let list = SettingsView()
  private var selection: FinderContext?
  private var applications: [(path: String, name: String)] = []
  private var subview = false
  private var probe: Task<Void, Never>?
  private var operation: Task<Void, Never>?
  private var query = ""
  private var entries = [Item]()
  private lazy var empty = setupState(
    localized("无结果", "No results"), icon: "apps-2-line", offset: (Style.chrome + Style.inset) / 2)

  #if VERIFY
    var idle: Bool { probe == nil && operation == nil }
    private(set) var ids: [String] = []
  #endif
  var body: NSView { root }
  var preferredHeight: CGFloat { list.preferredHeight }
  var summary: String {
    guard let paths = selection?.paths else { return "" }
    return paths.prefix(2).map { ($0 as NSString).lastPathComponent }.joined(separator: " / ")
      + (paths.count > 2 ? " +\(paths.count-2)" : "")
  }

  init(panel: Panel, feature: Feature, selection: FinderContext?) {
    self.panel = panel
    self.feature = feature
    self.selection = selection
    root.cover(list)
    build()
  }
  func activate() {
    selection = FinderContext(paths: [], target: "")
    feature.last = selection
    applications = []
    build()
    refresh()
  }
  func configure(_ screen: String?) {
    subview = screen == "openWith"
    query = ""
    build()
    if subview && selection != nil { refresh() }
  }

  private func refresh() {
    probe?.cancel()
    probe = Task { [weak self, feature, subview] in
      let current = try? await feature.selection()
      guard !Task.isCancelled else { return }
      let context = current ?? FinderContext(paths: [], target: "")
      let apps = subview ? (try? await feature.apps(context)) : nil
      guard !Task.isCancelled, let self else { return }
      probe = nil
      selection = context
      feature.last = context
      if subview { applications = apps ?? [] }
      build()
    }
  }

  private func build() {
    if subview {
      entries = applications.map { app in
        Item(app.name, id: app.path, icon: app.path) { [weak self] in self?.run(.open(app.path)) }
      }
    } else {
      entries = actions()
    }
    display()
  }

  private func display() {
    let visible =
      query.isEmpty
      ? entries
      : entries.filter {
        $0.title.localizedCaseInsensitiveContains(query)
          || $0.detail.localizedCaseInsensitiveContains(query)
          || (subview && $0.id.localizedCaseInsensitiveContains(query))
      }
    #if VERIFY
      ids = visible.map(\.id)
    #endif
    list.update(visible, selected: visible.first?.id)
    list.contentView.scroll(to: .zero)
    if subview && visible.isEmpty {
      if empty.superview == nil { root.cover(empty) }
    } else if root.subviews.count > 1 {
      empty.removeFromSuperview()
    }
    if panel.activePage === self { panel.resizeForContent() }
  }
  func input(_ text: String) {
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard query != value else { return }
    query = value
    display()
  }

  private func actions() -> [Item] {
    let paths = selection?.paths ?? []
    let videos = paths.filter { Self.video.contains(($0 as NSString).pathExtension.lowercased()) }
    let images = paths.filter { Self.image.contains(($0 as NSString).pathExtension.lowercased()) }
    let count = localized("\(paths.count) 个项目", "\(paths.count) Items")
    func describe(_ files: [String], _ plural: String) -> String {
      if files.isEmpty { return "" }
      return files.count == 1 ? (files[0] as NSString).lastPathComponent : plural
    }
    let general = localized("通用", "General")
    let group = localized("操作", "Actions")
    var items = [Item]()
    func add(
      _ id: String, _ title: String, _ icon: String, _ subtitle: String = "",
      perform: @escaping @MainActor (FinderPage) -> Void
    ) {
      items.append(
        Item(title, subtitle, id: id, group: group, icon: icon) { [weak self] in
          guard let self else { return }
          guard selection != nil else {
            panel.message(localized("请先切换到访达", "Switch to Finder first"))
            return
          }
          perform(self)
        })
    }
    add("open", localized("用 App 打开", "Open with App"), "apps-2-line", describe(paths, count)) {
      $0.panel.showScreen("openWith")
    }
    if selection == nil || !videos.isEmpty {
      add(
        "video", localized("视频处理", "Video Processing"), "video-line",
        describe(videos, localized("\(videos.count) 个视频", "\(videos.count) Videos"))
      ) { $0.send("video", videos) }
    }
    if selection == nil || !images.isEmpty {
      add(
        "image", localized("图片处理", "Image Processing"), "image-edit-line",
        describe(images, localized("\(images.count) 张图片", "\(images.count) Images"))
      ) { $0.send("image", images) }
    }
    if selection == nil || !paths.isEmpty {
      let title =
        paths.isEmpty
        ? localized("压缩 / 解压", "Archive")
        : paths.allSatisfy(Self.isArchive)
          ? localized("解压", "Extract") : localized("压缩", "Compress")
      add("archive", title, "file-zip-line", describe(paths, count)) { $0.send("archive", paths) }
    }
    add("copy", localized("拷贝路径", "Copy Path"), "file-copy-line") { $0.run(.copy) }
    add("terminal", localized("在终端中打开", "Open in Terminal"), "terminal-box-line") {
      $0.run(.open(nil))
    }
    add("new", localized("新建文件", "New File"), "file-add-line") { $0.nameFile() }
    add("hidden", localized("切换隐藏文件", "Toggle Hidden Files"), "eye-off-line") { $0.run(.toggle) }
    items.append(
      Item(
        localized("快捷键", "Shortcut"), id: "finder-ext", group: general,
        control: Button.shortcut(panel, "finder-ext")))
    return items
  }

  private func send(_ id: String, _ files: [String]) {
    guard !files.isEmpty else { return }
    let urls = files.map { URL(fileURLWithPath: $0, isDirectory: false) }
    if !panel.open(id, input: .files(urls)) {
      panel.message(localized("无法接收所选项目", "Cannot open the selected items"), error: true)
    }
  }

  private func run(_ command: FinderCommand) {
    guard operation == nil else { return }
    operation = Task { [weak self, feature, weak panel] in
      guard let panel else { return }
      defer { self?.operation = nil }
      do {
        try await feature.perform(command, panel: panel)
        guard panel.activePage === self else { return }
        if case .create = command { panel.closeOverlay() }
        panel.dismiss()
      } catch is CancellationError {} catch {
        guard panel.activePage === self else { return }
        let message: String
        switch error {
        case FinderFailure.noContext: message = localized("请先切换到访达", "Switch to Finder first")
        case FinderFailure.noSelection: message = localized("未选中任何项目", "No items selected")
        default: message = error.localizedDescription
        }
        panel.message(message, error: true, seconds: 4)
      }
    }
  }

  private func nameFile() {
    let content = Canvas(
      frame: NSRect(
        x: 0, y: 0, width: DialogSize.small.width,
        height: DialogLayout.top + 24 + Style.controlHeight + DialogLayout.bottom))
    let layout = DialogLayout(content.bounds)
    let area = layout.body
    let field = InlineField("Untitled.txt", width: area.width, alignment: .left) { $0 }
    field.field.placeholderString = "Untitled.txt"
    let submit: () -> Void = { [weak self, weak field] in
      guard let self, let field else { return }
      let value = field.field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !value.isEmpty else {
        panel.message(localized("文件名不能为空", "File name cannot be empty"), error: true)
        return
      }
      run(.create(value))
    }
    layout.heading(localized("新建文件", "New File"), in: content)
    content.place(
      NSTextField.caption(localized("文件名", "File Name"), size: 12, color: Style.muted),
      area.minX, area.minY, area.width, 18)
    content.place(
      field, area.minX, area.maxY - Style.controlHeight, area.width, Style.controlHeight)
    let ok = Button.action(localized("创建", "Create"), primary: true, perform: submit)
    let cancel = Button.action(localized("取消", "Cancel")) { [weak panel] in panel?.closeOverlay() }
    layout.buttons(in: content, confirm: ok, cancel: cancel)
    panel.sheet(
      content, focus: field.field, submit: submit,
      onCancel: { [weak self] in self?.operation?.cancel() })
    field.focus()
    field.field.currentEditor()?.selectedRange = NSRange(
      location: 0, length: ("Untitled" as NSString).length)
  }

  func key(_ event: NSEvent) -> Bool { list.key(event) }
  func deactivate() {
    probe?.cancel()
    probe = nil
  }
  private static let video: Set<String> = [
    "mp4", "mov", "mkv", "webm", "avi", "m4v", "wmv", "flv", "mts", "m2ts", "3gp", "mpeg", "mpg",
  ]
  private static let image: Set<String> = [
    "png", "jpg", "jpeg", "heic", "heif", "webp", "tiff", "tif", "bmp", "gif",
  ]
  nonisolated private static func isArchive(_ path: String) -> Bool {
    let name = path.lowercased() as NSString
    switch name.pathExtension {
    case "zip", "jar", "epub", "7z", "rar", "tar", "tgz", "tbz2", "txz", "tzst", "iso": return true
    case "gz", "bz2", "xz", "zst": return name.deletingPathExtension.hasSuffix(".tar")
    default: return false
    }
  }
}
