import AppKit
import Bindings
import Launcher

extension Feature {
  func start() {
    guard !busy, !pending.isEmpty, !stitch else { return }
    let config = options.value
    if engine == "bria" && config.briaToken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    {
      panel?.message(
        localized(
          "未配置 Bria API Token，请先在设置中填写", "Bria API Token is not configured. Add it in Settings."),
        error: true, seconds: 4)
      panel?.settings(true)
      return
    }
    total = pending.count
    phase = .removing
    index = 0
    detail = ""
    page?.refresh()
    runner = Task { [self, pending] in
      defer { complete() }
      await probe?.value
      var failed = 0
      var reason = ""
      for (i, file) in pending.enumerated() {
        if Task.isCancelled { return }
        index = i
        detail = ""
        page?.updateMedia()
        do {
          try cache.privateDirectory()
          guard let photo = metadata[file]?.photo(file) else {
            throw ImageError(reason: localized("无法读取图片", "Cannot read image"))
          }
          let result: URL
          if config.removeBgEngine == "bria" {
            result = try await bria(photo, config: config)
          } else {
            result = try await Foreground.remove(file, in: cache)
          }
          if Task.isCancelled {
            discard(result)
            return
          }
          results[file] = result
          page?.updateMedia()
        } catch {
          failed += 1
          reason = error.localizedDescription
        }
      }
      if config.removeBgEngine != engine || config.briaMaxEdge != options.value.briaMaxEdge {
        clearResults()
        panel?.message(
          localized("处理期间引擎已变更，结果已作废", "Engine changed during processing; results discarded"),
          seconds: 4)
        return
      }
      if failed == 0 {
        if pending.count > 1 {
          panel?.message(localized("已完成 \(total) 张", "Processed \(total) images"))
        }
        await flash()
      } else {
        let single = localized("处理失败：", "Processing failed: ") + reason
        let many = localized(
          "完成 \(total-failed)/\(total)，\(failed) 张失败",
          "\(total-failed)/\(total) done, \(failed) failed")
        panel?.message(total == 1 ? single : many, error: true, seconds: 5)
      }
    }
  }
  private func bria(_ photo: Photo, config: ImageOptions) async throws -> URL {
    let work = imageBria(
      photo: photo, token: config.briaToken, maxEdge: config.briaMaxEdge, cache: cache.path)
    transfer = work
    defer { transfer = nil }
    while let event = await work.next() {
      switch event.state {
      case .running:
        detail = event.detail
        page?.updateMedia()
      case .completed:
        guard let path = event.outputs.first else { throw CocoaError(.fileReadCorruptFile) }
        let url = URL(fileURLWithPath: path)
        guard await Metadata.probe(url) != nil else {
          discard(url)
          throw CocoaError(.fileReadCorruptFile)
        }
        return url
      case .failed: throw ImageError(reason: event.detail)
      case .cancelled: throw CancellationError()
      }
    }
    throw CancellationError()
  }

  func export(copy: Bool) {
    guard !busy, !images.isEmpty else { return }
    let config = options.value
    let sources: [URL]
    if stitch {
      guard images.count >= 2 else { return }
      sources = [images[0]]
    } else if copy {
      guard let current, results[current] != nil else { return }
      sources = [current]
    } else {
      sources = images.filter { results[$0] != nil }
    }
    guard !sources.isEmpty else { return }
    let version = copy ? panel?.pasteboard.changeCount : nil
    let generate = stitch && combined == nil
    phase = generate ? .joining : .exporting
    page?.refresh()
    runner = Task { [self] in
      defer {
        if engine != config.removeBgEngine || options.value.briaMaxEdge != config.briaMaxEdge {
          clearResults()
        }
        complete()
      }
      if generate {
        await probe?.value
        if Task.isCancelled { return }
        do {
          try cache.privateDirectory()
          let inputs = try images.map { file in
            guard let info = metadata[file] else {
              throw ImageError(reason: localized("无法读取图片", "Cannot read image"))
            }
            return info.photo(file)
          }
          let path = try await imageStitch(
            images: inputs, vertical: vertical, edge: edge, gap: gap, cache: cache.path)
          let target = URL(fileURLWithPath: path)
          if Task.isCancelled {
            discard(target)
            return
          }
          combined = target
          phase = .done
          page?.refresh()
        } catch {
          panel?.message(
            localized("拼接失败：", "Stitching failed: ") + error.localizedDescription, error: true,
            seconds: 4)
          return
        }
      }
      var saved = 0
      var reason = ""
      for url in sources {
        if Task.isCancelled { return }
        guard let file = stitch ? combined : results[url] else { continue }
        do {
          if copy {
            let bytes = try await Self.load(file)
            guard !Task.isCancelled, let version, let board = panel?.pasteboard else { return }
            guard board.writePNG(bytes, replacing: version) else {
              throw CocoaError(.fileWriteUnknown)
            }
          } else {
            let target = url.exported(in: config.outputDir, stitch: stitch)
            try await imageExport(source: file.path, destination: target.path)
          }
          saved += 1
        } catch { reason = error.localizedDescription }
      }
      let failed = sources.count - saved
      if failed == 0 {
        let success =
          saved == 1
          ? localized("已保存", "Saved") : localized("已保存 \(saved) 张", "Saved \(saved) images")
        panel?.message(copy ? localized("已复制到剪贴板", "Copied to clipboard") : success)
      } else {
        let single =
          (copy ? localized("复制失败：", "Copy failed: ") : localized("保存失败：", "Save failed: "))
          + reason
        panel?.message(
          sources.count == 1
            ? single
            : localized("已保存 \(saved) 张，\(failed) 张失败", "\(saved) saved, \(failed) failed"),
          error: true, seconds: 5)
      }
      if generate { await flash() }
    }
  }
  private nonisolated static func load(_ url: URL) async throws -> Data {
    try Data(contentsOf: url, options: .mappedIfSafe)
  }
  private func flash() async {
    if phase != .done {
      phase = .done
      page?.refresh()
    }
    try? await Task.sleep(for: .milliseconds(600))
  }
  private func complete() {
    phase = .idle
    runner = nil
    if !Task.isCancelled { page?.refresh() }
  }
}
