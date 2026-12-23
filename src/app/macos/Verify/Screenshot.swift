#if VERIFY
  import AppKit
  import ExtScreenshot
  import ExtVideo
  import Launcher

  extension Verification {
    func verifyScreenshot() throws {
      let feature = work.installed.screenshot!
      let video = work.installed.video!
      let fixture = try sampleVideo()
      let dest = try tmp.appendingPathComponent("录屏演练").privateDirectory()
      check(panel.open("screenshot"), "截图设置")
      try snapshot("screenshot")
      key(53)
      wait { panel.ready }
      try autoreleasepool {
        try feature.verifyCapture(
          directory: dest, fixture: fixture, check: check, wait: wait,
          reopen: {
            self.check(self.flushEdits(), "选区写入后再重建扩展")
            return try replayExtension(
              ExtScreenshot.Feature.self,
              at: self.tmp.appendingPathComponent("extensions/screenshot"))
          },
          send: { window, code, flags in self.key(code, flags, in: window) },
          snapshot: { name, target in try self.snapshot(name, of: target) })
      }
      wait { video.editorReady }
      check(video.activeClip != nil && !panel.isVisible, "录屏文件交给剪辑窗，主窗口未显示")
      if let editor = video.activeClip { key(13, [.command], in: editor) }
      check(video.activeClip == nil, "关闭从录屏接手的剪辑窗")
      try snapshot("shot-closed")
      feature.startOCR()
      check(panel.currentScreen == "ocr", "原生图像直接交给文字识别子视图")
      try snapshot("shot-ocr-pending")
      let end = now() + 70_000
      while feature.recognizing && now() < end { settle(0.02) }
      print(
        "文字识别", now() + 70_000 - end, "ms", feature.recognizing, feature.recognized,
        feature.recognitionError)
      check(!feature.recognizing && feature.recognized.contains("2026"), "Vision 识别合成文字")
      try snapshot("shot-ocr")
      if let field = descendants(view).compactMap({ $0 as? TextArea }).first {
        let original = field.value
        let base = field.frame.height
        check(base == 106 && panel.makeFirstResponder(field.editor), "OCR 结果至少四行并可进入编辑")
        field.editor.insertText(
          String(repeating: "中文段落\n", count: 70), replacementRange: NSRange(location: 0, length: 0))
        check(field.frame.height > base && field.frame.height < 1500, "长结果限制高度，文本框内部可滚动")
        field.editor.undoManager?.undo()
        check(
          field.value == original && feature.recognized == original && field.frame.height == base,
          "撤销恢复结果与高度")
        panel.makeFirstResponder(nil)
      } else {
        check(false, "OCR 编辑器未挂载")
      }
      key(124)
      key(124)
      key(36)
      check(!feature.recognized.contains(" "), "OCR 右键切到去空格")
      key(53)
      wait { panel.ready }
      check(panel.currentScreen == nil && panel.currentTool == nil, "从选区直达 OCR 后按 Esc 返回首页")
      check(panel.open("screenshot"), "主动进入截屏设置")
      panel.showScreen("ocr")
      key(36)
      check(board.string(forType: .string) == feature.recognized, "重进恢复识别内容，回车复制")
      key(53)
      check(
        panel.currentTool == "screenshot" && panel.currentScreen == nil, "从扩展内部进入 OCR 后按 Esc 返回截屏设置"
      )
      key(53)
      wait { panel.ready }
      try snapshot("shot-home")
      let split = ProcessInfo.processInfo.environment["VOIDNIX_VISION_SPLIT"] == "1"
      if split { settle(2.3) }
      autoreleasepool { feature.verifyTextMask(check: check, settle: settle, wait: wait) }
      if split { settle(2.3) }
      if let raw = ProcessInfo.processInfo.environment["VOIDNIX_VISION_ROUNDS"],
        let rounds = Int(raw), rounds > 0
      {
        for round in 1...rounds {
          autoreleasepool {
            feature.startOCR()
            let end = now() + 20_000
            while feature.recognizing && now() < end { settle(0.02) }
            check(!feature.recognizing && feature.recognized.contains("2026"), "重复原生文字识别")
            print(String(format: "识别轮次 %d %.2f ms", round, now() + 20_000 - end))
            key(53)
            key(53)
            wait { panel.ready }
          }
          try snapshot("shot-round-\(round)")
        }
        var mark: Double = 0
        for t in [1.0, 5.0, 15.0, 60.0] {
          settle(t - mark)
          mark = t
          try snapshot("shot-idle-\(Int(t))")
          fflush(nil)
        }
      }
      print("截屏验证通过 \(passed) 项")
    }
  }
#endif
