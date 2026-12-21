import AppKit

/// 同一个轨道接收确定比例或未知进度。合成层只在视图上屏时驱动。
package final class ProgressTrack: NSView {
  private let bar = CALayer()
  private let runner = CALayer()
  package var tone: NSColor = Style.accent { didSet { needsDisplay = true } }
  package var fraction: Double? { didSet { if oldValue != fraction { apply(animated: true) } } }
  package init(width: CGFloat, height: CGFloat = 6, fraction: Double? = nil) {
    self.fraction = fraction
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: height))
    wantsLayer = true
    layer?.cornerRadius = height / 2
    layer?.masksToBounds = true
    for child in [bar, runner] {
      child.anchorPoint = CGPoint(x: 0, y: 0.5)
      child.cornerRadius = height / 2
      layer?.addSublayer(child)
    }
    apply(animated: false)
  }
  @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }
  package override var wantsUpdateLayer: Bool { true }
  package override func updateLayer() {
    layer?.backgroundColor = Style.active.cgColor
    bar.backgroundColor = tone.cgColor
    runner.backgroundColor = tone.cgColor
  }
  package override func viewDidMoveToWindow() {
    super.viewDidMoveToWindow()
    apply(animated: false)
  }
  private func apply(animated: Bool) {
    let unknown = fraction == nil
    let motion = Style.motion && window != nil
    let running = motion && unknown
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    let target = CGFloat(min(1, max(0, fraction ?? 0))) * bounds.width
    if animated && motion {
      let width = CABasicAnimation(keyPath: "bounds.size.width")
      width.fromValue = bar.presentation()?.bounds.width ?? bar.bounds.width
      width.toValue = target
      width.timingFunction = Style.easeOut
      width.duration = Style.slow
      if !unknown { bar.add(width, forKey: "size") }
      if (bar.opacity == 0) != unknown {
        for item in [bar, runner] {
          let fade = CABasicAnimation(keyPath: "opacity")
          fade.fromValue = item.presentation()?.opacity ?? item.opacity
          fade.toValue = Float((item === runner) == unknown ? 1 : 0)
          fade.duration = Style.fast
          fade.timingFunction = Style.easeOut
          item.add(fade, forKey: "fade")
        }
      }
    }
    runner.frame = NSRect(x: 0, y: 0, width: bounds.width * 0.3, height: bounds.height)
    runner.opacity = unknown ? 1 : 0
    bar.opacity = unknown ? 0 : 1
    if !unknown || !animated {
      bar.frame = NSRect(x: 0, y: 0, width: target, height: bounds.height)
    }
    if running && runner.animation(forKey: "run") == nil {
      let sweep = CABasicAnimation(keyPath: "position.x")
      sweep.fromValue = -0.3 * bounds.width
      sweep.toValue = 1.3 * bounds.width
      sweep.duration = 1.4
      sweep.repeatCount = .infinity
      sweep.timingFunction = CAMediaTimingFunction(name: .linear)
      runner.add(sweep, forKey: "run")
    } else if !running {
      runner.removeAnimation(forKey: "run")
    }
    CATransaction.commit()
  }
}
