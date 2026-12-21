import AppKit
import Launcher

/// 当前步骤才安装脉动和等待动画，结束时立即拆掉，不在历史记录里保留动画层。
final class Step: NSView {
  private let icon = NSImageView()
  private let label = NSTextField.caption("", size: 12, weight: .medium)
  private var output: Readout?
  private var waiting: CALayer?
  private var active = false
  private var note = false
  private var failed = false
  private var detail = ""
  private var initial = true
  override var isFlipped: Bool { true }
  override init(frame: NSRect) {
    super.init(frame: frame)
    addSubview(icon)
    addSubview(label)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    animate()
  }
  func update(_ part: Message.Part, streaming: Bool, index: Int) {
    let thinking = part.kind == .reasoning
    let search = part.name == "web_search"
    failed = part.ok == false || part.kind == .error
    note = part.kind == .error || part.kind == .notice
    var body = ""
    let symbol: String
    if note {
      label.isHidden = true
      symbol =
        failed
        ? "error-warning-line"
        : part.text == localized("已停止", "Stopped") ? "stop-circle-line" : "information-line"
      detail = ""
      body = part.text
    } else {
      symbol =
        thinking
        ? "sparkling-2-line"
        : search ? "search-line" : part.name == "run_command" ? "terminal-box-line" : "tools-line"
      label.isHidden = false
      label.stringValue =
        thinking
        ? localized("思考", "Thinking")
        : search
          ? localized("搜索", "Search")
          : part.name == "run_command" ? localized("命令", "Command") : localized("工具", "Tool")
      label.textColor = failed ? Style.danger : Style.primary
      let w = ceil(label.intrinsicContentSize.width) + 6
      label.frame = NSRect(x: 16, y: 0, width: w, height: 18)
      if thinking {
        body = part.text
      } else {
        let arguments =
          (try? JSONSerialization.jsonObject(with: Data(part.arguments.utf8))) as? [String: Any]
        if search {
          detail = arguments?["query"] as? String ?? ""
        } else {
          let args = arguments?["args"] as? [String] ?? []
          detail = ([arguments?["cmd"] as? String ?? ""] + args).filter { !$0.isEmpty }.joined(
            separator: " ")
        }
        if part.ok != nil {
          if search && !failed {
            let json =
              (try? JSONSerialization.jsonObject(with: Data(part.text.utf8))) as? [String: Any]
            body = (json?["answer"] as? String ?? "").trimmingCharacters(
              in: .whitespacesAndNewlines)
          } else {
            body = part.text
          }
        }
      }
    }
    icon.show(symbol, tint: failed ? Style.danger : note ? Style.muted : Style.accent)
    icon.frame =
      note ? NSRect(x: 10, y: 8, width: 14, height: 14) : NSRect(x: 0, y: 3, width: 12, height: 12)
    var h: CGFloat = note ? 30 : 18
    if !body.isEmpty {
      let view = output ?? Readout()
      let fresh = output == nil
      if fresh {
        addSubview(view)
        output = view
      }
      let clipped = thinking || (search && !failed)
      let color = note && failed ? Style.danger : clipped ? Style.secondary : Style.muted
      let y: CGFloat = note ? 6 : 22
      h =
        y
        + view.show(
          body, width: bounds.width - (note ? 40 : 18), y: y, x: note ? 30 : 18, size: 12,
          color: color, clamp: clipped, console: !note && !clipped, streaming: thinking && streaming
        )
      if note { h += 6 }
      if fresh && !initial { view.enter() }
    } else {
      output?.removeFromSuperview()
      output = nil
    }
    frame.size.height = h
    let was = active
    active = thinking ? streaming : !note && part.ok == nil
    if was != active || active && !detail.isEmpty { animate() }
    if initial {
      enter(delay: Double(min(6, index)) * 0.04)
      initial = false
    }
    needsDisplay = true
  }
  private func animate() {
    waiting?.removeFromSuperlayer()
    waiting = nil
    icon.layer?.removeAnimation(forKey: "pulse")
    label.layer?.mask = nil
    guard active, window?.isVisible == true else { return }
    wantsLayer = true
    let group = CALayer()
    let w =
      detail.isEmpty
      ? 0 : ceil(detail.textWidth()) + 6
    group.frame = CGRect(
      x: min(bounds.width - 18, label.frame.maxX + w + 4), y: 5, width: 18, height: 8)
    layer?.addSublayer(group)
    waiting = group
    for i in 0..<3 {
      let dot = CALayer()
      dot.frame = CGRect(x: 6 * i, y: 2, width: 3, height: 3)
      dot.cornerRadius = 1.5
      dot.backgroundColor = Style.accent.cgColor
      group.addSublayer(dot)
      if Style.motion { pulse(dot, 0.6, delay: Double(i) * 0.15) }
    }
    guard Style.motion else { return }
    icon.wantsLayer = true
    pulse(icon.layer, 0.7)
    label.wantsLayer = true
    let shine = CAGradientLayer()
    shine.frame = label.bounds
    shine.startPoint = CGPoint(x: 0, y: 0.5)
    shine.endPoint = CGPoint(x: 1, y: 0.5)
    shine.colors = [
      NSColor.black.cgColor, NSColor.black.withAlphaComponent(0.3).cgColor, NSColor.black.cgColor,
    ]
    let animation = CABasicAnimation(keyPath: "locations")
    animation.fromValue = [-1.0, -0.5, 0]
    animation.toValue = [1.0, 1.5, 2.0]
    animation.duration = 2
    animation.repeatCount = .infinity
    shine.add(animation, forKey: "shine")
    label.layer?.mask = shine
  }
  private func pulse(_ layer: CALayer?, _ duration: Double, delay: Double = 0) {
    let animation = CABasicAnimation(keyPath: "opacity")
    animation.fromValue = 0.3
    animation.toValue = 1
    animation.beginTime = CACurrentMediaTime() + delay
    animation.duration = duration
    animation.autoreverses = true
    animation.repeatCount = .infinity
    layer?.add(animation, forKey: "pulse")
  }
  override func draw(_ dirtyRect: NSRect) {
    if note {
      bounds.rounded(
        Style.controlRadius, fill: failed ? Style.danger.withAlphaComponent(0.09) : Style.mist)
      return
    }
    if let view = output {
      NSRect(x: 5, y: view.frame.minY, width: 2, height: view.frame.height).rounded(
        1, fill: Style.divider)
    }
    if !detail.isEmpty {
      let x = label.frame.maxX + 4
      detail.paint(
        in: NSRect(x: x, y: 0, width: bounds.width - x - (active ? 22 : 0), height: 18), size: 12,
        color: Style.secondary)
    }
  }
}
