import AppKit
import Bindings
import Launcher

extension ProxyPage {
  func mainRows() -> [Item] {
    let proxy = localized("代理", "Proxy")
    let mode = localized("规则模式", "Rule Mode")
    let enable = localized("开启代理", "Enable Proxy")
    let nodes = localized("节点", "Nodes")
    let subs = localized("订阅", "Subscriptions")
    let groupTitle = localized("节点分组", "Node Group")
    var items = [Item]()
    if match(enable) {
      items.append(coreRow(enable, group: proxy))
    }
    if match(mode) {
      items.append(
        Item(
          mode,
          localized(
            "规则按分流策略，全局代理所有流量", "Rule splits traffic by policies; Global proxies all traffic"),
          id: "mode", group: proxy,
          control: Button.select(
            panel, options.mode,
            [("rule", localized("规则", "Rule")), ("global", localized("全局", "Global"))]
          ) { [weak feature] value in feature?.mode(value) }))
    }
    if let source = options.active, match(source.title) || match(source.url) || match(subs) {
      items.append(
        Item(
          source.title, id: "subscriptions", group: subs,
          control: Button.action(localized("管理", "Manage")) { [weak self] in
            self?.panel.replaceQuery("")
            self?.panel.showScreen("subscriptions")
          }, metadata: source.information(list: false), hint: source.lastError))
    }
    guard let group else { return items }
    let picker = groups.count > 1 && match(groupTitle)
    if picker {
      items.append(
        Item(
          groupTitle, localized("当前显示的节点分组", "The node group currently shown"), id: "groups",
          group: nodes,
          control: Button.select(panel, group.name, groups.map { ($0.name, $0.name) }) {
            [weak self] name in
            self?.cancelTest()
            self?.groupName = name
            self?.delays.removeAll()
            self?.render()
          }, heading: nodeHeading(nodes)))
    }
    var first = !picker
    for node in group.nodes where match(node.name) {
      var info = ""
      if let d = details[node.name] {
        info = [
          d.protocol, d.network, d.plugin, d.tls == true ? "TLS" : nil, d.udp == true ? "UDP" : nil,
        ].compactMap { $0 }.joined(separator: " · ").uppercased()
      }
      let delay = delays[node.name] ?? Int(node.delay)
      let value = delay > 0 ? "\(delay)ms" : delay < 0 ? localized("超时", "Timeout") : "\u{00A0}"
      let name = group.name
      let selected = node.name == group.selected
      items.append(
        Item(
          node.name, info, id: "node." + node.name, group: nodes,
          heading: first ? nodeHeading(nodes) : nil,
          color: selected ? Style.accent : Style.primary, trailing: value,
          trailingColor: delay < 0 ? Style.danger : Style.success
        ) {
          [weak feature] in if !selected { feature?.select(name, node.name) }
        })
      first = false
    }
    return items
  }
  private func nodeHeading(_ name: String) -> NSView {
    let view = Canvas(frame: NSRect(x: 0, y: 0, width: Style.rowWidth, height: Style.controlHeight))
    view.place(NSTextField.caption(name, size: 12, color: Style.muted), 0, 6, 350, 17)
    let locate = Button("focus-3-line", hint: localized("定位到选中节点", "Locate Selected")) {
      [weak self] in
      if let self, let selected = self.group?.selected {
        self.list.reveal("node." + selected, centered: true)
      }
    }
    locate.enabled = group?.nodes.contains { $0.name == group?.selected && match($0.name) } == true
    view.place(locate, 668, 0, 28, 28)
    let measure = Button(
      testing ? "loader-4-line" : "flashlight-line", hint: localized("全部测速", "Test All")
    ) {
      [weak self] in self?.test()
    }
    measure.enabled = !testing && group?.nodes.contains { match($0.name) } == true
    view.place(measure, 704, 0, 28, 28)
    return view
  }
  private func coreRow(_ title: String, group: String) -> Item {
    let state = feature.state
    let pending = feature.operation
    let downloading =
      pending == .download || pending == .update || feature.core?.downloading == true
    var labels: [(String, NSColor)] = []
    var buttons: [Button] = []
    if let status = feature.core {
      if status.downloaded {
        labels.append(
          (
            localized("核心版本：mihomo \(status.version)", "Core: mihomo \(status.version)"),
            Style.muted
          ))
        if !feature.error.isEmpty {
          labels.append((feature.error, Style.danger))
        } else if let latest = feature.latest, latest.hasUpdate {
          labels.append(
            (
              localized(
                "有新核心 \(latest.latest)，点击下载更新",
                "New core \(latest.latest) available — click to download update"), Style.success
            ))
        }
      } else {
        labels.append(
          (
            downloading
              ? localized("正在下载核心…", "Downloading core…")
              : localized("使用前需先下载核心", "Download the core first"),
            Style.muted
          ))
      }
      if downloading {
        let progress: String
        if let total = state.total {
          progress =
            state.received >= total
            ? localized("解压中", "Extracting")
            : "\(Int(100 * Double(state.received) / Double(total)))%"
        } else {
          progress =
            state.received > 0 ? formatBytes(state.received) : localized("下载中", "Downloading")
        }
        let label = Button.action(progress) {}
        label.enabled = false
        buttons.append(label)
        buttons.append(
          Button("close-line", hint: localized("取消", "Cancel")) { [weak feature] in
            feature?.service.cancelDownload()
          })
      } else if status.downloaded {
        if pending == .enable || pending == .disable || pending == .reconnect {
          let label = state.enabled ? localized("已开启", "On") : localized("已关闭", "Off")
          let busy = Button.action(label, primary: state.enabled, icon: "loader-4-line") {}
          busy.enabled = false
          buttons.append(busy)
        } else {
          buttons.append(.toggle(state.enabled) { [weak feature] _ in feature?.toggle() })
        }
        if state.enabled && !feature.error.isEmpty {
          buttons.append(
            .action(localized("重连", "Reconnect")) { [weak feature] in feature?.perform(.reconnect) }
          )
        }
        if feature.latest?.hasUpdate == true {
          buttons.append(
            Button("download-line", hint: localized("下载更新", "Download Update")) {
              [weak feature] in feature?.perform(.update)
            })
        }
      } else {
        buttons.append(
          .action(localized("下载核心", "Download Core")) { [weak feature] in
            feature?.perform(.download)
          })
      }
    }
    return Item(
      title, id: "enable", group: group, control: buttons.isEmpty ? nil : Button.toolbar(buttons),
      metadata: labels, hint: feature.error
    ) { [weak feature] in feature?.toggle() }
  }
}
