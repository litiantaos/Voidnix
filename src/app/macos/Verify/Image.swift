#if VERIFY
  import AppKit
  import ExtImage
  import Launcher
  import ImageIO
  import UniformTypeIdentifiers

  extension Verification {
    func verifyImage() throws {
      let service = work.installed.image!
      let root = try tmp.appendingPathComponent("图片", isDirectory: true).privateDirectory()
      let a = root.appendingPathComponent("红色.png")
      let b = root.appendingPathComponent("蓝色.png")
      let subject = root.appendingPathComponent("苹果.png")
      try autoreleasepool {
        try sampleImage(a, red: true)
        try sampleImage(b)
        try sampleImage(subject, width: 768, height: 768, subject: true)
      }
      func size(_ url: URL) -> String {
        guard let data = try? Data(contentsOf: url, options: .mappedIfSafe), data.count >= 24 else {
          return ""
        }
        return data.withUnsafeBytes { bytes in
          let w = bytes.loadUnaligned(fromByteOffset: 16, as: UInt32.self).bigEndian
          let h = bytes.loadUnaligned(fromByteOffset: 20, as: UInt32.self).bigEndian
          return "\(w)×\(h)"
        }
      }
      func open(_ files: [URL]) {
        check(panel.open("image", input: .files(files)), "交接 \(files.count) 张")
        settle()
        wait { service.idle && service.ready }
      }
      func save(_ expected: String) {
        let before = panel.noticeCount
        action("保存")
        wait { service.idle }
        let label = panel.lastNotice?.subviews.compactMap { $0 as? NSTextField }.first
        check(
          panel.noticeCount == before + 1
            && (panel.queuedNotices.last ?? label?.stringValue) == expected,
          "保存提示与落盘数量一致 · \(expected)")
      }
      func left() -> Int {
        (try? FileManager.default.contentsOfDirectory(atPath: service.folder.path).count) ?? 0
      }
      check(panel.open("image") && input.isHidden && service.urls.isEmpty, "图片首页输入禁用")
      try snapshot("image")
      action("设置")
      check(!input.isHidden && panel.isSettings, "图片设置可过滤")
      try snapshot("image-config")
      key(36)
      key(125)
      key(36)
      check(fields().first is NSSecureTextField, "切换云端显示密钥")
      action("显示")
      check(!(fields().first is NSSecureTextField), "显示密钥")
      action("隐藏")
      try snapshot("image-bria")
      search("令牌")
      check(fields().isEmpty, "过滤设置收起密钥")
      key(53)
      if panel.isSettings { key(53) }
      open([a, b, a])
      check(
        service.urls == [a, b] && service.stitching && service.focused == a
          && service.selectedRow == "source", "多图同步去重并定位文件行")
      try snapshot("image-stitch")
      action("下移")
      check(service.urls == [b, a] && service.focused == a, "移动保持当前张")
      action("下移")
      guard let gap = fields().first else {
        check(false, "找到间距输入")
        return
      }
      gap.stringValue = "-12"
      gap.delegate?.controlTextDidChange?(
        Notification(name: NSControl.textDidChangeNotification, object: gap))
      action("复制")
      check(!service.idle, "拼接时清单锁定")
      wait { service.done }
      check(service.stitched.map(size) == "500×612", "纵向宽 500 负间距 12")
      try snapshot("image-done")
      wait { service.idle }
      let before = service.stitched
      let bytes = try Data(contentsOf: before!)
      check(board.data(forType: .png) == bytes, "专用粘贴板收到 PNG")
      save("已保存")
      let out = root.appendingPathComponent("红色.stitch.png")
      let exported = try Data(contentsOf: out)
      check(service.stitched == before && exported == bytes && left() == 1, "相同参数复用同一份结果并保存")
      service.options(vertical: false, edge: 500, gap: 5)
      check(service.stitched == nil && left() == 0, "改变参数即时回收旧输出")
      try snapshot("image-horizontal")
      key(36)
      wait { service.idle }
      check(size(out) == "1605×500", "横向等高正间距与同名输出")
      action("移除图片")
      check(service.focused == b && service.urls == [b] && left() == 0, "删除当前张切到相邻项")
      open([a])
      check(!service.stitching && service.urls == [b, a] && service.focused == a, "单图追加直达移除背景")
      try snapshot("image-remove")
      service.choose(b)
      wait { service.ready }
      check(!Style.motion || service.hasTransition, "预览交叉淡入")
      key(36)
      check(panel.isSettings && !service.stitching, "缺少 Token 引导配置")
      service.configure(cloud: true, token: "fixture")
      check(
        flushEdits() && isPrivateFile(tmp.appendingPathComponent("extensions/image/config.json")),
        "Bria 配置仅属主可读写")
      key(53)
      action("开始")
      wait { service.stage == "uploading" || service.generated.count > 0 }
      try snapshot("image-processing")
      wait { service.idle }
      check(
        service.generated.count == 1 && service.generated[b] != nil && !service.done,
        "部分失败保留成功结果且无成功闪现")
      let existing = root.appendingPathComponent("蓝色.nobg.png")
      let sentinel = Data("已有内容".utf8)
      try sentinel.write(to: existing)
      save("已保存")
      let numbered = root.appendingPathComponent("蓝色.nobg 2.png")
      check(
        try Data(contentsOf: existing) == sentinel
          && Data(contentsOf: numbered) == Data(contentsOf: b),
        "多图只成功一张也编号并保留已有文件")
      try FileManager.default.removeItem(at: existing)
      key(36)
      wait { service.done }
      check(service.generated.count == 2, "只重试缺失结果")
      wait { service.idle }
      save("已保存 2 张")
      check(
        [a, b].allSatisfy {
          size($0.deletingPathExtension().appendingPathExtension("nobg.png")) == "320×200"
        }, "保存全部已出结果")
      action("复制")
      wait { service.idle }
      let original = try Data(contentsOf: b)
      check(
        board.data(forType: .png) == original && board.types?.contains(.voidnixSource) == true,
        "复制当前结果和来源")
      action("复制")
      board.clearContents()
      board.setString("稍后复制", forType: .string)
      wait { service.idle }
      check(board.string(forType: .string) == "稍后复制", "图片导出不覆盖更新的剪贴板内容")
      service.configure(cloud: true, token: "fixture", maxEdge: 1024)
      check(service.generated.isEmpty && left() == 0, "修改上限使旧结果失效")
      action("清空")
      open([a])
      action("开始")
      wait { service.stage == "uploading" }
      service.configure(cloud: false)
      wait { service.idle }
      check(service.generated.isEmpty && left() == 0, "引擎切换丢弃并清理在途结果")
      action("清空")
      open([subject])
      try snapshot("image-before-vision")
      func waitForVision() {
        let deadline = now() + 125000
        while !service.idle && now() < deadline {
          RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.01))
        }
      }
      let start = now()
      key(36)
      waitForVision()
      print(String(format: "本机抠图含完成闪现 %.2f ms", now() - start))
      guard let cut = service.generated[subject] else {
        check(false, "Vision 检测合成主体")
        return
      }
      check(size(cut) == "768×768", "Vision 保持原始画布")
      autoreleasepool {
        let image = CGImageSourceCreateImageAtIndex(
          CGImageSourceCreateWithURL(cut as CFURL, nil)!, 0, nil)!
        let ctx = CGContext(
          data: nil, width: 12, height: 12, bitsPerComponent: 8, bytesPerRow: 48,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: 12, height: 12))
        let pixels = ctx.data!.assumingMemoryBound(to: UInt8.self)
        check(pixels[3] < 25 && pixels[(6 * 12 + 6) * 4 + 3] > 230, "背景透明，主体保留不透明度")
      }
      try snapshot("image-vision")
      let apple = root.appendingPathComponent("苹果.nobg.png")
      try sentinel.write(to: apple)
      save("已保存")
      let png = try Data(contentsOf: cut)
      check(try Data(contentsOf: apple) == png, "单图仍更新同名文件")
      let other = root.appendingPathComponent("苹果.jpg")
      try sampleImage(other, width: 512, height: 512, subject: true, format: .jpeg)
      service.insert([other])
      wait { service.idle }
      action("开始")
      waitForVision()
      save("已保存 2 张")
      check(
        try Data(contentsOf: apple) == png
          && Data(contentsOf: root.appendingPathComponent("苹果.nobg 2.png")) == png
          && size(root.appendingPathComponent("苹果.nobg 3.png")) == "512×512",
        "同名 PNG 和 JPEG 的去背景结果分别保存")
      try FileManager.default.removeItem(at: cut)
      save("已保存 1 张，1 张失败")
      check(
        size(root.appendingPathComponent("苹果.nobg 4.png")) == "512×512",
        "一个结果丢失时继续保存另一张")
      action("清空")
      check(service.urls.isEmpty && left() == 0 && service.selectedRow == "tool", "清空结果与临时文件")
      key(53)
      let rounds = Int(ProcessInfo.processInfo.environment["VOIDNIX_IMAGE_ROUNDS"] ?? "") ?? 2
      var times = [Double]()
      for i in 0..<rounds {
        autoreleasepool {
          open([a, b, subject])
          if metrics && i < 3 {
            print(String(format: "%d 准备 %.2f 峰值 %.2f", i + 1, memory(), peakMemory()))
          }
          let vertical = i % 2 == 0
          service.options(
            vertical: vertical, edge: UInt32([500, 1000, 2000][i % 3]), gap: Int32(i % 5) - 2)
          let start = now()
          key(36)
          wait { service.done }
          times.append(now() - start)
          if metrics && i < 3 {
            print(String(format: "%d 编码完成 %.2f 峰值 %.2f", i + 1, memory(), peakMemory()))
          }
          wait { service.idle }
          check(service.stitched != nil && left() == 1, "第 \(i+1) 轮单个成品")
          action("清空")
          weak var page: (any Page)?
          page = panel.activePage
          key(53)
          settle()
          check(page == nil && left() == 0, "离开释放页面与成品")
        }
        if i == 0 || i == rounds - 1 || (i + 1) % 10 == 0 {
          try snapshot("image-cycle-" + String(i + 1))
        }
      }
      if !times.isEmpty { report("三图拼接", times) }
      func editToken(_ value: String) throws {
        guard let field = fields().first, panel.makeFirstResponder(field),
          let editor = field.currentEditor() as? NSTextView
        else { throw CocoaError(.validationMissingMandatoryProperty) }
        editor.selectAll(nil)
        editor.insertText(value, replacementRange: editor.selectedRange())
      }
      service.configure(cloud: true)
      panel.present("image")
      panel.showScreen(Screen.settingsID)
      try editToken("draft")
      check(service.token.isEmpty && flushEdits(), "编辑中的密钥不提交")
      try editToken("complete")
      action("显示")
      check(service.token == "complete" && fields().first?.stringValue == "complete", "切换显示保留完整密钥")
      try editToken("changed")
      panel.showScreen(nil)
      check(service.token == "changed", "切页提交密钥")
      panel.showScreen(Screen.settingsID)
      try editToken("last")
      panel.dismiss()
      check(service.token == "last" && flushEdits(), "关闭面板保存最后一次密钥输入")
      settle(0.2)
      print(String(format: "图片验证通过 %d 项，隐藏后 %.2f MiB", passed, memory()))
    }
  }
  func sampleImage(
    _ file: URL, width: Int = 320, height: Int = 200, red: Bool = false, subject: Bool = false,
    format: UTType = .png
  ) throws {
    let rgb = CGColorSpace(name: CGColorSpace.sRGB)!
    let ctx = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0, space: rgb,
      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
    let box = CGRect(x: 0, y: 0, width: width, height: height)
    ctx.setFillColor(
      subject
        ? CGColor(gray: 0.97, alpha: 1)
        : (red
          ? CGColor(red: 0.965, green: 0.451, blue: 0.384, alpha: 1)
          : CGColor(red: 0.239, green: 0.51, blue: 0.941, alpha: 1)))
    ctx.fill(box)
    if subject {
      ctx.translateBy(x: box.midX, y: box.midY)
      let scale = min(box.width, box.height) / 500
      ctx.scaleBy(x: scale, y: scale)
      ctx.saveGState()
      ctx.setShadow(
        offset: CGSize(width: 12, height: -18), blur: 18, color: CGColor(gray: 0, alpha: 0.38))
      let ball = CGRect(x: -150, y: -162, width: 300, height: 300)
      ctx.setFillColor(CGColor(red: 1, green: 0.1, blue: 0.01, alpha: 1))
      ctx.fillEllipse(in: ball)
      ctx.restoreGState()
      ctx.saveGState()
      ctx.addEllipse(in: ball)
      ctx.clip()
      let colors = [
        CGColor(red: 1, green: 0.85, blue: 0.59, alpha: 1),
        CGColor(red: 0.91, green: 0.18, blue: 0.06, alpha: 1),
        CGColor(red: 0.53, green: 0.026, blue: 0.015, alpha: 1),
      ]
      let gradient = CGGradient(
        colorsSpace: rgb, colors: colors as CFArray, locations: [0, 0.45, 1])!
      ctx.drawRadialGradient(
        gradient, startCenter: CGPoint(x: -56, y: 60), startRadius: 0, endCenter: .zero,
        endRadius: 171, options: [.drawsAfterEndLocation])
      ctx.restoreGState()
      ctx.setStrokeColor(CGColor(red: 0.36, green: 0.22, blue: 0.06, alpha: 1))
      ctx.setLineWidth(12)
      ctx.setLineCap(.round)
      ctx.move(to: CGPoint(x: 0, y: 116))
      ctx.addQuadCurve(to: CGPoint(x: 26, y: 200), control: CGPoint(x: 0, y: 152))
      ctx.strokePath()
      ctx.setFillColor(CGColor(red: 0.12, green: 0.5, blue: 0.06, alpha: 1))
      ctx.move(to: CGPoint(x: 4, y: 155))
      ctx.addQuadCurve(to: CGPoint(x: -112, y: 198), control: CGPoint(x: -60, y: 130))
      ctx.addQuadCurve(to: CGPoint(x: 4, y: 155), control: CGPoint(x: -24, y: 215))
      ctx.fillPath()
    }
    guard
      let writer = CGImageDestinationCreateWithURL(
        file as CFURL, format.identifier as CFString, 1, nil), let image = ctx.makeImage()
    else { throw CocoaError(.fileWriteUnknown) }
    CGImageDestinationAddImage(writer, image, nil)
    guard CGImageDestinationFinalize(writer) else { throw CocoaError(.fileWriteUnknown) }
  }

#endif
