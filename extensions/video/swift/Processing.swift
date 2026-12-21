import AppKit
import Bindings
import Launcher

extension Feature {
  private func observe(_ job: WorkTask) async -> WorkProgress? {
    task = job
    defer { task = nil }
    while let event = await job.next() {
      if Task.isCancelled { return nil }
      state = event
      if event.state != .running { return event }
      page?.updateProgress()
    }
    return nil
  }

  func install() {
    guard phase == .idle, status?.available == false else { return }
    state = nil
    phase = .installing
    cancelled = false
    page?.refresh()
    runner = Task { [self] in
      defer {
        phase = .idle
        runner = nil
        loadStatus()
      }
      guard !Task.isCancelled, !cancelled, let result = await observe(service.install()), !cancelled
      else { return }
      switch result.state {
      case .completed: panel?.message(localized("FFmpeg 已就绪", "FFmpeg is ready"))
      case .failed:
        panel?.message(
          localized("下载失败：", "Download failed: ") + result.detail, error: true, seconds: 4)
      default: break
      }
    }
  }

  func cancel() {
    guard phase != .done else { return }
    cancelled = true
    task?.cancel()
  }

  /// 串行队列只快照一次参数。清单在执行及完成反馈期间不可变，单项错误不终止其余输入。
  func begin() {
    guard ready, !busy, !inputs.isEmpty else { return }
    let config = options.value
    let params = config.params
    let folder = config.outputDir.isEmpty ? nil : config.outputDir
    cancelled = false
    state = nil
    phase = .running(params.mode, 0)
    page?.refresh()
    runner = Task { [self] in
      defer {
        let done = phase == .done
        phase = .idle
        runner = nil
        if done { clear() } else { page?.refresh() }
      }
      var passed = 0
      for (index, file) in inputs.enumerated() {
        if cancelled || Task.isCancelled { break }
        if index > 0 {
          phase = .running(params.mode, index)
          state = nil
          page?.updateProgress()
        }
        let request = VideoRequest(
          inputPath: file.path, outputDir: folder, params: params,
          durationSecs: metadata[file]?.durationSecs ?? 0)
        guard let result = await observe(service.encode(request: request)),
          result.state != .cancelled
        else {
          cancelled = true
          break
        }
        if result.state == .completed { passed += 1 }
      }
      guard !Task.isCancelled else { return }
      let n = inputs.count
      if cancelled {
        panel?.message(localized("已取消", "Canceled"))
      } else if passed < n {
        let detail =
          n == 1
          ? localized("失败：", "Failed: ") + (state?.detail ?? localized("未知错误", "Unknown error"))
          : localized(
            "完成 \(passed)/\(n)，\(n-passed) 个失败", "\(passed)/\(n) done, \(n-passed) failed")
        panel?.message(detail, error: true, seconds: 5)
      } else {
        phase = .done
        panel?.message(
          n == 1
            ? localized("处理完成", "Processing complete")
            : localized("已完成 \(n) 个视频", "Processed \(n) videos"))
        page?.refresh()
        try? await Task.sleep(for: .milliseconds(600))
      }
    }
  }
}
