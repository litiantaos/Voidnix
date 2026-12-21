import AppKit
import Launcher

/// 只保留识别结果与一份面板尺寸的预览，切换页面不打断进行中的识别。
@MainActor final class Recognition {
  var text = ""
  private(set) var preview: CGImage?
  private(set) var error = ""
  var loading: Bool { task != nil }
  private var task: Task<Void, Never>?
  var changed: (() -> Void)?
  func start(_ image: CGImage) {
    task?.cancel()
    error = ""
    text = ""
    let k = min(1, min(1512 / CGFloat(image.width), 4096 / CGFloat(image.height)))
    if k < 1,
      let context = bitmap(
        max(1, Int(CGFloat(image.width) * k)), max(1, Int(CGFloat(image.height) * k)))
    {
      context.draw(image, in: CGRect(x: 0, y: 0, width: context.width, height: context.height))
      preview = context.makeImage()
    } else {
      preview = image
    }
    task = Task { [weak self] in
      do {
        let value = try await ImageReader.shared.read(image).text
        guard !Task.isCancelled else { return }
        self?.text = value.isEmpty ? localized("未识别到内容", "No content recognized") : value
      } catch {
        guard !Task.isCancelled else { return }
        self?.error = error.localizedDescription
      }
      self?.task = nil
      self?.changed?()
    }
    changed?()
  }
  func finish() {
    task?.cancel()
    task = nil
    preview = nil
    Task { await ImageReader.shared.finish() }
  }
}

func textRegions(_ image: CGImage, within area: NSRect) async -> [NSRect] {
  let result = try? await ImageReader.shared.read(image, boxes: true)
  return (result?.boxes ?? []).map { box in
    return NSRect(
      x: area.minX + box.minX * area.width, y: area.minY + (1 - box.maxY) * area.height,
      width: box.width * area.width, height: box.height * area.height
    )
  }
}

@MainActor final class CapturePage: NSObject, Page {
  private unowned let panel: Panel
  private let feature: Feature
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  private let settings = SettingsView()
  private weak var result: TextArea?
  private var actions = [Button]()
  private var index = 0
  private var recognizing = false
  private var session: Recognition { feature.recognition }
  private(set) var preferredHeight: CGFloat = Style.height
  var summary: String { recognizing ? String(session.text.prefix(100)) : "" }
  var body: NSView { root }

  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    super.init()
    configure(nil)
    session.changed = { [weak self] in
      guard let self, recognizing else { return }
      configure("ocr")
      self.panel.resizeForContent()
    }
  }
  func configure(_ screen: String?) {
    root.subviews = []
    recognizing = screen == "ocr"
    index = 0
    actions = []
    if !recognizing {
      let group = localized("通用", "General")
      let path = feature.config.value.savePath
      let pick = Button.action(localized("选择", "Select")) { [weak self] in
        self?.panel.chooseFiles(directory: true) { [weak self] files in
          guard let self, let url = files.first else { return }
          self.feature.config.value.savePath = url.path
          self.configure(nil)
        }
      }
      settings.update([
        Item(
          localized("快捷键", "Shortcut"), group: group, control: Button.shortcut(panel, "screenshot")),
        Item(
          localized("保存位置", "Save Location"),
          path.isEmpty ? "~/Downloads" : (path as NSString).abbreviatingWithTildeInPath,
          group: group, control: pick, action: pick.click),
      ])
      root.cover(settings)
      preferredHeight = settings.preferredHeight
      return
    }
    var top = Style.chrome
    let w = Style.contentWidth
    if let cg = session.preview {
      let area = Surface(
        NSRect(x: 12, y: top, width: w, height: 176), radius: Style.panelRadius, fill: Style.fill,
        edge: Style.divider)
      root.addSubview(area)
      let k = max((w - 2) / CGFloat(cg.width), 174 / CGFloat(cg.height))
      let img = NSImageView(
        frame: NSRect(x: 0, y: 0, width: CGFloat(cg.width) * k, height: CGFloat(cg.height) * k))
      img.image = NSImage(cgImage: cg, size: img.frame.size)
      img.imageScaling = .scaleAxesIndependently
      let scroll = NSScrollView.plain(img)
      area.place(scroll, 1, 1, w - 2, 174)
      scroll.wantsLayer = true
      scroll.layer?.cornerRadius = 9
      scroll.layer?.masksToBounds = true
      scroll.contentView.scroll(to: NSPoint(x: 0, y: max(0, img.frame.height - 174)))
      let focus = NSClickGestureRecognizer(target: self, action: #selector(doneEditing))
      scroll.addGestureRecognizer(focus)
      if session.loading {
        let overlay = NSVisualEffectView(frame: area.bounds)
        overlay.blendingMode = .withinWindow
        overlay.state = .active
        overlay.material = .headerView
        area.addSubview(overlay)
        let wheel = NSProgressIndicator(frame: NSRect(x: w / 2 - 9, y: 79, width: 18, height: 18))
        wheel.style = .spinning
        wheel.controlSize = .small
        overlay.addSubview(wheel)
        wheel.startAnimation(nil)
      }
      top += 188
    }
    if !session.error.isEmpty {
      root.place(NSTextField.caption(session.error, size: 13, color: Style.danger), 12, top, w, 36)
      top += 48
    } else if !session.text.isEmpty {
      let maximum = max(
        144, (((panel.screen ?? NSScreen.main)?.visibleFrame.height ?? 900) * 0.9).rounded() - 330)
      let field = TextArea(
        width: w, placeholder: localized("识别结果", "Recognition result"), rows: 4,
        radius: Style.panelRadius,
        maxHeight: maximum
      )
      field.value = session.text
      field.change = { [weak self] value in
        guard let self else { return }
        session.text = value
        fit()
        panel.resizeForContent()
      }
      result = field
      field.frame.origin = NSPoint(x: 12, y: top)
      root.addSubview(field)
      let labels = [
        localized("复制", "Copy"), localized("翻译", "Translate"), localized("去空格", "Trim Spaces"),
        localized("去换行", "Trim Newlines"),
        localized("去空行", "Trim Empty Lines"),
      ]
      for (i, title) in labels.enumerated() {
        let button = Button.action(title) { [weak self] in self?.run(i) }
        actions.append(button)
        root.addSubview(button)
      }
      select(0)
      fit()
      return
    }
    preferredHeight = max(Style.chrome + 36, top)
  }
  @objc private func doneEditing() { panel.makeFirstResponder(nil) }
  private func fit() {
    guard let result else { return }
    let empty = session.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    var x: CGFloat = 12
    for b in actions {
      b.frame.origin = NSPoint(x: x, y: result.frame.maxY + 12)
      b.isHidden = empty
      x = b.frame.maxX + 8
    }
    preferredHeight = result.frame.maxY + (empty ? 12 : 52)
  }
  private func select(_ i: Int) {
    index = i
    for (n, button) in actions.enumerated() {
      button.color = n == i ? Style.accent : Style.primary
      button.active = n == i
    }
  }
  private func run(_ i: Int) {
    guard !session.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
    select(i)
    switch i {
    case 0:
      panel.pasteboard.clearContents()
      if panel.pasteboard.setString(session.text, forType: .string) {
        panel.dismiss()
      } else {
        panel.message(localized("复制失败", "Copy failed"), error: true)
      }
      return
    case 1:
      if !panel.open("translate", input: .text(session.text)) {
        panel.message(localized("未启用翻译", "Translation unavailable"))
      }
      return
    case 2: session.text.removeAll { " \t\u{3000}".contains($0) }
    case 3: session.text.removeAll { $0.isNewline }
    default:
      session.text = session.text.split(separator: "\n").filter {
        !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      }.joined(separator: "\n")
    }
    result?.value = session.text
    fit()
    panel.resizeForContent()
  }
  func key(_ event: NSEvent) -> Bool {
    if !recognizing { return settings.key(event) }
    guard panel.firstResponder !== result?.editor, !actions.isEmpty,
      actions.first?.isHidden == false
    else {
      return false
    }
    switch event.keyCode {
    case 123, 124: select((index + actions.count + (event.keyCode == 123 ? -1 : 1)) % actions.count)
    case 36, 76: if !event.isARepeat { run(index) }
    default: return false
    }
    return true
  }
}
