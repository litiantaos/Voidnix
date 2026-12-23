import AppKit
import UniformTypeIdentifiers

/// 选取器使用所有声明的扩展名，访达可以进一步缩小推荐范围。直接交接由工具自行处理。
package struct FileTypes: Sendable {
  package static let none = FileTypes([])
  private let extensions: [String]
  package let recommends: @Sendable (String) -> Bool

  package init(
    _ extensions: [String],
    recommend: @escaping @Sendable (String, String) -> Bool = { _, _ in true }
  ) {
    self.extensions = extensions
    let allowed = Set(extensions)
    recommends = { path in
      let ext = (path as NSString).pathExtension.lowercased()
      return allowed.contains(ext) && recommend(path, ext)
    }
  }

  package var contentTypes: [UTType] { extensions.compactMap { UTType(filenameExtension: $0) } }
  package func contains(_ url: URL) -> Bool { extensions.contains(url.pathExtension.lowercased()) }
}

extension Panel {
  /// 选取期间保持原面板和焦点目标。系统文件面板由调用者显式触发。
  package func chooseFiles(
    types: FileTypes = .none, directory: Bool = false, multiple: Bool = true,
    includeDirectories: Bool = false,
    receive: @escaping ([URL]) -> Void
  ) {
    guard attachedSheet == nil, !choosing else { return }
    let picker = NSOpenPanel()
    picker.canChooseDirectories = directory || includeDirectories
    picker.canChooseFiles = !directory
    picker.allowsMultipleSelection = multiple && !directory
    picker.canCreateDirectories = directory
    let contentTypes = types.contentTypes
    if !contentTypes.isEmpty { picker.allowedContentTypes = contentTypes }
    choosing = true
    picker.beginSheetModal(for: self) { [weak self] result in
      self?.choosing = false
      if result == .OK { receive(picker.urls) }
    }
  }
  private func chooseDirectory(_ update: @escaping (String) -> Void) -> Button {
    Button.action(localized("选择", "Select")) { [weak self] in
      self?.chooseFiles(directory: true) { if let url = $0.first { update(url.path) } }
    }
  }
  package func outputRow(
    _ path: String, id: String = "outputDir", group: String, icon: String = "", locked: Bool,
    change: @escaping (String) -> Void
  ) -> Item {
    var buttons = [Button]()
    if !path.isEmpty {
      buttons.append(Button.action(localized("同目录", "Same Folder")) { change("") })
    }
    let choose = chooseDirectory(change)
    buttons.append(choose)
    for button in buttons { button.enabled = !locked }
    return Item(
      localized("输出目录", "Output Folder"),
      path.isEmpty
        ? localized("与源文件相同", "Same as source") : (path as NSString).abbreviatingWithTildeInPath,
      id: id, group: group, icon: icon, control: .toolbar(buttons), action: choose.click)
  }
}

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
