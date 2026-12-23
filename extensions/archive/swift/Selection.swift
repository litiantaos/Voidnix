import Bindings
import Foundation
import Launcher

struct CatalogEntry {
  let format: ArchiveFormat
  let count: Int
  let bytes: UInt64
  let truncated, encrypted: Bool
  init(_ info: ArchiveInfo) {
    format = info.format
    count = info.entries.count
    bytes = info.totalSize
    truncated = info.truncated
    encrypted = info.encrypted
  }
  @MainActor var label: String {
    let type: String =
      switch format {
      case .zip: "ZIP"
      case .tar: "TAR"
      case .tarBz2: "TAR.BZ2"
      case .tarGz: "TAR.GZ"
      case .tarXz: "TAR.XZ"
      case .tarZst: "TAR.ZST"
      case .sevenZ: "7Z"
      case .rar: "RAR"
      case .iso: "ISO"
      }
    var parts = [type, "\(count) " + localized("个条目", "entries")]
    if bytes > 0 { parts.append(archiveBytes(bytes)) }
    if truncated { parts.append(localized("条目过多", "Truncated")) }
    return parts.joined(separator: " · ")
  }
}

func archiveBytes(_ size: UInt64?) -> String {
  guard let size else { return "—" }
  if size < 1024 { return "\(size) B" }
  let units = ["KB", "MB", "GB", "TB"]
  var value = Double(size) / 1024
  var index = 0
  while value >= 1024 && index < 3 {
    index += 1
    value /= 1024
  }
  return (value >= 100 ? String(Int(value.rounded())) : String(format: "%.1f", value)) + " "
    + units[index]
}

private let tarCompression = ["gz", "xz", "bz2", "zst"]

private func archiveSuffix(_ ext: String, tar: @autoclosure () -> Bool) -> Bool {
  !tarCompression.contains(ext) || tar()
}

extension Feature {
  nonisolated static let fileTypes = FileTypes(
    ["zip", "jar", "epub", "7z", "rar", "tar", "tgz", "tbz2", "txz", "tzst", "iso"] + tarCompression
  ) { path, ext in
    archiveSuffix(ext, tar: (path as NSString).deletingPathExtension.lowercased().hasSuffix(".tar"))
  }

  // 交接时按 URL 解析，隐藏文件 .tar.gz 没有第二层扩展名。
  nonisolated private static func isArchive(_ url: URL) -> Bool {
    fileTypes.contains(url)
      && archiveSuffix(
        url.pathExtension.lowercased(),
        tar: url.deletingPathExtension().pathExtension.lowercased() == "tar")
  }

  var suffix: String { format == .sevenZ ? ".7z" : ".zip" }
  var archiveName: String {
    let input = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let stem = input.replacingOccurrences(
      of: #"(?i)\.(?:tar\.gz|zip|7z)$"#, with: "", options: .regularExpression)
    return (stem.isEmpty ? "archive" : stem) + suffix
  }
  private func autoName() {
    guard !manual, let first = inputs.first else { return }
    let raw =
      inputs.count > 1
      ? "archive"
      : first.lastPathComponent.replacingOccurrences(
        of: #"(?i)\.(tar\.)?[a-z0-9]+$"#, with: "", options: .regularExpression)
    name = (raw.isEmpty ? "archive" : raw) + suffix
  }
  func setFormat(_ value: CompressFormat) {
    guard !busy else { return }
    format = value
    if manual { name = archiveName } else { autoName() }
    page?.refresh()
  }
  func clear(refresh: Bool = true) {
    guard !busy else { return }
    inspection?.cancel()
    inspection = nil
    inputs = []
    inventory.removeAll()
    contents = nil
    password = ""
    unlock = ""
    format = .zip
    manual = false
    name = ""
    folder = ""
    extractFolder = ""
    filterJunk = true
    filterHidden = false
    selected = "mode"
    if refresh { page?.refresh() }
  }
  func append(_ files: [URL], replace: Bool = false) {
    guard !busy else { return }
    var known = Set(replace ? [] : inputs)
    let new = files.filter { $0.isFileURL && known.insert($0).inserted }
    guard !new.isEmpty else { return }
    let bottom = !replace && !inputs.isEmpty
    if !bottom { clear(refresh: false) }
    if replace { packing = !new.allSatisfy(Self.isArchive) }
    inputs += new
    selected = "source"
    if packing { autoName() } else { inspect() }
    if !replace { page?.refresh(bottom: bottom) }
  }
  func remove(_ index: Int) {
    guard !busy, inputs.indices.contains(index) else { return }
    let file = inputs.remove(at: index)
    inventory[file] = nil
    if inputs.isEmpty {
      clear()
      return
    }
    if packing { autoName() } else { inspect() }
    page?.refresh()
  }
  func switchMode(_ compress: Bool) {
    guard !busy, compress != packing else { return }
    if !compress && !inputs.isEmpty {
      guard inputs.allSatisfy(Self.isArchive) else {
        panel?.message(
          localized("解压仅支持压缩包文件", "Extraction accepts archive files only"), error: true)
        return
      }
      inspect(switching: true)
    } else {
      inspection?.cancel()
      inspection = nil
      packing = compress
      if compress { autoName() }
    }
    page?.refresh()
  }
  /// 多包只保留计数。并发读两个目录，移除、切换和新投递都会撤销旧结果。
  func inspect(switching: Bool = false) {
    inspection?.cancel()
    let one = inputs.count == 1
    if !one { contents = nil }
    let files = inputs.filter { switching || one || inventory[$0] == nil }
    inspection = Task { [weak self] in
      var failed = [URL]()
      var firstError: String?
      var details = [URL: CatalogEntry]()
      var tree: ArchiveInfo?
      await withTaskGroup(of: (URL, ArchiveInfo?, String?).self) { group in
        var rest = files.makeIterator()
        func schedule(_ url: URL) {
          group.addTask {
            do {
              return (url, try await archiveInspect(path: url.path), nil)
            } catch {
              return (url, nil, error.localizedDescription)
            }
          }
        }
        for _ in 0..<2 { if let url = rest.next() { schedule(url) } }
        for await (url, info, error) in group {
          guard !Task.isCancelled else {
            group.cancelAll()
            return
          }
          if let info {
            details[url] = CatalogEntry(info)
            if one { tree = info }
          } else {
            failed.append(url)
            if firstError == nil { firstError = error }
          }
          if let url = rest.next() { schedule(url) }
        }
      }
      guard let self, !Task.isCancelled else { return }
      inspection = nil
      if let firstError {
        panel?.message(firstError, error: true)
        if switching {
          page?.refresh()
          return
        }
        let bad = Set(failed)
        inputs.removeAll { bad.contains($0) }
        if inputs.isEmpty {
          clear()
          return
        }
      }
      if switching {
        packing = false
        unlock = ""
        inventory.removeAll()
      }
      inventory.merge(details) { _, current in current }
      contents = tree
      if !one && inputs.count == 1 { inspect() }
      page?.refresh()
    }
  }
}
