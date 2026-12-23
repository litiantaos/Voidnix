#if VERIFY
  import AppKit
  import ExtArchive
  import Launcher

  extension Verification {
    func verifyArchive() throws {
      let service = work.installed.archive!
      let fs = FileManager.default
      let root = try tmp.appendingPathComponent("归档验证", isDirectory: true).privateDirectory()
      let folder = try root.appendingPathComponent("示例文件夹", isDirectory: true).privateDirectory()
      let note = "Voidnix\n这是一个原生测试。"
      let text = folder.appendingPathComponent("说明.txt")
      let doc = root.appendingPathComponent("说明.txt")
      let broken = root.appendingPathComponent("损坏.zip")
      let target = try root.appendingPathComponent("目标", isDirectory: true).privateDirectory()
      let img = folder.appendingPathComponent("图片.png")
      for url in [
        text, doc, broken, folder.appendingPathComponent(".DS_Store"),
        folder.appendingPathComponent(".hidden"),
      ] {
        try Data(note.utf8).write(to: url)
      }
      try sampleImage(img)
      func open(_ urls: [URL]) {
        check(panel.open("archive", input: .files(urls)), "文件交接 \(urls.count) 项")
        wait { service.idle }
        check(service.selectedItem == "source" && service.ready, "输入行默认已选，可直接回车")
      }
      func secure(_ entries: [String]) {
        let secrets = fields().compactMap { $0 as? NSSecureTextField }
        check(secrets.count == entries.count, "密码框数量 \(entries.count)")
        for (input, value) in zip(secrets, entries) { input.stringValue = value }
        key(36)
        settle()
      }
      func finish(_ output: URL) {
        wait { service.idle }
        check(
          service.lastOutput?.path == output.path && service.urls.isEmpty
            && fs.fileExists(atPath: output.path), "完成后揭晓 \(output.lastPathComponent) 并释放清单")
      }
      func select(_ path: String) {
        for _ in service.entries where service.selectedEntry != path { key(125) }
        check(service.selectedEntry == path, "定位树条目 \(path)")
      }
      check(panel.open("archive") && input.isHidden && !service.compressing, "默认解压空态")
      try snapshot("archive")
      key(36)
      key(125)
      key(36)
      check(service.compressing, "模式下拉按键切换压缩")
      open([folder, doc, doc])
      check(service.urls == [folder, doc] && service.outputName == "archive.zip", "压缩清单去重、默认名称")
      try snapshot("archive-compress")
      service.row("mode")
      key(36)
      key(126)
      key(36)
      check(service.compressing && service.urls == [folder, doc], "拒绝把普通文件当成归档解压")
      service.row("name")
      key(36)
      guard let editor = fields().first else {
        check(false, "归档名称")
        return
      }
      check(editor.currentEditor() != nil, "归档名称行回车聚焦")
      editor.stringValue = "测试输入.7z"
      editor.delegate?.controlTextDidChange?(
        Notification(name: NSControl.textDidChangeNotification, object: editor))
      key(36)
      check(
        service.idle && service.outputName == "测试输入.7z" && editor.currentEditor() == nil, "编辑时回车只失焦"
      )
      service.config(seven: true)
      check(service.outputName == "测试输入.7z", "更换格式保留手写名称")
      service.config()
      check(service.outputName == "测试输入.zip", "扩展名跟随格式")
      action("未加密")
      try snapshot("archive-password")
      secure(["123", "xyz"])
      check(panel.modal && !service.encrypted, "密码不一致不写入")
      secure(["", ""])
      check(!panel.modal && !service.encrypted, "留空清除密码")
      action("已关闭")
      service.row("source")
      service.config(name: "示例")
      key(36)
      action("取消")
      wait { service.idle }
      let plain = root.appendingPathComponent("示例.zip")
      check(service.urls.count == 2 && !fs.fileExists(atPath: plain.path), "取消保留清单且无半成品")
      key(36)
      wait { service.done }
      check(!service.ready, "完成闪现锁定二次执行")
      try snapshot("archive-done")
      finish(plain)
      open([plain])
      check(!service.compressing && !service.encrypted, "自动识别 ZIP")
      try snapshot("archive-extract")
      service.row("browse")
      key(36)
      check(panel.currentScreen == "entries" && !input.isHidden, "单包进入可搜索文件树")
      check(
        service.entries.count == 4 && service.entries.first == "示例文件夹"
          && !service.entries.contains(where: { $0.contains(".hidden") || $0.contains("Store") }),
        "首层展开、过滤隐藏及垃圾记录")
      try snapshot("archive-tree")
      key(123)
      check(service.entries.count == 2, "左键折叠")
      key(124)
      check(service.entries.count == 4, "右键展开")
      search("图片")
      check(service.entries == ["示例文件夹"], "搜索按原版提升包含匹配文件的目录")
      search("")
      select("示例文件夹/说明.txt")
      key(36)
      wait { service.preview == "text" }
      try snapshot("archive-preview")
      select("示例文件夹/图片.png")
      wait { service.preview == "image" }
      try snapshot("archive-picture")
      key(36)
      check(!panel.modal && service.preview == "none", "回车退出文件预览")
      key(36)
      key(53)
      check(!panel.modal && panel.currentScreen == "entries", "Esc 先关闭预览")
      key(53)
      check(panel.currentScreen == nil && panel.query.isEmpty, "返回归档与清除树过滤")
      open([doc])
      action("未加密")
      let secret = "fixture-local-only"
      secure([secret, secret])
      check(service.encrypted, "压缩密码仅本次有效")
      service.config(name: "私密")
      key(36)
      let encrypted = root.appendingPathComponent("私密.zip")
      finish(encrypted)
      open([broken, plain, encrypted])
      check(service.urls == [plain, encrypted], "坏包剔除，其余按原顺序")
      service.config(folder: target)
      key(36)
      wait { service.prompting }
      try snapshot("archive-unlock")
      key(53)
      wait { service.idle }
      let first = target.appendingPathComponent("示例")
      check(
        service.urls == [encrypted] && service.encrypted && fs.fileExists(atPath: first.path),
        "第二个包取消密码，保留未完成项")
      key(36)
      wait { service.prompting }
      secure(["incorrect"])
      wait { service.idle }
      check(
        service.urls == [encrypted]
          && !fs.fileExists(atPath: target.appendingPathComponent("私密").path), "错密码不留临时目录")
      key(36)
      wait { service.prompting }
      secure([secret])
      let extracted = target.appendingPathComponent("私密")
      finish(extracted)
      let payload = try String(
        contentsOf: extracted.appendingPathComponent("说明.txt"), encoding: .utf8)
      check(
        payload == note && !fs.fileExists(atPath: target.appendingPathComponent("示例 2").path),
        "重试只解出剩余包，内容一致")

      open([doc])
      service.config(name: "取消验证", folder: root)
      key(36)
      key(36)
      wait { service.idle }
      check(
        service.urls == [doc]
          && !fs.fileExists(atPath: root.appendingPathComponent("取消验证.zip").path),
        "回车取消尚未开始的归档，保留输入且无残留")
      service.config(seven: true, name: "归档", folder: root)
      action("未加密")
      secure([secret, secret])
      key(36)
      let seven = root.appendingPathComponent("归档.7z")
      finish(seven)
      open([seven])
      check(service.encrypted, "7Z 列表识别加密项")
      service.config(folder: target)
      key(36)
      wait { service.prompting }
      secure([secret])
      let expanded = target.appendingPathComponent("归档")
      finish(expanded)
      let decoded = try String(
        contentsOf: expanded.appendingPathComponent("说明.txt"), encoding: .utf8)
      check(decoded == note, "7Z 口令往返内容一致")
      let config = tmp.appendingPathComponent("extensions/archive/config.json")
      settle(0.38)
      let data = try Data(contentsOf: config)
      let prefs = try JSONSerialization.jsonObject(with: data) as? [String: Int]
      check(prefs == ["level": 1], "配置仅持久化压缩级别")
      try snapshot("archive-after-encryption")
      let rounds = Int(ProcessInfo.processInfo.environment["VOIDNIX_ARCHIVE_ROUNDS"] ?? "") ?? 1
      var immediate = [Double]()
      var stable = [Double]()
      var prepared = [Double]()
      var dispatch = [Double]()
      for i in 0..<rounds {
        try autoreleasepool {
          let entry = now()
          open([doc])
          service.config(name: "副本", folder: root)
          if i % 2 != 0 {
            settle(0.001)
            CATransaction.flush()
            prepared.append(now() - entry)
          }
          let start = now()
          key(36)
          dispatch.append(now() - start)
          wait { service.done }
          if i % 2 == 0 { immediate.append(now() - start) } else { stable.append(now() - start) }
          let path = root.appendingPathComponent(i == 0 ? "副本.zip" : "副本 \(i+1).zip")
          finish(path)
          open([path])
          service.row("browse")
          key(36)
          key(36)
          wait { service.preview == "text" }
          key(53)
          key(53)
          service.row("source")
          service.config(folder: target)
          key(36)
          finish(target.appendingPathComponent(path.deletingPathExtension().lastPathComponent))
          weak var old: (any Page)?
          old = panel.activePage
          key(53)
          settle()
          check(old == nil, "第 \(i+1) 轮归档页与条目树释放")
          if !metrics && i == 0 { try snapshot("archive-home") }
        }
        if metrics && (i == 0 || (i + 1) % 5 == 0 || i + 1 == rounds) {
          try snapshot("archive-cycle-" + String(i + 1))
        }
      }
      if !prepared.isEmpty { report("交接至首帧提交", prepared) }
      if !dispatch.isEmpty { report("回车事件同步处理", dispatch) }
      if !immediate.isEmpty { report("立即回车至 ZIP 完成反馈", immediate) }
      if !stable.isEmpty { report("首帧后回车至 ZIP 完成反馈", stable) }
      print(String(format: "归档验证通过 %d 项，退出页后 %.2f MiB", passed, memory()))
    }
  }
#endif
