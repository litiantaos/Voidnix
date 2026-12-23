#if VERIFY
  import AppKit
  import Launcher
  import ExtZshAutosuggestions

  extension Verification {
    func verifyZsh() throws {
      let feature = work.installed.zshAutosuggestions!
      let home = work.settings.system.home
      let files = FileManager.default
      check(home.path.hasPrefix(tmp.path + "/") && !work.settings.system.live, "使用临时用户目录")
      try home.privateDirectory()
      let rc = home.appendingPathComponent(".zshrc")
      let original = "export VOIDNIX_PROBE='ok'\n"
      try original.write(to: rc, atomically: true, encoding: .utf8)
      let dir = tmp.appendingPathComponent("extensions/zsh-autosuggestions")
      let bin = dir.appendingPathComponent("bin/zsh-autosuggestions")
      let contents = { try? String(contentsOf: rc, encoding: .utf8) }
      search("/zsh")
      check(panel.titles.first == "终端自动建议", "快捷搜索与名称")
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(
        panel.currentTool == "zsh-autosuggestions" && !feature.enabled && contents() == original,
        "默认关闭且不注入")
      try snapshot("zsh")
      let start = now()
      key(36)
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(feature.enabled && files.isExecutableFile(atPath: bin.path), "开启后程序可执行")
      check(
        contents()?.components(separatedBy: "# voidnix zsh-autosuggestions\n").count == 2, "连按不重复写入"
      )
      print(String(format: "部署和写入开关 %.2f ms", now() - start))
      try snapshot("zsh-on")
      let proc = Process()
      proc.executableURL = URL(fileURLWithPath: "/bin/zsh")
      proc.currentDirectoryURL = home
      proc.environment = [
        "HOME": home.path, "ZDOTDIR": home.path,
        "HISTFILE": home.appendingPathComponent("history").path, "PATH": "/usr/bin:/bin",
        "TERM": "xterm-256color",
      ]
      proc.arguments = [
        "-dfc",
        #"""
        source "$HOME/.zshrc" 2>/dev/null
        zshexit_functions=()
        _ZSH_AUTOSUGGESTIONS_IDX_VERSION=2
        _zsh_autosuggestions_sorted=("echo voidnix-example")
        BUFFER="echo voidnix-"
        _zsh_autosuggestions_fetch
        [[ "$POSTDISPLAY" == "example" ]] || exit 1
        [[ $VOIDNIX_PROBE == ok && -x "$ZSH_AS_BIN" && $+functions[_zsh_autosuggestions_fetch] == 1 &&
          $(bindkey '^I') == *zsh-as-cycle && $(bindkey '^C') == *zsh-as-ctrl-c && $(bindkey '^X') == *zsh-as-toggle ]]
        """#,
      ]
      proc.standardInput = FileHandle.nullDevice
      try proc.run()
      proc.waitUntilExit()
      check(proc.terminationStatus == 0, "新终端渲染建议后缀并绑定 Tab、Ctrl+C、Ctrl+X")
      key(53)
      wait { panel.ready }
      let bundled = Bundle.main.executableURL!.deletingLastPathComponent()
        .appendingPathComponent(bin.lastPathComponent)
      let handle = try FileHandle(forUpdating: bin)
      let last = try handle.seekToEnd() - 1
      try handle.seek(toOffset: last)
      let originalByte = try handle.read(upToCount: 1)!.first!
      try handle.seek(toOffset: last)
      try handle.write(contentsOf: Data([originalByte ^ 1]))
      try handle.close()
      check(!files.contentsEqual(atPath: bin.path, andPath: bundled.path), "注入同长度损坏")
      let legacy = dir.appendingPathComponent("config.json")
      check(!files.fileExists(atPath: legacy.path), "开关不另写配置文件")
      try "{".write(to: legacy, atomically: true, encoding: .utf8)
      let again = ExtZshAutosuggestions.Feature(directory: dir)
      let desktop = Desktop(directory: tmp, live: true)
      precondition(!desktop.production && desktop.home == home)
      again.connect(panel, desktop: desktop)
      waitForFinish(again.finish())
      check(again.enabled, "重启后保留开关")
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(
        files.isExecutableFile(atPath: bin.path)
          && files.contentsEqual(atPath: bin.path, andPath: bundled.path), "修复同长度损坏")
      for name in ["index.zsh", "signals.log"] {
        try Data([1]).write(to: dir.appendingPathComponent(name))
      }
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(
        !feature.enabled && contents() == original && files.isExecutableFile(atPath: bin.path),
        "关闭还原用户行并保留程序")
      check(
        !["index.zsh", "signals.log"].contains {
          files.fileExists(atPath: dir.appendingPathComponent($0).path)
        }, "清理自己的缓存和记录")
      let user = home.appendingPathComponent("user")
      try files.moveItem(at: rc, to: user)
      try files.createSymbolicLink(at: rc, withDestinationURL: user)
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(!feature.enabled && contents() == original, "改写失败保持关闭且链接目标不变")
      try files.removeItem(at: rc)
      try files.moveItem(at: user, to: rc)
      let count = min(
        500, max(1, Int(ProcessInfo.processInfo.environment["VOIDNIX_ZSH_ROUNDS"] ?? "") ?? 1))
      var times: [Double] = []
      for _ in 0..<count {
        autoreleasepool {
          let t = now()
          key(36)
          wait { !feature.finishing }
          precondition(feature.enabled)
          key(36)
          wait { !feature.finishing }
          precondition(!feature.enabled)
          times.append(now() - t)
        }
      }
      check(contents() == original, "反复启停保留用户内容")
      report("连续开启和关闭", times)
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      key(53)
      wait { panel.ready }
      try original.write(to: rc, atomically: true, encoding: .utf8)
      key(36)
      wait { panel.currentTool == "zsh-autosuggestions" && !feature.finishing }
      check(!feature.enabled && contents() == original, "手动移除后不会被重新开启")
      check((try? String(contentsOf: legacy, encoding: .utf8)) == "{", "损坏的旧配置不影响启停且保持原样")
      print("终端建议通过", passed, "项")
    }
  }
#endif
