import Foundation

private struct Input: Codable {
  let source: URL
  let target: URL
}
private struct ResultInfo: Codable {
  var error: String?
  #if VERIFY
    var peak: Double?
  #endif
}

#if FOREGROUND
  import Vision
  import VideoToolbox
  import ImageIO

  /// Vision 只在用户处理图片时载入，退出时一起归还模型和图形缓存。
  @main struct Foreground {
    static func main() throws {
      alarm(120)
      var result = ResultInfo()
      do {
        let data = FileHandle.standardInput.readDataToEndOfFile()
        let input = try JSONDecoder().decode(Input.self, from: data)
        let handler = VNImageRequestHandler(url: input.source)
        let request = VNGenerateForegroundInstanceMaskRequest()
        try handler.perform([request])
        guard let observation = request.results?.first, !observation.allInstances.isEmpty else {
          throw Failure.noForeground
        }
        let buffer = try observation.generateMaskedImage(
          ofInstances: observation.allInstances, from: handler, croppedToInstancesExtent: false)
        // 直接复用 Vision 输出的像素缓冲。保留色彩空间与透明度，省掉 CIContext 中间纹理。
        var image: CGImage?
        guard VTCreateCGImageFromCVPixelBuffer(buffer, options: nil, imageOut: &image) == noErr,
          let image,
          let out = CGImageDestinationCreateWithURL(
            input.target as CFURL, "public.png" as CFString, 1, nil)
        else { throw Failure.encoding }
        CGImageDestinationAddImage(out, image, nil)
        guard CGImageDestinationFinalize(out) else { throw Failure.encoding }
      } catch let failure as Failure { result.error = failure.rawValue } catch {
        result.error = error.localizedDescription
      }
      #if VERIFY
        result.peak = peakMemory()
      #endif
      try FileHandle.standardOutput.write(contentsOf: JSONEncoder().encode(result))
    }
    enum Failure: String, Error {
      case noForeground = "未检测到前景主体"
      case encoding = "无法编码结果"
    }
  }
#else
  import Launcher

  struct ImageError: LocalizedError {
    let reason: String
    var errorDescription: String? { reason }
  }

  enum Foreground {
    static func remove(_ source: URL, in directory: URL) async throws -> URL {
      let target = directory.appendingPathComponent(UUID().uuidString + ".png")
      let job = try Process(helper: "Foreground")
      let input = Pipe()
      let output = Pipe()
      job.standardInput = input
      job.standardOutput = output
      let data = try JSONEncoder().encode(Input(source: source, target: target))
      let sender = input.fileHandleForWriting
      _ = fcntl(sender.fileDescriptor, F_SETNOSIGPIPE, 1)
      try Task.checkCancellation()
      #if VERIFY
        let run = WorkerRun()
      #endif
      try job.run()
      do {
        return try await withTaskCancellationHandler {
          defer {
            job.waitUntilExit()
            #if VERIFY
              run.report(job)
            #endif
          }
          #if VERIFY
            async let measurement: Void = measureFootprint(job, name: "抠图")
          #endif
          do {
            try sender.write(contentsOf: data)
            try sender.close()
          } catch {
            if job.isRunning { job.terminate() }
            throw error
          }
          let bytes = try output.fileHandleForReading.readToEnd() ?? Data()
          #if VERIFY
            await measurement
          #endif
          try Task.checkCancellation()
          let response = try JSONDecoder().decode(ResultInfo.self, from: bytes)
          #if VERIFY
            if let peak = response.peak {
              print(String(format: "抠图辅助进程峰值 %.2f MiB，pid=%d", peak, job.processIdentifier))
            }
          #endif
          if let reason = response.error { throw ImageError(reason: reason) }
          guard FileManager.default.fileExists(atPath: target.path) else {
            throw CocoaError(.fileReadNoSuchFile)
          }
          return target
        } onCancel: {
          if job.isRunning { job.terminate() }
        }
      } catch {
        try? FileManager.default.removeItem(at: target)
        throw error
      }
    }
  }
#endif
