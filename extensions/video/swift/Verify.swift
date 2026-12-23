#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  extension Feature {
    package var sourceFiles: [String] { inputs.map(\.path) }
    package var checkedCore: Bool? { status?.available }
    package var converted: WorkProgress? { busy ? nil : state }
    package var activeClip: NSWindow? { editor?.window }
    package var editorReady: Bool { editor?.ready == true && editor?.player.hasFrame == true }
    package var selectedItem: String? { page?.list.selection }
    package var details: [[String]] { inputs.map { metadata[$0]?.columns ?? [] } }
    package var done: Bool { phase == .done }
    package var idle: Bool { runner == nil && phase == .idle }
    package var displayMode: String { options.value.defaultMode }
    package var format: String { options.value.defaultFormat }
    package var executing: Bool { task != nil }
    package func row(_ id: String) { page?.list.reveal(id) }
    package func verifyParameters(_ check: (Bool, String) -> Void) throws {
      let original = VideoOptions()
      check(
        original.params
          == EncodeParams(
            mode: .compress, format: .mp4, quality: .balanced, scale: .original,
            preferHardware: true), "默认压缩 MP4，标准质量，原始大小，优先硬件")
      let modes: [(String, VideoMode, [String], [OutputFormat])] = [
        ("compress", .compress, ["mp4", "mov", "mkv"], [.mp4, .mov, .mkv]),
        (
          "convert", .convert, ["mp4", "mov", "mkv", "webm", "gif"],
          [.mp4, .mov, .mkv, .webm, .gif]
        ),
        ("extract-audio", .extractAudio, ["m4a", "mp3"], [.m4a, .mp3]),
      ]
      check(VideoOptions.modes.map(\.id) == modes.map(\.0), "三种模式保留菜单顺序")
      for (id, mode, names, values) in modes {
        var saved = original
        saved.defaultMode = id
        check(saved.mode.formats.map(\.id) == names, "\(id) 格式菜单顺序")
        for (name, value) in zip(names, values) {
          saved.defaultFormat = name
          saved.normalize()
          check(
            saved.params.mode == mode && saved.params.format == value, "\(id) \(name) 传递准确的模式与格式")
        }
      }
      let legacy = Data(
        #"{"defaultMode":"convert","defaultQuality":"high","defaultFormat":"webm","defaultScale":"1080","outputDir":"out","preferHardware":false}"#
          .utf8)
      var saved = try JSONDecoder().decode(VideoOptions.self, from: legacy)
      saved.normalize()
      let encoded = try JSONEncoder().encode(saved)
      let fields = try JSONSerialization.jsonObject(with: encoded) as? NSDictionary
      let prior = try JSONSerialization.jsonObject(with: legacy) as? NSDictionary
      check(
        fields == prior
          && saved.params
            == EncodeParams(
              mode: .convert, format: .webm, quality: .high, scale: .p1080, preferHardware: false),
        "旧配置字段和硬件偏好原样往返")
      saved.defaultMode = "compress"
      saved.normalize()
      check(saved.defaultFormat == "mp4" && saved.params.scale == .p1080, "从 WebM 切到压缩只纠正容器")
      var invalid = VideoOptions(
        defaultMode: "?", defaultQuality: "?", defaultFormat: "?", defaultScale: "?")
      invalid.normalize()
      check(invalid == original, "未知值分别恢复默认预设")
      var config = VideoOptions(
        defaultMode: "extract-audio", defaultQuality: "small", defaultFormat: "gif",
        defaultScale: "480")
      config.normalize()
      check(
        config.defaultFormat == "m4a" && config.params.scale == .original
          && config.defaultScale == "480" && config.params.quality == .small,
        "音频格式回正，忽略分辨率且保留视频配置")
      config.defaultMode = "convert"
      config.normalize()
      check(config.params.scale == .p480 && config.defaultFormat == "mp4", "从音频切回视频恢复 480p")
      config.defaultScale = "720"
      check(config.params.scale == .p720, "按原值识别 720p")
      var meta = VideoMeta(
        path: "", durationSecs: 3660.6, width: 0, height: 42, videoCodec: "", audioCodec: "",
        sizeBytes: 0, container: "")
      check(meta.columns == ["—", "1:01:01", "—", "—"], "跨小时元数据按秒四舍五入，缺失项不假造")
      meta.durationSecs = .nan
      check(meta.columns[1] == "—", "异常时长显示占位符")
    }
    package func verifyClip(
      _ check: (Bool, String) -> Void, silent: URL, wait: (() -> Bool) -> Void,
      send: (NSWindow, UInt16, NSEvent.ModifierFlags) -> Void,
      snapshot: (String, NSView) throws -> Void
    ) throws {
      guard let editor, let view = editor.window.contentView else {
        throw CocoaError(.fileReadUnknown)
      }
      let window = editor.window
      window.appearance = NSAppearance(named: .aqua)
      func key(_ code: UInt16, _ flags: NSEvent.ModifierFlags = []) { send(window, code, flags) }
      wait { editor.ready && editor.player.hasFrame && editor.hasFilm }
      let total = editor.model.duration
      check(
        total == 3_003_000 && editor.model.current?.frames == 0..<90, "30000/1001 fps，90 帧保留整数时长")
      try snapshot("clip", view)
      func mouse(_ part: NSView, _ kind: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat) {
        let point = part.convert(NSPoint(x: x, y: y), to: nil)
        let event = NSEvent.mouseEvent(
          with: kind == .mouseExited ? .mouseMoved : kind, location: point, modifierFlags: [],
          timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
          context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        switch kind {
        case .leftMouseDown: part.mouseDown(with: event)
        case .leftMouseDragged: part.mouseDragged(with: event)
        case .leftMouseUp: part.mouseUp(with: event)
        case .mouseMoved: part.mouseMoved(with: event)
        case .mouseExited: part.mouseExited(with: event)
        default: break
        }
      }
      let track = editor.track
      let rows = editor.rows
      let source = editor.model.sources[0]
      let initial = view.frame.size
      check(track.frame.size == NSSize(width: 1130, height: 94), "1180×780 工作台的时间轴内容尺寸")
      key(34)
      key(124, [.shift])
      key(31)
      mouse(track, .mouseMoved, 292, 49)
      wait { editor.player.hasFrame }
      check(
        abs(editor.player.transportTime - 1_001_000) < 1000
          && editor.player.visibleTime == 1_001_000,
        "第 30 帧，播放时钟与定格图时间戳一致")
      try snapshot("clip-io", view)
      check(editor.controlsClear, "默认窗口的时间码、传输键和检查器居中且无交叠")
      mouse(track, .mouseExited, 0, 0)
      window.setContentSize(NSSize(width: 900, height: 600))
      view.layoutSubtreeIfNeeded()
      try snapshot("clip-small", view)
      check(
        editor.controlsClear && track.frame.size == NSSize(width: 850, height: 94),
        "最小剪辑窗保留时间轴与检查器宽度")
      window.setContentSize(initial)
      view.layoutSubtreeIfNeeded()
      key(7)
      key(1)
      let first = editor.model.segments[0]
      let last = editor.model.segments[1]
      mouse(track, .leftMouseDown, 765, 42)
      mouse(track, .leftMouseDragged, 765, 45)
      check(track.subviews.count == 3, "轨道短移不触发排序")
      mouse(track, .leftMouseDragged, 15, 42)
      try snapshot("clip-drag", view)
      mouse(track, .leftMouseUp, 15, 42)
      check(editor.model.segments == [last, first], "按轨道边界向前拖动排序")
      let number = rows.handle(0)
      mouse(rows, .leftMouseDown, number.midX, number.midY)
      mouse(rows, .leftMouseDragged, number.midX, rows.card(1).maxY)
      try snapshot("clip-cards", view)
      mouse(rows, .leftMouseUp, number.midX, rows.card(1).maxY)
      check(editor.model.segments == [first, last], "卡片把手拖到末尾按插入位置调整索引")
      let card = rows.card(0)
      mouse(rows, .leftMouseDown, card.midX, card.midY)
      mouse(rows, .leftMouseDragged, card.midX, rows.card(1).midY)
      mouse(rows, .leftMouseUp, card.midX, rows.card(1).midY)
      check(editor.model.segments == [first, last] && editor.model.cursor == 0, "卡身只跳转不排序")
      mouse(track, .leftMouseDown, 0, 8)
      mouse(track, .leftMouseDragged, 565, 8)
      mouse(track, .leftMouseUp, 565, 8)
      check(editor.model.cursor == total / 2 && editor.model.selected == 1, "标尺擦洗切段，播放头决定当前片段")
      mouse(track, .mouseExited, 0, 0)
      editor.speed.click?()
      try snapshot("clip-speed", view)
      key(125)
      key(49)
      check(editor.model.current?.rate == 6, "倍速菜单向下和空格选择")
      editor.speed.click?()
      key(126)
      key(53)
      check(editor.model.current?.rate == 6, "倍速菜单 Esc 丢弃选择")
      wait { editor.player.hasFrame }
      try snapshot("clip-split", view)
      editor.tab(true)
      try snapshot("clip-src", view)
      editor.tab(false)
      var tiny = source
      tiny.durationUs = 33_367
      var room = source
      room.durationUs = 6_673_333
      var invalid = source
      invalid.durationUs = .max
      check(
        !CutList.canRepresent([source, invalid]) && CutList.canRepresent([tiny, room]),
        "异常元数据不能使帧对齐、变速或总时长溢出")
      var extreme = CutList([tiny])
      extreme.silence([SilenceRange(startUs: .max, endUs: .min)], source: 0)
      check(extreme.pending.isEmpty, "忽略异常静音区间")
      extreme.speed(1)
      extreme.step(1)
      check(extreme.cursor == 8_342, "1/4 倍速遵循现版逐帧步长")
      let rail = Rail(cuts: CutList([tiny, tiny, room]), width: 1000)
      check(
        rail.hit(rail.edge(1) + 0.1) == 1 && rail.hit(rail.edge(2) + 0.1) == 2 && rail.hit(-2) == 0
          && rail.hit(-9) == nil, "窄段向中心吸附，宽段按包含关系命中")
      var hidden = source
      hidden.hasAudio = false
      hidden.path = silent.deletingLastPathComponent().appendingPathComponent("unreadable.mp4").path
      editor.edit { $0 = CutList([hidden]) }
      key(2, [.command])
      check(!editor.analyzing && !editor.player.playing, "无音轨时不发起静音分析")
      wait { editor.previewFailed }
      check(editor.previewFailed, "原生播放器无法读取素材时展示预览错误")
      try snapshot("clip-unsupported", view)
      key(51)
      check(editor.model.segments.isEmpty, "删除最后一段进入空态")
      key(36, .command)
      check(!editor.exporting, "空轨禁止快捷键导出")
      editor.tab(true)
      mouse(rows, .leftMouseDown, card.midX, card.midY)
      check(editor.model.selected == nil, "已清空的素材不可点回时间线")
      editor.tab(false)
      var a = source
      a.durationUs = 300_300
      var b = a
      b.path =
        URL(fileURLWithPath: source.path).deletingLastPathComponent().appendingPathComponent(
          "第二个样例.mov"
        ).path
      editor.edit { $0 = CutList([a, b, a]) }
      wait { editor.player.hasFrame }
      key(49)
      let began = ProcessInfo.processInfo.systemUptime
      wait { editor.model.selected == 1 }
      let firstCut = ProcessInfo.processInfo.systemUptime - began
      check(editor.player.composed, "播放头跨片段时 AVPlayer 仍在同一条组合时间线")
      wait { editor.model.selected == 2 }
      let secondCut = ProcessInfo.processInfo.systemUptime - began
      wait { !editor.player.playing }
      let elapsed = ProcessInfo.processInfo.systemUptime - began
      print(
        String(
          format: "三段跨源播放，第一刀 %.1f ms，第二刀 %.1f ms，总长 %.1f ms，理论 900.9 ms", firstCut * 1000,
          secondCut * 1000, elapsed * 1000))
      check(editor.model.cursor == editor.model.duration, "跨源连续播放直至最后一帧")
      editor.edit { $0 = CutList([source]) }
      wait { editor.player.hasFrame }
      key(124)
      check(editor.model.cursor == 33_367, "下一帧")
      key(123)
      key(34)
      key(124, [.shift])
      key(31)
      check(editor.model.markIn == 0 && editor.model.markOut == 1_000_000, "I/O 打点")
      key(51)
      check(editor.model.current?.frames == 30..<90 && editor.model.markIn == nil, "删除选区精确落在帧边界")
      key(124, [.shift])
      key(1)
      check(
        editor.model.segments.count == 2 && editor.model.segments[0].frames == 30..<60, "切分无帧重叠")
      key(48)
      check(editor.model.selected == 1, "Tab 跳到下一段")
      key(126, [.command])
      check(editor.model.segments[0].frames == 60..<90, "⌘↑ 移动片段")
      key(125, [.command])
      key(24)
      check(editor.model.segments.contains { $0.speed == 1.5 }, "按预设变速")
      key(27)
      key(123, [.command])
      key(49)
      wait { editor.model.cursor > 0 || !editor.player.playing }
      key(40)
      check(editor.model.cursor > 0 && !editor.player.playing, "AVPlayer 播放推进和 K 暂停")
      let src = editor.model.sources[0]
      var cuts = CutList([src, src])
      cuts.seek(1_000_000)
      cuts.mark(true)
      cuts.seek(5_000_000)
      cuts.mark(false)
      cuts.remove()
      check(cuts.segments.map(\.frames) == [0..<30, 60..<90], "跨素材区间删除")
      cuts.seek(0)
      cuts.split()
      cuts.seek(.max)
      cuts.split()
      check(cuts.segments.count == 2, "首尾切分不生成空段")
      cuts.silence([SilenceRange(startUs: 1_000_000, endUs: 2_000_000)], source: 0)
      cuts.applySilence()
      check(cuts.segments.map(\.frames) == [0..<30, 60..<90], "停顿不跨素材或现有出点")
      editor.load([URL(fileURLWithPath: src.path)])
      wait { editor.ready && editor.player.hasFrame }
      key(2, [.command])
      wait { !editor.analyzing }
      check(editor.model.pending.count == 1 && editor.model.duration == total, "去停顿先预览")
      try snapshot("clip-silence", view)
      key(53)
      check(editor.model.pending.isEmpty && editor.model.duration == total, "Esc 取消保留片段")
      key(2, [.command])
      wait { !editor.analyzing }
      key(36)
      check(
        editor.model.segments.count == 2 && (2_100_000...2_500_000).contains(editor.model.duration),
        "回车应用并保留前后余量")
      func exportAndReload() throws {
        key(36, [.command])
        wait { !editor.exporting }
        guard let output = editor.output else { throw CocoaError(.fileWriteUnknown) }
        editor.load([output])
        wait { editor.ready && editor.player.hasFrame }
      }
      try exportAndReload()
      check((2_100_000...2_550_000).contains(editor.model.duration), "⌘↩ 精确导出并回读时长")

      editor.load([silent])
      wait { editor.ready && editor.player.hasFrame }
      var mute = editor.model.sources[0]
      try exportAndReload()
      check(!editor.model.sources[0].hasAudio, "纯无声素材不添加音轨")

      // 同一段有声素材前后复用，中间插入双倍速无声素材。回读成片验证声音与切点对齐。
      a.durationUs = 700_700
      mute.durationUs = a.durationUs * 2
      editor.edit {
        $0 = CutList([a, mute, a])
        $0.seek(a.durationUs)
        $0.speed(8)
      }
      let expected = 3 * a.durationUs
      check(editor.model.duration == expected, "无声段变速计入虚拟时间线")
      try exportAndReload()
      check(editor.model.sources[0].hasAudio, "有声与无声素材混剪保留音轨")
      check(abs(editor.model.duration - expected) < 150_000, "混剪回读时长与预览一致")
      func pauseMatches(_ range: Range<Int64>) -> Bool {
        key(2, [.command])
        wait { !editor.analyzing }
        guard editor.model.pending.count == 1, let gap = editor.model.pending.first else {
          return false
        }
        return abs(gap.lowerBound - (range.lowerBound + 150_000)) < 120_000
          && abs(gap.upperBound - (range.upperBound - 150_000)) < 120_000
      }
      check(pauseMatches(a.durationUs..<(2 * a.durationUs)), "只在中间无声段检测到停顿，前后有声")
      mute.durationUs = a.durationUs
      editor.edit { $0 = CutList([mute, a, a]) }
      try exportAndReload()
      check(pauseMatches(0..<mute.durationUs), "无声段开头不影响后续素材的声音")
      key(13, [.command])
      check(self.editor == nil, "⌘W 清理播放器、回调和时间轴")
    }
  }
#endif
