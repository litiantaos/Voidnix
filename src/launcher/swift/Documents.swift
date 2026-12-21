import Foundation

/// 只保留尚未写入成功的编辑。退出时可以在关闭服务前重试或取消退出。
@MainActor package enum PendingEdits {
  private static var jobs: [ObjectIdentifier: () async throws -> Void] = [:]
  package static func track(_ owner: AnyObject, _ job: (() async throws -> Void)?) {
    jobs[ObjectIdentifier(owner)] = job
  }
  package static func flush() async throws {
    // 成功的写者会注销自身。等待期间新增的修改也要保存，失败项留给下次重试。
    var failed = [ObjectIdentifier: Error]()
    while let (id, save) = jobs.first(where: { failed[$0.key] == nil }) {
      do { try await save() } catch { failed[id] = error }
    }
    if let error = failed.values.first { throw error }
  }
}

/// 单写者快照。计时只负责合并输入，退出与跨服务交接都能明确等到落盘。
@MainActor package final class Document<Value: Codable & Sendable> {
  private let file: URL
  private let encode: @Sendable (Value) throws -> Data
  private let writer = DispatchQueue(label: "voidnix.document", qos: .utility)
  private var timer: Timer?
  private var dirtySince: TimeInterval?
  private var revision: UInt64 = 0
  package var failure: ((String) -> Void)?
  package var value: Value {
    didSet { schedule() }
  }

  package convenience init(_ path: URL, initial: @autoclosure () -> Value) throws {
    try self.init(
      path, encode: { try JSONEncoder().encode($0) },
      decode: { data in
        guard let data else { return initial() }
        let decoder = JSONDecoder()
        do { return try decoder.decode(Value.self, from: data) } catch DecodingError.keyNotFound(
          _, let context) where context.codingPath.isEmpty
        {
          // 新增的顶层偏好从当前默认值补齐，类型错误和损坏的嵌套数据仍然拒绝。
          let encoded = try JSONEncoder().encode(initial())
          guard var defaults = try JSONSerialization.jsonObject(with: encoded) as? [String: Any],
            let saved = try JSONSerialization.jsonObject(with: data) as? [String: Any]
          else {
            throw CocoaError(.coderReadCorrupt)
          }
          defaults.merge(saved) { _, old in old }
          return try decoder.decode(
            Value.self, from: JSONSerialization.data(withJSONObject: defaults))
        }
      })
  }

  package convenience init(text path: URL) throws where Value == String {
    try self.init(
      path, encode: { Data($0.utf8) },
      decode: { data in
        guard let data else { return "" }
        guard let text = String(data: data, encoding: .utf8) else {
          throw CocoaError(.fileReadInapplicableStringEncoding)
        }
        return text
      })
  }

  private init(
    _ path: URL, encode: @escaping @Sendable (Value) throws -> Data, decode: (Data?) throws -> Value
  ) throws {
    self.encode = encode
    file = path
    let descriptor = open(path.path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC)
    if descriptor < 0 {
      guard errno == ENOENT else { throw POSIXError(.init(rawValue: errno) ?? .EIO) }
      value = try decode(nil)
      return
    }
    let handle = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    var info = stat()
    guard fstat(descriptor, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
      info.st_uid == geteuid(), info.st_nlink == 1
    else {
      throw CocoaError(.fileReadUnsupportedScheme)
    }
    let bytes = try handle.readToEnd() ?? Data()
    do { value = try decode(bytes) } catch {
      throw CocoaError(
        .fileReadCorruptFile,
        userInfo: [NSFilePathErrorKey: path.path, NSUnderlyingErrorKey: error])
    }
  }

  private func schedule() {
    revision &+= 1
    let now = ProcessInfo.processInfo.systemUptime
    if dirtySince == nil {
      dirtySince = now
      PendingEdits.track(self) { try await self.commit() }
    }
    timer?.invalidate()
    let delay = max(0.01, min(0.3, 2 - (now - (dirtySince ?? now))))
    timer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.save() }
    }
  }

  package func save() {
    guard dirtySince != nil else { return }
    submit(nil)
  }
  package func commit() async throws {
    try await withCheckedThrowingContinuation { reply in submit(reply) }
  }
  private func submit(_ reply: CheckedContinuation<Void, Error>?) {
    timer?.invalidate()
    timer = nil
    dirtySince = nil
    revision &+= 1
    writer.async { [self, value, file, revision, encode] in
      let result = Swift.Result { try Self.write(encode(value), to: file) }
      DispatchQueue.main.async { [self] in
        defer { reply?.resume(with: result) }
        guard self.revision == revision else { return }
        switch result {
        case .success:
          PendingEdits.track(self, nil)
        case .failure(let error):
          dirtySince = ProcessInfo.processInfo.systemUptime
          PendingEdits.track(self) { try await self.commit() }
          if reply == nil {
            if let failure {
              failure(error.localizedDescription)
            } else {
              NSLog("保存失败 %@", error.localizedDescription)
            }
          }
        }
      }
    }
  }
  package func finish() {
    save()
    writer.sync {}
  }

  nonisolated private static func write(_ bytes: Data, to url: URL) throws {
    let dir = try url.deletingLastPathComponent().privateDirectory()
    let temp = dir.appendingPathComponent("." + UUID().uuidString)
    let descriptor = open(temp.path, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
    guard descriptor >= 0 else { throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO) }
    defer { try? FileManager.default.removeItem(at: temp) }
    let file = FileHandle(fileDescriptor: descriptor, closeOnDealloc: true)
    try file.write(contentsOf: bytes)
    try file.close()
    guard rename(temp.path, url.path) == 0 else {
      throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
    }
  }
}
