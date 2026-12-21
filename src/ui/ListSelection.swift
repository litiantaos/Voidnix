import AppKit

/// 色块和徽标分居行内容的下、上两层，始终共用同一个行矩形。
package final class ListSelection: Surface {
  private var lastMove: TimeInterval = 0
  private var follow: (from: NSRect, to: NSRect, start: CGFloat, end: CGFloat)?
  private(set) weak var badge: NSView?

  private let topInset: CGFloat

  package init(topInset: CGFloat = Style.chrome) {
    self.topInset = topInset
    super.init(.zero, radius: Style.panelRadius, fill: Style.active)
  }

  func badgeOrigin(_ badge: NSView, in rect: NSRect) -> NSPoint {
    NSPoint(x: rect.maxX - Style.inset - badge.frame.width, y: rect.midY - badge.frame.height / 2)
  }

  private func place(_ rect: NSRect, animated: Bool = false) {
    let view = animated ? animator() : self
    view.frame = rect
    if let badge {
      let origin = badgeOrigin(badge, in: rect)
      (animated ? badge.animator() : badge).setFrameOrigin(origin)
    }
  }

  // NSClipView 的位移按屏幕像素取整。只根据实际滚过的距离插值，避免两条动画错帧。
  @objc private func scrolled(_ note: Notification) {
    guard let f = follow, let clip = note.object as? NSClipView else { return }
    let t = (clip.bounds.minY - f.start) / (f.end - f.start)
    if t >= 1 || t < 0 {
      stopFollowing()
      place(f.to)
      return
    }
    var r = f.from
    r.origin.y += (f.to.minY - r.minY) * t
    r.size.height += (f.to.height - r.height) * t
    place(r)
  }

  private func stopFollowing() {
    guard follow != nil else { return }
    follow = nil
    NotificationCenter.default.removeObserver(
      self, name: NSView.boundsDidChangeNotification, object: nil)
  }

  package func move(
    to rect: NSRect, badge: NSView? = nil, animated: Bool = true, reveal: Bool = true,
    heading: CGFloat = 0, centered: Bool = false
  ) {
    self.badge = badge
    let wasScrolling = follow != nil
    stopFollowing()
    guard let clip = enclosingScrollView?.contentView else {
      place(rect)
      return
    }
    let viewport = clip.bounds
    if wasScrolling {
      // 单独调用 scroll(to:) 不会取消仍在执行的 NSClipView 动画。
      NSAnimationContext.runAnimationGroup { ctx in
        ctx.duration = 0
        clip.animator().setBoundsOrigin(viewport.origin)
      }
    }
    let start = viewport.minY
    var y = start
    if centered {
      y = rect.midY - (viewport.height + topInset - Style.inset) / 2
    } else if reveal {
      let top = rect.minY - heading - topInset
      let bottom = rect.maxY + Style.inset - viewport.height
      y = min(top, max(start, bottom))
    }
    let target = clip.constrainBoundsRect(viewport.offsetBy(dx: 0, dy: y - start)).origin
    let scrolling = target.y != start
    let duration = scrolling ? Style.normal : Style.fast
    let now = ProcessInfo.processInfo.systemUptime
    let smooth =
      animated && window?.isVisible == true && Style.motion
      && now - lastMove > duration * 0.8 && !frame.isEmpty
      && (centered || abs(frame.minY - rect.minY) < viewport.height)
    lastMove = animated ? now : 0
    guard smooth else {
      if scrolling { clip.scroll(to: target) }
      place(rect)
      return
    }
    NSAnimationContext.runAnimationGroup { ctx in
      ctx.duration = duration
      ctx.timingFunction = scrolling ? Style.easeInOut : Style.easeOut
      if scrolling {
        follow = (frame, rect, start, target.y)
        NotificationCenter.default.addObserver(
          self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
          object: clip)
        clip.animator().setBoundsOrigin(target)
      } else {
        place(rect, animated: true)
      }
    }
  }
}
