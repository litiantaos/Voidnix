import AppKit
import Bindings
import Launcher

@MainActor package final class Feature: NativeExtension {
  let service: GatewayService
  private(set) var options: GatewayOptions
  private(set) var report: GatewayReport
  private var providers: [ProviderDefinition] = []
  private(set) var models = [GatewayModel]()
  private(set) var failure: String?
  private var revision = 0
  private var writer: Task<Void, Error>?
  private var started = false
  weak var page: GatewayPage?

  package init(directory: URL) throws {
    // 独立预览的客户端接管只演练隔离目录内的配置文件。
    #if VERIFY
      let port =
        ProcessInfo.processInfo.environment["VOIDNIX_TEST_GATEWAY_PORT"].flatMap(UInt16.init) ?? 0
    #else
      let port: UInt16 = Desktop.release ? 8788 : 18788
    #endif
    let client =
      Desktop.release
      ? FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(
        ".claude/settings.json")
      : directory.appendingPathComponent("preview/settings.json")
    service = GatewayService(directory: directory.path, clientSettings: client.path, port: port)
    options = try service.options()
    report = GatewayReport(
      running: false, port: port, routes: 0, managed: service.managed(), error: nil,
      clientError: nil, options: options)
  }
  package var tool: Tool {
    Tool(
      id: "ai-gateway", order: 36, name: localized("AI 网关", "AI Gateway"),
      description: localized("所有 AI 工具，共用一个入口", "One local entry point for all your AI tools"),
      icon: "shuffle-line",
      aliases: [
        "gateway", "claude", "code", "anthropic", "responses", "rotate", "models", "网关", "轮换", "切换",
      ],
      height: .fit,
      page: { [self] panel, _ in GatewayPage(panel: panel, feature: self) })
  }
  package func sync(_ rows: [ProviderDefinition]) {
    providers = rows
    do {
      models = try gatewayModels(providers: rows)
      failure = report.error
    } catch { failure = error.localizedDescription }
    if options.enabled || report.managed { update(options) } else { page?.refresh() }
  }

  // 一个写入者合并连续修改。异步完成时只呈现当前版本。
  func update(_ next: GatewayOptions) {
    options = next
    revision += 1
    page?.refresh()
    write()
  }

  private func write() {
    guard writer == nil else { return }
    started = true
    // 退出时先等最后一份设置落盘。上次失败则重新保存，仍失败交由宿主提示。
    PendingEdits.track(self) { [self] in
      write()
      try await writer?.value
    }
    writer = Task {
      defer { writer = nil }
      while !Task.isCancelled {
        let id = revision
        do {
          let result = try await service.configure(options: options, providers: providers)
          guard revision == id, !Task.isCancelled else { continue }
          options = result.options
          report = result
          failure = result.error
          PendingEdits.track(self, nil)
          page?.refresh()
          return
        } catch {
          guard revision == id, !Task.isCancelled else { continue }
          failure = error.localizedDescription
          page?.refresh()
          throw error
        }
      }
    }
  }
  private func shutdown() throws {
    try service.shutdown()
    PendingEdits.track(self, nil)
  }
  package func finish() {
    writer?.cancel()
    guard started || report.managed else { return }
    do { try shutdown() } catch {
      PendingEdits.track(self) { try self.shutdown() }
    }
  }
}

#if VERIFY
  extension Feature {
    package var idle: Bool { writer == nil }
    package var running: Bool { report.running }
    package var managed: Bool { report.managed }
    package var port: UInt16 { report.port }
    package var activity: Int { page?.events ?? 0 }
    package var linkCount: Int { page?.linkCount ?? 0 }
    package var transfers: Int { page?.transfers ?? 0 }
  }
#endif
