import AppKit
import Launcher

@MainActor final class CapturePalette {
  enum Pop { case colors, record }
  unowned let owner: CaptureOverlay
  let bar = Canvas(), popup = Canvas()
  private var pop: Pop?
  private var anchor: CGFloat = 0

  init(_ owner: CaptureOverlay) {
    self.owner = owner
    for v in [bar, popup] {
      owner.root.addSubview(v)
    }
    bar.isHidden = true
    popup.isHidden = true
    rebuild()
  }
  var occupied: NSRect { pop == nil ? bar.frame : bar.frame.union(popup.frame) }
  func contains(_ p: NSPoint) -> Bool {
    [bar, popup].contains { !$0.isHidden && $0.alphaValue > 0 && $0.frame.contains(p) }
  }
  func place(_ rect: NSRect?, visible: Bool) {
    guard visible, let r = rect else {
      popup.setPopupVisible(false)
      bar.setPopupVisible(false)
      return
    }
    let area = owner.root.bounds
    let w = bar.frame.width
    let h = bar.frame.height
    let x =
      r.minX + w <= area.width - 8 ? max(8, r.minX) : max(8, min(r.maxX - w, area.width - w - 8))
    let y =
      r.maxY + 8 + h <= area.height - 8
      ? r.maxY + 8 : r.minY - h - 8 >= 8 ? r.minY - h - 8 : max(8, r.maxY - h - 8)
    bar.frame.origin = NSPoint(x: x, y: y)
    let left = x + anchor - (pop == .colors ? popup.frame.width / 2 : popup.frame.width)
    popup.frame.origin = NSPoint(
      x: max(8, min(area.width - popup.frame.width - 8, left)),
      y: y + h + 8 + popup.frame.height <= area.height - 8
        ? y + h + 8 : max(8, y - popup.frame.height - 8))
    bar.setPopupVisible(true)
    popup.setPopupVisible(pop != nil)
  }
  func close() {
    if pop != nil {
      pop = nil
      rebuild()
    }
  }
  private func toggle(_ value: Pop) {
    pop = pop == value ? nil : value
    rebuild()
  }
  private func button(
    _ icon: String, _ title: String, active: Bool = false,
    do action: @escaping (CaptureOverlay) -> Void
  ) -> Button {
    let b = Button(icon, hint: title) { [weak owner] in if let owner { action(owner) } }
    b.plain = true
    b.active = active
    if active { b.color = Style.accent }
    return b
  }
  private func cycle(
    _ icon: String, _ title: String, value: String? = nil,
    action: @escaping () -> Void
  ) -> Button {
    let width: CGFloat =
      value.map { ceil($0.textWidth()) + 24 }
      ?? 36
    let b = Button("", hint: title, width: width, action: action)
    b.plain = true
    let arrow = NSImageView()
    arrow.show("arrow-down-s-line", tint: Style.muted)
    b.place(arrow, width - 14, 10, 8, 8)
    if let value {
      let number = NSTextField.caption(value, size: 12, alignment: .center)
      number.lineBreakMode = .byClipping
      b.place(number, 0, 5, width - 12, 18)
    } else {
      let image = NSImageView()
      image.show(icon, tint: Style.primary)
      b.place(image, 6, 7, 14, 14)
    }
    return b
  }
  private func color(_ index: Int, select: Bool = false) -> Button {
    let b = button("", localized("颜色", "Color"), active: select) { [weak self] view in
      if self?.pop == .colors {
        view.pen.color = index
        view.changedPen()
        self?.close()
      } else {
        self?.toggle(.colors)
      }
    }
    b.place(Surface(.zero, radius: 8, fill: index == 7 ? Style.divider : .white), 6, 6, 16, 16)
    b.place(Surface(.zero, radius: 6, fill: Pen.colors[index]), 8, 8, 12, 12)
    return b
  }
  private func fill(_ view: Canvas, _ items: [NSView?]) {
    view.subviews = []
    view.addGlass()
    let pad: CGFloat = view === bar ? 4 : 5
    var left = pad
    for item in items {
      if let item {
        view.addSubview(item)
        item.frame.origin = NSPoint(x: left, y: pad)
        left += item.frame.width + 6
      } else {
        view.place(Surface(.zero, radius: 0, fill: Style.active), left + 2, pad + 4, 1, 20)
        left += 11
      }
    }
    view.frame.size = NSSize(width: max(8, left + pad - 6), height: 28 + pad * 2)
    view.captureShadow()
  }
  func rebuild() {
    let prefs = owner.feature.config.value
    let pen = owner.pen
    let tool = owner.tool
    let colorTrigger = color(pen.color, select: pop == .colors)
    let record = button("record-circle-line", localized("录屏", "Record"), active: pop == .record) {
      [weak self] _ in self?.toggle(.record)
    }
    var items = [NSView?]()
    if !owner.scrolling {
      let names = [
        ("checkbox-blank-line", localized("矩形", "Rectangle")),
        ("subtract-line", localized("直线", "Line")),
        ("arrow-right-line", localized("箭头", "Arrow")), ("text", localized("文字", "Text")),
        ("drop-line", localized("模糊", "Blur")),
      ]
      for brush in Brush.allCases {
        let (icon, hint) = names[brush.rawValue]
        items.append(
          button(icon, hint, active: tool == brush) { [weak self] view in
            self?.pop = nil
            view.choose(view.tool == brush ? nil : brush)
          })
      }
      items.append(nil)
      if tool == .text {
        items.append(
          cycle(
            pen.filled ? "input-method-fill" : "input-method-line",
            pen.filled ? localized("底色模式", "Background mode") : localized("纯文本", "Plain text")
          ) { [weak self, weak owner] in
            owner?.pen.filled.toggle()
            owner?.changedPen()
            self?.rebuild()
          })
      }
      if tool != .blur { items.append(colorTrigger) }
      if tool == .blur {
        items.append(
          cycle(
            pen.textOnly ? "t-box-line" : "checkbox-blank-line",
            pen.textOnly
              ? localized("模糊选区内文本", "Blur text in selection")
              : localized("模糊整个选区", "Blur entire selection")
          ) { [weak self, weak owner] in
            owner?.pen.textOnly.toggle()
            owner?.changedPen()
            self?.rebuild()
          })
      }
      if tool != nil {
        let control: (WritableKeyPath<Pen, CGFloat>, ClosedRange<Int>, String) =
          switch tool {
          case .blur: (\.blur, 5...50, localized("模糊度", "Blur amount"))
          case .text: (\.font, 12...64, localized("字号", "Font size"))
          default: (\.width, 1...12, localized("线宽", "Line width"))
          }
        items.append(
          ValueSlider(value: Int(pen[keyPath: control.0]), range: control.1, hint: control.2) {
            [weak owner] n in
            owner?.pen[keyPath: control.0] = CGFloat(n)
            owner?.changedPen()
          })
      }
      items += [
        nil, button("qr-scan-2-line", localized("识别", "OCR")) { $0.commit(.ocr) },
        button("arrow-down-double-line", localized("滚动截屏", "Scroll capture")) { $0.beginScroll() },
        record,
        button("pushpin-line", localized("钉图", "Pin")) { $0.commit(.pin) },
      ]
    }
    items += [
      button("save-line", localized("保存", "Save")) { $0.commit(.save) }, nil,
      button("close-line", localized("关闭 (Esc)", "Close (Esc)")) { $0.feature.cancel() },
      button("check-line", localized("复制并关闭 (Enter)", "Copy & Close (Enter)")) { $0.commit(.copy) },
    ]
    fill(bar, items)
    switch pop {
    case .colors:
      fill(popup, Pen.colors.indices.map { color($0, select: $0 == pen.color) })
      anchor = colorTrigger.frame.midX
    case .record:
      func option(
        _ key: WritableKeyPath<CaptureOptions, Bool>, _ enabled: String, _ disabled: String,
        _ title: String
      ) -> Button {
        let on = prefs[keyPath: key]
        return button(on ? enabled : disabled, title, active: on) { [weak self] v in
          v.feature.config.value[keyPath: key].toggle()
          self?.rebuild()
        }
      }
      let fps = cycle("", localized("录制帧率", "Recording Frame Rate"), value: String(prefs.recordFps))
      {
        [weak self] in
        self?.owner.feature.config.value.recordFps = prefs.recordFps == 30 ? 60 : 30
        self?.rebuild()
      }
      let start = button("record-circle-line", localized("开始录屏", "Start Recording")) {
        [weak self] view in
        self?.close()
        view.record()
      }
      start.plain = false
      start.primary = true
      start.color = .white
      fill(
        popup,
        [
          option(
            \.recordSystemAudio, "volume-up-line", "volume-mute-line",
            localized("录制系统声音", "Record System Audio")),
          option(
            \.recordMicrophone, "mic-line", "mic-off-line", localized("录制麦克风", "Record Microphone")),
          fps,
          option(
            \.openClipAfterRecord, "film-line", "film-line",
            localized("录屏后打开剪辑", "Open Clip Editor After Recording")),
          nil, start,
        ])
      anchor = record.frame.maxX
    case nil: break
    }
    place(owner.selection, visible: !owner.feature.recorder.busy)
  }
}
