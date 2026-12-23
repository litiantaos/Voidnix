import CoreGraphics
import Foundation

/// 只通过匿名管道传递当前选区。Vision 的模型与缓存由根据需要启动的原生进程持有。
struct Readout: Codable, Sendable {
  var text = ""
  var boxes: [CGRect] = []
  var error: String?
  #if VERIFY
    var peak: Double?
    var elapsed: Double?
  #endif
}

extension FileHandle {
  fileprivate func receive(_ count: Int) throws -> Data? {
    var data = Data(count: count)
    var offset = 0
    try data.withUnsafeMutableBytes { (buffer: UnsafeMutableRawBufferPointer) in
      while offset < count {
        let n = Darwin.read(
          fileDescriptor, buffer.baseAddress!.advanced(by: offset), count - offset)
        if n < 0 && errno == EINTR { continue }
        if n == 0 && offset == 0 { return }
        guard n > 0 else { throw CocoaError(.fileReadCorruptFile) }
        offset += n
      }
    }
    return offset == 0 ? nil : data
  }
  fileprivate func send(_ values: [UInt32]) throws {
    try values.withUnsafeBytes { try write(contentsOf: $0) }
  }
}

#if VISION_READER
  import Vision
  @main struct VisionReader {
    static func main() throws {
      while let header = try FileHandle.standardInput.receive(16) {
        try autoreleasepool {
          // 进程被宿主关闭时输入 EOF。系统识别器长期无响应时也能让本次调用收束。
          alarm(60)
          let start = ProcessInfo.processInfo.systemUptime
          var output: Readout
          do { output = try read(header) } catch {
            output = Readout(error: error.localizedDescription)
          }
          #if VERIFY
            output.elapsed = (ProcessInfo.processInfo.systemUptime - start) * 1000
            output.peak = peakMemory()
          #endif
          let bytes = try JSONEncoder().encode(output)
          try FileHandle.standardOutput.send([UInt32(bytes.count)])
          try FileHandle.standardOutput.write(contentsOf: bytes)
          alarm(0)
        }
      }
    }
    static func read(_ header: Data) throws -> Readout {
      func field(_ i: Int) -> Int {
        header.withUnsafeBytes { Int($0.loadUnaligned(fromByteOffset: i * 4, as: UInt32.self)) }
      }
      let w = field(0)
      let h = field(1)
      let stride = field(2)
      guard (1...65536).contains(w), (1...65536).contains(h), w * h <= 100_000_000,
        (w * 4...w * 4 + 1024).contains(stride),
        let raw = try FileHandle.standardInput.receive(stride * h)
      else { throw CocoaError(.fileReadCorruptFile) }
      guard let provider = CGDataProvider(data: raw as CFData),
        let image = CGImage(
          width: w, height: h, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: stride,
          space: CGColorSpace(name: CGColorSpace.sRGB)!,
          bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
          provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent)
      else { throw CocoaError(.fileReadCorruptFile) }
      let detect = VNRecognizeTextRequest()
      detect.recognitionLanguages = ["zh-Hans", "zh-Hant", "en-US", "ja"]
      detect.recognitionLevel = .accurate
      if field(3) == 1 {
        detect.usesLanguageCorrection = false
        try VNImageRequestHandler(cgImage: image).perform([detect])
        return Readout(boxes: (detect.results ?? []).map(\.boundingBox))
      }
      let codes = VNDetectBarcodesRequest()
      detect.usesLanguageCorrection = true
      try VNImageRequestHandler(cgImage: image).perform([detect, codes])
      let symbols = codes.results?.compactMap(\.payloadStringValue) ?? []
      let lines =
        symbols.isEmpty
        ? (detect.results ?? []).compactMap { $0.topCandidates(1).first?.string } : symbols
      return Readout(text: lines.joined(separator: "\n"))
    }
  }
#else
  import Launcher

  /// 同时至多一次识别，已过期的请求在排队时取消。退出和错误路径均关闭管道并等到进程回收。
  actor ImageReader {
    static let shared = ImageReader()
    private final class Worker {
      let child: Process
      let input = Pipe(), output = Pipe()
      let boxes: Bool
      #if VERIFY
        let run: WorkerRun
      #endif
      init(boxes: Bool) throws {
        self.boxes = boxes
        child = try Process(helper: "VisionReader")
        child.standardInput = input
        child.standardOutput = output
        _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
        #if VERIFY
          run = WorkerRun()
        #endif
        try child.run()
        #if VERIFY
          Task.detached { [child] in await measureFootprint(child, name: "Vision") }
        #endif
      }
      func finish() {
        try? input.fileHandleForWriting.close()
        try? output.fileHandleForReading.close()
        child.waitUntilExit()
        #if VERIFY
          run.report(child)
        #endif
      }
      func result(_ pixels: CGImage, _ data: CFData) throws -> Readout {
        let out = input.fileHandleForWriting
        let reader = output.fileHandleForReading
        try out.send([
          UInt32(pixels.width), UInt32(pixels.height), UInt32(pixels.bytesPerRow), boxes ? 1 : 0,
        ])
        try out.write(contentsOf: data as Data)
        guard let frame = try reader.receive(4) else {
          throw CocoaError(.executableRuntimeMismatch)
        }
        let n = frame.withUnsafeBytes { Int($0.loadUnaligned(as: UInt32.self)) }
        guard (1...16_777_216).contains(n), let raw = try reader.receive(n) else {
          throw CocoaError(.fileReadCorruptFile)
        }
        return try JSONDecoder().decode(Readout.self, from: raw)
      }
    }
    private var worker: Worker?
    private var expiry: Task<Void, Never>?
    func finish() {
      expiry?.cancel()
      expiry = nil
      worker?.finish()
      worker = nil
    }
    func read(_ image: CGImage, boxes: Bool = false) throws -> Readout {
      try Task.checkCancellation()
      let w = image.width
      let h = image.height
      guard w <= 65536, h <= 65536, w * h <= 100_000_000 else {
        throw CocoaError(.fileReadTooLarge)
      }
      let pixels: CGImage
      if image.bitsPerComponent == 8 && image.bitsPerPixel == 32
        && image.alphaInfo == .premultipliedLast
        && image.bytesPerRow <= w * 4 + 1024 && image.bitmapInfo.intersection(.byteOrderMask) == []
      {
        pixels = image
      } else {
        guard let ctx = bitmap(w, h) else { throw CocoaError(.fileReadCorruptFile) }
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        guard let converted = ctx.makeImage() else { throw CocoaError(.fileReadCorruptFile) }
        pixels = converted
      }
      guard let data = pixels.dataProvider?.data, CFDataGetLength(data) == pixels.bytesPerRow * h
      else { throw CocoaError(.fileReadCorruptFile) }
      expiry?.cancel()
      // 两种识别流程会各自保留模型缓存。只有相同流程在短时间内复用进程。
      if let worker, worker.boxes != boxes || !worker.child.isRunning { finish() }
      let channel = try worker ?? Worker(boxes: boxes)
      worker = channel
      let result: Readout
      do {
        result = try channel.result(pixels, data)
      } catch {
        finish()
        throw error
      }
      expiry = Task { [weak self] in
        do { try await Task.sleep(for: .seconds(2)) } catch { return }
        guard !Task.isCancelled else { return }
        await self?.expire()
      }
      #if VERIFY
        if let peak = result.peak, let duration = result.elapsed {
          print(
            String(
              format: "Vision 辅助进程峰值 %.2f MiB，处理 %.2f ms，pid=%d", peak, duration,
              channel.child.processIdentifier))
        }
      #endif
      if let reason = result.error { throw CaptureFailure(errorDescription: reason) }
      return result
    }
    private func expire() { if !Task.isCancelled { finish() } }
  }
#endif
