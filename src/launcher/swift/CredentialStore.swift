import Bindings
import Foundation
import Security
import Synchronization

/// 配置中的引用只在本工具和原来的用途下有效。更换地址后不会读出旧地址的密钥。
private struct CredentialItem {
  let account: String
  private static let prefix = credentialPrefix()

  init() { account = Self.prefix + UUID().uuidString }
  init?(reference: String) throws {
    guard reference.hasPrefix(Self.prefix) else { return nil }
    guard UUID(uuidString: String(reference.dropFirst(Self.prefix.count))) != nil else {
      throw CocoaError(.fileReadCorruptFile)
    }
    account = reference
  }

  #if VERIFY
    func read() throws -> Data? {
      try CredentialFixture.items.withLock {
        guard !$0.locked else { throw CredentialError() }
        return $0.values[account]
      }
    }
    func insert(_ bytes: Data) throws {
      try CredentialFixture.items.withLock {
        guard !$0.locked, $0.values[account] == nil else { throw CredentialError() }
        $0.values[account] = bytes
      }
    }
    func remove() {
      _ = CredentialFixture.items.withLock { $0.values.removeValue(forKey: account) }
    }
  #else
    private var query: [String: Any] {
      [
        kSecClass as String: kSecClassGenericPassword,
        kSecAttrService as String:
          (Bundle.main.bundleIdentifier ?? ProcessInfo.processInfo.processName) + ".credentials",
        kSecAttrAccount as String: account,
      ]
    }
    func read() throws -> Data? {
      var request = query
      request[kSecReturnData as String] = true
      request[kSecMatchLimit as String] = kSecMatchLimitOne
      var result: CFTypeRef?
      let status = SecItemCopyMatching(request as CFDictionary, &result)
      if status == errSecItemNotFound { return nil }
      guard status == errSecSuccess, let bytes = result as? Data else { throw CredentialError() }
      return bytes
    }
    func insert(_ bytes: Data) throws {
      var request = query
      request[kSecValueData as String] = bytes
      guard SecItemAdd(request as CFDictionary, nil) == errSecSuccess else {
        throw CredentialError()
      }
    }
    func remove() {
      let status = SecItemDelete(query as CFDictionary)
      if status != errSecSuccess && status != errSecItemNotFound {
        NSLog("Voidnix Keychain cleanup failed (%d)", status)
      }
    }
  #endif
}

#if VERIFY
  package enum CredentialFixture {
    package struct State: Sendable {
      package var locked = false
      package var values = [String: Data]()
    }
    package static let items = Mutex(State())
  }
#endif

struct CredentialError: LocalizedError {
  var errorDescription: String? {
    localized("无法访问钥匙串。请解锁钥匙串并允许访问后重试。", "Unlock the keychain and allow access, then retry.")
  }
}

/// 文件是提交点。只为改变的凭据新增条目，验证读回后才发布引用。
package final class CredentialStore<Value: Sendable>: Sendable {
  package typealias Transform = (_ scope: [String], _ value: String) throws -> String
  private let visit: @Sendable (inout Value, Transform) throws -> Void
  private let owner: String
  private struct Payload: Codable {
    let owner: String
    let scope: [String]
    let value: String
  }
  private struct Entry {
    let item: CredentialItem
    let value: String
  }
  private let entries = Mutex<[[String]: Entry]>([:])

  package init(_ directory: URL, visit: @escaping @Sendable (inout Value, Transform) throws -> Void)
  {
    owner = directory.lastPathComponent
    self.visit = visit
  }

  package func open(_ stored: Value, migrate: (Value) throws -> Void) throws -> Value {
    try entries.withLock { previous in
      var loaded = [[String]: Entry]()
      var legacy = false
      var result = stored
      try visit(&result) { scope, reference in
        guard !reference.isEmpty else { return "" }
        guard let item = try CredentialItem(reference: reference) else {
          legacy = true
          return reference
        }
        var value = ""
        if let bytes = try item.read() {
          let record = try JSONDecoder().decode(Payload.self, from: bytes)
          if record.owner == owner, record.scope == scope { value = record.value }
        }
        // 只有配置的备份也能打开。缺失时保留引用，等待用户重新填写。
        loaded[scope] = Entry(item: item, value: value)
        return value
      }
      if legacy { try commit(result, entries: &loaded, persist: migrate) }
      previous = loaded
      return result
    }
  }

  package func save(_ value: Value, persist: (Value) throws -> Void) throws {
    try entries.withLock { try commit(value, entries: &$0, persist: persist) }
  }

  private func commit(
    _ value: Value, entries: inout [[String]: Entry], persist: (Value) throws -> Void
  ) throws {
    var pending = [CredentialItem]()
    var next = [[String]: Entry]()
    var stored = value
    do {
      try visit(&stored) { scope, secret in
        guard next[scope] == nil else { throw CocoaError(.fileWriteInvalidFileName) }
        if let old = entries[scope], old.value == secret {
          next[scope] = old
          return old.item.account
        }
        guard !secret.isEmpty else { return "" }
        let item = CredentialItem()
        let bytes = try JSONEncoder().encode(Payload(owner: owner, scope: scope, value: secret))
        try item.insert(bytes)
        pending.append(item)
        guard try item.read() == bytes else { throw CredentialError() }
        next[scope] = Entry(item: item, value: secret)
        return item.account
      }
      try persist(stored)
    } catch {
      for item in pending { item.remove() }
      throw error
    }
    for (scope, old) in entries
    where !old.value.isEmpty && next[scope]?.item.account != old.item.account {
      old.item.remove()
    }
    entries = next
  }
}
