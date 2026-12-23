import AppKit
import Bindings
import Launcher

@MainActor final class GatewayPage: Page {
  unowned let panel: Panel
  private let feature: Feature
  private let stage = FlowStage()
  private let list: SettingsView
  private let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  #if VERIFY
    var events: Int { stage.eventCount }
    var linkCount: Int { stage.linkCount }
    var transfers: Int { stage.transfers }
  #endif
  private var watch: Task<Void, Never>?
  private var active = true
  private var models = [GatewayModel]()
  var body: NSView { root }
  var preferredHeight: CGFloat { list.superview == nil ? Style.height : list.preferredHeight }
  var accessory: NSView {
    .toolbar(
      Button("information-line", hint: localized("配置说明", "Config Guide")) { [weak self] in
        self?.guide()
      })
  }

  init(panel: Panel, feature: Feature) {
    self.panel = panel
    self.feature = feature
    list = SettingsView(header: stage)
    feature.page = self
    refresh(reloadModels: true)
  }
  private func guide() {
    let url = "http://127.0.0.1:\(feature.report.port)"
    let takeover =
      Desktop.release
      ? localized(
        "开启接管会修改 ~/.claude/settings.json 中的接入键，关闭接管后恢复原配置。",
        "Enabling takeover changes the connection keys in ~/.claude/settings.json. Turning it off restores the original settings."
      )
      : localized(
        "预览版仅在独立配置副本中演练接管和还原。", "This preview applies and restores settings in a private copy.")
    panel.guide(
      localized("使用说明", "Usage Guide"),
      localized(
        """
        开启后，配置好的所有提供商和模型统一从本地地址提供服务，多把 Key 自动轮换，额度用完后自动换下一把。

        **Claude Code** 需要同时开启网关和接管开关。\(takeover)正式接入后，重开会话即可使用 **/model** 切换模型。

        **其它工具** 可把Chat Completions、Responses 或 Anthropic Messages 的接口地址改为 `\(url)`，Key 填任意占位符。填入 `voidnix-<工具名>`（如 voidnix-editor）即可在链路图显示工具名。

        提供商、Key 与模型都在「AI 提供商」里管理，保存即生效，工具无需重启。
        """,
        """
        All providers and models share one local address. Keys rotate automatically when a quota is exhausted.

        **Claude Code** requires both the gateway and takeover to be enabled. \(takeover) Once connected, start a new session and use **/model** to switch.

        **Other tools** can use `\(url)` as their Chat Completions, Responses, or Anthropic Messages endpoint with any placeholder API key. Use `voidnix-<tool>` (e.g. voidnix-editor) to show the tool name in the flow.

        Manage providers, keys and models in AI Providers. Changes apply without a restart.
        """))
  }

  func refresh(reloadModels: Bool = false) {
    guard active else { return }
    if reloadModels, let updated = feature.loadModels() { models = updated }
    let report = feature.report
    let options = feature.options
    let go: () -> Void = { [weak panel] in panel?.open("ai-providers") }
    if models.isEmpty && !options.enabled && !report.managed && feature.failure == nil
      && feature.conflict == nil
    {
      root.subviews = []
      root.cover(
        setupState(
          localized(
            "无可路由提供商:在 AI 提供商中配置任一协议端点与 Key",
            "No routable providers: configure any protocol endpoint and keys in AI Providers"),
          icon: "",
          action: .action(
            localized("去配置", "Configure"), primary: true, icon: "key-2-line", perform: go)))
      stop()
      return
    }
    if list.superview == nil {
      root.subviews = []
      root.cover(list)
    }
    let status =
      feature.failure.map { localized("启动失败：\($0)", "Failed to start: \($0)") }
      ?? (report.running
        ? localized(
          "运行中 · 127.0.0.1:\(report.port) · \(report.routes) 提供商",
          "Running · 127.0.0.1:\(report.port) · \(report.routes) providers")
        : localized("已停止", "Stopped"))
    let group = localized("网关", "Gateway")
    let toggle = Button.toggle(options.enabled) { [weak self] enabled in
      self?.feature.change {
        $0.enabled = enabled
        if !enabled { $0.ccTakeover = false }
      }
    }
    let cc = Button.toggle(options.ccTakeover) { [weak self] enabled in
      self?.feature.change {
        $0.ccTakeover = enabled
        if enabled { $0.enabled = true }
      }
    }
    var items = [
      Item(
        localized("开启网关", "Enable Gateway"), feature.conflict?.title ?? status, group: group,
        icon: report.running ? "broadcast-line" : "stop-circle-line",
        control: toggle,
        color: feature.failure == nil && feature.conflict == nil ? Style.primary : Style.danger),
      Item(
        localized("AI 提供商", "AI Providers"),
        localized("管理提供商、Key 与模型", "Manage providers, keys and models"),
        group: group, icon: "key-2-line", action: go),
      Item(
        localized("接管 Claude Code", "Take over Claude Code"),
        report.clientError.map { localized("接管失败：\($0)", "Takeover failed: \($0)") }
          ?? (Desktop.release
            ? localized(
              "改写 ~/.claude/settings.json 接入键，接管会同时开启网关，关闭后还原",
              "Rewires ~/.claude/settings.json entry keys; turning it on also enables the gateway, off restores the original"
            )
            : localized(
              "预览版仅修改独立配置副本，接管会同时开启网关，关闭后还原",
              "This preview uses a private copy and restores it on exit.")),
        group: "Claude Code",
        icon: "terminal-box-line", control: cc,
        color: report.clientError == nil ? Style.primary : Style.danger),
    ]
    if options.ccTakeover {
      let context = Button.select(
        panel, options.ccContext,
        [("default", localized("默认", "Default")), ("1m", "1M")]
      ) { [weak self] value in self?.feature.change { $0.ccContext = value } }
      items.append(
        Item(
          localized("上下文", "Context"),
          localized(
            "1M 档追加 [1m] 后缀启用百万 token 上下文，默认为裸名",
            "1M appends the [1m] suffix for million-token context; Default uses bare ids"),
          group: "Claude Code", icon: "expand-width-line", control: context))
      let choices = models.filter(\.anthropic)
      items += [
        tier("Sonnet", localized("新会话开局默认模型", "Default model for new sessions"), \.sonnet, choices),
        tier(
          "Opus", localized("旗舰档，经 /model 手动切换", "Flagship tier, switched manually via /model"),
          \.opus, choices),
        tier(
          "Haiku", localized("后台小任务（标题生成等）", "Background tasks (title generation, etc.)"),
          \.haiku, choices),
      ]
    }
    list.update(items)
    if report.running { listen() } else { stop() }
    stage.update(models: models, report: report)
    if panel.activePage === self { panel.resizeForContent() }
  }
  private func tier(
    _ name: String, _ hint: String, _ path: WritableKeyPath<GatewayOptions, GatewayAlias?>,
    _ models: [GatewayModel]
  ) -> Item {
    let current: GatewayModel?
    if let stored = feature.options[keyPath: path] {
      let label = gatewayModelLabel(model: stored.model)
      current = models.first { $0.alias.providerId == stored.providerId && $0.label == label }
    } else {
      current = models.first
    }
    let label =
      current?.alias.model
      ?? (models.isEmpty
        ? localized("无 Anthropic 可路由模型", "No Anthropic-routable models")
        : localized("请选择", "Select"))
    let button = Button.menuTrigger(label)
    button.click = { [weak self, weak button] in
      guard let self else { return }
      if models.isEmpty {
        panel.menu(
          [Choice(label) { [weak self] in self?.feature.change { $0[keyPath: path] = nil } }],
          from: button)
        return
      }
      panel.menu(
        models, from: button, selected: current, group: \.provider, label: { $0.alias.model },
        choose: { [weak self] item in
          self?.feature.change { $0[keyPath: path] = item.alias }
        })
    }
    return Item(
      localized(name + " 档", name + " tier"), hint, group: "Claude Code", icon: "cpu-line",
      control: button)
  }

  // 页面离开时唤醒等待者，不轮询。下次进入从最近活动快照重建。
  private func listen() {
    guard watch == nil else { return }
    let ticket = Ticket()
    watch = Task { [weak stage, service = feature.service] in
      await withTaskCancellationHandler {
        var previous: UInt64?
        while !Task.isCancelled {
          let events = await service.changes(since: previous, ticket: ticket)
          guard !Task.isCancelled, let stage, previous == nil || !events.isEmpty else { return }
          stage.activity(events, previous: previous)
          previous = events.first?.seq ?? 0
        }
      } onCancel: {
        ticket.cancel()
      }
    }
  }
  func input(_ query: String) {
    if !active {
      active = true
      refresh(reloadModels: true)
    }
    if feature.conflict != nil { Task { [weak self] in self?.showConflict() } }
  }
  func showConflict() {
    guard active, panel.activePage === self, let conflict = feature.conflict else { return }
    panel.resolve(conflict)
  }
  func key(_ event: NSEvent) -> Bool {
    if list.superview == nil && event.isReturn { return panel.open("ai-providers") }
    return list.key(event)
  }
  func deactivate() {
    active = false
    stop()
  }
  private func stop() {
    watch?.cancel()
    watch = nil
    stage.stop()
  }
}
