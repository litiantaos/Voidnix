#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  func now() -> Double { Double(DispatchTime.now().uptimeNanoseconds) / 1_000_000 }
  func usage() -> rusage_info_v0 {
    guard let info = processUsage(getpid()) else { preconditionFailure("无法读取宿主资源用量") }
    return info
  }
  func memory() -> Double {
    mebibytes(usage().ri_phys_footprint)
  }
  func report(_ label: String, _ samples: [Double]) {
    let t = samples.sorted()
    func p(_ quantile: Double) -> Double { t[max(0, Int(ceil(Double(t.count) * quantile)) - 1)] }
    print(
      String(
        format: "%@  n=%d  P50 %.3f ms  P95 %.3f ms  P99 %.3f ms  max %.3f ms", label, t.count,
        p(0.5), p(0.95), p(0.99), t.last!))
  }
  @MainActor func runUntil(_ condition: () -> Bool) -> Bool {
    let end = now() + 4000
    while !condition() && now() < end {
      RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.0003))
    }
    return condition()
  }

  @MainActor func replay<T: Sendable>(_ body: @escaping @MainActor () async throws -> T) throws -> T
  {
    var result: Result<T, Error>?
    let task = Task {
      do { result = .success(try await body()) } catch { result = .failure(error) }
    }
    guard runUntil({ result != nil }), let result else {
      task.cancel()
      throw CocoaError(.executableLoad)
    }
    return try result.get()
  }

  @MainActor func replayWorkspace(
    _ root: URL, board: NSPasteboard,
    retry: @escaping (String, Error) throws -> Bool = { _, error in throw error }
  ) throws -> Workspace {
    try replay { try await Workspace(root: root, board: board, live: false, retry: retry) }
  }

  @MainActor func replayExtension<E: NativeExtension>(_ type: E.Type, at directory: URL) throws -> E
  {
    try replay { try await E(directory: directory) }
  }

  @MainActor func waitForFinish(_ task: Task<Void, Never>?) {
    guard let task else { return }
    do { try replay { await task.value } } catch { fatalError("服务未能收尾") }
  }

  @MainActor func verify() throws {
    if CommandLine.arguments.count == 2 && CommandLine.arguments[1] == "test-idle" {
      let hosts = NSRunningApplication.runningApplications(withBundleIdentifier: Desktop.releaseID)
      guard hosts.allSatisfy(\.isTerminated) else {
        print("请退出 Voidnix 后再安装。")
        exit(1)
      }
      let root = URL.applicationSupportDirectory.appendingPathComponent(Desktop.releaseID)
      if FileManager.default.fileExists(atPath: root.path) {
        do { try App.checkData(root) } catch {
          print(error.localizedDescription)
          exit(1)
        }
      }
      return
    }
    if CommandLine.arguments.count == 1, getenv("VOIDNIX_LAUNCH_ACK") != nil {
      do { try verifyRelaunch() } catch { exit(2) }
      return
    }
    guard CommandLine.arguments.count == 3 else {
      print("请指定验证模式和输出目录")
      exit(64)
    }
    let suite = try Verification()
    defer {
      waitForFinish(suite.work.finish())
      guard suite.flushEdits() else { fatalError("收尾后仍有未保存的修改") }
      suite.board.releaseGlobally()
      if suite.mode == "test-mixed" || suite.mode == "test-heavy" {
        print(String(format: "清理临时文件前峰值 %.2f MiB", peakMemory()))
      }
      try? FileManager.default.removeItem(at: suite.tmp)
      print(String(format: "结束前物理内存高水位 %.2f MiB", peakMemory()))
    }
    switch suite.mode {
    case "test-heavy": try suite.verifyHeavy()
    case "test-visual": try suite.verifyVisual()
    case "test-layout": try suite.verifyLayout()
    case "test-binding": suite.verifyBinding()
    case "test-mixed": try suite.verifyMixed()
    case "test-video": try suite.verifyVideo()
    case "test-screenshot": try suite.verifyScreenshot()
    case "test-windows": try suite.verifyWindows()
    case "test-proxy": try suite.verifyProxy()
    case "test-answers": try suite.verifyAnswers()
    case "test-update": try suite.verifyUpdate()
    case "test-package": try suite.verifyPackage()
    case "test-host": try suite.verifyHost()
    case "test-settings": try suite.verifySettings()
    case "test-translate": try suite.verifyTranslate()
    case "test-providers": try suite.verifyProviders()
    case "test-chat": try suite.verifyChat()
    case "test-clean": try suite.verifyClean()
    case "test-finder": try suite.verifyFinder()
    case "test-image": try suite.verifyImage()
    case "test-archive": try suite.verifyArchive()
    case "test-scroll": try suite.verifyScroll()
    case "test-zsh": try suite.verifyZsh()
    case "test-status": try suite.verifyStatus()
    case "test-awake": try suite.verifyAwake()
    case "test-brew": try suite.verifyBrew()
    case "test-agent": try suite.verifyAI()
    case "test-motion", "test-notes": try suite.verifyNoteMotion()
    case "test", "test-memory", "bench", "test-window", "test-surface": try suite.verifyLauncher()
    default:
      print("未知验证模式")
      exit(64)
    }
  }
  @MainActor final class Verification {
    let mode = CommandLine.arguments[1]
    let output = URL(fileURLWithPath: CommandLine.arguments[2])
    let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(
      "native-tests-" + UUID().uuidString)
    let board = NSPasteboard.withUniqueName()
    let start = now()
    let work: Workspace
    var panel: Panel { work.panel }
    var view: NSView { panel.contentView! }
    var input: NSTextField { panel.searchField }
    init() throws {
      work = try replayWorkspace(tmp, board: board)
      panel.appearance = NSAppearance(named: .aqua)
    }
    var metrics: Bool {
      mode == "test-memory" || ProcessInfo.processInfo.environment["VOIDNIX_METRICS"] == "1"
    }
    func descendants(_ root: NSView) -> [NSView] {
      [root] + root.subviews.flatMap { descendants($0) }
    }
    func fields() -> [NSTextField] {
      descendants(view).compactMap { $0 as? NSTextField }.filter {
        $0 !== input && $0.isEditable && !$0.isHiddenOrHasHiddenAncestor
      }
    }
    func action(_ name: String) {
      let button = descendants(view).compactMap { $0 as? Button }.first {
        $0.accessibilityLabel() == name && !$0.isHiddenOrHasHiddenAncestor
      }
      check(button != nil, "找到按钮 \(name)")
      button?.click?()
    }
    func isPrivateFile(_ url: URL) -> Bool {
      var info = stat()
      return lstat(url.path, &info) == 0 && info.st_uid == geteuid() && info.st_nlink == 1
        && info.st_mode & S_IFMT == S_IFREG && info.st_mode & 0o7777 == 0o600
    }
    var passed = 0
    func check(_ ok: Bool, _ label: String) {
      guard ok else {
        print(
          "失败", label, "查询", panel.query, "当前", panel.currentTool ?? "home", "选择",
          panel.selectedTitle ?? "nil")
        exit(1)
      }
      passed += 1
      print("通过", label)
    }
    func settle(_ seconds: Double = 0.025) {
      RunLoop.current.run(until: Date(timeIntervalSinceNow: seconds))
      view.layoutSubtreeIfNeeded()
      view.displayIfNeeded()
    }
    func wait(_ condition: () -> Bool) {
      if !runUntil(condition) { check(false, "异步操作超时") }
    }
    func search(_ value: String) {
      panel.replaceQuery(value)
      wait { panel.ready }
    }
    func key(_ code: UInt16, _ modifiers: NSEvent.ModifierFlags = [], in target: NSWindow? = nil) {
      let panel = target ?? self.panel
      let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: modifiers,
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber,
        context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false,
        keyCode: code
      )!
      panel.sendEvent(event)
    }
    func pointer(_ kind: NSEvent.EventType, in target: NSView, at point: NSPoint) {
      let event = NSEvent.mouseEvent(
        with: kind, location: target.convert(point, to: nil), modifierFlags: [],
        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber,
        context: nil, eventNumber: 0, clickCount: 1, pressure: kind == .leftMouseUp ? 0 : 1)!
      switch kind {
      case .leftMouseDown: target.mouseDown(with: event)
      case .leftMouseDragged: target.mouseDragged(with: event)
      default: target.mouseUp(with: event)
      }
    }
    func snapshot(_ name: String, of target: NSView? = nil) throws {
      settle()
      let view = target ?? self.view
      view.layoutSubtreeIfNeeded()
      view.displayIfNeeded()
      if metrics {
        CATransaction.flush()
        print(String(format: "%@  %.2f MiB，峰值 %.2f MiB", name, memory(), peakMemory()))
        return
      }
      try autoreleasepool {
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else {
          throw CocoaError(.fileWriteUnknown)
        }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let png = bitmap.representation(using: .png, properties: [:])!
        try png.write(to: output.appendingPathComponent(name + ".png"))
      }
    }
    func click(_ type: NSEvent.EventType, at point: NSPoint, count: Int = 1) {
      let event = NSEvent.mouseEvent(
        with: type, location: view.convert(point, to: nil),
        modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
        windowNumber: panel.windowNumber,
        context: nil, eventNumber: 0, clickCount: count, pressure: 1)!
      // 不上屏的 NSWindow 会丢弃鼠标事件，显式从根视图走 AppKit 命中测试。
      if panel.modal {
        panel.sendEvent(event)
        return
      }
      let hit = view.hitTest(view.convert(point, to: view.superview))
      if type == .rightMouseDown {
        hit?.rightMouseDown(with: event)
      } else {
        hit?.mouseDown(with: event)
        if let button = hit as? Button {
          let up = NSEvent.mouseEvent(
            with: .leftMouseUp, location: event.locationInWindow, modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber,
            context: nil, eventNumber: 0, clickCount: count, pressure: 0)!
          button.mouseUp(with: up)
        }
      }
    }
  }
#endif
