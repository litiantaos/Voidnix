import Bindings
import Foundation

// UniFFI 默认的 LocalizedError 会向用户展示枚举类型和关联值。
// 在展示层统一取服务给出的说明，扩展只处理需要区别对待的失败。
extension ServiceError: LocalizedError {
  public var errorDescription: String? {
    switch self {
    case .Failed(let reason): reason
    case .InvalidRecord(let index, _):
      localized("第 \(index + 1) 条记录无效", "Record \(index + 1) is invalid.")
    case .ConfigChanged: localized("配置已在外部更改", "Settings changed on disk.")
    }
  }
}

extension StorageError: LocalizedError {
  public var errorDescription: String? {
    switch self {
    case .Failure(let reason): reason
    case .InvalidPath: localized("数据库或日志路径不可用", "The database or journal path is unavailable.")
    case .Stale: localized("记录已失效", "This record is no longer available.")
    }
  }
}

extension ExtensionLoader {
  /// 解析器的原始错误可能带有配置值。只显示工具内的相对路径和可操作的原因。
  package static func issue(_ id: String, _ error: Error) -> String {
    let path = "extensions/" + id
    if let error = error as? CredentialError {
      return path + "\n" + error.localizedDescription
    }
    if error is ServiceError {
      // 由 Rust 载入的工具配置在读取或解析失败时共用服务错误。
      return path + "/config.json\n"
        + localized(
          "配置无法载入。请检查读取权限、JSON 格式和字段类型。",
          "Check read permissions, JSON syntax, and field types.")
    }
    guard let file = error as? CocoaError, let name = file.filePath else {
      return path + "\n"
        + localized("请检查工具的数据文件和读取权限。", "Check the tool’s files and read permissions.")
    }
    let reason: String
    switch file.code {
    case .fileReadInapplicableStringEncoding:
      reason = localized("文本编码无效。请将文件保存为 UTF-8。", "Save the file as UTF-8 text.")
    case .fileReadCorruptFile:
      reason = localized(
        "配置格式无效。请检查 JSON 语法和字段类型。", "Invalid configuration. Check JSON syntax and field types.")
    default:
      reason = localized(
        "无法读取。请检查文件归属、链接和读取权限。", "Check file ownership, links, and read permissions.")
    }
    return path + "/" + (name as NSString).lastPathComponent + "\n" + reason
  }
}
