import AppKit
import Bindings
import Launcher

/// 数字和图标合在一个文档内绘制。进度条与柱图保留图层，数值刷新不重建整页。
final class StatusGrid: NSView {
  struct Field {
    let frame: NSRect, value: String, confirmation: String
  }
  private struct Label: Equatable {
    let text: String, rect: NSRect, color: NSColor, size: CGFloat, weight: NSFont.Weight
  }
  private var labels = [Label](), icons = [(String, NSRect, NSColor)](), cards = [NSRect]()
  private var tracks = [String: ProgressTrack]()
  private var used = Set<String>()
  private let cores = Series(), down = Series(), up = Series()
  private var downstream = [Double](repeating: 0, count: 16),
    upstream = [Double](repeating: 0, count: 16)
  private(set) var fields = [Field]()
  var copy: ((String, String) -> Void)?
  private var hover: NSRect?
  private var tracking: NSTrackingArea?
  override var isFlipped: Bool { true }

  private func width(_ value: String, _ size: CGFloat = 12, _ weight: NSFont.Weight = .regular)
    -> CGFloat
  {
    ceil(value.textWidth(size, weight) * 2) / 2
  }

  @discardableResult private func label(
    _ value: String, _ x: CGFloat, _ y: CGFloat, _ color: NSColor = Style.muted,
    _ weight: NSFont.Weight = .regular, size: CGFloat = 12, limit: CGFloat = 700,
    right: Bool = false, copy hint: String? = nil
  ) -> CGFloat {
    let w = min(width(value, size, weight) + 0.5, max(0, limit))
    let rect = NSRect(x: right ? x - w : x, y: y, width: w, height: size == 18 ? 28 : 16)
    labels.append(Label(text: value, rect: rect, color: color, size: size, weight: weight))
    if let hint, w > 0 && !value.isEmpty {
      fields.append(Field(frame: rect, value: value, confirmation: hint))
      self.hint(rect, localized("点击复制", "Click to copy"))
    }
    return right ? rect.minX : rect.maxX
  }
  private var padding: CGFloat { Style.inset + 1 }
  private var iconStep: CGFloat { Style.compactIcon + Style.spacing }
  private func icon(_ name: String, _ x: CGFloat, _ y: CGFloat, color: NSColor) {
    let side = Style.compactIcon
    icons.append((name, NSRect(x: x, y: y + (16 - side) / 2, width: side, height: side), color))
  }
  private func card(_ icon: String, _ title: String, _ frame: NSRect) -> (
    body: NSRect, end: CGFloat
  ) {
    cards.append(frame)
    let body = frame.insetBy(dx: padding, dy: padding)
    self.icon(icon, body.minX, body.minY, color: Style.secondary)
    let end = label(title, body.minX + iconStep, body.minY, Style.secondary, .medium)
    return (body, end)
  }

  private func meter(
    _ key: String, _ body: NSRect, _ top: CGFloat, _ value: Double, small: Bool = false,
    tone: NSColor? = nil
  ) {
    let x = body.minX + (small ? iconStep : 0)
    let width = body.maxX - x
    let track =
      tracks[key]
      ?? ProgressTrack(width: width, height: small ? 2 : 6, fraction: value.rounded() / 100)
    track.frame = NSRect(x: x, y: top, width: width, height: track.frame.height)
    track.tone = tone ?? Display.usage(value)
    track.fraction = value.rounded() / 100
    if track.superview == nil {
      addSubview(track)
      tracks[key] = track
    }
    used.insert(key)
  }
  func update(_ info: SystemStaticInfo, _ s: SystemSnapshot) {
    labels.removeAll(keepingCapacity: true)
    icons.removeAll(keepingCapacity: true)
    let previous = cards
    cards.removeAll(keepingCapacity: true)
    fields.removeAll(keepingCapacity: true)
    used.removeAll(keepingCapacity: true)
    hints.removeAll(keepingCapacity: true)
    removeAllToolTips()
    var y = Style.chrome
    func row(_ height: CGFloat) -> NSRect {
      defer { y += height + Style.inset }
      return Style.row(y: y, height: height)
    }
    func pair(_ height: CGFloat) -> (NSRect, NSRect) {
      var left = row(height)
      left.size.width = (left.width - Style.inset) / 2
      return (left, left.offsetBy(dx: left.width + Style.inset, dy: 0))
    }
    device(info, s, row(42))
    let (cpu, ram) = pair(134)
    processor(info, s, cpu)
    memory(s, ram)
    let battery = s.battery.map(Display.battery) ?? []
    let lines = wrapped(battery, width: ram.width - 2 * padding)
    let (disks, powerSource) = pair(
      max(
        42 + 34 * CGFloat(s.disksUsage.count),
        s.battery == nil ? 66 : 114 + 22 * CGFloat(max(0, lines.count - 1))))
    storage(info, s, disks)
    power(s.battery, lines, powerSource)
    let (tasks, traffic) = pair(max(110, 42 + 28 * CGFloat(s.processes.count)))
    processes(s, tasks)
    network(s, traffic)
    setFrameSize(NSSize(width: Style.width, height: y))
    for (id, v) in tracks where !used.contains(id) {
      v.removeFromSuperview()
      tracks[id] = nil
    }
    if previous != cards { updateCards() }
    window?.invalidateCursorRects(for: self)
    renderLabels()
  }

  private func device(_ info: SystemStaticInfo, _ s: SystemSnapshot, _ frame: NSRect) {
    let (body, endOfTitle) = card("computer-line", localized("设备", "Device"), frame)
    let start = endOfTitle + Style.iconSize
    let os = info.osName + " " + info.osVersion
    let model = Display.model(info.model)
    let uptime = localized("运行 ", "Uptime ") + Display.uptime(s.uptime)
    let percentage = s.loadFifteen * 100 / Double(max(1, info.cpuCores))
    let load = localized("负载 15m ", "Load 15m ") + String(format: "%.0f%%", percentage)
    let loadColor =
      percentage >= 100 ? Style.danger : (percentage >= 60 ? Style.warning : Style.muted)
    let thermal = s.thermal
    var end: [(String, NSColor)] = [(uptime, Style.muted), (load, loadColor)]
    if thermal != "nominal" {
      let text =
        switch thermal {
        case "fair": localized("轻微发热", "Slightly warm")
        case "serious": localized("过热降速", "Thermal throttling")
        case "critical": localized("严重过热", "Critically hot")
        default: thermal
        }
      end.append((text, thermal == "fair" ? Style.warning : Style.danger))
    }
    if s.lowPowerMode { end.append((localized("低电量模式", "Low Power Mode"), Style.warning)) }
    let sep = " · "
    let available = max(
      0,
      body.maxX - start - width(os) - end.reduce(0) { $0 + width($1.0) } - CGFloat(end.count + 2)
        * (width(sep) + 1) - 6)
    let a = width(model, 12, .medium)
    let b = width(info.hostname)
    let portion = min(1, available / max(1, a + b))
    var x = label(
      model, start, body.minY, Style.secondary, .medium, limit: a * portion + 0.5,
      copy: localized("已复制机型", "Model copied"))
    x = label(sep + os + sep, x, body.minY)
    x = label(
      info.hostname, x, body.minY, limit: b * portion + 0.5,
      copy: localized("已复制主机名", "Hostname copied"))
    for (text, color) in end {
      x = label(sep, x, body.minY)
      let next = label(text, x, body.minY, color, limit: max(0, body.maxX - x))
      if thermal != "nominal", text == end[2].0 {
        hint(
          NSRect(x: x, y: body.minY, width: next - x, height: 16),
          localized("系统热状态", "Thermal state") + " · " + thermal.capitalized)
      }
      x = next
    }
  }

  private func processor(_ info: SystemStaticInfo, _ s: SystemSnapshot, _ frame: NSRect) {
    let body = card("cpu-line", localized("处理器", "CPU"), frame).body
    let top = body.minY
    let value = Double(s.cpuUsage)
    let end = label(
      String(format: "%.1f", value), body.minX, top + 24, Style.primary, .semibold, size: 18)
    label("%", end, top + 33, Style.muted, .semibold)
    if let t = s.cpuTemp { label(String(format: "%.0f°C", t), body.maxX, top + 33, right: true) }
    meter("cpu", body, top + 58, value)
    place(cores, body.minX, top + 72, body.width, 12)
    cores.update(s.cpuCoresUsage.map(Double.init))
    let cpu = localized("\(info.cpuCores) 核 CPU", "\(info.cpuCores)-core CPU")
    let gpu = info.gpuCores.map { localized("\($0) 核 GPU", "\($0)-core GPU") } ?? info.gpuModel
    let rest = [cpu, gpu].filter { !$0.isEmpty }.joined(separator: " · ")
    let suffix = (!info.cpuModel.isEmpty ? " · " : "") + rest
    let x = label(info.cpuModel, body.minX, top + 92, limit: body.width - width(suffix))
    label(suffix, x, top + 92, limit: body.maxX - x)
  }
  private func memory(_ s: SystemSnapshot, _ frame: NSRect) {
    let body = card("database-2-line", localized("内存", "Memory"), frame).body
    let top = body.minY
    let value = Display.pct(s.usedMemory, s.totalMemory)
    let end = label(
      formatBytes(s.usedMemory), body.minX, top + 24, Style.primary, .semibold, size: 18)
    label("/ " + formatBytes(s.totalMemory), end + 10, top + 33, Style.muted, .semibold)
    label(String(format: "%.0f%%", value), body.maxX, top + 33, right: true)
    meter("ram", body, top + 58, value)
    label(localized("可用 ", "Available ") + formatBytes(s.availableMemory), body.minX, top + 72)
    if s.totalSwap > 0 || s.usedSwap > 0 {
      label(
        localized("交换空间 ", "Swap ") + formatBytes(s.usedSwap)
          + (s.totalSwap > 0 ? " / " + formatBytes(s.totalSwap) : ""), body.minX, top + 90)
    }
  }
  private func storage(_ info: SystemStaticInfo, _ s: SystemSnapshot, _ frame: NSRect) {
    let body = card("hard-drive-3-line", localized("磁盘", "Disk"), frame).body
    let top = body.minY
    var formats = [String]()
    for disk in info.disks {
      let fs = disk.fsType.uppercased()
      if !fs.isEmpty && !formats.contains(fs) { formats.append(fs) }
    }
    label(formats.joined(separator: " / "), body.maxX, top, limit: 244, right: true)
    for (i, disk) in s.disksUsage.enumerated() {
      let y = top + 24 + CGFloat(i) * 34
      let limit = label(
        formatBytes(disk.used) + " / " + formatBytes(disk.total), body.maxX, y, right: true)
      var suffix = disk.kind == "Unknown" || disk.kind.isEmpty ? "" : " · " + disk.kind
      if disk.removable { suffix += " · " + localized("外置", "External") }
      let end = label(
        disk.name.isEmpty ? disk.mountPoint : disk.name, body.minX, y, Style.secondary, .medium,
        limit: limit - body.minX - Style.spacing - width(suffix))
      label(suffix, end, y, limit: limit - end - Style.spacing)
      meter("disk" + disk.mountPoint, body, y + 20, Display.pct(disk.used, disk.total))
    }
  }
  private func wrapped(_ parts: [String], width available: CGFloat) -> [[String]] {
    var lines = [[String]]()
    var row = [String]()
    var used: CGFloat = 0
    for part in parts {
      let w = width(part) + 0.5
      if !row.isEmpty && used + w > available {
        lines.append(row)
        row = []
        used = 0
      }
      row.append(part)
      used += w + Style.gap
    }
    if !row.isEmpty { lines.append(row) }
    return lines
  }
  private func power(_ battery: BatteryInfo?, _ lines: [[String]], _ frame: NSRect) {
    let title = localized("电池", "Battery")
    guard let b = battery else {
      let body = card("plug-line", title, frame).body
      let top = body.minY
      label(localized("无电池（台式机）", "No battery (desktop)"), body.minX, top + 24)
      return
    }
    let icon =
      b.state == "charging"
      ? "battery-charge-line" : (b.level >= 90 ? "battery-line" : "battery-low-line")
    let body = card(icon, title, frame).body
    let top = body.minY
    let state =
      switch b.state {
      case "full": localized("已充满", "Full")
      case "charging": localized("充电中", "Charging")
      case "discharging": localized("使用中", "Discharging")
      default: b.state
      }
    label(state, body.maxX, top, right: true)
    let end = label("\(b.level)", body.minX, top + 24, Style.primary, .semibold, size: 18)
    label("%", end, top + 33, Style.muted, .semibold)
    if let health = b.health {
      label(localized("健康 ", "Health ") + "\(health)%", body.maxX, top + 33, right: true)
    }
    meter(
      "battery", body, top + 58, Double(b.level),
      tone: b.level <= 20 ? Style.danger : (b.level <= 40 ? Style.warning : Style.accent))
    for (i, row) in lines.enumerated() {
      var x: CGFloat = body.minX
      for text in row { x = label(text, x, top + 72 + CGFloat(i) * 22) + 6 }
    }
  }
  private func processes(_ s: SystemSnapshot, _ frame: NSRect) {
    let body = card("apps-2-line", localized("进程", "Processes"), frame).body
    let top = body.minY
    for (i, p) in s.processes.enumerated() {
      let y = top + 24 + 28 * CGFloat(i)
      label("\(i+1)", body.minX, y + 2)
      let limit = label(
        String(format: "%.1f%% · ", p.cpu) + formatBytes(p.memory), body.maxX, y, right: true)
      label(
        p.name, body.minX + iconStep, y, Style.secondary, .medium,
        limit: limit - body.minX - iconStep - Style.spacing)
      meter("process\(i)", body, y + 18, Double(p.cpu), small: true)
    }
  }
  private func network(_ s: SystemSnapshot, _ frame: NSRect) {
    let body = card("signal-tower-line", localized("网络", "Network"), frame).body
    let top = body.minY
    func render(
      _ series: Series, _ history: inout [Double], _ speed: Double, _ y: CGFloat, _ icon: String,
      _ tone: NSColor
    ) {
      self.icon(icon, body.minX, y, color: Style.muted)
      let limit = label(Display.rate(speed), body.maxX, y, Style.secondary, .medium, right: true)
      history.removeFirst()
      history.append(speed)
      let peak = max(1, history.max() ?? 1)
      place(
        series, body.minX + iconStep, y + 2, max(0, limit - body.minX - iconStep - Style.inset), 12)
      series.update(history.map { max(8, $0 / peak * 100) }, tone: tone)
    }
    render(down, &downstream, s.netDown, top + 24, "arrow-down-line", Style.accent)
    render(up, &upstream, s.netUp, top + 46, "arrow-up-line", Style.warning)
    let x = label(localized("内网", "LAN"), body.minX, top + 68)
    label(
      s.localIp.isEmpty ? "—" : s.localIp, x + 6, top + 68, limit: body.maxX - Style.gap - x,
      copy: s.localIp.isEmpty ? nil : localized("已复制内网 IP", "LAN IP copied"))
  }

  private var hints = [NSView.ToolTipTag: String]()
  private func hint(_ rect: NSRect, _ value: String) {
    hints[addToolTip(rect, owner: self, userData: nil)] = value
  }
  @objc func view(
    _ view: NSView, stringForToolTip tag: NSView.ToolTipTag, point: NSPoint,
    userData: UnsafeMutableRawPointer?
  ) -> String { hints[tag] ?? "" }
  override func resetCursorRects() {
    for field in fields { addCursorRect(field.frame, cursor: .pointingHand) }
  }
  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let tracking { removeTrackingArea(tracking) }
    let area = NSTrackingArea(
      rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect],
      owner: self)
    addTrackingArea(area)
    tracking = area
  }
  override func mouseMoved(with event: NSEvent) {
    let point = convert(event.locationInWindow, from: nil)
    let next = fields.first { $0.frame.contains(point) }?.frame
    if hover != next {
      hover = next
      renderLabels()
    }
  }
  override func mouseExited(with event: NSEvent) {
    if hover != nil {
      hover = nil
      renderLabels()
    }
  }
  override func mouseDown(with event: NSEvent) {
    activate(convert(event.locationInWindow, from: nil))
  }
  func activate(_ point: NSPoint) {
    if let field = fields.first(where: { $0.frame.contains(point) }) {
      copy?(field.value, field.confirmation)
    }
  }
  // 同一张小图供所有卡片共用。只改变图层的目标矩形，不在每次刷新时栅格化整张背景。
  private var plates = [CALayer]()
  private var rendered = [Label]()
  private var captions = [CALayer]()
  override init(frame: NSRect) {
    super.init(frame: frame)
    wantsLayer = true
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    updateCards()
    renderLabels(force: true)
  }
  override func viewDidChangeBackingProperties() {
    super.viewDidChangeBackingProperties()
    updateCards()
    renderLabels(force: true)
  }
  private func updateCards() {
    effectiveAppearance.performAsCurrentDrawingAppearance { renderCards() }
  }
  private func renderCards() {
    guard !cards.isEmpty else { return }
    let scale = window?.backingScaleFactor ?? 2
    let bounds = NSRect(x: 0, y: 0, width: 72, height: 72)
    let dark = effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    guard
      let image = bitmap(
        bounds.size, scale: scale,
        draw: {
          let rect = bounds.insetBy(dx: 16, dy: 16)
          let path = NSBezierPath(roundedRect: rect, xRadius: 10, yRadius: 10)
          NSGraphicsContext.saveGraphicsState()
          let clip = NSBezierPath(rect: bounds)
          clip.append(path)
          clip.windingRule = .evenOdd
          clip.addClip()
          let shadow = NSShadow()
          for (radius, offset, opacity) in [
            (10.0, 0.0, dark ? 0.28 : 0.06), (3.0, 1.0, dark ? 0.2 : 0.03),
          ] {
            shadow.shadowBlurRadius = CGFloat(radius)
            shadow.shadowOffset = NSSize(width: 0, height: -offset)
            shadow.shadowColor = NSColor.black.withAlphaComponent(opacity)
            shadow.set()
            NSColor.black.setFill()
            path.fill()
          }
          NSGraphicsContext.restoreGraphicsState()
          rect.insetBy(dx: -1, dy: -1).rounded(
            11, fill: .clear, edge: Style.primary.withAlphaComponent(dark ? 0.06 : 0.05))
          rect.rounded(Style.panelRadius, fill: Style.fill, edge: Style.edge)

        })
    else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    while plates.count < cards.count {
      let item = CALayer()
      item.contentsCenter = CGRect(x: 0.48, y: 0.48, width: 0.04, height: 0.04)
      layer?.insertSublayer(item, at: 0)
      plates.append(item)
    }
    for (bg, rect) in zip(plates, cards) {
      bg.contentsScale = scale
      bg.frame = rect.insetBy(dx: -16, dy: -16)
      bg.contents = image
    }
  }

  /// 局部文字用精确尺寸的位图。未变的字段只保留内容，不反复栅格化大块透明区域。
  private func renderLabels(force: Bool = false) {
    var next = labels
    for (icon, rect, color) in icons {
      next.append(Label(text: icon, rect: rect, color: color, size: 0, weight: .regular))
    }
    if let hover, let i = next.firstIndex(where: { $0.rect == hover }) {
      let item = next[i]
      next[i] = Label(
        text: item.text, rect: item.rect, color: Style.primary, size: item.size, weight: item.weight
      )
    }
    let scale = window?.backingScaleFactor ?? 2
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    while captions.count > next.count { captions.removeLast().removeFromSuperlayer() }
    effectiveAppearance.performAsCurrentDrawingAppearance {
      for (i, item) in next.enumerated() {
        if !force && i < rendered.count && rendered[i] == item { continue }
        if captions.count <= i {
          let element = CALayer()
          layer?.addSublayer(element)
          captions.append(element)
        }
        let element = captions[i]
        element.contentsScale = scale
        let rect = item.rect
        let size = NSSize(width: ceil(rect.width * scale) / scale, height: rect.height)
        element.frame = NSRect(
          x: (rect.minX * scale).rounded() / scale, y: rect.minY, width: size.width,
          height: size.height)
        guard size.width > 0 else {
          element.contents = nil
          continue
        }
        element.contents = bitmap(size, scale: scale) {
          let box = NSRect(origin: .zero, size: size)
          if item.size == 0 {
            Icons.draw(item.text, in: box, color: item.color)
          } else {
            item.text.paint(in: box, size: item.size, color: item.color, weight: item.weight)
          }
        }
      }
    }
    rendered = next
  }
}
