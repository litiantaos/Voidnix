import AppKit
import Bindings
import Launcher

@MainActor final class BrewPage: Page {
  private unowned let panel: Panel
  private let feature: Feature
  private let container = Canvas(frame: NSRect(origin: .zero, size: Style.size))
  let list = SettingsView()
  var body: NSView { container }
  private var state: NSView?
  private var query = ""
  private var request: Task<Void, Never>?
  private var previousSelection: String?
  private var error: String?
  private(set) var detail = false
  private(set) var info: BrewInfo?
  private(set) var loading = false
  private var bars = [String: (name: String, bar: ProgressGroup)]()
  private weak var update: Button?

  init(_ panel: Panel, _ feature: Feature) {
    self.panel = panel
    self.feature = feature
    container.cover(list)
  }
  func configure(_ screen: String?) {
    if screen != nil { previousSelection = list.selection }
    detail = screen != nil
    info = nil
    query = ""
    list.contentView.scroll(to: .zero)
    load()
    if !detail, let previousSelection { list.reveal(previousSelection) }
  }
  func input(_ query: String) {
    if feature.page == nil {
      feature.page = self
      load()
    }
    let next = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard self.query != next else { return }
    self.query = next
    list.contentView.scroll(to: .zero)
    render()
  }
  func key(_ event: NSEvent) -> Bool { !list.isHidden && list.key(event) }
  func deactivate() {
    request?.cancel()
    request = nil
    info = nil
    bars.removeAll()
    list.update([])
    feature.leave()
  }
  func load() {
    request?.cancel()
    error = nil
    loading = feature.finishing || (detail ? info == nil : feature.catalog == nil)
    render()
    guard !feature.finishing else { return }
    loading = true
    request = Task { [weak self] in
      guard !Task.isCancelled, let feature = self?.feature else { return }
      do {
        if self?.detail == true {
          guard let target = feature.target else {
            self?.failed(localized("缺少包信息", "Missing package info"))
            return
          }
          let next = try await feature.client().info(name: target.name)
          guard !Task.isCancelled else { return }
          self?.info = next
        } else {
          let next = try await feature.client().catalog()
          guard !Task.isCancelled, !feature.finishing, self != nil else { return }
          feature.loaded(next)
        }
        self?.loading = false
        self?.render()
      } catch {
        if !Task.isCancelled { self?.failed(error.localizedDescription) }
      }
    }
  }
  private func failed(_ reason: String) {
    error = reason
    loading = false
    render()
  }
  private func show(_ view: NSView?) {
    state?.removeFromSuperview()
    state = view
    list.isHidden = view != nil
    if let view { container.cover(view) }
  }
  func render() {
    if let error {
      show(setupState(error, icon: "error-warning-line", color: Style.danger))
      return
    }
    if detail ? info == nil : feature.catalog == nil {
      show(setupState("", icon: "loader-4-line"))
      return
    }
    let items = detail ? details() : overview()
    list.update(items)
    if items.isEmpty {
      let empty = detail ? localized("无匹配", "No match") : localized("无匹配包", "No matching packages")
      show(setupState(empty, icon: "search-eye-line"))
    } else {
      show(nil)
    }
  }

  /// 数字变化只更新对应进度条与按钮，分组或行尾控件有变化才重建列表。
  func changed(_ previous: BrewProgress?) {
    guard !detail, let frame = feature.progress else { return }
    let old = previous?.items ?? [:]
    guard old.count == frame.items.count,
      old.allSatisfy({ frame.items[$0.key]?.done == $0.value.done })
    else {
      render()
      return
    }
    for (name, bar) in bars.values {
      let fraction = frame.items[name]?.percent.map { $0 / 100 }
      if fraction != bar.fraction { bar.fraction = fraction }
    }
    if let update {
      let label = feature.label
      if update.label != label {
        update.label = label
        let width = Button.fittedWidth(label, icon: !update.symbol.isEmpty, primary: update.primary)
        let right = update.frame.maxX
        update.frame = NSRect(
          x: right - width, y: update.frame.minY, width: width, height: update.frame.height)
      }
    }
  }
  private func open(_ item: PackageSummary) {
    feature.target = item
    if detail {
      info = nil
      panel.replaceQuery("")
      load()
    } else {
      panel.showScreen("detail")
    }
  }
  private func overview() -> [Item] {
    guard let catalog = feature.catalog else { return [] }
    var outdated = [Item]()
    var installed = [Item]()
    let status = catalog.status
    let frames = feature.progress?.items ?? [:]
    var formulas = 0
    var current = [String: (name: String, bar: ProgressGroup)]()
    for pkg in status.packages {
      if pkg.kind == "formula" { formulas += 1 }
      guard query.isEmpty || pkg.name.localizedCaseInsensitiveContains(query) else { continue }
      let row = frames[pkg.name]
      let old = !pkg.newVersion.isEmpty && row?.done != true
      let release = !old && !pkg.newVersion.isEmpty ? pkg.newVersion : pkg.version
      let target = PackageSummary(name: pkg.name, version: release, desc: pkg.desc)
      let key = pkg.kind + ":" + pkg.name
      if let row, !row.done {
        let bar = bars[key]?.bar ?? ProgressGroup(compact: true)
        bar.fraction = row.percent.map { $0 / 100 }
        current[key] = (pkg.name, bar)
      }
      let meta = old ? release + " -> " + pkg.newVersion : release
      let title = old ? localized("可更新", "Updates") : (pkg.kind == "formula" ? "Formulae" : "Casks")
      let item = Item(
        pkg.name, pkg.desc, id: key, group: title, control: current[key]?.bar,
        metadata: meta.isEmpty ? [] : [(meta, old ? Style.warning : Style.muted)]
      ) { [weak self] in self?.open(target) }
      if old { outdated.append(item) } else { installed.append(item) }
    }
    bars = current
    guard query.isEmpty else { return outdated + installed }
    var fields = [(String, NSColor)]()
    if !status.version.isEmpty { fields.append(("v" + status.version, Style.muted)) }
    fields.append(("\(formulas) formula", Style.secondary))
    fields.append(("\(status.packages.count-formulas) cask", Style.secondary))
    if !outdated.isEmpty {
      fields.append(
        (localized("\(outdated.count) 项可更新", "\(outdated.count) updates available"), Style.warning))
    }
    var button: Button?
    if status.hasUpdate || feature.operation == .refresh {
      let busy = feature.finishing
      let b = Button.action(feature.label, icon: busy ? "loader-4-line" : "arrow-up-circle-line") {
        [weak feature] in feature?.start(.update)
      }
      b.frame.size.width += 2
      b.enabled = !busy
      button = b
    }
    update = button
    let header = Item("Homebrew", id: "status", icon: "cup-fill", control: button, metadata: fields)
    return [header] + outdated + catalog.services.map(service) + installed
  }

  private func service(_ service: BrewService) -> Item {
    let name = service.name
    let active = service.status == "started"
    let label =
      switch service.status {
      case "started": localized("运行中", "Running")
      case "stopped": localized("已停止", "Stopped")
      case "error": localized("错误", "Error")
      default: service.status
      }
    let toggle = Button(
      active ? "stop-circle-line" : "play-circle-line",
      hint: active ? localized("停止", "Stop") : localized("启动", "Start")
    ) {
      [weak feature] in feature?.start(active ? .stop : .start, name)
    }
    let restart = Button("restart-line", hint: localized("重启", "Restart")) { [weak feature] in
      feature?.start(.restart, name)
    }
    toggle.enabled = !feature.finishing
    restart.enabled = !feature.finishing
    return Item(
      name, id: "svc:" + name, group: localized("服务", "Services"),
      control: .toolbar([toggle, restart], gap: 4), color: active ? Style.accent : Style.primary,
      metadata: [(label, active ? Style.success : Style.muted)]
    ) { [weak self] in
      let pkg = self?.feature.catalog?.status.packages.first { $0.name == name }
      self?.open(PackageSummary(name: name, version: pkg?.version ?? "", desc: pkg?.desc ?? ""))
    }
  }

  private func details() -> [Item] {
    guard let info, var target = feature.target else { return [] }
    if target.desc.isEmpty { target.desc = info.desc }
    var items = [Item]()
    func add(_ pkg: PackageSummary, _ group: String, _ id: String) {
      guard
        query.isEmpty
          || [pkg.name, group, pkg.desc].contains(where: {
            $0.localizedCaseInsensitiveContains(query)
          })
      else { return }
      let header = group.isEmpty
      var remove: Button?
      if header {
        let b = Button.action(localized("卸载", "Uninstall"), danger: true, icon: "uninstall-line") {
          [weak self] in self?.confirm()
        }
        b.frame.size.width += 2
        b.enabled = !feature.finishing
        remove = b
      }
      items.append(
        Item(
          pkg.name, pkg.desc, id: id, group: group, icon: header ? "box-3-line" : "",
          control: remove,
          metadata: pkg.version.isEmpty ? [] : [(pkg.version, Style.muted)]
        ) { [weak self] in
          if header { self?.confirm() } else { self?.open(pkg) }
        })
    }
    add(target, "", "self")
    for p in info.deps { add(p, localized("依赖", "Dependencies"), "dep:" + p.name) }
    for p in info.uses { add(p, localized("被依赖", "Dependents"), "use:" + p.name) }
    return items
  }

  private func confirm() {
    guard let name = feature.target?.name, let info, !feature.finishing else { return }
    var parts = [String]()
    if !info.uses.isEmpty {
      let count = info.uses.count
      let names = info.uses.map(\.name).joined(separator: localized("、", ", "))
      parts.append(
        localized("有 \(count) 个软件依赖它：\(names)", "\(count) packages depend on it: \(names)"))
    }
    if !info.deps.isEmpty {
      parts.append(localized("孤立的依赖将自动清理", "Orphaned dependencies will be cleaned up"))
    }
    parts.append(localized("确定要卸载此包吗？", "Are you sure you want to uninstall this package?"))
    panel.dialog(
      localized("卸载 \(name)？", "Uninstall \(name)?"), parts.joined(separator: localized("，", ". ")),
      confirmTitle: localized("确定", "Confirm")
    ) { [weak feature] _ in
      feature?.start(.uninstall, name)
    }
  }
}
