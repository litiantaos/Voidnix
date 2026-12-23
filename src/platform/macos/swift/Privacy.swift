import AppKit
import ApplicationServices

package enum Privacy: String, Sendable {
  case accessibility = "Accessibility"
  case files = "AllFiles"
  case screen = "ScreenCapture"
  @MainActor package var title: String {
    switch self {
    case .accessibility:
      if #available(macOS 27.3, *) {
        return localized("系统与 App 保护覆盖", "System & App Protection Override")
      }
      if #available(macOS 27, *) {
        return localized("设备控制与数据访问", "Device Control and Data Access")
      }
      return localized("辅助功能", "Accessibility")
    case .files: return localized("完全磁盘访问权限", "Full Disk Access")
    case .screen: return localized("录屏与系统录音", "Screen & System Audio Recording")
    }
  }

  @MainActor package var prompt: String {
    localized("请在「隐私与安全」的「\(title)」中授权", "Allow access in Privacy & Security › \(title)")
  }

  package var settingsURL: URL {
    // 27.3 移除了 Privacy_AllFiles。文件权限从“隐私与安全”总页进入。
    if #available(macOS 27.3, *), self == .files {
      return URL(string: "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension")!
    }
    return URL(
      string: "x-apple.systempreferences:com.apple.preference.security?Privacy_" + rawValue)!
  }

  @MainActor func steps(for app: String) -> String {
    switch self {
    case .accessibility:
      return localized(
        "点「＋」添加 \(app)，按需选择允许控制的 App。\n已在列表中时，点右侧的 ⓘ 查看控制范围。",
        "Use + to add \(app) and choose which apps it can control. If already listed, click ⓘ to review access."
      )
    case .files:
      return localized(
        "点左侧「隐私与安全」，再打开「完全磁盘访问权限」。\n启用 \(app)。未列出时点「＋」添加并选择范围。",
        "Click Privacy & Security in the sidebar, then Full Disk Access. Enable \(app). If missing, use + to add it and choose its access."
      )
    case .screen:
      return localized(
        "在上方「录屏与系统录音」中开启 \(app)。\n未列出时点上方的「＋」添加。「仅系统录音」无法截屏。",
        "Enable \(app) in the top section. Use its + button if missing. System Audio Only does not allow screenshots."
      )
    }
  }

  package var granted: Bool {
    switch self {
    case .accessibility: return AXIsProcessTrusted()
    case .screen: return CGPreflightScreenCaptureAccess()
    case .files:
      let fd = Darwin.open(
        "/Library/Application Support/com.apple.TCC/TCC.db", O_RDONLY | O_CLOEXEC)
      guard fd >= 0 else { return false }
      Darwin.close(fd)
      return true
    }
  }
  private static let notarized: Bool = {
    let tool = Process(isolated: URL(fileURLWithPath: "/usr/bin/xcrun"))
    tool.arguments = ["stapler", "validate", Bundle.main.bundlePath]
    tool.standardOutput = FileHandle.nullDevice
    tool.standardError = FileHandle.nullDevice
    do { try tool.run() } catch { return false }
    tool.waitUntilExit()
    return tool.terminationStatus == 0
  }()
  func automatic() async -> Bool {
    guard self != .files else { return false }
    return await Task.detached(priority: .utility) {
      guard Privacy.notarized else { return false }
      if self == .screen { return CGRequestScreenCaptureAccess() }
      let options = ["AXTrustedCheckOptionPrompt": true] as CFDictionary
      return AXIsProcessTrustedWithOptions(options)
    }.value
  }
}

struct SystemSettings {
  let app: NSRunningApplication
  let frame: NSRect
  let windows: Set<Int>

  @MainActor static func current() -> Self? {
    guard
      let app = ["com.apple.systemsettings", "com.apple.systempreferences"].lazy.compactMap({
        NSRunningApplication.runningApplications(withBundleIdentifier: $0).first
      }).first,
      let infos = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]],
      let height = NSScreen.screens.first?.frame.height
    else { return nil }
    var ids = Set<Int>()
    var rect = CGRect.zero
    for info in infos where (info[kCGWindowOwnerPID as String] as? pid_t) == app.processIdentifier {
      guard info[kCGWindowLayer as String] as? Int == 0 else { continue }
      if let id = info[kCGWindowNumber as String] as? Int { ids.insert(id) }
      guard
        let box = info[kCGWindowBounds as String] as? NSDictionary,
        let r = CGRect(dictionaryRepresentation: box), r.width > 320, r.height > 240,
        r.width * r.height > rect.width * rect.height
      else { continue }
      rect = CGRect(x: r.minX, y: height - r.maxY, width: r.width, height: r.height)
    }
    guard !rect.isEmpty else { return nil }
    return Self(app: app, frame: rect, windows: ids)
  }
}
