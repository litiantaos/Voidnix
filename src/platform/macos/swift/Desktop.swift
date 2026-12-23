import AppKit
import Bindings
import ServiceManagement

extension Process {
  package convenience init(isolated executable: URL) {
    self.init()
    executableURL = executable
    environment = toolEnvironment()
  }

  package convenience init(helper name: String) throws {
    guard let app = Bundle.main.executableURL else { throw CocoaError(.executableNotLoadable) }
    self.init(isolated: app.deletingLastPathComponent().appendingPathComponent(name))
  }
}

/// 系统写入都从用户动作进入。回放环境不接触登录项、外部应用或真实用户目录。
@MainActor package final class Desktop {
  package static let releaseID = AppID.release
  #if VERIFY
    package static let identifier = AppID.verify
  #elseif VOIDNIX_RELEASE
    package static let identifier = releaseID
  #else
    package static let identifier = AppID.preview
  #endif
  package static let release = identifier == releaseID && Bundle.main.bundleIdentifier == identifier
  package let live: Bool
  package let production: Bool
  package let home: URL
  private var simulatedLogin = false
  #if VERIFY
    package private(set) var opened: URL?
    package private(set) var terminated = false
  #endif

  package init(directory: URL, live: Bool) {
    self.live = live
    production = live && Self.release
    home =
      production
      ? FileManager.default.homeDirectoryForCurrentUser
      : directory.appendingPathComponent("Home", isDirectory: true)
  }

  package var startsAtLogin: Bool {
    production ? SMAppService.mainApp.status == .enabled : simulatedLogin
  }

  package func startAtLogin(_ value: Bool) async throws {
    guard production else {
      simulatedLogin = value
      return
    }
    if value {
      try SMAppService.mainApp.register()
    } else {
      try await SMAppService.mainApp.unregister()
    }
    if SMAppService.mainApp.status == .requiresApproval {
      SMAppService.openSystemSettingsLoginItems()
    }
  }

  package func open(_ url: URL) -> Bool {
    guard let scheme = url.scheme, ["https", "http", "mailto"].contains(scheme) else {
      return false
    }
    if live { return NSWorkspace.shared.open(url) }
    #if VERIFY
      opened = url
    #endif
    return true
  }

  package func quit() {
    if live {
      NSApp.terminate(nil)
      return
    }
    #if VERIFY
      terminated = true
    #endif
  }
}
