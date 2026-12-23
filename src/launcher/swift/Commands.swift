import AppKit

/// 默认键由扩展提供。预览应用只有在用户明确打开某个键后才会向系统注册。
package struct Shortcut: Sendable {
  package let id: String
  package let key: KeyStroke
  package let enabled: @MainActor @Sendable () -> Bool
  package let invoke: (@MainActor @Sendable (Panel) -> Void)?
  package init(
    _ id: String, _ token: String,
    enabled: @escaping @MainActor @Sendable () -> Bool = { true },
    invoke: (@MainActor @Sendable (Panel) -> Void)? = nil
  ) {
    self.id = id
    guard let chord = KeyStroke(token) else { preconditionFailure("快捷键默认值无效") }
    key = chord
    self.enabled = enabled
    self.invoke = invoke
  }

  @MainActor package func perform(in panel: Panel) {
    guard enabled() else { return }
    if let invoke {
      invoke(panel)
      return
    }
    if panel.isVisible && (id == "home" || panel.currentTool == id) {
      panel.dismiss()
    } else {
      panel.present(id == "home" ? nil : id, fill: id == "home")
    }
  }
}

package struct MenuSection: Sendable {
  package let title: String
  package let order: Int
  package let build: @MainActor @Sendable () -> [NSMenuItem]
  package init(
    _ title: String, order: Int, build: @escaping @MainActor @Sendable () -> [NSMenuItem]
  ) {
    self.title = title
    self.order = order
    self.build = build
  }
}

/// 一处维护偏好、实际注册和冲突。录制中的事件先交给控件，禁止同一个键又执行原动作。
@MainActor package final class Shortcuts {
  private let global = GlobalKeys()
  private var commands: [Shortcut] = []
  private var overrides: [String: String] = [:]
  private var persist: (([String: String]) -> Void)?
  private var automatic = false
  private var pending = Set<String>()
  package private(set) var conflicts = Set<String>()

  package func configure(
    _ commands: [Shortcut], panel: Panel, values: [String: String],
    automatic: Bool, save: @escaping ([String: String]) -> Void
  ) {
    precondition(Set(commands.map(\.id)).count == commands.count)
    self.commands = commands
    self.automatic = automatic
    overrides = values
    persist = save
    global.pressed = { [weak self, weak panel] id, key in
      guard let self, let panel else { return }
      if let recorder = panel.firstResponder as? ShortcutField {
        recorder.accept?(key)
      } else {
        self.commands.first { $0.id == id }?.perform(in: panel)
      }
    }
    if automatic {
      for command in commands where command.enabled() { enable(command.id, true) }
    }
  }

  package func reload(_ values: [String: String]) {
    // 外部文件可以一次互换两个快捷键，先释放所有受影响的旧键。
    let changed = pending.filter { overrides[$0] != values[$0] }
    for id in changed { enable(id, false) }
    overrides = values
    for id in changed { enable(id, true) }
  }

  private func key(_ command: Shortcut) -> KeyStroke? {
    if let value = overrides[command.id] { return KeyStroke(value) }
    return command.key
  }
  package func label(_ id: String) -> String { parts(id).joined() }
  package func parts(_ id: String) -> [String] {
    commands.first { $0.id == id }.flatMap(key)?.legends ?? []
  }
  package func registered(_ id: String) -> Bool { global.registered(id) != nil }
  @discardableResult package func enable(_ id: String, _ enabled: Bool) -> Bool {
    guard let command = commands.first(where: { $0.id == id }) else { return false }
    if !enabled {
      pending.remove(id)
      conflicts.remove(id)
      global.set(id, nil)
      return true
    }
    guard command.enabled() else { return false }
    pending.insert(id)
    let chord = key(command)
    guard chord != nil || overrides[id] == "", global.set(id, chord) else {
      conflicts.insert(id)
      return false
    }
    conflicts.remove(id)
    return true
  }

  @discardableResult func assign(_ id: String, _ value: KeyStroke?) -> Bool {
    guard let command = commands.first(where: { $0.id == id }) else { return false }
    let wanted = command.enabled() && (automatic || pending.contains(id))
    // 先试新键。注册失败时旧键和持久化偏好都保持原值。
    if let value,
      command.enabled()
        && commands.contains(where: { $0.id != id && $0.enabled() && key($0) == value })
    {
      conflicts.insert(id)
      return false
    }
    guard global.set(id, wanted ? value : nil) else {
      conflicts.insert(id)
      return false
    }
    conflicts.remove(id)
    overrides[id] = value == command.key ? nil : value?.token ?? ""
    persist?(overrides)
    return true
  }
  package func stop() {
    global.stop()
    global.pressed = nil
    pending.removeAll()
    conflicts.removeAll()
  }
  #if VERIFY
    package func reserve(_ value: KeyStroke) { global.unavailable.append(value) }
    package func simulate(_ id: String) {
      if let key = global.registered(id) { global.pressed?(id, key) }
    }
    package func receive(_ serial: UInt32) { global.receive(serial) }
  #endif
}
