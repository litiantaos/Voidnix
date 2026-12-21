import AppKit
import Bindings
import Launcher

extension Feature {
  private struct Failure: LocalizedError {
    let message: String
    var errorDescription: String? { message }
  }
  func start() {
    guard canRun else { return }
    if packing && (name.contains("/") || name.contains("\0") || ![1, 6, 9].contains(level)) {
      panel?.message(
        localized("归档名称或压缩级别无效", "Invalid archive name or compression level"), error: true)
      return
    }
    if packing { name = archiveName }
    phase = .running
    fraction = nil
    cancelled = false
    index = 0
    page?.refresh()
    runner = Task { [self] in
      defer {
        job = nil
        runner = nil
        phase = .idle
        fraction = nil
        page?.refresh()
      }
      if cancelled || Task.isCancelled { return }
      if packing { await compress() } else { await extract() }
    }
  }
  func cancel() {
    guard phase == .running else { return }
    cancelled = true
    job?.cancel()
    if waiting { panel?.closeOverlay() }
  }

  private func observe(_ task: WorkTask) async throws -> (URL, WorkProgress) {
    job = task
    defer { job = nil }
    while let event = await task.next() {
      if Task.isCancelled { throw CancellationError() }
      fraction = event.fraction
      page?.progress.fraction = fraction
      switch event.state {
      case .running: continue
      case .cancelled: throw CancellationError()
      case .failed: throw Failure(message: event.detail)
      case .completed:
        guard let path = event.outputs.first else { throw CocoaError(.fileWriteUnknown) }
        let url = URL(fileURLWithPath: path)
        #if VERIFY
          saved.append(url)
        #endif
        return (url, event)
      }
    }
    throw CancellationError()
  }
  private func outputFolder(_ url: URL) -> URL {
    destination.isEmpty
      ? url.deletingLastPathComponent() : URL(fileURLWithPath: destination, isDirectory: true)
  }
  private func compress() async {
    guard let file = inputs.first, !Task.isCancelled else { return }
    let output = outputFolder(file).appendingPathComponent(name)
    let request = CompressRequest(
      inputPaths: inputs.map(\.path), outputPath: output.path, format: format, level: level,
      junkFilter: filterJunk, hiddenFilter: filterHidden,
      password: password.isEmpty ? nil : password)
    do {
      let (path, record) = try await observe(archiveCompress(request: request))
      let bytes = (try? path.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
      let size = archiveBytes(UInt64(bytes))
      var summary = localized(
        "已压缩 \(record.processed) 个文件（\(size)）", "Compressed \(record.processed) files (\(size))")
      if record.skipped > 0 {
        summary +=
          " · " + localized("已过滤 \(record.skipped) 个条目", "\(record.skipped) entries filtered")
      }
      await success(summary, path)
    } catch is CancellationError {
      panel?.message(localized("已取消", "Cancelled"))
    } catch { panel?.message(error.localizedDescription, error: true, seconds: 5) }
  }
  private func prompt() async -> String? {
    guard let panel, panel.currentTool == "archive", !panel.modal else { return nil }
    waiting = true
    defer { waiting = false }
    return await withCheckedContinuation { reply in
      let title = localized("密码", "Password")
      panel.form(
        title, fields: [Field(title, secret: true, revealable: false)], size: .small,
        confirm: localized("确定", "Confirm"),
        onCancel: { reply.resume(returning: nil) },
        submit: { values in
          guard !values[0].isEmpty else { return localized("请输入密码", "Enter a password") }
          reply.resume(returning: values[0])
          return nil
        })
    }
  }
  private func extract() async {
    let total = inputs.count
    var completed = Set<URL>()
    var firstError: String?
    var count: UInt64 = 0
    var blocked: UInt64 = 0
    var latest: URL?
    for (i, file) in inputs.enumerated() {
      if Task.isCancelled || cancelled { break }
      index = i
      fraction = nil
      page?.progress.fraction = nil
      page?.heading()
      let encrypted = inventory[file]?.encrypted == true
      if encrypted && unlock.isEmpty {
        guard let pwd = await prompt(), !Task.isCancelled else {
          cancelled = true
          break
        }
        unlock = pwd
      }
      let request = ExtractRequest(
        archivePath: file.path, destDir: outputFolder(file).path, selected: nil,
        password: encrypted ? unlock : nil)
      do {
        let (url, event) = try await observe(archiveExtract(request: request))
        count += event.processed
        blocked += event.skipped
        completed.insert(file)
        latest = url
      } catch is CancellationError {
        cancelled = true
        break
      } catch {
        let reason = error.localizedDescription
        if reason.contains("密码") || reason.localizedCaseInsensitiveContains("password") {
          unlock = ""
        }
        if firstError == nil { firstError = reason }
      }
    }
    if Task.isCancelled { return }
    if completed.count != total {
      inputs.removeAll { completed.contains($0) }
      inventory = inventory.filter { !completed.contains($0.key) }
      if inputs.count == 1 && contents == nil { inspect() }
      if cancelled {
        panel?.message(localized("已取消", "Cancelled"))
      } else if let firstError {
        let n = completed.count
        let k = total - n
        let detail = localized(
          "已解压 \(n)/\(total) 个压缩包，\(k) 个失败（\(firstError)）",
          "Extracted \(n)/\(total) archives, \(k) failed (\(firstError))")
        panel?.message(total == 1 ? firstError : detail, error: true, seconds: 5)
      }
      return
    }
    guard let latest else { return }
    var summary =
      total == 1
      ? localized("已解压 \(count) 个文件", "Extracted \(count) files")
      : localized(
        "已解压 \(total) 个压缩包（共 \(count) 个文件）", "Extracted \(total) archives (\(count) files)")
    if blocked > 0 {
      summary +=
        " · " + localized("已拦截 \(blocked) 个危险路径条目", "\(blocked) unsafe path entries blocked")
    }
    await success(summary, total == 1 ? latest : outputFolder(inputs[0]))
  }
  private func success(_ message: String, _ file: URL) async {
    phase = .done
    fraction = 1
    panel?.message(message)
    if panel?.currentTool == "archive" && panel?.currentScreen == "entries" {
      panel?.closeOverlay()
      panel?.showScreen(nil)
    }
    page?.refresh()
    do { try await Task.sleep(for: .milliseconds(600)) } catch { return }
    #if VERIFY
      lastOutput = file
    #else
      NSWorkspace.shared.activateFileViewerSelecting([file])
    #endif
    if panel?.currentTool == "archive" { panel?.dismiss() }
    phase = .idle
    clear(refresh: false)
  }
}
