import AppKit
import Launcher

// 输入停止后只剩合成器的光标闪烁。
@MainActor private let spring = CAMediaTimingFunction(controlPoints: 0.34, 1.56, 0.64, 1)
private func basic(_ key: String, from: Any, to: Any) -> CABasicAnimation {
  let a = CABasicAnimation(keyPath: key)
  a.fromValue = from
  a.toValue = to
  return a
}
@MainActor extension CALayer {
  private func run(
    _ animations: [CAAnimation], duration: CFTimeInterval, curve: CAMediaTimingFunction,
    delay: Double = 0
  ) {
    let group = CAAnimationGroup()
    for part in animations {
      part.duration = duration
      if !(part is CAKeyframeAnimation) { part.timingFunction = curve }
    }
    group.animations = animations
    group.duration = duration
    if delay > 0 { group.beginTime = CACurrentMediaTime() + delay }
    group.fillMode = .both
    group.isRemovedOnCompletion = false
    add(group, forKey: "edit")
  }
  func pop(id: Int, delay: Double) {
    let angle = CGFloat((id &* 37) % 9 - 4) * 1.4 * .pi / 180
    // 多个非叠加的 transform 子属性会相互覆盖，按 CSS 顺序合成一个矩阵。
    func frame(_ remaining: CGFloat) -> CATransform3D {
      let scale = 1 - 0.82 * remaining
      let move = CATransform3DMakeTranslation(0, 7 * remaining, 0)
      return CATransform3DRotate(
        CATransform3DScale(move, scale, scale, 1), angle * remaining, 0, 0, 1)
    }
    // Core Animation 会截掉时序函数超出 1 的部分。按原三次贝塞尔曲线的极值拆成两段。
    let pop = CAKeyframeAnimation(keyPath: "transform")
    pop.values = [frame(1), frame(-0.097804), CATransform3DIdentity]
    pop.keyTimes = [0, 0.572795, 1]
    pop.timingFunctions = [
      CAMediaTimingFunction(controlPoints: 0.345517, 0.82716, 0.667373, 1),
      CAMediaTimingFunction(controlPoints: 0.320194, 0, 0.647833, 1),
    ]
    run(
      [basic("opacity", from: 0.2, to: 1), pop], duration: Style.normal, curve: spring, delay: delay
    )
  }
  func vanish() {
    run(
      [basic("opacity", from: 1, to: 0), basic("transform.translation.x", from: 0, to: 12.6)],
      duration: Style.fast, curve: CAMediaTimingFunction(controlPoints: 0.4, 0, 1, 1))
  }
  func slide(dx: CGFloat, dy: CGFloat) {
    run(
      [
        basic("transform", from: CATransform3DMakeTranslation(dx, dy, 0), to: CATransform3DIdentity)
      ],
      duration: Style.fast, curve: Style.easeOut)
  }
}

@MainActor final class Caret {
  private let core = CALayer()
  private var trails = [CALayer]()
  init() {
    core.bounds = CGRect(x: 0, y: 0, width: 2, height: 18)
    core.cornerRadius = 1
    core.backgroundColor = Style.accent.cgColor
    core.zPosition = 4
  }
  func hide() {
    core.removeAllAnimations()
    core.removeFromSuperlayer()
    for trail in trails { trail.removeFromSuperlayer() }
    trails.removeAll()
  }
  func move(to p: CGPoint, in host: CALayer) {
    let target = CGPoint(x: p.x + 1, y: p.y + 3)
    let first = core.superlayer == nil
    guard first || target != core.position else { return }
    CATransaction.begin()
    CATransaction.setDisableActions(true)
    defer { CATransaction.commit() }
    let last = core.position
    if first { host.addSublayer(core) }
    core.position = target
    guard Style.motion else {
      core.removeAllAnimations()
      return
    }
    if core.animation(forKey: "blink") == nil {
      let blink = basic("opacity", from: 1, to: 0.14)
      blink.duration = 0.55
      blink.autoreverses = true
      blink.repeatCount = .infinity
      blink.timingFunction = Style.easeInOut
      core.add(blink, forKey: "blink")
    }
    guard !first else { return }
    let dx = target.x - last.x
    let dy = target.y - last.y
    let dist = hypot(dx, dy)
    let horizontal = abs(dx) >= abs(dy)
    let shift = basic("position", from: core.presentation()?.position ?? last, to: target)
    shift.duration = Style.fast
    shift.timingFunction = Style.easeOut
    core.add(shift, forKey: "shift")
    let s = min(1.2 + dist / 90, 1.6)
    let w = min(1.5 + dist / 80, 2.6)
    let shape = CAKeyframeAnimation(keyPath: "transform")
    shape.values = [
      CATransform3DMakeScale(w, horizontal ? 1 - (s - 1) * 0.8 : s, 1),
      CATransform3DMakeScale(max(2 - w, 0.5), horizontal ? 1 + (s - 1) * 0.6 : 2 - s, 1),
      CATransform3DIdentity,
    ]
    shape.keyTimes = [0, 0.45, 1]
    shape.timingFunctions = [Style.easeOut, spring]
    shape.duration = Style.slow
    core.add(shape, forKey: "shape")

    guard trails.count < 12, abs(dx) + abs(dy) >= 2 else { return }
    let strip = CAGradientLayer()
    strip.zPosition = 3
    strip.colors = [Style.accent.withAlphaComponent(0).cgColor, Style.accent.cgColor]
    let axis = horizontal ? dx : dy
    let end: CGFloat = axis > 0 ? 1 : 0
    strip.startPoint = horizontal ? CGPoint(x: 1 - end, y: 0.5) : CGPoint(x: 0.5, y: 1 - end)
    strip.endPoint = horizontal ? CGPoint(x: end, y: 0.5) : CGPoint(x: 0.5, y: end)
    strip.anchorPoint = strip.endPoint
    strip.bounds = NSRect(
      x: 0, y: 0, width: horizontal ? max(abs(dx), 6) : 3, height: horizontal ? 18 : max(abs(dy), 6)
    )
    strip.position = target
    strip.cornerRadius = 2
    strip.opacity = 0
    trails.append(strip)
    CATransaction.begin()
    CATransaction.setCompletionBlock { [weak self, weak strip] in
      MainActor.assumeIsolated {
        strip?.removeFromSuperlayer()
        self?.trails.removeAll { $0 === strip }
      }
    }
    host.addSublayer(strip)
    let group = CAAnimationGroup()
    group.animations = [
      basic("opacity", from: 0.55, to: 0),
      basic(horizontal ? "transform.scale.x" : "transform.scale.y", from: 1, to: 0.15),
    ]
    group.duration = Style.slow
    group.timingFunction = Style.easeOut
    strip.add(group, forKey: "trail")
    CATransaction.commit()
  }
}
