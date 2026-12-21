import AppKit
import Bindings
import Launcher

/// 路由表和请求共用节点键。拓扑改变才重排，单次请求只向已有曲线附加粒子。
final class FlowStage: NSView {
  override var isFlipped: Bool { true }
  private struct Node: Equatable {
    let key, title: String
    var detail = ""
    var idle = false
    var width: CGFloat {
      let font = Style.font(12, .medium)
      let w = min(160, ceil((title as NSString).size(withAttributes: [.font: font]).width))
      return w + 40
        + (detail.isEmpty
          ? 0 : ceil(detail.textWidth()) + 6)
    }
  }
  private var models: [GatewayModel] = []
  private var port: UInt16 = 0
  private var running = false
  private var activity: [GatewayActivity] = []
  private var expiry: Task<Void, Never>?
  private var left: [Node] = []
  private var right: [Node] = []
  private var chips: [String: Chip] = [:]
  private var links: [String: CGPath] = [:]
  private let lines = CALayer()
  private let particles = CALayer()
  private let dot = CALayer()
  private var center = NSRect.zero
  private var now: Int64 { Int64(Date().timeIntervalSince1970 * 1000) }
  private var address: String { "127.0.0.1:\(port)" }
  private var animate: Bool {
    Style.motion && window?.isVisible == true && !isHiddenOrHasHiddenAncestor
  }
  #if VERIFY
    var eventCount: Int { activity.count }
    var linkCount: Int { lines.sublayers?.count ?? 0 }
    private(set) var transfers = 0
  #endif

  init() {
    super.init(frame: NSRect(x: 0, y: 0, width: Style.contentWidth, height: 182))
    wantsLayer = true
    for part in [lines, particles] {
      part.frame = bounds
      layer?.addSublayer(part)
    }
    layer?.addSublayer(dot)
    dot.cornerRadius = 3.5
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

  func update(models: [GatewayModel], report: GatewayReport) {
    self.models = models
    port = report.port
    running = report.running
    let width =
      ceil(address.textWidth(11, .medium)) + 34
    let box = NSRect(x: (bounds.width - width) / 2, y: 69.5, width: width, height: 43)
    let resized = center != box
    center = box
    rebuild(force: resized)
    needsDisplay = true
  }

  private func modelKey(_ e: GatewayActivity) -> String { "m:\(e.model)|\(e.provider)" }
  private func target(_ e: GatewayActivity) -> String {
    "c:" + (e.consumer ?? (e.protocolName == "anthropic" ? "cc" : "tools"))
  }
  func activity(_ events: [GatewayActivity], previous: UInt64?) {
    activity = events
    rebuild()
    guard let previous else { return }
    let time = now
    for event in activity where event.seq > previous && time - event.timestamp <= 15000 {
      guard let incoming = links[modelKey(event)], let outgoing = links[target(event)] else {
        continue
      }
      #if VERIFY
        transfers += 1
      #endif
      if animate { fly(incoming, outgoing) }
    }
  }

  func stop() {
    expiry?.cancel()
    expiry = nil
    activity.removeAll()
    links.removeAll(keepingCapacity: true)
    lines.sublayers = nil
    particles.sublayers = nil
    dot.removeAllAnimations()
  }

  override func viewDidChangeEffectiveAppearance() {
    super.viewDidChangeEffectiveAppearance()
    needsDisplay = true
    for chip in chips.values { chip.needsDisplay = true }
    if superview != nil { rebuild(force: true) }
  }

  private func rebuild(force: Bool = false) {
    expiry?.cancel()
    let time = now
    activity.removeAll { time - $0.timestamp >= 90000 }
    if let oldest = activity.last {
      let remain = max(1, 90000 - time + oldest.timestamp)
      expiry = Task { [weak self] in
        do { try await Task.sleep(for: .milliseconds(remain)) } catch { return }
        self?.rebuild()
      }
    }
    var seen = Set<String>()
    var sources: [Node] = []
    var targets: [Node] = []
    for e in activity {
      if sources.count < 5, seen.insert(modelKey(e)).inserted {
        sources.append(Node(key: modelKey(e), title: e.model))
      }
      if targets.count < 5, seen.insert(target(e)).inserted {
        let name =
          e.consumer
          ?? (e.protocolName == "anthropic" ? "Claude Code" : localized("其它工具", "Other tools"))
        let suffix =
          e.protocolName == "anthropic"
          ? "Messages" : e.protocolName == "responses" ? "Responses" : "Chat"
        targets.append(Node(key: target(e), title: name, detail: "· " + suffix))
      }
      if sources.count == 5 && targets.count == 5 { break }
    }
    if activity.isEmpty {
      for m in models {
        let key = "m:\(m.label)|\(m.provider)"
        if seen.insert(key).inserted { sources.append(Node(key: key, title: m.label, idle: true)) }
        if sources.count == 5 { break }
      }
    }
    updateDot()
    guard force || left != sources || right != targets || links.isEmpty else { return }
    left = sources
    right = targets
    needsDisplay = true
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    lines.sublayers = nil
    links.removeAll(keepingCapacity: true)
    for key in chips.keys where !seen.contains(key) {
      chips.removeValue(forKey: key)?.removeFromSuperview()
    }
    func column(_ entries: [Node], model: Bool) {
      let w = entries.map(\.width).max() ?? 0
      for (i, item) in entries.enumerated() {
        let y = bounds.midY + (CGFloat(i) - CGFloat(entries.count - 1) / 2) * 34
        let rect = NSRect(
          x: model ? 27 + w - item.width : bounds.width - 27 - w, y: y - 13, width: item.width,
          height: 26)
        let chip = chips[item.key] ?? Chip()
        if chip.superview == nil {
          addSubview(chip)
          chips[item.key] = chip
          if animate {
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = 0
            fade.duration = Style.slow
            fade.timingFunction = Style.easeOut
            chip.layer?.add(fade, forKey: "appear")
          }
        }
        chip.frame = rect.insetBy(dx: -3, dy: -3)
        chip.node = item
        chip.alphaValue = item.idle ? 0.72 : 1
        if model {
          line(
            item.key, NSPoint(x: rect.maxX + 5, y: y), NSPoint(x: center.minX - 5, y: bounds.midY))
        } else {
          line(
            item.key, NSPoint(x: center.maxX + 5, y: bounds.midY), NSPoint(x: rect.minX - 5, y: y))
        }
      }
    }
    column(left, model: true)
    column(right, model: false)
    if activity.isEmpty {
      line(
        "idle", NSPoint(x: center.maxX + 5, y: bounds.midY),
        NSPoint(x: bounds.maxX - 59, y: bounds.midY))
    }
  }

  private func updateDot() {
    let name = localized("网关", "Gateway")
    let width = name.textWidth(12, .medium)
    dot.frame = NSRect(x: round(bounds.midX - (width + 13) / 2), y: 81, width: 7, height: 7)
    dot.backgroundColor = (running ? Style.accent : Style.danger).cgColor
    if running && animate {
      guard dot.animation(forKey: "heartbeat") == nil else { return }
      let pulse = CAKeyframeAnimation(keyPath: "opacity")
      pulse.values = [0.35, 1, 0.35]
      pulse.duration = Style.normal
      pulse.repeatCount = .infinity
      pulse.timingFunctions = [Style.easeOut, Style.easeOut]
      dot.add(pulse, forKey: "heartbeat")
    } else {
      dot.removeAllAnimations()
    }
  }
  private func line(_ key: String, _ a: NSPoint, _ b: NSPoint) {
    let path = CGMutablePath()
    path.move(to: a)
    let x = (a.x + b.x) / 2
    path.addCurve(to: b, control1: NSPoint(x: x, y: a.y), control2: NSPoint(x: x, y: b.y))
    links[key] = path
    let link = CAShapeLayer()
    link.path = path
    link.strokeColor =
      (activity.isEmpty
      ? Style.controlEdge.withAlphaComponent(0.22) : Style.accent.withAlphaComponent(0.38)).cgColor
    link.fillColor = nil
    link.lineWidth = 1.5
    link.lineDashPattern = activity.isEmpty ? [2, 4] : [3, 5]
    if !activity.isEmpty && animate {
      let dash = CABasicAnimation(keyPath: "lineDashPhase")
      dash.fromValue = 0
      dash.toValue = -8
      dash.timingFunction = CAMediaTimingFunction(name: .linear)
      dash.duration = 1.1
      dash.repeatCount = .infinity
      link.add(dash, forKey: "flow")
    }
    lines.addSublayer(link)
  }

  private func fly(_ incoming: CGPath, _ outgoing: CGPath) {
    let pair = CALayer()
    pair.frame = bounds
    if let existing = particles.sublayers, existing.count >= 32 {
      existing[0].removeFromSuperlayer()
    }
    particles.addSublayer(pair)
    for (path, delay) in [(incoming, 0.0), (outgoing, 0.24)] {
      for i in 0...1 {
        let particle = CALayer()
        let d = CGFloat(5 - i)
        particle.bounds = NSRect(x: 0, y: 0, width: d, height: d)
        particle.cornerRadius = d / 2
        particle.backgroundColor = Style.accent.cgColor
        particle.opacity = 0
        pair.addSublayer(particle)
        let move = CAKeyframeAnimation(keyPath: "position")
        move.path = path
        move.calculationMode = .paced
        move.timingFunction = CAMediaTimingFunction(controlPoints: 1 / 3, 1, 2 / 3, 1)
        let fade = CAKeyframeAnimation(keyPath: "opacity")
        let strength: NSNumber = i == 0 ? 1 : 0.3
        fade.values = [strength, strength, 0]
        fade.keyTimes = [0, 0.85, 1]
        let group = CAAnimationGroup()
        group.duration = 0.38
        move.duration = group.duration
        fade.duration = group.duration
        group.animations = [move, fade]
        group.beginTime = CACurrentMediaTime() + delay + Double(i) * 0.025
        particle.add(group, forKey: "transfer")
      }
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.66) { [weak pair] in
      pair?.removeFromSuperlayer()
    }
  }

  override func draw(_ dirtyRect: NSRect) {
    bounds.rounded(Style.panelRadius, fill: Style.fill, edge: Style.divider)
    let rim = Style.controlEdge.blended(withFraction: 0.45, of: Style.accent) ?? Style.focusRing
    let path = NSBezierPath(
      roundedRect: center.insetBy(dx: 0.5, dy: 0.5), xRadius: 5.5, yRadius: 5.5)
    NSGradient(starting: Style.accent.withAlphaComponent(0.07), ending: Style.control)?.draw(
      in: path, angle: 90)
    rim.setStroke()
    path.stroke()
    localized("网关", "Gateway").paint(
      in: NSRect(x: center.minX + 6.5, y: center.minY + 8, width: center.width, height: 14),
      size: 12, weight: .medium, align: .center)
    address.paint(
      in: NSRect(x: center.minX, y: center.minY + 23, width: center.width, height: 13), size: 11,
      color: Style.secondary, weight: .medium, align: .center)
    if activity.isEmpty {
      let anchor = NSBezierPath(
        ovalIn: NSRect(x: bounds.maxX - 54, y: bounds.midY - 7, width: 14, height: 14))
      Style.controlEdge.setStroke()
      anchor.setLineDash([3, 3], count: 2, phase: 0)
      anchor.lineWidth = 1.5
      anchor.stroke()
    }
  }

  private final class Chip: NSView {
    var node: Node? { didSet { if oldValue != node { needsDisplay = true } } }
    override var isFlipped: Bool { true }
    init() {
      super.init(frame: .zero)
      wantsLayer = true
    }
    @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
    override func draw(_ dirtyRect: NSRect) {
      guard let node else { return }
      let rect = bounds.insetBy(dx: 3, dy: 3)
      NSGraphicsContext.saveGraphicsState()
      let shadow = NSShadow()
      shadow.shadowColor = Style.shadowInk.withAlphaComponent(0.12)
      shadow.shadowBlurRadius = 2
      shadow.shadowOffset = NSSize(width: 0, height: -1)
      shadow.set()
      rect.rounded(Style.controlRadius, fill: Style.control, edge: Style.controlEdge)
      NSGraphicsContext.restoreGraphicsState()
      Icons.draw(
        node.detail.isEmpty ? "box-3-line" : "computer-line",
        in: NSRect(x: 14, y: 10, width: 12, height: 12), color: Style.secondary)
      let w = ceil(node.detail.textWidth())
      node.title.paint(
        in: NSRect(x: 32, y: 8, width: rect.width - 40 - (w == 0 ? 0 : w + 6), height: 16),
        size: 12, weight: .medium)
      if w > 0 {
        node.detail.paint(
          in: NSRect(x: rect.maxX - 11 - w, y: 8, width: w, height: 16), size: 12,
          color: Style.secondary)
      }
    }
  }
}
