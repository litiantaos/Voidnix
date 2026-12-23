#if VERIFY
  import AppKit
  import ExtCleanMode
  import Launcher

  extension Verification {
    func verifyClean() throws {
      let mode = work.installed.cleanMode!
      check(mode.localOnly && panel.open("clean-mode"), "清洁模式使用离屏窗口")
      try snapshot("clean")
      key(36)
      check(mode.covers.isEmpty, "没有可用屏幕时不开启")
      mode.displays = [
        NSRect(x: 0, y: 0, width: 900, height: 520),
        NSRect(x: -720, y: -80, width: 720, height: 480),
      ]
      key(36)
      check(
        mode.localOnly && mode.covers.count == 2
          && mode.covers.allSatisfy { !$0.isVisible && $0.level == .screenSaver && !$0.hasShadow },
        "双屏覆盖不接管真实键鼠")
      try snapshot("clean-cover", of: mode.covers[0].contentView)
      check(mode.covers[1].contentView?.frame.size == mode.displays[1].size, "副屏按各自尺寸布局")
      key(36)
      check(mode.covers.count == 2, "重复开启幂等")
      check(
        !mode.simulate(.keyDown, time: 1) && !mode.simulate(.scrollWheel, time: 1), "清洁时拦截键盘与滚动")
      check(
        mode.simulate(.mouseMoved, time: 1) && mode.simulate(.flagsChanged, time: 1), "鼠标移动与修饰键事件保留"
      )
      check(mode.simulate(.leftMouseDown, time: 2), "按下传给黑窗")
      mode.advance(3.999)
      check(!mode.covers.isEmpty, "不足两秒不退出")
      _ = mode.simulate(.leftMouseUp, time: 3.999)
      mode.advance(5)
      check(!mode.covers.isEmpty, "短按释放清空计时")
      _ = mode.simulate(.leftMouseDown, time: 6)
      _ = mode.simulate(.leftMouseDown, time: 6.25)
      mode.advance(8)
      check(mode.covers.isEmpty, "双路按下不延后退出")
      key(36)
      let event = NSEvent.mouseEvent(
        with: .leftMouseDown, location: .zero, modifierFlags: [], timestamp: 10,
        windowNumber: mode.covers[1].windowNumber, context: nil, eventNumber: 1, clickCount: 1,
        pressure: 1)!
      mode.covers[1].contentView?.mouseDown(with: event)
      mode.advance(12)
      check(mode.covers.isEmpty, "黑窗单独收到鼠标也能退出")
      key(36)
      _ = mode.simulate(.tapDisabledByUserInput, time: 15)
      check(mode.covers.isEmpty, "系统打断后恢复输入")
      let rounds = min(
        100,
        max(1, ProcessInfo.processInfo.environment["VOIDNIX_CLEAN_ROUNDS"].flatMap(Int.init) ?? 1))
      var costs = [Double]()
      for i in 1...rounds {
        weak var old: NSView?
        try autoreleasepool {
          let start = now()
          key(36)
          old = mode.covers.first?.contentView
          _ = mode.simulate(.leftMouseDown, time: 20)
          mode.advance(22)
          costs.append(now() - start)
          settle(0.01)
          if i.isMultiple(of: 10) { try snapshot("clean-\(i)") }
        }
        check(old == nil && mode.covers.isEmpty && mode.localOnly, "双屏清理后释放黑窗")
      }
      report("双屏创建到释放（离屏）", costs)
      key(36)
      waitForFinish(mode.finish())
      waitForFinish(mode.finish())
      check(mode.covers.isEmpty && mode.localOnly, "退出应用时归还全部资源")
      key(53)
      wait { panel.ready }
      try snapshot("clean-after")
      print("清洁验证通过 \(passed) 项")
    }
  }
#endif
