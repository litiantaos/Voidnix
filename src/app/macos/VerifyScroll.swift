#if VERIFY
  import AppKit
  import Bindings
  import Launcher

  extension Verification {
    func verifyScroll() throws {
      let count = min(
        5, max(1, Int(ProcessInfo.processInfo.environment["VOIDNIX_SCROLL_ROUNDS"] ?? "") ?? 1))
      var samples = [Double]()
      var outputs = [Double]()
      func mark(_ title: String) {
        print(String(format: "%@ %.2f MiB，峰值 %.2f MiB", title, memory(), peakMemory()))
      }
      mark("长图前")
      for round in 1...count {
        var done = false
        var staged: URL?
        Task { @MainActor in
          defer { done = true }
          let capture = ScrollCapture()
          do {
            let offsets = Array(0...56) + Array((48..<56).reversed()) + Array(49...96)
            var valid = true
            for i in offsets {
              let begin = now()
              let frame = try await capture.sample(
                x: 0, y: Double(i * 80), width: 480, height: 320, below: 0, preview: true)
              samples.append(now() - begin)
              if i == 0 || i == 96 {
                guard let data = frame.preview,
                  let ref = CGImageSourceCreateWithData(data as CFData, nil),
                  let info = CGImageSourceCopyPropertiesAtIndex(ref, 0, nil) as? [CFString: Any],
                  let w = info[kCGImagePropertyPixelWidth] as? Int,
                  let h = info[kCGImagePropertyPixelHeight] as? Int
                else { throw CocoaError(.fileReadCorruptFile) }
                print("缩略图像素", w, h)
                check(
                  i == 0 ? (w, h) == (960, 640) : h >= 2000 && w * 16000 == h * 960,
                  "预览保留 Retina 像素和长宽比")
              }
              if frame.stopped
                || (i > 2 && (frame.height != UInt32(640 + i * 160) || frame.preview == nil))
              {
                print("长图错位", i, frame.height, frame.preview?.count ?? 0)
                valid = false
                break
              }
              if [0, 40, 96].contains(i) { mark("长图第 \(i) 帧") }
            }
            check(valid, "连续滚动，反向八次回退再向前，缩略图与实际高度同步")
            let start = now()
            let path = try await capture.finish()
            outputs.append(now() - start)
            mark("PNG 落盘后")
            let url = URL(fileURLWithPath: path)
            staged = url
            guard let ref = CGImageSourceCreateWithURL(url as CFURL, nil),
              let meta = CGImageSourceCopyPropertiesAtIndex(ref, 0, nil) as? [CFString: Any]
            else { throw CocoaError(.fileReadCorruptFile) }
            check(
              meta[kCGImagePropertyPixelWidth] as? Int == 960
                && meta[kCGImagePropertyPixelHeight] as? Int == 16000,
              "PNG 原始尺寸 960×16000")
            check(
              abs((meta[kCGImagePropertyDPIWidth] as? Double ?? 0) - 144) < 0.1,
              "Retina 长图保留 144 dpi")
            check(try await capture.finish() == path, "重复完成沿用同一产物")
          } catch { check(false, error.localizedDescription) }
        }
        let deadline = now() + 30_000
        while !done && now() < deadline { settle(0.003) }
        check(done, "长图导出在时限内")
        wait { staged.map { !FileManager.default.fileExists(atPath: $0.path) } == true }
        mark("长图结束 \(round)")
      }
      report("匹配与实时预览", samples)
      report("长图 PNG 导出", outputs)
      print("长图验证通过 \(passed) 项")
    }
  }
#endif
