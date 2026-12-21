import AppKit

/// 固定表头与独立滚动区。文件顺序和选择由调用方保管，操作按钮只为可见行创建。
package final class FilePanel: NSView {
  private let list = FileRows()
  private static let padding = Style.inset + 1
  private lazy var scroll = NSScrollView.plain(list)
  private let actions: NSView
  private let add: Button
  private let title = NSTextField.caption("", size: 12, weight: .medium, color: Style.secondary)
  private let suffix = NSTextField.caption("", size: 12, color: Style.muted)
  override package var isFlipped: Bool { true }

  package init(
    clear: @escaping () -> Void, append: @escaping () -> Void, remove: @escaping (Int) -> Void,
    removeHint: String = localized("移除文件", "Remove file")
  ) {
    add = Button.action(localized("添加", "Add"), icon: "add-line", perform: append)
    actions = NSView.toolbar(Button.action(localized("清空", "Clear"), perform: clear), add)
    super.init(frame: .zero)
    list.remove = remove
    list.hint = removeHint
    cover(Surface(bounds, radius: Style.cardRadius, fill: Style.fill, edge: Style.divider))
    addSubview(title)
    addSubview(suffix)
    addSubview(actions)
    addSubview(scroll)
    NotificationCenter.default.addObserver(
      self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
      object: scroll.contentView)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  @objc private func scrolled() { list.buttons() }
  package func update(
    _ files: [URL], locked: Bool, appendable: Bool = true, bottom: Bool = false,
    widths: [CGFloat] = [], columns: @escaping (URL) -> [String] = { _ in [] },
    selected: URL? = nil, select: ((URL) -> Void)? = nil,
    marked: ((URL) -> Bool)? = nil, move: ((Int, Int) -> Void)? = nil
  ) {
    list.files = files
    list.locked = locked
    list.widths = widths
    list.columns = columns
    list.selected = selected
    list.select = select
    list.marked = marked
    list.move = move
    let width = Style.contentWidth
    let padding = Self.padding
    let content = max(0, CGFloat(files.count) * FileRows.step - 1)
    let visible = min(192, content)
    actions.setFrameOrigin(NSPoint(x: width - padding - actions.frame.width, y: padding))
    actions.isHidden = locked
    add.enabled = appendable
    let top = actions.frame.maxY + Style.spacing
    frame.size = NSSize(width: width, height: top + visible + padding)
    scroll.frame = NSRect(x: padding, y: top, width: width - 2 * padding, height: visible)
    list.frame = NSRect(x: 0, y: 0, width: scroll.contentSize.width, height: content)
    if bottom { scroll.contentView.scroll(to: NSPoint(x: 0, y: content - visible)) }
    list.buttons(force: true)
    list.needsDisplay = true
    arrangeHeading()
  }
  package func reloadColumns() { list.needsDisplay = true }
  package func heading(_ label: String, detail: String, selected: URL? = nil) {
    if list.selected != selected {
      list.selected = selected
      list.needsDisplay = true
    }
    if title.stringValue != label {
      title.stringValue = label
      arrangeHeading()
    }
    if suffix.stringValue != detail { suffix.stringValue = detail }
  }
  private func arrangeHeading() {
    let size = title.captionSize
    let h = size.height
    title.frame = NSRect(
      x: Style.inset - 1, y: floor(actions.frame.midY - h / 2), width: size.width, height: h)
    let x = title.frame.maxX
    let end = actions.isHidden ? bounds.width - Self.padding : actions.frame.minX - Style.spacing
    suffix.frame = NSRect(x: x, y: title.frame.minY, width: max(0, end - x), height: h)
  }
}

private final class FileRows: NSView {
  var files = [URL]()
  var widths = [CGFloat]()
  var columns: (URL) -> [String] = { _ in [] }
  var selected: URL?
  var select: ((URL) -> Void)?
  var marked: ((URL) -> Bool)?
  var move: ((Int, Int) -> Void)?
  var remove: ((Int) -> Void)?
  var locked = false
  var hint = ""
  private static let height = Style.controlHeight + Style.spacing
  static let step = height + 1
  private var rendered = 0..<0
  override var isFlipped: Bool { true }

  private func range(_ rect: NSRect) -> Range<Int> {
    let lo = max(0, min(files.count, Int(floor(rect.minY / Self.step))))
    let hi = max(lo, min(files.count, Int(ceil(rect.maxY / Self.step))))
    return lo..<hi
  }
  private var contentEnd: CGFloat {
    bounds.maxX - (move == nil ? 1 : 3) * (Style.controlHeight + Style.spacing)
  }
  private func row(_ index: Int) -> NSRect {
    NSRect(x: 0, y: CGFloat(index) * Self.step, width: bounds.width, height: Self.height)
  }
  func buttons(force: Bool = false) {
    let rows = locked ? 0..<0 : range((superview as? NSClipView)?.bounds ?? visibleRect)
    guard force || rows != rendered else { return }
    rendered = rows
    subviews.removeAll()
    for i in rows {
      let rect = row(i)
      let close = Button("close-line", hint: hint) { [weak self] in self?.remove?(i) }
      var buttons = [Button]()
      if let move {
        let up = Button("arrow-up-line", hint: localized("上移", "Move Up")) { move(i, -1) }
        let down = Button("arrow-down-line", hint: localized("下移", "Move Down")) { move(i, 1) }
        up.enabled = i > 0
        down.enabled = i < files.count - 1
        buttons = [up, down]
      }
      buttons.append(close)
      var x = contentEnd
      for button in buttons {
        x += Style.spacing
        button.setFrameOrigin(NSPoint(x: x, y: rect.midY - button.frame.height / 2))
        addSubview(button)
        x += button.frame.width
      }
    }
  }
  override func draw(_ dirty: NSRect) {
    let mark = marked == nil ? 0 : 2 * Style.inset
    let end = contentEnd - mark
    let gap = 2 * Style.spacing
    let amount = widths.reduce(0, +) + CGFloat(max(0, widths.count - 1)) * gap
    for i in range(dirty) {
      let rect = row(i)
      let file = files[i]
      if i > 0 {
        Style.divider.setFill()
        NSRect(x: 0, y: rect.minY - 1, width: rect.width, height: 1).fill()
      }
      let values = columns(file)
      let label = values.first ?? ""
      let fixed =
        widths.isEmpty
        ? min(420, ceil(label.textWidth()))
        : amount
      var x = end - fixed
      file.lastPathComponent.paint(
        in: NSRect(x: 0, y: rect.minY, width: x - Style.spacing, height: rect.height), size: 14,
        color: file == selected ? Style.accent : Style.primary, weight: .medium)
      for (value, width) in zip(values, widths.isEmpty ? [fixed] : widths) where width > 0 {
        value.paint(
          in: NSRect(x: x, y: rect.minY, width: width, height: rect.height), size: 12,
          color: Style.muted)
        x += width + gap
      }
      if marked?(file) == true {
        Icons.draw(
          "check-line",
          in: NSRect(x: end, y: rect.minY, width: mark, height: rect.height).square(Style.iconSize),
          color: Style.success)
      }
    }
  }
  override func mouseDown(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    let i = Int(point.y / Self.step)
    guard files.indices.contains(i), row(i).contains(point) else { return }
    select?(files[i])
  }
}

extension Panel {
  package func outputRow(
    _ path: String, id: String = "outputDir", group: String, icon: String = "", locked: Bool,
    change: @escaping (String) -> Void
  ) -> Item {
    var buttons = [Button]()
    if !path.isEmpty {
      buttons.append(Button.action(localized("同目录", "Same Folder")) { change("") })
    }
    let choose = Button.action(localized("选择", "Select")) { [weak self] in
      self?.chooseFiles(directory: true) { files in
        if let first = files.first { change(first.path) }
      }
    }
    buttons.append(choose)
    for button in buttons { button.enabled = !locked }
    return Item(
      localized("输出目录", "Output Folder"),
      path.isEmpty
        ? localized("与源文件相同", "Same as source") : (path as NSString).abbreviatingWithTildeInPath,
      id: id, group: group, icon: icon, control: .toolbar(buttons), action: choose.click)
  }
}
