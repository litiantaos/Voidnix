import AppKit
import Bindings
import Launcher

@MainActor package final class Feature: NativeExtension {
  let service: GatewayService
  private(set) var options: GatewayOptions
  private(set) var report: GatewayReport
  private var providers: [ProviderDefinition] = []
  private(set) var failure: String?
  private(set) var conflict: DocumentConflict?
  private var revision = 0
  private var writer: Task<Void, Error>?
  private var afterReload: [(inout GatewayOptions) -> Void]?
  private var started = false
  weak var page: GatewayPage?

  @concurrent nonisolated package init(directory: URL) async throws {
    // 独立预览的客户端接管只演练隔离目录内的配置文件。
    let production = await Desktop.release
    #if VERIFY
      let port =
        ProcessInfo.processInfo.environment["VOIDNIX_TEST_GATEWAY_PORT"].flatMap(UInt16.init) ?? 0
    #else
      let port: UInt16 = production ? 8788 : 18788
    #endif
    let client =
      production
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
    failure = report.error
    page?.refresh(reloadModels: true)
    if conflict == nil && (options.enabled || report.managed) { write(notify: true) }
  }

  func loadModels() -> [GatewayModel]? {
    do { return try gatewayModels(providers: providers) } catch {
      failure = error.localizedDescription
      return nil
    }
  }

  // 一个写入者合并连续修改。异步完成时只呈现当前版本。
  func change(_ edit: @escaping (inout GatewayOptions) -> Void) {
    edit(&options)
    afterReload?.append(edit)
    revision += 1
    conflict = nil
    page?.refresh()
    write(notify: true)
  }

  private func write(resolution: GatewayResolution? = nil, notify: Bool = false) {
    guard writer == nil else { return }
    started = true
    let requested = revision
    // 退出时先等最后一份设置落盘。上次失败则重新保存，仍失败交由宿主提示。
    PendingEdits.track(self) { [self] in
      if let conflict { throw conflict }
      write()
      try await writer?.value
    }
    writer = Task { [self] in
      defer { writer = nil }
      while !Task.isCancelled {
        let id = revision
        let rows = providers
        let choice = id == requested ? resolution : nil
        if case .reload = choice { afterReload = [] }
        defer { afterReload = nil }
        do {
          let result = try await service.configure(
            options: options, providers: rows, resolution: choice)
          guard !Task.isCancelled else { return }
          if revision != id {
            // 重新载入期间的新操作以刚载入的配置为准，不带回已放弃的设置。
            if let afterReload {
              options = result.options
              for edit in afterReload { edit(&options) }
            }
            continue
          }
          options = result.options
          if rows != providers {
            revision += 1
            continue
          }
          report = result
          failure = result.error
          PendingEdits.track(self, nil)
          page?.refresh()
          return
        } catch ServiceError.ConfigChanged(let version) {
          guard revision == id, !Task.isCancelled else { continue }
          let change = DocumentConflict(owner: tool.id, filename: "config.json") {
            [weak self] choice in
            guard let self, self.revision == id, self.conflict != nil, self.writer == nil else {
              throw CocoaError(.userCancelled)
            }
            self.revision += 1
            self.conflict = nil
            self.write(
              resolution: choice == .reload
                ? .reload(version: version) : .overwrite(version: version))
            try await self.writer?.value
          }
          conflict = change
          page?.refresh()
          if notify { page?.showConflict() }
          throw change
        } catch {
          guard revision == id, !Task.isCancelled else { continue }
          failure = error.localizedDescription
          page?.refresh()
          throw error
        }
      }
    }
  }
  private func shutdown() async throws {
    try await service.shutdown()
    PendingEdits.track(self, nil)
  }
  package func finish() -> Task<Void, Never>? {
    writer?.cancel()
    guard started || report.managed else { return nil }
    return Task {
      do { try await shutdown() } catch {
        PendingEdits.track(self) { try await self.shutdown() }
      }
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
