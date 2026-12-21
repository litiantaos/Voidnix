import AppKit
import UniformTypeIdentifiers

extension Panel {
  /// 选取期间保持原面板和焦点目标。系统文件面板由调用者显式触发。
  package func chooseFiles(
    types: [UTType] = [], directory: Bool = false, multiple: Bool = true,
    includeDirectories: Bool = false,
    receive: @escaping ([URL]) -> Void
  ) {
    guard attachedSheet == nil, !choosing else { return }
    let picker = NSOpenPanel()
    picker.canChooseDirectories = directory || includeDirectories
    picker.canChooseFiles = !directory
    picker.allowsMultipleSelection = multiple && !directory
    picker.canCreateDirectories = directory
    if !types.isEmpty { picker.allowedContentTypes = types }
    choosing = true
    picker.beginSheetModal(for: self) { [weak self] result in
      self?.choosing = false
      if result == .OK { receive(picker.urls) }
    }
  }
  package func directoryButton(_ current: String, update: @escaping (String) -> Void) -> NSView {
    let select = Button.action(localized("选择", "Select")) { [weak self] in
      self?.chooseFiles(directory: true) { if let url = $0.first { update(url.path) } }
    }
    guard !current.isEmpty else { return select }
    return .toolbar(Button("refresh-line", hint: localized("恢复默认", "Reset")) { update("") }, select)
  }
}

package final class DropArea: NSView {
  package override var isFlipped: Bool { true }
  package var receive: (([URL]) -> Bool)?
  private var dropping = false { didSet { needsDisplay = true } }
  package init(_ view: NSView) {
    super.init(frame: NSRect(origin: .zero, size: Style.size))
    cover(view)
    registerForDraggedTypes([.fileURL])
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  package override func draggingEntered(_ sender: any NSDraggingInfo) -> NSDragOperation {
    dropping = receive != nil
    return dropping ? .copy : []
  }
  package override func draggingExited(_ sender: (any NSDraggingInfo)?) { dropping = false }
  package override func performDragOperation(_ sender: any NSDraggingInfo) -> Bool {
    dropping = false
    guard
      let urls = sender.draggingPasteboard.readObjects(
        forClasses: [NSURL.self],
        options: [.urlReadingFileURLsOnly: true]) as? [URL], !urls.isEmpty
    else { return false }
    return receive?(urls) ?? false
  }
  package override func draw(_ dirtyRect: NSRect) {
    if dropping {
      bounds.insetBy(dx: Style.spacing, dy: Style.spacing).rounded(
        Style.cardRadius, fill: Style.accent.withAlphaComponent(0.08), edge: Style.accent)
    }
  }
}

/// 时间和传输进度共用，固定数字槽位避免更新时挤动同一行按钮。
package final class ProgressGroup: NSView {
  private static let percentWidth: CGFloat = 32
  private let track: ProgressTrack
  private let compact: Bool
  package var fraction: Double? {
    didSet {
      track.fraction = fraction
      needsDisplay = true
    }
  }
  package init(width: CGFloat = 200, compact: Bool = false) {
    self.compact = compact
    let width: CGFloat = compact ? 112 : width
    let slot = Self.percentWidth + (compact ? Style.gap : Style.spacing)
    track = ProgressTrack(width: width - slot)
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: Style.controlHeight))
    track.setFrameOrigin(NSPoint(x: compact ? slot : 0, y: bounds.midY - track.frame.height / 2))
    addSubview(track)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  package override func draw(_ dirtyRect: NSRect) {
    guard let fraction, fraction.isFinite else { return }
    let percent = Int((min(1, max(0, fraction)) * 100).rounded())
    "\(percent)%".paint(
      in: NSRect(
        x: compact ? 0 : bounds.width - Self.percentWidth, y: 0, width: Self.percentWidth,
        height: bounds.height), size: 12,
      color: compact ? Style.muted : Style.secondary, align: compact ? .right : .left)
  }
  package func cancelling(_ cancel: @escaping () -> Void) -> NSView {
    let button = Button.action(localized("取消", "Cancel"), perform: cancel)
    let x = frame.width + Style.inset
    let bar = Canvas(frame: NSRect(x: 0, y: 0, width: x + button.frame.width, height: frame.height))
    setFrameOrigin(.zero)
    bar.addSubview(self)
    button.setFrameOrigin(NSPoint(x: x, y: 0))
    bar.addSubview(button)
    return bar
  }
}
