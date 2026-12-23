import AppKit

@MainActor package protocol NativeExtension: Sendable {
  init(directory: URL) async throws
  var tool: Tool { get }
  func connect(_ panel: Panel, desktop: Desktop)
  /// 同步请求停止。已有写入或子进程尚未结束时交回任务，由宿主等候。
  func finish() -> Task<Void, Never>?
}
extension NativeExtension {
  package func connect(_ panel: Panel, desktop: Desktop) {}
  package func finish() -> Task<Void, Never>? { nil }
}

/// 目录安全检查失败不能降级为跳过工具。重试前重新检查，以防修复时换了目录。
@MainActor package struct ExtensionLoader {
  private let root: URL
  package init(root: URL) { self.root = root }

  private func directory(_ id: String) throws -> URL {
    try Task.checkCancellation()
    try root.checkDataDirectory()
    let path = root.appendingPathComponent(id, isDirectory: true)
    try path.checkDataDirectory()
    return path
  }

  private func make<E: NativeExtension>(_ type: E.Type, at path: URL) async throws -> E {
    let value = try await E(directory: path)
    precondition(value.tool.id == path.lastPathComponent, "扩展目录与入口 ID 不一致")
    return value
  }

  package func require<E: NativeExtension>(_ type: E.Type, _ id: String) async throws -> E {
    try await make(type, at: directory(id))
  }

  package func load<E: NativeExtension>(
    _ type: E.Type, _ id: String, retry: (String, Error) throws -> Bool
  ) async throws -> E? {
    while true {
      let path = try directory(id)
      do { return try await make(type, at: path) } catch {
        try Task.checkCancellation()
        if try !retry(id, error) { return nil }
      }
    }
  }
}

extension URL {
  /// 装配前也检查尚未创建的扩展目录，避免链接把读写和清理引向别处。
  @discardableResult package func checkDataDirectory(allowMissing: Bool = true) throws -> stat? {
    var info = stat()
    guard lstat(path, &info) == 0 else {
      if allowMissing && errno == ENOENT { return nil }
      throw POSIXError(.init(rawValue: errno) ?? .EIO)
    }
    guard info.st_mode & S_IFMT == S_IFDIR, info.st_uid == geteuid() else {
      throw POSIXError(.EPERM)
    }
    return info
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
  package static let settingsID = "config"
  package static var settingsTitle: String { localized("设置", "Settings") }
  package static func settings(height: WindowHeight? = nil) -> Screen {
    Screen(settingsID, settingsTitle, height: height)
  }
  package static func settingsIcon(selected: Bool = false) -> String {
    selected ? "settings-3-fill" : "settings-3-line"
  }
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
