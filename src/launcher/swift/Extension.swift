import AppKit

@MainActor package protocol NativeExtension {
  init(directory: URL) throws
  var tool: Tool { get }
  func connect(_ panel: Panel, desktop: Desktop)
  var finishing: Bool { get }
  func finish()
}
extension NativeExtension {
  package func connect(_ panel: Panel, desktop: Desktop) {}
  package var finishing: Bool { false }
  package func finish() {}
}

extension URL {
  /// 装配前也检查尚未创建的扩展目录，避免链接把读写和清理引向别处。
  package func checkDataDirectory(allowMissing: Bool = true) throws {
    var info = stat()
    guard lstat(path, &info) == 0 else {
      if allowMissing && errno == ENOENT { return }
      throw POSIXError(.init(rawValue: errno) ?? .EIO)
    }
    guard info.st_mode & S_IFMT == S_IFDIR, info.st_uid == geteuid() else {
      throw POSIXError(.EPERM)
    }
  }

  /// 仅需要持久化的服务创建目录。
  @discardableResult package func privateDirectory() throws -> URL {
    try FileManager.default.createDirectory(
      at: self, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    try checkDataDirectory(allowMissing: false)
    return self
  }
}

package enum WindowHeight: Sendable {
  case standard
  case fixed(CGFloat)
  case fit
}

package struct Screen: Sendable {
  package let id: String
  package let title: String
  package let height: WindowHeight?
  package init(_ id: String, _ title: String, height: WindowHeight? = nil) {
    self.id = id
    self.title = title
    self.height = height
  }
  @MainActor package static var settings: Screen { Screen("config", localized("设置", "Settings")) }
}

/// 文件始终以 URL 交接。接收方返回成功才转移临时文件的清理权。
package enum Transfer: Sendable {
  case text(String)
  case files([URL])
}
package enum Delivery: Sendable {
  case reject
  case show
  case external
}
