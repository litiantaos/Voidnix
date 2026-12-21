import AppKit
import Bindings
import Launcher

@MainActor final class ProxyPage: Page {
  unowned let panel: Panel
  let feature: Feature
  let root = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  let list = SettingsView()
  let diagnostics = Diagnostics()
  let traffic = Traffic()
  private var empty: NSView?
  var screen: String?
  var query = ""
  var active = false
  var groups = [ProxyGroup]()
  var details = [String: NodeDetail]()
  var groupName = ""
  var delays = [String: Int]()
  var group: ProxyGroup? { groups.first { $0.name == groupName } ?? groups.first }
  private var tasks = [Task<Void, Never>]()
  private var feeds = [ProxyFeed]()
  private var load: Task<Void, Never>?
  private var delayJob: Task<Void, Never>?
  private var delayFeed: ProxyFeed?
  private var redraw: Task<Void, Never>?
  var options: Options { feature.document.value }
  var body: NSView { root }
  var preferredHeight: CGFloat { list.preferredHeight }
  var summary: String {
    switch screen {
    case "connections", "logs", "rules": return diagnostics.summary
    case "subscriptions":
      let count = localized(
        "\(options.subscriptions.count) 个订阅", "\(options.subscriptions.count) subscriptions")
      return [count, options.active?.name ?? ""].filter { !$0.isEmpty }.joined(separator: " · ")
    case nil:
      guard let sub = options.active, !sub.name.isEmpty || !sub.url.isEmpty else { return "" }
      let status = feature.state.enabled ? localized("已开启", "On") : localized("已关闭", "Off")
      return feature.core == nil ? sub.title : sub.title + " · " + status
    default: return ""
    }
  }
  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    feature.page = self
    root.addSubview(list)
    root.addSubview(diagnostics)
    diagnostics.frame = root.bounds
    diagnostics.autoresizingMask = [.width, .height]
    feature.inspect()
    start()
  }
  var accessory: NSView {
    var buttons = [Button]()
    for (id, name) in [
      ("connections", localized("连接", "Connections")), ("rules", localized("规则", "Rules")),
      ("logs", localized("日志", "Logs")),
    ] {
      buttons.append(.action(name, primary: screen == id) { [weak self] in self?.toggle(id) })
    }
    buttons.append(
      Button(
        screen == "config" ? "settings-3-fill" : "settings-3-line",
        hint: localized("代理设置", "Proxy Settings")
      ) { [weak self] in self?.toggle("config") })
    return Button.toolbar(buttons)
  }
  func toggle(_ id: String) { panel.showScreen(screen == id ? nil : id) }
  func configure(_ screen: String?) {
    stop()
    self.screen = screen
    query = ""
    list.contentView.scroll(to: .zero)
    start()
  }
  func input(_ text: String) {
    if !active {
      feature.inspect()
      start()
    }
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    if value != query {
      query = value
      list.contentView.scroll(to: .zero)
      render()
    }
  }
  func key(_ event: NSEvent) -> Bool { list.isHidden ? diagnostics.key(event) : list.key(event) }
  func deactivate() {
    active = false
    stop()
    groups.removeAll()
    details.removeAll()
    delays.removeAll()
    diagnostics.reset(nil)
    empty?.removeFromSuperview()
    empty = nil
    list.setHeader(nil)
    list.update([])
    traffic.clear()
  }
  func restart() {
    guard active else { return }
    stop()
    start()
  }
  private func stop() {
    load?.cancel()
    for task in tasks { task.cancel() }
    tasks.removeAll()
    for feed in feeds { feed.cancel() }
    feeds.removeAll()
    cancelTest()
  }
  private func start() {
    active = true
    let stream = screen == "connections" || screen == "rules" || screen == "logs"
    diagnostics.isHidden = !stream
    list.isHidden = stream
    if stream { list.update([]) }
    diagnostics.reset(screen, loading: screen == "rules" && feature.state.running)
    list.actionHint = { [weak feature] id in id != "add" && id != feature?.manual }
    list.context = screen == "subscriptions" ? { [weak self] id in self?.context(id) } : nil
    if !feature.state.enabled { traffic.clear() }
    list.setHeader(screen == nil && feature.state.enabled ? traffic : nil)
    if screen == nil {
      groups.removeAll()
      delays.removeAll()
      details.removeAll()
      loadGroups()
    }
    render()
    guard feature.state.running else { return }
    switch screen {
    case "rules":
      tasks.append(
        Task { [weak self, service = feature.service] in
          let rules = (try? await service.rules()) ?? []
          if !Task.isCancelled { self?.diagnostics.rules(rules) }
        })
    case "connections": listen(.connections)
    case "logs": listen(.logs(level: "debug"))
    case nil: if feature.state.enabled { listen(.traffic) }
    default: break
    }
  }
  func loadGroups(measure: Bool = false) {
    guard screen == nil, active, feature.state.running else { return }
    load?.cancel()
    load = Task { [weak self, service = feature.service, id = options.activeSubscriptionId] in
      async let groups = service.groups()
      async let details = service.details(id: id)
      let entries: [ProxyGroup]
      do { entries = try await groups } catch {
        if !Task.isCancelled, self?.feature.state.enabled == true { self?.feature.report(error) }
        return
      }
      let meta = (try? await details) ?? [:]
      guard let self, !Task.isCancelled, self.options.activeSubscriptionId == id else { return }
      let current = self.group?.name
      self.groups = entries
      self.groupName = self.group?.name ?? ""
      self.details = meta
      if current != self.group?.name {
        self.cancelTest()
        self.delays.removeAll()
      }
      self.render()
      if measure { self.test() }
    }
  }
  func selected(_ node: String, within group: String) {
    guard active, screen == nil, let i = groups.firstIndex(where: { $0.name == group }) else {
      return
    }
    groups[i].selected = node
    render()
    loadGroups()
  }
  private func listen(_ kind: ProxyChannel) {
    guard let feed = try? feature.service.listen(channel: kind) else { return }
    feeds.append(feed)
    tasks.append(
      Task { [weak self] in
        while !Task.isCancelled, let value = await feed.next() {
          guard let self, !Task.isCancelled else { return }
          switch value {
          case .traffic(let up, let down): self.traffic.append(up: up, down: down)
          case .connections(let rows): self.diagnostics.connections(rows)
          case .log(let level, let text): self.diagnostics.log(level, text)
          default: break
          }
        }
      })
  }
  func cancelTest() {
    redraw?.cancel()
    redraw = nil
    delayJob?.cancel()
    delayJob = nil
    delayFeed?.cancel()
    delayFeed = nil
  }
  var testing: Bool { delayJob != nil }
  func test() {
    guard !testing, let group, !group.nodes.isEmpty,
      let feed = try? feature.service.listen(channel: .delay(group: group.name))
    else { return }
    delayFeed = feed
    delayJob = Task { [weak self, key = group.name] in
      var updated = false
      while !Task.isCancelled, let event = await feed.next() {
        guard let self, !Task.isCancelled, self.group?.name == key else { return }
        if case .delay(let name, let ms) = event {
          updated = true
          self.delays[name] = ms == 0 ? -1 : Int(ms)
          self.scheduleRedraw()
        }
      }
      guard let self, !Task.isCancelled, self.group?.name == key else { return }
      if !updated {
        for node in self.group?.nodes ?? [] { self.delays[node.name] = -1 }
      }
      self.redraw?.cancel()
      self.redraw = nil
      self.delayFeed = nil
      self.delayJob = nil
      self.render()
    }
    render()
  }
  private func scheduleRedraw() {
    guard redraw == nil else { return }
    redraw = Task { [weak self] in
      try? await Task.sleep(for: .milliseconds(50))
      if !Task.isCancelled {
        self?.redraw = nil
        self?.render()
      }
    }
  }
  func render() {
    guard active else { return }
    empty?.isHidden = true
    if list.isHidden {
      diagnostics.filter(query)
      return
    }
    switch screen {
    case "config":
      list.update(settings())
      list.filter(query)
      if panel.activePage === self { panel.resizeForContent() }
    case "subscriptions":
      list.filter("")
      let rows = subscriptions()
      list.update(rows)
      if rows.isEmpty {
        if empty == nil {
          let placeholder = setupState(
            localized("无结果", "No results"), icon: "rss-line",
            offset: (Style.chrome + Style.inset) / 2)
          root.cover(placeholder)
          empty = placeholder
        }
        empty?.isHidden = false
      }
    default:
      list.filter("")
      list.update(mainRows())
    }
  }
  func match(_ label: String) -> Bool {
    query.isEmpty || label.localizedCaseInsensitiveContains(query)
  }
}
