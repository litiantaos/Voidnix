import AppKit
import Carbon.HIToolbox

/// 物理键与持久化名称一一对应，不读取 Option 合成的文本或输入法候选。
package struct KeyStroke: Equatable, Sendable {
  package let code: UInt16
  let flags: NSEvent.ModifierFlags
  private static let keys: [UInt16: String] = [
    0: "A", 1: "S", 2: "D", 3: "F", 4: "H", 5: "G", 6: "Z", 7: "X", 8: "C", 9: "V", 11: "B",
    12: "Q", 13: "W", 14: "E", 15: "R", 16: "Y", 17: "T", 18: "1", 19: "2", 20: "3", 21: "4",
    22: "6", 23: "5", 24: "=", 25: "9", 26: "7", 27: "-", 28: "8", 29: "0", 30: "]", 31: "O",
    32: "U", 33: "[", 34: "I", 35: "P", 37: "L", 38: "J", 39: "'", 40: "K", 41: ";", 42: "\\",
    43: ",",
    44: "/", 45: "N", 46: "M", 47: ".", 48: "Tab", 49: "Space", 50: "\u{0060}",
    64: "F17", 65: "NumpadDecimal", 67: "NumpadMultiply", 69: "NumpadAdd", 71: "Clear",
    75: "NumpadDivide",
    76: "NumpadEnter", 78: "NumpadSubtract", 79: "F18", 80: "F19", 81: "NumpadEqual",
    82: "Numpad0", 83: "Numpad1", 84: "Numpad2", 85: "Numpad3", 86: "Numpad4", 87: "Numpad5",
    88: "Numpad6",
    89: "Numpad7", 90: "F20", 91: "Numpad8", 92: "Numpad9",
    96: "F5", 97: "F6", 98: "F7", 99: "F3", 100: "F8", 101: "F9", 103: "F11", 105: "F13",
    106: "F16", 107: "F14", 109: "F10", 111: "F12", 113: "F15", 114: "Help", 115: "Home",
    116: "PageUp",
    118: "F4", 119: "End", 120: "F2", 121: "PageDown", 122: "F1", 123: "ArrowLeft",
    124: "ArrowRight", 125: "ArrowDown", 126: "ArrowUp",
  ]
  private static let mods: [(NSEvent.ModifierFlags, String, String, Int)] = [
    (.command, "CommandOrControl", "⌘", cmdKey), (.control, "Control", "⌃", controlKey),
    (.option, "Alt", "⌥", optionKey), (.shift, "Shift", "⇧", shiftKey),
  ]

  package init?(code: UInt16, flags: NSEvent.ModifierFlags) {
    guard Self.keys[code] != nil else { return nil }
    self.code = code
    self.flags = flags.intersection([.command, .control, .option, .shift])
  }
  package init?(_ value: String) {
    var tokens = value.split(separator: "+", omittingEmptySubsequences: false)
    guard let key = tokens.popLast(),
      let code = Self.keys.first(where: {
        $0.value.caseInsensitiveCompare(String(key)) == .orderedSame
      })?.key
    else { return nil }
    var flags = NSEvent.ModifierFlags()
    for token in tokens {
      let flag: NSEvent.ModifierFlags
      switch token.lowercased() {
      case "commandorcontrol", "command", "cmd": flag = .command
      case "control", "ctrl": flag = .control
      case "alt", "option": flag = .option
      case "shift": flag = .shift
      default: return nil
      }
      if flags.contains(flag) { return nil }
      flags.insert(flag)
    }
    self.init(code: code, flags: flags)
  }
  private var name: String { Self.keys[code]! }
  private var parts: [(NSEvent.ModifierFlags, String, String, Int)] {
    Self.mods.filter { flags.contains($0.0) }
  }
  package var token: String { (parts.map(\.1) + [name]).joined(separator: "+") }
  package var label: String { legends.joined() }
  var legends: [String] {
    let key: String
    switch name {
    case "Tab": key = "⇥"
    case "Space": key = name
    default: key = name.hasPrefix("Numpad") ? "Num" + name.dropFirst(6) : name.uppercased()
    }
    return parts.map(\.2) + [key]
  }
  fileprivate var carbon: UInt32 { UInt32(parts.reduce(0) { $0 | $1.3 }) }
}

/// 注册和注销仅在主线程发生。每次换键分配新序号，迟到的旧事件不能触发新动作。
@MainActor final class GlobalKeys {
  private static let signature: OSType = 0x566E_6978
  private var handler: EventHandlerRef?
  private var next: UInt32 = 0
  private var registrations: [String: (serial: UInt32, key: KeyStroke, token: EventHotKeyRef?)] =
    [:]
  var pressed: ((String, KeyStroke) -> Void)?
  #if VERIFY
    var unavailable = [KeyStroke]()
  #endif

  private func listen() -> Bool {
    if handler != nil { return true }
    var spec = EventTypeSpec(
      eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    return InstallEventHandler(
      GetApplicationEventTarget(),
      { _, event, context in
        var code = EventHotKeyID()
        guard let event, let context,
          GetEventParameter(
            event, EventParamName(kEventParamDirectObject),
            EventParamType(typeEventHotKeyID), nil, MemoryLayout<EventHotKeyID>.size, nil, &code)
            == noErr
        else { return OSStatus(eventNotHandledErr) }
        let sender = code.signature
        let serial = code.id
        let owner = Unmanaged<GlobalKeys>.fromOpaque(context).takeUnretainedValue()
        return MainActor.assumeIsolated {
          guard sender == GlobalKeys.signature else { return OSStatus(eventNotHandledErr) }
          owner.receive(serial)
          return noErr
        }
      }, 1, &spec, Unmanaged.passUnretained(self).toOpaque(), &handler) == noErr
  }

  func receive(_ serial: UInt32) {
    if let (id, registration) = registrations.first(where: { $0.value.serial == serial }) {
      pressed?(id, registration.key)
    }
  }
  func registered(_ id: String) -> KeyStroke? { registrations[id]?.key }
  @discardableResult func set(_ id: String, _ key: KeyStroke?) -> Bool {
    let old = registrations[id]
    if old?.key == key { return true }
    var token: EventHotKeyRef?
    if let key {
      guard !registrations.values.contains(where: { $0.key == key }) else { return false }
      next &+= 1
      #if VERIFY
        guard !unavailable.contains(key) else { return false }
      #else
        guard listen(),
          RegisterEventHotKey(
            UInt32(key.code), key.carbon, EventHotKeyID(signature: Self.signature, id: next),
            GetApplicationEventTarget(), 0, &token) == noErr, token != nil
        else { return false }
      #endif
    }
    if let previous = old?.token { UnregisterEventHotKey(previous) }
    registrations[id] = key.map { (next, $0, token) }
    return true
  }
  func stop() {
    for value in registrations.values {
      if let token = value.token { UnregisterEventHotKey(token) }
    }
    registrations.removeAll()
    if let handler {
      RemoveEventHandler(handler)
      self.handler = nil
    }
  }
  isolated deinit { stop() }
}
