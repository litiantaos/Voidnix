#if VERIFY
  import AppKit
  import Bindings
  import ExtVideo
  import Launcher

  extension Verification {
    private func generateVideo(_ args: [String]) throws {
      let tool = Process()
      tool.executableURL = URL(fileURLWithPath: "/usr/bin/env")
      let path = ProcessInfo.processInfo.environment["PATH"] ?? ""
      let dirs = path.split(separator: ":").filter { $0.hasPrefix("/") }
      guard !dirs.isEmpty else { throw CocoaError(.fileNoSuchFile) }
      tool.environment = ["PATH": dirs.joined(separator: ":")]
      tool.arguments = ["ffmpeg", "-nostdin", "-hide_banner", "-loglevel", "error"] + args
      try tool.run()
      tool.waitUntilExit()
      if tool.terminationStatus != 0 { throw CocoaError(.fileWriteUnknown) }
    }
    func sampleVideo() throws -> URL {
      let fixture = tmp.appendingPathComponent("示例录制.mp4")
      try generateVideo([
        "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=30000/1001:duration=3",
        "-f", "lavfi", "-i", "sine=frequency=440:duration=3", "-af",
        "volume=0:enable='between(t,1,2)'",
        "-g", "30", "-vcodec", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
        "-c:a", "aac", "-movflags", "+faststart", fixture.path,
      ])
      return fixture
    }
    func verifyVideo() throws {
      let feature = work.installed.video!
      let fixture = try sampleVideo()
      let silent = tmp.appendingPathComponent("无音轨.mp4")
      try generateVideo(["-i", fixture.path, "-an", "-c:v", "copy", silent.path])
      check(panel.open("video"), "打开转码面板")
      wait { feature.checkedCore != nil }
      check(feature.checkedCore == true, "本机 FFmpeg 可用")
      try snapshot("video")
      try feature.verifyParameters(check)
      let copy = tmp.appendingPathComponent("第二个样例.mov")
      let broken = tmp.appendingPathComponent("损坏的文件.mp4")
      try FileManager.default.copyItem(at: fixture, to: copy)
      try Data("此文件不是视频".utf8).write(to: broken)
      let fm = FileManager.default
      func exists(_ name: String) -> Bool {
        fm.fileExists(atPath: tmp.appendingPathComponent(name).path)
      }
      func load(_ files: [URL]) {
        check(panel.open("video", input: .files(files)), "通过附件导入 \(files.count) 项")
        check(feature.selectedItem == "source", "选中文件行，回车可直接开始")
      }
      let stream = tmp.appendingPathComponent("样例.TS")
      let plain = tmp.appendingPathComponent("无后缀")
      try fm.copyItem(at: fixture, to: stream)
      try fm.copyItem(at: fixture, to: plain)
      let drop = panel.activePage?.body as? DropArea
      check(
        drop?.receive?([stream, plain, stream]) == true && feature.sourceFiles == [stream.path],
        "拖入保留 TS、过滤无后缀并去重")
      load([plain])
      wait { feature.details.first?.count == 4 }
      check(feature.sourceFiles == [plain.path], "直接交接无后缀视频仍能探测内容")
      load([fixture, fixture])
      wait { feature.details.first?.count == 4 }
      check(
        feature.sourceFiles == [fixture.path]
          && Array(feature.details[0].prefix(3)) == ["640×360", "0:03", "h264"],
        "FFprobe 的四列元数据，交接去重")
      try snapshot("video-file")
      key(36)
      check(!feature.idle, "回车开始")
      try snapshot("video-processing")
      wait { feature.done }
      check(feature.sourceFiles.count == 1, "完成态保留选择")
      key(36)
      try snapshot("video-encoded")
      wait { feature.idle }
      check(
        feature.converted?.state == .completed && feature.converted?.outputs.count == 1
          && feature.sourceFiles.isEmpty && feature.selectedItem == "mode"
          && exists("示例录制.compressed.mp4"),
        "压缩反馈后释放清单，回车不重复处理")
      load([fixture])
      board.clearContents()
      board.writeObjects([fixture as NSURL, copy as NSURL])
      key(9, .command)
      wait { feature.details.count == 2 && feature.details[1].count == 4 }
      check(
        feature.sourceFiles == [fixture.path, copy.path]
          && panel.activePage?.summary == "示例录制.mp4 / 第二个样例.mov", "粘贴多选去重与最近屏摘要")
      try snapshot("video-multi")
      feature.row("mode")
      key(36)
      key(125)
      key(125)
      key(36)
      check(feature.displayMode == "extract-audio" && feature.format == "m4a", "切到提取音频，格式随模式回正")
      try snapshot("video-audio")
      feature.row("source")
      key(36)
      wait { feature.executing }
      key(36)
      wait { feature.idle }
      check(feature.sourceFiles.count == 2 && !exists("第二个样例.audio.m4a"), "回车取消整批且清单保留")
      key(36)
      check(
        !panel.open("video", input: .files([broken])) && feature.sourceFiles.count == 2,
        "处理期间拒绝覆盖队列")
      key(53)
      check(panel.currentTool == nil, "退出视频页不中断任务")
      check(panel.open("video") && feature.sourceFiles.count == 2, "重新进入恢复处理现场")
      wait { feature.done }
      wait { feature.idle }
      check(
        exists("示例录制.audio.m4a") && exists("第二个样例.audio.m4a") && feature.sourceFiles.isEmpty,
        "两个音轨成功写入并清空选择")
      load([broken, copy])
      key(36)
      wait { feature.idle }
      check(
        feature.sourceFiles == [broken.path, copy.path] && feature.converted?.state == .completed,
        "单项解析失败后继续后续任务并保留完整清单")
      check(exists("第二个样例.audio-1.m4a"), "重试输出不覆盖既有文件")
      action("移除视频")
      check(feature.sourceFiles == [copy.path], "逐项移除")
      action("清空")
      check(feature.sourceFiles.isEmpty && feature.selectedItem == "mode", "清空返回首行")
      load([fixture])
      key(53)
      check(panel.open("video") && feature.sourceFiles.isEmpty, "空闲新会话不带入上轮未处理选择")
      feature.row("mode")
      key(36)
      key(126)
      key(36)
      check(feature.displayMode == "convert" && feature.format == "mp4", "转换格式并校正不兼容的音频格式")
      feature.row("format")
      key(36)
      for _ in 0..<4 { key(125) }
      key(36)
      check(feature.format == "gif", "选择 GIF 帧率模式")
      try snapshot("video-gif")
      load([fixture])
      key(36)
      wait { feature.done }
      wait { feature.idle }
      check(exists("示例录制.converted.gif"), "真实转换 GIF")
      let rounds = Int(ProcessInfo.processInfo.environment["VOIDNIX_MEDIA_ROUNDS"] ?? "") ?? 1
      for _ in 0..<max(1, rounds) {
        try autoreleasepool {
          check(panel.open("video", screen: "clip", input: .files([fixture])), "附件直达剪辑窗")
          wait { feature.activeClip != nil }
          try feature.verifyClip(
            check, silent: silent, wait: wait,
            send: { window, code, flags in self.key(code, flags, in: window) },
            snapshot: { name, target in try self.snapshot(name, of: target) })
        }
        settle(0.3)
        try snapshot("clip-closed")
      }
      key(53)
      wait { panel.ready }
      try snapshot("video-home")
      print("视频验证通过 \(passed) 项")
    }
  }
#endif
