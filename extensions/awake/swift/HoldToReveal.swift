import AppKit

/// 只在开盖隐私屏启用时观测鼠标，按下才开始一次性计时。事件始终透传。
@MainActor final class HoldToReveal {
  var reveal: (() -> Void)?
  private var monitors = [Any]()
  private var timer: Timer?
  private var down: (point: NSPoint, time: TimeInterval)?
  var monitoring: Bool { !monitors.isEmpty }

  func start() -> Bool {
    if monitoring { return true }
    let mask: NSEvent.EventTypeMask = [.leftMouseDown, .leftMouseUp, .leftMouseDragged]
    let global = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] event in
      self?.receive(event)
    }
    let local = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
      self?.receive(event)
      return event
    }
    monitors = [global, local].compactMap { $0 }
    if monitors.count == 2 { return true }
    stop()
    return false
  }

  private func receive(_ event: NSEvent) {
    handle(event.type, NSEvent.mouseLocation, ProcessInfo.processInfo.systemUptime)
  }
  func handle(_ type: NSEvent.EventType, _ point: NSPoint, _ time: TimeInterval) {
    switch type {
    case .leftMouseDown:
      cancel()
      down = (point, time)
      guard monitoring else { return }
      let timer = Timer(fire: Date(timeIntervalSinceNow: 2), interval: 0, repeats: false) {
        [weak self] _ in
        MainActor.assumeIsolated {
          guard let down = self?.down, NSEvent.pressedMouseButtons & 1 != 0 else {
            self?.cancel()
            return
          }
          self?.handle(
            .leftMouseDragged, NSEvent.mouseLocation,
            max(down.time + 2, ProcessInfo.processInfo.systemUptime))
        }
      }
      self.timer = timer
      RunLoop.main.add(timer, forMode: .common)
    case .leftMouseUp: cancel()
    case .leftMouseDragged:
      guard let down, time - down.time >= 2,
        hypot(point.x - down.point.x, point.y - down.point.y) <= 4
      else { return }
      cancel()
      reveal?()
    default: break
    }
  }
  private func cancel() {
    timer?.invalidate()
    timer = nil
    down = nil
  }
  func stop() {
    cancel()
    for m in monitors { NSEvent.removeMonitor(m) }
    monitors = []
  }
}
