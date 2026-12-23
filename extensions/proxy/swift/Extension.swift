import AppKit
import Bindings
import Launcher

struct Subscription: Codable, Sendable {
  var id = UUID().uuidString
  var name = "", url = "", updatedAt = "", expiresAt = ""
  var proxyCount = 0
  var lastError: String?
  @MainActor var title: String { name.isEmpty ? localized("未命名订阅", "Unnamed Subscription") : name }
  static func from(_ raw: String) -> Date? {
    guard !raw.isEmpty else { return nil }
    var value = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    if value.dropFirst(10).first == " " {
      value =
        String(value.prefix(10)) + "T" + value.dropFirst(11).replacingOccurrences(of: " ", with: "")
    }
    if !value.hasSuffix("Z"), !value.dropFirst(10).contains(where: { $0 == "+" || $0 == "-" }) {
      value += "Z"
    }
    return try? Date(
      value, strategy: Date.ISO8601FormatStyle(includingFractionalSeconds: value.contains(".")))
  }
  @MainActor func information(list: Bool) -> [(String, NSColor)] {
    let first =
      proxyCount > 0
      ? localized("\(proxyCount) 节点", "\(proxyCount) nodes")
      : url.isEmpty ? localized("未配置", "Not configured") : url
    var parts = [(first, Style.muted)]
    if proxyCount > 0, let expiry = Self.from(expiresAt) {
      let c = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: expiry)
      if let year = c.year, let month = c.month, let day = c.day {
        let date = String(format: "%04d-%02d-%02d", year, month, day)
        parts.append(
          (
            localized("\(date) 到期", "\(date) expiry"),
            list && expiry < Date() ? Style.danger : Style.muted
          ))
      }
    }
    if lastError?.isEmpty == false {
      parts.append((localized("自动更新失败", "Auto-update failed"), Style.danger))
    }
    return parts
  }
}
struct Options: Codable, Sendable {
  var mode: String
  var mixedPort: Int, controllerPort: Int
  var secret = UUID().uuidString
  var subscriptions = [Subscription()]
  var activeSubscriptionId = ""
  var tunConfirmed = false, menubarVisible = false, autoUpdateEnabled = true
  var autoUpdateIntervalHours = 24
  init(production: Bool = false) {
    let defaults = proxyDefaults(production: production)
    mode = defaults.mode
    mixedPort = Int(defaults.mixedPort)
    controllerPort = Int(defaults.controllerPort)
    activeSubscriptionId = subscriptions[0].id
  }
  func sameRuntimeSettings(as other: Options) -> Bool {
    activeSubscriptionId == other.activeSubscriptionId && active?.id == other.active?.id
      && mode == other.mode && mixedPort == other.mixedPort
      && controllerPort == other.controllerPort && secret == other.secret
  }
  var active: Subscription? {
    subscriptions.first { $0.id == activeSubscriptionId } ?? subscriptions.first
  }
}

@MainActor package final class Feature: NativeExtension, ProxySelection {
  let document: Document<Options>
  let service: ProxyService
  weak var panel: Panel?
  weak var page: ProxyPage?
  var state: ProxyUpdate
  var core: CoreStatus?
  var latest: UpdateInfo?
  var operation: ProxyOperation? { didSet { resumeIfIdle() } }
  var error = ""
  var live = false
  var pending = Set<String>()
  var manual: String?
  var subscriptionChange: (current: String, removing: String?)? { didSet { resumeIfIdle() } }
  var addressEdit: AddressEdit? { didSet { resumeIfIdle() } }
  var switching: Bool { subscriptionChange != nil || addressEdit != nil }
  var menuRevision: UInt64 = 0
  var menuGroup: ProxyGroup?
  private var observer: Task<Void, Never>?
  var scheduled: Task<Void, Never>?
  private(set) var inspection: Task<Void, Never>?
  private var changingMode = false { didSet { resumeIfIdle() } }
  private var stopped: CheckedContinuation<Void, Never>?
  var finished = false

  package init(directory: URL) async throws {
    let production = Desktop.release
    document = try await Document(preferences: directory, initial: Options(production: production))
    service = ProxyService(directory: directory.path)
    state = service.current()
    normalizeOptions()
    document.validateReload = { [weak self] next in
      guard let self else { throw CocoaError(.userCancelled) }
      let changed = !next.sameRuntimeSettings(as: document.value)
      if changed && (state.running || service.current().running) {
        throw ServiceError.Failed(
          reason: localized(
            "代理运行参数已更改，请停止核心后重新载入设置",
            "Proxy settings on disk affect the running core. Stop the core before reloading."))
      }
      if switching || (changed && changingMode) { throw CocoaError(.userCancelled) }
    }
  }
  private func normalizeOptions() {
    if document.value.subscriptions.isEmpty { document.value.subscriptions = [Subscription()] }
    if let active = document.value.active, active.id != document.value.activeSubscriptionId {
      document.value.activeSubscriptionId = active.id
    }
    if document.value.secret.isEmpty { document.value.secret = UUID().uuidString }
  }
  package var tool: Tool {
    Tool(
      id: "proxy", order: 40, name: localized("代理", "Proxy"),
      description: localized("一键连接，全局代理", "One click to connect, system-wide proxy"),
      icon: "signal-tower-line",
      aliases: ["proxy", "代理", "mihomo", "vpn", "节点", "订阅"], searchField: .standard,
      height: .fixed(840),
      screens: [
        Screen(
          "subscriptions", localized("订阅", "Subscriptions")),
        .settings(height: .fit),
        Screen("connections", localized("连接", "Connections")),
        Screen("rules", localized("规则", "Rules")),
        Screen("logs", localized("日志", "Logs")),
      ],
      menu: MenuSection(localized("代理", "Proxy"), order: 40) { [weak self] in self?.menu() ?? [] },
      page: { [self] panel, _ in ProxyPage(panel, self) })
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    self.panel = panel
    panel.watch(document) { [weak self] in
      guard let self, !finished else { return }
      normalizeOptions()
      schedule(immediate: false)
      refreshMenu()
      page?.render()
    }
    live = desktop.production
    guard live else { return }
    observer = Task { [weak self, service] in
      do {
        try await service.restore(production: desktop.production)
      } catch {
        self?.report(error)
        return
      }
      guard !Task.isCancelled else { return }
      let restored = service.current()
      self?.apply(restored)
      // 接手已有连接时，等下一轮定时检查再更新订阅，避免启动就重载配置。
      self?.schedule(immediate: !restored.enabled)
      if self?.document.value.menubarVisible == true { self?.inspect() }
      var revision = restored.revision
      while !Task.isCancelled, let update = await service.nextUpdate(after: revision) {
        guard let self, !self.finished else { return }
        revision = update.revision
        self.apply(update)
      }
    }
  }
  func apply(_ next: ProxyUpdate) {
    guard next.revision >= state.revision else { return }
    let old = state
    state = next
    if let mode = service.mode(), ["rule", "global"].contains(mode), document.value.mode != mode {
      document.value.mode = mode
    }
    if next.messageId != old.messageId && !next.message.isEmpty {
      error = next.failed ? next.message : ""
      panel?.message(next.message, error: next.failed, seconds: 4)
    }
    let changed = old.enabled != next.enabled || old.running != next.running
    if changed {
      refreshMenu()
      page?.restart()
    } else {
      page?.render()
    }
  }
  func inspect() {
    guard inspection == nil, operation == nil, !finished else { return }
    inspection = Task { [weak self, service] in
      defer { if !Task.isCancelled { self?.inspection = nil } }
      let info = try? await service.status()
      guard let self, !Task.isCancelled, !self.finished else { return }
      self.core = info
      self.page?.render()
      if info?.downloaded == true && self.live && self.latest == nil {
        let latest = try? await service.checkUpdate()
        guard !Task.isCancelled, !self.finished, info?.version == self.core?.version else { return }
        self.latest = latest
        self.panel?.menuChanged?()
        self.page?.render()
      }
    }
  }
  func report(_ error: Error) {
    guard !finished else { return }
    if let conflict = error as? DocumentConflict {
      panel?.resolve(conflict)
    } else {
      panel?.message(error.localizedDescription, error: true, seconds: 4)
    }
  }
  func toggle() {
    guard operation == nil else { return }
    if state.enabled {
      perform(.disable)
      return
    }
    guard let core else {
      inspect()
      return
    }
    if !core.downloaded {
      perform(.download)
      return
    }
    if document.value.tunConfirmed {
      perform(.enable)
      return
    }
    panel?.dialog(
      localized("开启代理（TUN 全局模式）", "Enable Proxy (TUN Mode)"),
      localized(
        """
        首次开启需管理员授权安装以下组件。

        - 安装 **LaunchDaemon**（`/Library/LaunchDaemons/…mihomo.plist`），mihomo 以 **root 常驻**运行，开机自启，崩溃自愈
        - 核心副本存入 `/Library/PrivilegedHelperTools`，运行日志存入 `/Library/Logs`
        - 开启后 TUN 虚拟网卡接管本机**全部 IP 流量**（含终端、Docker 等原生应用），关闭代理即恢复直通
        - 关闭代理不卸载常驻组件，可在代理设置（搜索栏齿轮）**完全卸载**彻底移除
        """,
        """
        First-time setup requires administrator approval.

        - A **LaunchDaemon** (`/Library/LaunchDaemons/…mihomo.plist`) runs mihomo as **root** at startup and restarts it after a crash
        - The core is installed in `/Library/PrivilegedHelperTools` and its log in `/Library/Logs`
        - Once enabled, a TUN virtual interface takes over **all IP traffic** (terminal, Docker and native apps included), and disabling restores direct connection
        - Disabling keeps the resident components. Use **Full Uninstall** in proxy settings (gear icon) to remove them entirely
        """), size: .large, markdown: true,
      confirmTitle: localized("安装并开启", "Install & Enable")
    ) { [weak self] _ in self?.enable() }
  }
  private func enable() {
    guard live else {
      perform(.enable)
      return
    }
    document.value.tunConfirmed = true
    perform(.enable)
  }
  func completed(_ command: ProxyOperation) {
    apply(service.current())
    switch command {
    case .enable, .reconnect:
      if state.enabled { page?.loadGroups(measure: true) }
      if command == .reconnect { panel?.message(localized("代理已重连", "Proxy reconnected")) }
    case .restart, .update:
      // 进程变更会断开所有旧流，即使开关的最终值与之前相同。
      page?.restart()
      refreshMenu()
      if command == .update { latest = nil }
      panel?.message(
        command == .restart
          ? localized("核心已重启", "Core restarted") : localized("核心已更新", "Core updated"))
    case .stop: panel?.message(localized("核心已停止", "Core stopped"), seconds: 3)
    case .uninstall:
      latest = nil
      panel?.message(localized("已完全卸载代理核心", "Proxy core fully uninstalled"))
    case .disable, .download: break
    }
  }
  func perform(_ command: ProxyOperation) {
    guard operation == nil, !finished, !switching, !changingMode, let panel else { return }
    guard live else {
      panel.message(
        localized("独立预览不操作系统代理", "System proxy changes are unavailable in the preview"), error: true
      )
      return
    }
    inspection?.cancel()
    inspection = nil
    operation = command
    error = ""
    page?.render()
    Task { [self] in
      defer {
        operation = nil
        if !finished {
          apply(service.current())
          inspect()
        }
      }
      do {
        if command == .enable { try await document.commit() }
        let needsApproval =
          [ProxyOperation.restart, .stop, .uninstall].contains(command)
          || (command == .update && core?.daemonInstalled == true)
          || (command == .enable && core?.daemonInstalled != true)
        if needsApproval {
          try await panel.systemInteraction { try await self.service.perform(operation: command) }
        } else {
          try await service.perform(operation: command)
        }
        if !finished { completed(command) }
      } catch {
        self.error = error.localizedDescription
        report(error)
      }
    }
  }
  func mode(_ value: String) {
    guard value != document.value.mode, !finished, !changingMode, operation == nil else { return }
    changingMode = true
    Task { [self] in
      defer { changingMode = false }
      do {
        try await service.changeMode(mode: value)
        document.value.mode = value
        if !finished { page?.render() }
      } catch { report(error) }
    }
  }
  package var finishing: Bool { operation != nil || switching || changingMode }
  private func resumeIfIdle() {
    guard let stopped, !finishing else { return }
    self.stopped = nil
    stopped.resume()
  }
  package func finish() -> Task<Void, Never>? {
    finished = true
    addressEdit?.cancel()
    scheduled?.cancel()
    observer?.cancel()
    inspection?.cancel()
    inspection = nil
    service.close()
    guard finishing else { return nil }
    return Task {
      guard finishing else { return }
      await withCheckedContinuation { stopped = $0 }
    }
  }
}
