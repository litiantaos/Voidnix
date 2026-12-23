import Darwin
import Foundation
import Security

/// 暂存目录与安装目录同卷。替换前后只交换两个完整应用，不覆盖正在运行的可执行文件。
struct Upgrade: Sendable {
  let current: URL
  let token: UUID
  let version: String
  var folder: URL {
    current.deletingLastPathComponent().appendingPathComponent(
      ".Voidnix-" + token.uuidString, isDirectory: true)
  }
  var next: URL { folder.appendingPathComponent("Voidnix.app", isDirectory: true) }

  #if VERIFY
    static let identifier = "com.litiantao.voidnix.native.update-trial"
  #else
    static let identifier = "com.litiantao.voidnix"
  #endif

  #if VERIFY
    static let expression = "identifier \"\(identifier)\""
  #else
    static let expression =
      "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"NB22FJ9QD3\""
  #endif
  #if VOIDNIX_RELEASE
    static func signedHost() -> Bool {
      var code: SecCode?
      var rule: SecRequirement?
      guard SecCodeCopySelf([], &code) == errSecSuccess, let code,
        SecRequirementCreateWithString(expression as CFString, [], &rule) == errSecSuccess, let rule
      else { return false }
      return SecCodeCheckValidity(code, .noNetworkAccess, rule) == errSecSuccess
    }
  #endif
  private func validate(_ app: URL) throws -> String {
    let attributes = try app.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
    guard attributes.isDirectory == true, attributes.isSymbolicLink != true else {
      throw CocoaError(.fileReadNoPermission)
    }
    var code: SecStaticCode?
    var rule: SecRequirement?
    let flags = SecCSFlags(
      rawValue: kSecCSCheckNestedCode | kSecCSStrictValidate | kSecCSCheckAllArchitectures
        | SecCSFlags.noNetworkAccess.rawValue)
    guard SecStaticCodeCreateWithPath(app as CFURL, [], &code) == errSecSuccess, let code,
      SecRequirementCreateWithString(Self.expression as CFString, [], &rule) == errSecSuccess,
      let rule,
      SecStaticCodeCheckValidity(code, flags, rule) == errSecSuccess
    else {
      throw CocoaError(.executableLoad)
    }
    let data = try Data(contentsOf: app.appendingPathComponent("Contents/Info.plist"))
    guard
      let info = try PropertyListSerialization.propertyList(from: data, format: nil)
        as? [String: Any],
      info["CFBundleIdentifier"] as? String == Self.identifier,
      info["CFBundleExecutable"] as? String == "NativeLauncher",
      let value = info["CFBundleShortVersionString"] as? String,
      value.split(separator: ".").count == 3,
      value.allSatisfy({ $0 == "." || $0.isASCII && $0.isNumber })
    else {
      throw CocoaError(.fileReadCorruptFile)
    }
    return value
  }
  func check() throws {
    let attr = try FileManager.default.attributesOfItem(atPath: folder.path)
    guard attr[.type] as? FileAttributeType == .typeDirectory,
      attr[.ownerAccountID] as? UInt32 == geteuid(),
      attr[.posixPermissions] as? Int == 0o700,
      try validate(next) == version,
      try validate(current).compare(version, options: .numeric) == .orderedAscending
    else {
      throw CocoaError(.executableNotLoadable)
    }
  }

  #if UPDATER
    private func swap() throws {
      guard renamex_np(current.path, next.path, UInt32(RENAME_SWAP)) == 0 else {
        throw POSIXError(POSIXErrorCode(rawValue: errno) ?? .EIO)
      }
    }
    private func launch() throws -> Bool {
      let process = Process()
      process.executableURL = current.appendingPathComponent("Contents/MacOS/NativeLauncher")
      let pipe = Pipe()
      process.standardInput = FileHandle.nullDevice
      process.standardOutput = pipe
      var environment = ProcessInfo.processInfo.environment
      environment["VOIDNIX_LAUNCH_ACK"] = "1"
      process.environment = environment
      try process.run()
      let handle = pipe.fileHandleForReading
      var pollFD = pollfd(fd: handle.fileDescriptor, events: Int16(POLLIN), revents: 0)
      let end = ProcessInfo.processInfo.systemUptime + 20
      while process.isRunning && ProcessInfo.processInfo.systemUptime < end {
        if poll(&pollFD, 1, 100) > 0 {
          if (try? handle.read(upToCount: 1)) == Data([1]) {
            usleep(250_000)
            if process.isRunning { return true }
          }
          break
        }
      }
      // 未确认但仍存活时保留两个版本。绝不能在应用活着时换回它的文件。
      if process.isRunning { usleep(150_000) }
      if process.isRunning { throw LaunchPending() }
      process.waitUntilExit()
      return false
    }
    private struct LaunchPending: Error {}
    private func apply() throws {
      do {
        try check()
        try swap()
      } catch {
        _ = try validate(current)
        _ = try launch()
        throw error
      }
      do {
        guard try validate(current) == version, try launch() else {
          throw CocoaError(.executableLoad)
        }
      } catch is LaunchPending {
        throw LaunchPending()
      } catch {
        try swap()
        _ = try validate(current)
        _ = try launch()
        throw error
      }
      try? FileManager.default.removeItem(at: folder)
    }
    static func run() throws {
      let args = CommandLine.arguments
      guard args.count == 4, let token = UUID(uuidString: args[1]), let pid = pid_t(args[3]),
        pid > 1,
        getppid() == pid || getppid() == 1
      else { throw CocoaError(.fileReadNoPermission) }
      let binary = URL(fileURLWithPath: args[0]).resolvingSymlinksInPath()
      let current = binary.deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent()
      let plan = Upgrade(current: current, token: token, version: args[2])
      let end = ProcessInfo.processInfo.systemUptime + 30
      while getppid() == pid {
        guard ProcessInfo.processInfo.systemUptime < end else { throw CocoaError(.executableLoad) }
        usleep(25_000)
      }
      try plan.apply()
    }
  #endif
}

#if !UPDATER
  import Bindings

  extension Upgrade {
    static func prepare(current: URL, release: NativeRelease, package: URL) async throws -> Self {
      let plan = Self(current: current, token: UUID(), version: release.version())
      try FileManager.default.createDirectory(
        at: plan.folder, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
      do {
        try await release.unpack(package: package.path, directory: plan.folder.path)
        try Task.checkCancellation()
        try plan.check()
        return plan
      } catch {
        plan.cancel()
        throw error
      }
    }
    func cancel() { try? FileManager.default.removeItem(at: folder) }

    /// 只有用户已确认且所有服务均收尾完毕时才移交。辅助程序等待本进程完全退出。
    func relaunch() throws {
      let process = Process()
      process.executableURL = current.appendingPathComponent("Contents/MacOS/Updater")
      process.arguments = [token.uuidString, version, String(getpid())]
      process.environment = ProcessInfo.processInfo.environment.filter {
        ["HOME", "USER", "LOGNAME", "PATH", "TMPDIR", "LANG", "__CF_USER_TEXT_ENCODING"].contains(
          $0.key)
      }
      process.standardInput = FileHandle.nullDevice
      process.standardOutput = FileHandle.nullDevice
      try process.run()
    }
    static func ready() {
      guard getenv("VOIDNIX_LAUNCH_ACK") != nil else { return }
      unsetenv("VOIDNIX_LAUNCH_ACK")
      var info = stat()
      if fstat(STDOUT_FILENO, &info) == 0 && info.st_mode & S_IFMT == S_IFIFO {
        // 只向更新进程持有的管道写就绪信号。后续子进程不能继承它。
        _ = fcntl(STDOUT_FILENO, F_SETNOSIGPIPE, 1)
        try? FileHandle.standardOutput.write(contentsOf: Data([1]))
        if let sink = FileHandle(forWritingAtPath: "/dev/null") {
          _ = dup2(sink.fileDescriptor, STDOUT_FILENO)
        }
      }
    }
  }
#endif
#if UPDATER
  @main enum Updater {
    static func main() {
      #if VERIFY
        let run = WorkerRun()
      #endif
      var status = EXIT_SUCCESS
      do { try Upgrade.run() } catch {
        NSLog("更新未完成 %@", error.localizedDescription)
        status = EXIT_FAILURE
      }
      #if VERIFY
        let summary = run.summary(
          ProcessInfo.processInfo.processName, pid: getpid(), status: status)
        let line = String(format: "%@ peak=%.2fMiB\n", summary, peakMemory())
        try? FileHandle.standardError.write(contentsOf: Data(line.utf8))
      #endif
      if status != EXIT_SUCCESS { exit(status) }
    }
  }
#endif
