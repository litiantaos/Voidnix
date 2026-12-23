#if VERIFY
  import AppKit
  import Bindings
  import ExtFinderExt
  import ExtVideo
  import ExtImage
  import ExtArchive
  import Launcher
  import UniformTypeIdentifiers

  extension Verification {
    func verifyFinder() throws {
      let finder = work.installed.finderExt!
      let root = tmp.appendingPathComponent("Finder", isDirectory: true)
      try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
      let movie = try sampleVideo()
      let files = [
        movie.path, tmp.appendingPathComponent("彩色图.PNG").path,
        root.appendingPathComponent("压缩包.tar.xz").path,
      ]
      finder.sample = FinderContext(paths: files, target: root.path)
      let apps = [
        "/System/Applications/TextEdit.app", "/System/Applications/Preview.app",
        "/System/Applications/Utilities/Terminal.app", "/System/Applications/Notes.app",
      ]
      let names = Dictionary(uniqueKeysWithValues: zip(apps, ["文本编辑", "预览", "终端", "备忘录"]))
      finder.installed = { _ in names }
      finder.suggestions = [apps[0], "/Missing.app", apps[1], apps[1], apps[2], apps[3]]
      let all = [
        "open", "video", "image", "archive", "copy", "terminal", "new", "hidden", "finder-ext",
      ]
      check(panel.open("finder-ext"), "打开访达工具浏览模式")
      check(
        finder.ids == all && finder.reads == 0 && panel.keys.label("finder-ext") == "⌥F",
        "浏览时不请求访达选区")
      try snapshot("finder")
      guard let list = descendants(view).compactMap({ $0 as? SettingsView }).first else {
        check(false, "访达操作列表未挂载")
        return
      }
      check(list.labelsCoverViewport, "自适应增高后仍显示末行和通用分组")
      key(126)
      settle()
      check(list.selection == "finder-ext" && list.labelsCoverViewport, "回绕末行仍完整")
      key(125)
      key(36)
      check(panel.currentScreen == nil && finder.reads == 0, "浏览不能执行操作")
      search("新建")
      check(finder.ids == ["new"] && list.labelsCoverViewport, "过滤后收缩，保留命中行")
      search("")
      finder.invoke(in: panel)
      wait { finder.idle }
      check(finder.ids == all && panel.activePage?.summary == "示例录制.mp4 / 彩色图.PNG +1", "选区数量与摘要")
      try snapshot("finder-selection")
      search("彩色图")
      check(finder.ids == ["image"], "过滤选区文件名")
      search("")
      key(36)
      wait { finder.idle }
      check(panel.currentScreen == "openWith" && finder.ids == apps, "按系统推荐去重、清理缺失应用")
      try snapshot("finder-open")
      search("PREVIEW.APP")
      check(finder.ids == [apps[1]], "按应用路径过滤")
      finder.failOpen = true
      key(36)
      wait { finder.idle }
      check(finder.history.isEmpty, "打开失败不写最近使用")
      finder.failOpen = false
      key(36)
      wait { finder.idle }
      check(finder.history == [apps[1]] && finder.opened?.1 == files, "全选区传给所选 App")
      for target in [apps[2], apps[0], apps[3], apps[0]] {
        search(target)
        key(36)
        wait { finder.idle }
      }
      check(finder.history == [apps[0], apps[3], apps[2]], "最近使用去重且最多三项")
      check(flushEdits(), "访达最近应用保存完成")
      let opened = try replayExtension(
        ExtFinderExt.Feature.self, at: tmp.appendingPathComponent("extensions/finder-ext"))
      check(opened.history == finder.history, "从独立文件恢复最近应用")
      key(53)
      check(panel.currentScreen == nil && panel.query.isEmpty && finder.ids == all, "返回目录清除二级过滤")
      key(36)
      wait { finder.idle }
      check(finder.ids == [apps[0], apps[3], apps[2], apps[1]], "最近应用置顶后合并推荐")
      key(53)
      search("视频")
      key(36)
      check(
        panel.currentTool == "video" && work.installed.video!.sourceFiles == [movie.path],
        "选区按类型同步交接目标页")
      key(53)
      check(
        panel.currentTool == "finder-ext" && finder.ids == all
          && panel.activePage?.summary.contains("彩色图") == true, "跨扩展返回恢复上下文")
      try sampleImage(URL(fileURLWithPath: files[1]))
      search("彩色图")
      key(36)
      wait { work.installed.image!.ready }
      check(
        panel.currentTool == "image" && work.installed.image!.focused?.path == files[1],
        "访达投递图片并完成预览")
      key(53)
      check(panel.currentTool == "finder-ext" && finder.ids == all, "图片返回访达选区")
      search("拷贝")
      let revision = board.changeCount
      let sample = finder.sample
      finder.sample = nil
      key(36)
      wait { finder.idle }
      check(
        board.changeCount == revision && panel.currentTool == "finder-ext",
        "复查选区失败时保留剪贴板和当前界面")
      finder.sample = sample
      key(36)
      wait { finder.idle }
      check(board.string(forType: .string) == files.joined(separator: "\n"), "多选路径由专用粘贴板接收")
      search("")
      finder.sample = FinderContext(paths: [], target: root.path)
      finder.invoke(in: panel)
      wait { finder.idle }
      check(
        finder.ids == ["open", "copy", "terminal", "new", "hidden", "finder-ext"],
        "重入重读选区，空选区移除三个入口")
      search("拷贝")
      key(36)
      wait { finder.idle }
      check(board.string(forType: .string) == root.path, "空选区回退窗口目录")
      search("新建")
      key(36)
      try snapshot("finder-create")
      guard let editor = fields().first else {
        check(false, "新建文件输入框")
        return
      }
      check(
        editor.stringValue == "Untitled.txt"
          && editor.currentEditor()?.selectedRange == NSRange(location: 0, length: 8), "只选中扩展名前的主体")
      editor.stringValue = "../非法"
      key(36)
      wait { finder.idle }
      check(panel.modal && finder.created == nil && editor.stringValue == "../非法", "非法名字保留编辑现场")
      editor.stringValue = " 笔记.txt "
      key(36)
      key(36)
      wait { finder.idle }
      check(
        !panel.modal
          && (try? FileManager.default.contentsOfDirectory(atPath: root.path)) == ["笔记.txt"],
        "回车连按不重复创建")
      key(36)
      fields().first?.stringValue = "笔记.txt"
      key(36)
      wait { finder.idle }
      check(finder.created?.hasSuffix("/笔记 2.txt") == true, "同名文件保留并自动编号")
      search("隐藏")
      key(36)
      wait { finder.idle }
      check(finder.toggles == 1, "隐藏文件仅命中模拟操作")
      search("")
      finder.sample = FinderContext(
        paths: [files[2], root.appendingPathComponent("第二个.ZIP").path], target: root.path)
      finder.invoke(in: panel)
      wait { finder.idle }
      search("解压")
      check(finder.ids == ["archive"], "复合扩展名与全归档选择")
      search("")
      let zip = tmp.appendingPathComponent("归档.zip")
      try (Data([80, 75, 5, 6]) + Data(repeating: 0, count: 18)).write(to: zip)
      finder.sample = FinderContext(paths: [zip.path], target: root.path)
      finder.invoke(in: panel)
      wait { finder.idle }
      search("解压")
      key(36)
      wait { work.installed.archive!.idle }
      check(
        panel.currentTool == "archive" && work.installed.archive!.urls == [zip]
          && !work.installed.archive!.compressing, "真实空 ZIP 从访达进入解压页")
      key(53)
      check(panel.currentTool == "finder-ext" && panel.query.isEmpty, "从解压页返回访达")
      func selectFiles(_ urls: [URL]) {
        search("")
        finder.sample = FinderContext(paths: urls.map(\.path), target: root.path)
        finder.invoke(in: panel)
        wait { finder.idle }
      }
      let video = panel.fileTypes(for: "video")
      let archive = panel.fileTypes(for: "archive")
      let stream = root.appendingPathComponent("源码.TS")
      let gzip = root.appendingPathComponent("日志.gz")
      let plain = root.appendingPathComponent("无后缀")
      check(
        panel.fileTypes(for: "image").contentTypes.contains(.png)
          && UTType(filenameExtension: "ts").map(video.contentTypes.contains) == true
          && UTType(filenameExtension: "gz").map(archive.contentTypes.contains) == true,
        "选取器保留 PNG、TS 和单层 GZ")
      selectFiles([stream, gzip, plain])
      check(!finder.ids.contains("video") && !finder.ids.contains("image"), "访达不把 TS 当作视频推荐")
      search("解压")
      check(finder.ids.isEmpty && !archive.recommends(gzip.path), "单层 GZ 和混合选区不推荐解压")
      let other = root.appendingPathComponent(movie.lastPathComponent)
      try FileManager.default.copyItem(at: movie, to: other)
      selectFiles([movie, stream, other, plain])
      search("视频")
      key(36)
      check(
        work.installed.video!.sourceFiles == [movie.path, other.path],
        "访达按原顺序交接不同目录的同名视频，排除 TS 和无后缀文件")
      key(53)
      let tar = root.appendingPathComponent("样例.TAR.GZ")
      try FileManager.default.copyItem(at: zip, to: tar)
      selectFiles([tar])
      search("解压")
      key(36)
      wait { work.installed.archive!.idle }
      check(
        work.installed.archive!.urls == [tar] && work.installed.archive!.ready
          && !work.installed.archive!.compressing, "大写 TAR.GZ 推荐解压，实际格式按 ZIP 内容探测")
      key(53)
      let hidden = root.appendingPathComponent(".tar.gz")
      check(
        archive.recommends(hidden.path) && panel.open("archive", input: .files([hidden]))
          && work.installed.archive!.compressing, "隐藏文件 .tar.gz 保留访达后缀提示和交接时的压缩模式")
      key(53)
      finder.pause = 50
      finder.invoke(in: panel)
      key(53)
      wait { panel.ready }
      settle(0.08)
      check(panel.currentTool == nil, "退出不接收过期选区")
      finder.pause = 0
      let rounds = min(
        100,
        max(1, ProcessInfo.processInfo.environment["VOIDNIX_FINDER_ROUNDS"].flatMap(Int.init) ?? 1))
      var samples = [Double]()
      for round in 1...rounds {
        weak var old: (any Page)?
        try autoreleasepool {
          let start = now()
          finder.invoke(in: panel)
          wait { finder.idle }
          old = panel.activePage
          key(36)
          wait { finder.idle }
          check(finder.ids.count == apps.count, "恢复推荐应用")
          key(53)
          key(53)
          wait { panel.ready }
          samples.append(now() - start)
          if round.isMultiple(of: 10) { try snapshot("finder-\(round)") }
        }
        check(old == nil, "旧访达界面释放")
      }
      report("访达进入、推荐与返回（合成输入）", samples)
      try snapshot("finder-after")
      print("访达验证通过 \(passed) 项")
    }
  }
#endif
