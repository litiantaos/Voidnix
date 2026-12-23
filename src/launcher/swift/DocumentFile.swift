import CryptoKit
import Foundation

/// 初始化后，只有这条串行队列能读写磁盘版本。
final class DocumentFile: @unchecked Sendable {
  enum Kind {
    case text, preferences, credentials

    // 长笔记只保留摘要。普通偏好需要用原始字段区分缺省值、格式和未知键。
    func baseline(_ bytes: Data?) -> Data? {
      switch self {
      case .text: bytes.map { Data(SHA256.hash(data: $0)) }
      case .preferences: bytes
      case .credentials: nil
      }
    }
  }

  struct Conflict: Error {
    fileprivate let observed: Version
  }

  fileprivate struct Version: Sendable {
    let directory: stat?
    let item: stat?

    func checkDirectory(_ current: stat?) throws {
      if let directory, current.map(directory.sameFile) != true { throw POSIXError(.ESTALE) }
    }
  }

  let url: URL
  let kind: Kind
  private let queue = DispatchQueue(label: "voidnix.document", qos: .utility)
  private var version: Version
  private var baseline: Data?

  private init(_ url: URL, kind: Kind, version: Version, bytes: Data? = nil) {
    self.url = url
    self.kind = kind
    self.version = version
    baseline = kind.baseline(bytes)
  }

  static func read(_ url: URL, kind: Kind) throws -> (DocumentFile, Data?) {
    let parent = try url.deletingLastPathComponent().checkDataDirectory()
    let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
    if fd < 0 {
      guard errno == ENOENT else { throw posixError() }
      let version = Version(directory: parent, item: nil)
      return (DocumentFile(url, kind: kind, version: version), nil)
    }
    let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    var info = stat()
    guard fstat(fd, &info) == 0, info.isPrivateFile else {
      throw CocoaError(.fileReadUnsupportedScheme)
    }
    let bytes = try handle.readToEnd() ?? Data()
    var after = stat()
    guard fstat(fd, &after) == 0, info.matches(after) else { throw POSIXError(.EAGAIN) }
    let version = Version(directory: parent, item: info)
    return (DocumentFile(url, kind: kind, version: version, bytes: bytes), bytes)
  }

  static func text(_ bytes: Data?) throws -> String {
    guard let bytes else { return "" }
    guard let text = String(data: bytes, encoding: .utf8) else {
      throw CocoaError(.fileReadInapplicableStringEncoding)
    }
    return text
  }

  // 先按文件身份和时间快速排除未变的情况。只对变化的文件读取内容。
  private func changed(since version: Version) throws -> (DocumentFile, Data?)? {
    try version.checkDirectory(url.deletingLastPathComponent().checkDataDirectory())
    var current = stat()
    if lstat(url.path, &current) == 0 {
      if version.item?.matches(current) == true { return nil }
    } else {
      guard errno == ENOENT else { throw Self.posixError() }
      if version.item == nil { return nil }
    }
    let (source, bytes) = try Self.read(url, kind: kind)
    try version.checkDirectory(source.version.directory)
    return (source, bytes)
  }

  // JSON 仅比较内容，键序和缩进不构成修改。保留未知字段参与比较。
  private func sameContents(_ a: Data?, _ b: Data?) -> Bool {
    if a == b { return true }
    guard kind == .preferences, let a, let b else { return false }
    func sorted(_ bytes: Data) throws -> Data {
      let object = try JSONSerialization.jsonObject(with: bytes)
      return try JSONSerialization.data(withJSONObject: object, options: .sortedKeys)
    }
    guard let left = try? sorted(a) else { return false }
    return left == (try? sorted(b))
  }

  typealias Load<Value> = (file: DocumentFile, value: Value)

  // 钥匙串发布引用时必须匹配读取的文件版本，包括首次迁移。
  func publish(_ bytes: Data, replacing conflict: Conflict? = nil) throws {
    try coordinated {
      version = try Self.replace(bytes, at: url, expecting: conflict?.observed ?? version)
    }
  }

  func write<Value: Sendable>(
    _ value: Value, replacing conflict: Conflict? = nil, requireUnchanged: Bool = false,
    credentials: CredentialStore<Value>? = nil,
    encode: @escaping @Sendable (Value) throws -> Data,
    decode: @escaping @Sendable (DocumentFile, Data?) throws -> Value,
    completion: @escaping @MainActor @Sendable (Swift.Result<Load<Value>?, Error>) -> Void
  ) {
    queue.async { [self] in
      let result = Swift.Result<Load<Value>?, Error> {
        if let credentials {
          try credentials.save(value) { try publish(encode($0), replacing: conflict) }
          return nil
        }
        let bytes = try encode(value)
        let version = conflict?.observed ?? self.version
        let edit = kind.baseline(bytes)
        func matchesEdit(_ content: Data?) -> Bool {
          if content == edit { return true }
          if kind == .text { return content == nil && bytes.isEmpty }
          return (try? encode(decode(self, content))) == bytes
        }
        return try coordinated {
          var expected = version
          if let (source, disk) = try changed(since: version) {
            let current = source.version
            // 试载中的选择只对原版本有效，不能在提交时改为采纳另一个版本。
            if requireUnchanged { throw Conflict(observed: current) }
            // 两边已相同，无须替换文件。撤销回原值时只接收磁盘上的修改。
            if matchesEdit(source.baseline) {
              self.version = current
              baseline = source.baseline
              return nil
            }
            if conflict == nil, matchesEdit(baseline) { return (source, try decode(source, disk)) }
            guard conflict == nil, sameContents(baseline, source.baseline) else {
              throw Conflict(observed: current)
            }
            expected = current
          } else if conflict == nil, matchesEdit(baseline) {
            return nil
          }
          self.version = try Self.replace(bytes, at: url, expecting: expected)
          baseline = edit
          return nil
        }
      }
      DispatchQueue.main.async { completion(result) }
    }
  }

  /// 与参与系统文件协调的写者串行提交，不能只靠改名前的一次 stat。
  private func coordinated<T>(_ body: () throws -> T) throws -> T {
    var error: NSError?
    var saved: Swift.Result<T, Error>?
    NSFileCoordinator().coordinate(writingItemAt: url, options: .forReplacing, error: &error) { _ in
      saved = Swift.Result(catching: body)
    }
    if let error { throw error }
    guard let saved else { throw CocoaError(.fileWriteUnknown) }
    return try saved.get()
  }

  func reload<Value: Sendable>(
    force: Bool = false, _ decode: @escaping @Sendable (DocumentFile, Data?) throws -> Value
  ) async throws -> Load<Value>? {
    try await withCheckedThrowingContinuation { reply in
      queue.async { [self] in
        reply.resume(
          with: Swift.Result {
            let source: DocumentFile
            let bytes: Data?
            if !force {
              guard let change = try changed(since: version) else { return nil }
              (source, bytes) = change
              if kind != .credentials && sameContents(baseline, source.baseline) {
                self.version = source.version
                return nil
              }
            } else {
              (source, bytes) = try Self.read(url, kind: kind)
            }
            return (source, try decode(source, bytes))
          })
      }
    }
  }

  @discardableResult private static func replace(
    _ bytes: Data, at url: URL, expecting version: Version
  ) throws -> Version {
    let parent = url.deletingLastPathComponent()
    if version.directory == nil { try parent.privateDirectory() }
    let dir = open(parent.path, O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
    guard dir >= 0 else { throw posixError() }
    defer { close(dir) }
    var directory = stat()
    guard fstat(dir, &directory) == 0 else { throw posixError() }
    guard directory.st_uid == geteuid() else { throw POSIXError(.EPERM) }
    try version.checkDirectory(directory)

    let temp = "." + UUID().uuidString
    let fd = openat(dir, temp, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw posixError() }
    let handle = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    var saved = stat()
    guard fstat(fd, &saved) == 0 else { throw posixError() }
    var published = false
    defer {
      var leftover = stat()
      if !published, fstatat(dir, temp, &leftover, AT_SYMLINK_NOFOLLOW) == 0,
        saved.sameFile(as: leftover)
      {
        unlinkat(dir, temp, 0)
      }
    }
    try handle.write(contentsOf: bytes)
    // 外部操作依赖保存结果。发布后才报告关闭失败会让运行状态回退而文件已被替换。
    try handle.close()
    let name = url.lastPathComponent
    var staged = stat()
    guard fstatat(dir, temp, &staged, AT_SYMLINK_NOFOLLOW) == 0, staged.isPrivateFile,
      saved.sameFile(as: staged)
    else { throw POSIXError(.EPERM) }
    var flags: UInt32 = 0
    guard let current = try parent.checkDataDirectory(), directory.sameFile(as: current)
    else { throw POSIXError(.ESTALE) }
    var existing = stat()
    let exists = fstatat(dir, name, &existing, AT_SYMLINK_NOFOLLOW) == 0
    guard exists || errno == ENOENT else { throw posixError() }
    guard !exists || existing.isPrivateFile else { throw POSIXError(.EPERM) }
    // 只授权用户看见冲突时的版本。对话框打开期间再次变化，仍会被拦住。
    guard exists == (version.item != nil), version.item?.matches(existing) ?? true
    else {
      throw Conflict(observed: Version(directory: directory, item: exists ? existing : nil))
    }
    if !exists { flags = UInt32(RENAME_EXCL) }
    guard renameatx_np(dir, temp, dir, name, flags) == 0 else { throw posixError() }
    published = true
    // 只接收刚才发布的文件的时间戳。无法核实时沿用原快照，下一次访问再比对。
    var publishedInfo = stat()
    if fstatat(dir, name, &publishedInfo, AT_SYMLINK_NOFOLLOW) == 0,
      staged.sameFile(as: publishedInfo)
    {
      staged = publishedInfo
    }
    return Version(directory: directory, item: staged)
  }

  private static func posixError() -> POSIXError { POSIXError(.init(rawValue: errno) ?? .EIO) }
}

extension stat {
  fileprivate var isPrivateFile: Bool {
    st_mode & S_IFMT == S_IFREG && st_uid == geteuid() && st_nlink == 1
  }

  fileprivate func sameFile(as other: stat) -> Bool {
    st_dev == other.st_dev && st_ino == other.st_ino
  }

  fileprivate func matches(_ other: stat) -> Bool {
    other.isPrivateFile && sameFile(as: other) && st_size == other.st_size
      && st_mtimespec.tv_sec == other.st_mtimespec.tv_sec
      && st_mtimespec.tv_nsec == other.st_mtimespec.tv_nsec
      && st_ctimespec.tv_sec == other.st_ctimespec.tv_sec
      && st_ctimespec.tv_nsec == other.st_ctimespec.tv_nsec
  }
}
