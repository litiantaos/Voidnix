#if VERIFY
  import AppKit
  import Bindings
  import Launcher
  import ExtHomebrew

  extension Verification {
    func verifyBrew() throws {
      let feature = work.installed.homebrew!
      let dir = try tmp.appendingPathComponent("extensions/homebrew").privateDirectory()
      func url(_ file: String) -> URL { dir.appendingPathComponent(file) }
      func touch(_ file: String) throws { try Data().write(to: url(file)) }
      func remove(_ file: String) throws { try FileManager.default.removeItem(at: url(file)) }
      func calls() -> [String] {
        ((try? String(contentsOf: url("calls"), encoding: .utf8)) ?? "").split(separator: "\n").map(
          String.init)
      }
      func awaitData() { wait { feature.ready } }
      func selected(_ id: String) -> Bool { feature.controls?.selection == id }
      let flags = ProcessInfo.processInfo.environment
      let rounds = Int(flags["VOIDNIX_BREW_ROUNDS"] ?? "") ?? 1
      let initial = [
        ("ffmpeg", "7.1", "Play, record, convert, and stream audio and video"),
        ("git", "2.51.2", "Distributed revision control system"),
        ("redis", "8.2.2", "Persistent key-value database"),
        ("xz", "5.8.1", "General-purpose data compression"),
        ("zlib", "1.3.1", "Compression library implementing the deflate method"),
        ("firefox", "145.0", "Web browser"),
        ("iina", "1.4.0", "现代化媒体播放器"),
      ]
      func packages(_ extra: Int) throws {
        var formulae = [[String: Any]]()
        var casks = [[String: Any]]()
        for (index, pkg) in initial.enumerated() {
          let (name, version, desc) = pkg
          if index < 5 {
            formulae.append([
              "name": name, "desc": desc, "installed": [["version": version]],
              "versions": ["stable": version],
            ])
          } else {
            casks.append(["token": name, "desc": desc, "installed": version, "version": version])
          }
        }
        for i in 0..<extra {
          formulae.append([
            "name": "pkg\(i)", "desc": "离线包 \(i)", "installed": [["version": "1.0"]],
          ])
        }
        try JSONSerialization.data(withJSONObject: ["formulae": formulae, "casks": casks]).write(
          to: url("installed.json"))
      }
      try packages(0)
      try
        #"{"formulae":[{"name":"ffmpeg","current_version":"8.0"}],"casks":[{"name":"firefox","current_version":"146.0"}]}"#
        .write(to: url("outdated.json"), atomically: true, encoding: .utf8)
      let api = try url("Library/Caches/Homebrew/api").privateDirectory()
      let metadata = api.appendingPathComponent("formula.jws.json")
      try Data().write(to: metadata)
      try touch("fixture")
      let program = #"""
        #!/bin/sh
        set -eu
        [ -f "$HOME/fixture" ] || exit 2
        [ "$HOMEBREW_NO_AUTO_UPDATE" = 1 ] || exit 2
        [ -z "${VOIDNIX_METRICS+x}${HOMEBREW_API_DOMAIN+x}${HTTPS_PROXY+x}" ] || exit 2
        cd "$HOME"
        printf '%s\n' "$*" >> ./calls
        case "$*" in
          --version) echo 'Homebrew 5.0.3' ;;
          'info --json=v2 --installed') cat installed.json ;;
          'outdated --json=v2') cat outdated.json ;;
          'services list')
            echo 'Name Status User File'
            if [ -f stopped ]; then echo 'redis stopped'; else echo 'redis started'; fi
            echo 'postgresql@16 stopped' ;;
          'services stop redis') : > stopped ;;
          'services start redis') mv stopped started ;;
          'services restart redis') echo 'restart' ;;
          'deps ffmpeg') printf 'xz\nzlib\n' ;;
          'uses --installed ffmpeg') echo 'redis' ;;
          deps*|uses*) : ;;
          'info --json=v2 '*) cat installed.json ;;
          update) test -f pause || exit 0; sleep 0.04 ;;
          upgrade)
            [ -t 1 ] && [ -t 2 ] || exit 2
            printf '==> Fetching downloads for: ffmpeg and firefox\n'
            sleep 0.04
            printf '\r⠚ Bottle ffmpeg (8.0)   ##    Downloading  1.0MB/4.0MB\033[K'
            i=0
            while test -f pause && [ "$i" -lt 200 ];do sleep 0.03; i=$((i+1)); done
            printf '\r✔ Bottle ffmpeg (8.0)   ####    Downloaded  4.0MB/4.0MB\033[K\n'
            printf '\360\237\215\272  /opt/homebrew/Cellar/ffmpeg/8.0: done\n'
            sleep 0.09
            printf '\360\237\215\272  firefox was successfully upgraded!\n' ;;
          'uninstall ffmpeg') if test -f fail; then exit 9; fi ;;
          cleanup|autoremove) : ;;
          *) exit 3 ;;
        esac
        """#
      try program.write(to: url("brew"), atomically: true, encoding: .utf8)
      try FileManager.default.setAttributes(
        [.posixPermissions: 0o700], ofItemAtPath: url("brew").path)
      check(!work.settings.system.production, "命令只在临时目录内执行")
      search("/homebrew")
      key(36)
      awaitData()
      check(
        feature.count == 7 && selected("status") && !calls().contains("update"), "7 个包，最新元数据不更新")
      try snapshot("brew")
      key(125)
      key(36)
      awaitData()
      check(
        panel.currentScreen == "detail" && feature.name == "ffmpeg" && feature.hasInfo
          && selected("self"), "按回车打开包详情")
      try snapshot("brew-detail")
      key(36)
      check(panel.modal, "卸载前说明依赖和清理影响")
      try snapshot("brew-confirm")
      let message = descendants(view).compactMap { $0 as? NSTextView }.first {
        $0.string.contains("孤立的依赖")
      }
      check(
        (message?.enclosingScrollView?.bounds.height ?? 0) >= 62
          && message?.string.hasSuffix("确定要卸载此包吗？") == true, "确认框显示完整的换行正文")
      key(123)
      key(36)
      check(!panel.modal && !calls().contains("uninstall ffmpeg"), "左方向键后按回车走取消")
      key(36)
      key(53)
      check(!panel.modal && !calls().contains("uninstall ffmpeg"), "取消保留详情、不启动子进程")
      panel.replaceQuery("compression")
      check(selected("dep:xz"), "详情按描述匹配")
      key(36)
      awaitData()
      check(feature.name == "xz" && feature.hasInfo && panel.query.isEmpty, "进入依赖项清空筛选")
      key(53)
      awaitData()
      check(selected("formula:ffmpeg"), "返回后保留主列表选择")
      panel.replaceQuery("re")
      try snapshot("brew-re")
      check(selected("cask:firefox"), "仅按包名过滤，可更新置顶")
      key(125)
      check(selected("formula:redis"), "筛选时隐藏服务和状态")
      panel.replaceQuery("")
      action("停止")
      awaitData()
      check(calls().contains("services stop redis") && !feature.finishing, "停止指定的测试服务")
      action("启动")
      awaitData()
      action("重启")
      awaitData()
      check(
        calls().contains("services start redis") && calls().contains("services restart redis"),
        "启动与重启只操作指定服务")
      try touch("pause")
      action("更新")
      wait { feature.activeLabel == "25%" }
      let bars = descendants(view).compactMap { $0 as? ProgressGroup }
      check(
        feature.progressCount == 2 && bars.count == 2 && bars.contains { $0.fraction == nil }
          && bars.contains { $0.fraction == 0.25 }, "并行进度，已知和未知总量同屏")
      try snapshot("brew-progress")
      let client = try BrewClient(directory: dir.path, system: false)
      do {
        _ = try client.begin(action: .restart, target: "redis")
        check(false, "应拒绝并发")
      } catch { check(feature.finishing, "Rust 入口互斥") }
      key(53)
      check(panel.currentTool == nil && feature.finishing, "切出保留运行态")
      panel.replaceQuery("")
      wait { panel.ready }
      check(panel.selectedTitle == "Homebrew", "最近列表显示刚才的工具")
      key(36)
      check(
        panel.currentTool == "homebrew" && feature.activeLabel == "25%"
          && feature.progressCount == 2, "最近记录恢复进行中的升级")
      var quit: Bool?
      Task { quit = await feature.waitForWrite(after: .zero) { feature.cancelQuit() } }
      wait { quit != nil }
      check(quit == false && feature.finishing, "取消退出不打断无输出的升级")
      quit = nil
      var warned = false
      Task { quit = await feature.waitForWrite(after: .zero) { warned = true } }
      wait { warned }
      check(quit == nil && feature.finishing, "长写提示后仍等待原任务")
      try remove("pause")
      wait { feature.activeLabel == "1/2" }
      check(descendants(view).compactMap { $0 as? ProgressGroup }.count == 1, "完成的包退出置顶和进度")
      awaitData()
      wait { quit != nil }
      check(quit == true && !feature.finishing, "写操作完成后自动继续退出")
      let commands = calls().filter { ["update", "upgrade", "cleanup", "autoremove"].contains($0) }
      check(commands == ["update", "upgrade", "cleanup", "autoremove"], "升级步骤恰好一次，退出后回收任务")
      feature.controls?.reveal("formula:ffmpeg")
      key(36)
      awaitData()
      try touch("fail")
      key(36)
      key(36)
      awaitData()
      check(
        panel.currentScreen == "detail" && feature.hasInfo
          && calls().lastIndex(of: "autoremove")! < calls().lastIndex(of: "uninstall ffmpeg")!,
        "卸载失败不继续清理、不退出详情")
      try remove("fail")
      key(36)
      key(36)
      awaitData()
      check(
        panel.currentScreen == nil
          && calls().lastIndex(of: "autoremove")! > calls().lastIndex(of: "uninstall ffmpeg")!,
        "确认卸载并清理后退出详情")
      key(53)
      try FileManager.default.removeItem(at: metadata)
      _ = panel.open("homebrew")
      awaitData()
      check(
        calls().filter { $0 == "update" }.count == 2 && !feature.finishing, "元数据过期只刷新一次，重拉受冷却保护")
      key(53)
      try packages(Int(flags["VOIDNIX_BREW_EXTRA"] ?? "") ?? 0)
      var timings = [Double]()
      var filters = [Double]()
      for i in 1...max(1, rounds) {
        autoreleasepool {
          let t = now()
          _ = panel.open("homebrew")
          awaitData()
          timings.append(now() - t)
          let start = now()
          panel.replaceQuery("ffm")
          panel.replaceQuery("")
          CATransaction.flush()
          filters.append(now() - start)
          weak var old: (any Page)?
          old = panel.activePage
          key(53)
          if old != nil { check(false, "退出释放列表和进度控件") }
        }
        if i == 1 || i == rounds || i % 20 == 0 {
          print(String(format: "第 %d 轮退出 %.2f MiB", i, memory()))
        }
      }
      report("打开并查询四项本地命令", timings)
      report("过滤和恢复列表", filters)
      check(feature.count == 0 && !feature.finishing, "空闲不保留软件包或运行任务")
      print("Homebrew 通过 \(passed) 项")
    }
  }
#endif
