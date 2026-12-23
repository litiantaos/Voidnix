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

/// 选择只对触发提示的那一次本地编辑和磁盘版本有效。
@MainActor package struct DocumentConflict: LocalizedError {
  package enum Choice { case reload, overwrite }
  let owner: String
  package let title: String
  package let detail: String
  package let resolve: (Choice) async throws -> Void
  package init(
    owner: String, filename: String, resolve: @escaping (Choice) async throws -> Void
  ) {
    self.owner = owner
    title = Self.title(owner, filename)
    detail = localized(
      "重新载入会放弃本次未保存的修改。写回原文件会用当前内容替换磁盘内容。",
      "Reload discards your unsaved edits. Overwrite File replaces the contents on disk with your edits."
    )
    self.resolve = resolve
  }
  static func title(_ owner: String, _ filename: String) -> String {
    let name = owner + "/" + filename
    return localized("文件已更改 · \(name)", "File changed · \(name)")
  }
  nonisolated package var errorDescription: String? { title }
  package var reloadTitle: String { localized("重新载入", "Reload") }
  package var overwriteTitle: String { localized("写回原文件", "Overwrite File") }
}

/// 单写者快照。普通偏好和记事本只在原文件上解决冲突。
@MainActor package final class Document<Value: Codable & Sendable> {
  private var file: DocumentFile
  private let encode: @Sendable (Value) throws -> Data
  private let decode: @Sendable (DocumentFile, Data?) throws -> Value
  private let credentials: CredentialStore<Value>?
  private var timer: Timer?
  private var dirtySince: TimeInterval?
  private var revision: UInt64 = 0
  private var resolving: Task<Void, Error>?
  private var reloading = false
  private var checking: Task<Void, Never>?
  private typealias Reply = CheckedContinuation<Void, Error>
  private var joinWrite: ((Reply) -> Void)?
  package var failure: ((String) -> Void)?
  package var validateReload: ((Value) throws -> Void)?
  var reloaded: (() -> Void)?
  var canReload: (() -> Bool)?
  var owner: String { file.url.deletingLastPathComponent().lastPathComponent }
  private(set) var conflict: DocumentConflict?
  package var value: Value {
    didSet { if !reloading { schedule() } }
  }

  /// 所有偏好都在后台打开。需要迁移凭据时，只替换原 JSON 中声明的字段。
  @concurrent nonisolated package convenience init(
    preferences directory: URL, filename: String = "config.json",
    initial: @autoclosure @escaping @Sendable () -> Value,
    credentials fields: [String: WritableKeyPath<Value, String> & Sendable] = [:]
  ) async throws {
    let store =
      fields.isEmpty
      ? nil
      : CredentialStore<Value>(directory) { value, transform in
        for (field, key) in fields {
          value[keyPath: key] = try transform([field], value[keyPath: key])
        }
      }
    try self.init(
      directory.appendingPathComponent(filename), kind: store == nil ? .preferences : .credentials,
      credentials: store,
      fields: Array(fields.keys),
      encode: { value in
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return try encoder.encode(value)
      },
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

  nonisolated package convenience init(text path: URL) throws where Value == String {
    try self.init(path, kind: .text, encode: { Data($0.utf8) }, decode: DocumentFile.text)
  }

  nonisolated private init(
    _ path: URL, kind: DocumentFile.Kind,
    credentials: CredentialStore<Value>? = nil, fields: [String] = [],
    encode: @escaping @Sendable (Value) throws -> Data,
    decode: @escaping @Sendable (Data?) throws -> Value
  ) throws {
    self.credentials = credentials
    self.decode = { file, bytes in
      let stored = try decode(bytes)
      guard let credentials, let bytes else { return stored }
      return try credentials.open(stored) { masked in
        guard var original = try JSONSerialization.jsonObject(with: bytes) as? [String: Any],
          let safe = try JSONSerialization.jsonObject(with: encode(masked)) as? [String: Any]
        else { throw CocoaError(.fileReadCorruptFile) }
        for field in fields { original[field] = safe[field] }
        try file.publish(JSONSerialization.data(withJSONObject: original, options: .sortedKeys))
      }
    }
    self.encode = encode
    let bytes: Data?
    do { (file, bytes) = try DocumentFile.read(path, kind: kind) } catch {
      throw CocoaError(
        .fileReadUnknown, userInfo: [NSFilePathErrorKey: path.path, NSUnderlyingErrorKey: error])
    }
    do { value = try self.decode(file, bytes) } catch let error as CredentialError {
      throw error
    } catch is DocumentFile.Conflict {
      throw CocoaError(.fileWriteFileExists, userInfo: [NSFilePathErrorKey: path.path])
    } catch {
      throw CocoaError(
        kind == .text ? .fileReadInapplicableStringEncoding : .fileReadCorruptFile,
        userInfo: [NSFilePathErrorKey: path.path, NSUnderlyingErrorKey: error])
    }
  }

  private func schedule() {
    revision &+= 1
    joinWrite = nil
    conflict = nil
    let now = ProcessInfo.processInfo.systemUptime
    if dirtySince == nil {
      dirtySince = now
      PendingEdits.track(self) { try await self.commit() }
    }
    if file.kind == .preferences {
      // 同一轮操作中的连续赋值合并为一次后台写入。显式 commit 可先接管。
      DispatchQueue.main.async { [weak self] in self?.save() }
      return
    }
    timer?.invalidate()
    let delay = max(0.01, min(0.3, 2 - (now - (dirtySince ?? now))))
    timer = Timer.scheduledTimer(withTimeInterval: delay, repeats: false) { [weak self] _ in
      MainActor.assumeIsolated { self?.save() }
    }
  }

  package func save() {
    guard dirtySince != nil, conflict == nil, resolving == nil else { return }
    submit(nil)
  }

  package func commit() async throws {
    if let resolving {
      try await resolving.value
      if dirtySince == nil { return }
    }
    // 自动保存已提交同一代编辑时，退出和显式提交只等待它的结果。
    try await withCheckedThrowingContinuation { reply in
      if let joinWrite { joinWrite(reply) } else { submit(reply) }
    }
  }

  /// 先写入候选值，成功后在最新值上应用同一项修改，保留等待期间的其他编辑。
  package func commit(_ edit: @escaping (inout Value) -> Void) async throws {
    guard file.kind == .preferences, resolving == nil else { throw CocoaError(.userCancelled) }
    if let conflict { throw conflict }
    checking?.cancel()
    let submitted = revision
    try await serialize { [self] in
      var candidate = value
      edit(&candidate)
      do {
        try await withCheckedThrowingContinuation { (reply: Reply) in
          file.write(candidate, requireUnchanged: true, encode: encode, decode: decode) { result in
            reply.resume(with: result.map { _ in () })
          }
        }
      } catch is DocumentFile.Conflict {
        let title = DocumentConflict.title(owner, file.url.lastPathComponent)
        throw CocoaError(.fileWriteFileExists, userInfo: [NSLocalizedDescriptionKey: title])
      }
      reloading = true
      edit(&value)
      reloading = false
      if revision == submitted {
        dirtySince = nil
        PendingEdits.track(self, nil)
      }
    }
  }

  private func submit(
    _ reply: Reply?, replacing observed: DocumentFile.Conflict? = nil
  ) {
    timer?.invalidate()
    timer = nil
    dirtySince = nil
    checking?.cancel()
    let submitted = revision
    var replies = [reply].compactMap { $0 }
    joinWrite = { replies.append($0) }
    file.write(
      value, replacing: observed, credentials: credentials, encode: encode,
      decode: decode
    ) { [self] result in
      var outcome = result.map { _ in () }
      defer { for reply in replies { reply.resume(with: outcome) } }
      guard revision == submitted else { return }
      joinWrite = nil
      conflict = nil
      switch result {
      case .success(let load):
        PendingEdits.track(self, nil)
        if let load, canReload?() != false { outcome = Swift.Result { try apply(load) } }
      case .failure(let cause):
        dirtySince = ProcessInfo.processInfo.systemUptime
        PendingEdits.track(self) { try await self.commit() }
        if let change = cause as? DocumentFile.Conflict {
          conflict = DocumentConflict(owner: owner, filename: file.url.lastPathComponent) {
            [weak self] choice in
            try await self?.resolve(choice, change: change, submitted: submitted)
          }
        }
        outcome = .failure(conflict ?? cause)
      }
      guard replies.isEmpty, case .failure(let error) = outcome else { return }
      if let failure {
        failure(error.localizedDescription)
      } else {
        NSLog("保存失败 %@", error.localizedDescription)
      }
    }
  }

  /// 只在访问页面时检查。读盘期间的编辑和输入法组字优先。
  func refresh(while current: @escaping () -> Bool) {
    checking?.cancel()
    guard dirtySince == nil, resolving == nil else { return }
    let requested = revision
    checking = Task { [weak self, file, decode] in
      guard !Task.isCancelled else { return }
      do {
        guard let load = try await file.reload(decode), let self,
          !Task.isCancelled, current(), revision == requested, dirtySince == nil, joinWrite == nil,
          canReload?() != false
        else { return }
        try apply(load)
      } catch {
        guard !Task.isCancelled, current(), self?.revision == requested else { return }
        self?.failure?(error.localizedDescription)
      }
    }
  }

  private func apply(_ load: DocumentFile.Load<Value>) throws {
    try validateReload?(load.value)
    if dirtySince != nil {
      dirtySince = nil
      conflict = nil
      PendingEdits.track(self, nil)
    }
    revision &+= 1
    file = load.file
    reloading = true
    defer { reloading = false }
    value = load.value
    reloaded?()
  }

  private func resolve(
    _ choice: DocumentConflict.Choice, change: DocumentFile.Conflict, submitted: UInt64
  ) async throws {
    guard revision == submitted, conflict != nil, resolving == nil, joinWrite == nil else {
      throw CocoaError(.userCancelled)
    }
    try await serialize { [self] in
      guard revision == submitted, canReload?() != false else { throw CocoaError(.userCancelled) }
      switch choice {
      case .overwrite:
        try await withCheckedThrowingContinuation { reply in submit(reply, replacing: change) }
      case .reload:
        guard let load = try await file.reload(force: true, decode), revision == submitted,
          canReload?() != false
        else { throw CocoaError(.userCancelled) }
        try apply(load)
      }
    }
  }

  private func serialize(_ work: @escaping @MainActor () async throws -> Void) async throws {
    let submitted = revision
    let pending = dirtySince != nil && conflict == nil
    let task = Task { try await work() }
    resolving = task
    defer {
      resolving = nil
      // 同一轮的自动保存可能在等候回执时被挡住，结束后继续保存原有和新增的编辑。
      if timer?.isValid == false
        || (file.kind == .preferences && (pending || revision != submitted))
      {
        save()
      }
    }
    try await task.value
  }
}
