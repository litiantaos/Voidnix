import AppKit
import Bindings
import Launcher

extension Feature {
  func schedule(immediate: Bool = true) {
    scheduled?.cancel()
    scheduled = nil
    guard live, !finished, document.value.autoUpdateEnabled,
      document.value.subscriptions.contains(where: { !$0.url.isEmpty })
    else { return }
    scheduled = Task { [weak self] in
      if immediate { await self?.refreshDue() }
      while !Task.isCancelled {
        do { try await Task.sleep(for: .seconds(3600)) } catch { return }
        await self?.refreshDue()
      }
    }
  }
  private func refreshDue() async {
    let age = Double(max(1, document.value.autoUpdateIntervalHours)) * 3600
    for item in document.value.subscriptions where !item.url.isEmpty {
      guard !Task.isCancelled else { return }
      if let date = Subscription.from(item.updatedAt), Date().timeIntervalSince(date) < age {
        continue
      }
      await update(item, automatic: true)
    }
  }
  func update(_ item: Subscription, automatic: Bool = false, activate: Bool = false) async {
    guard !finished, !switching, !item.url.isEmpty, automatic || manual == nil,
      document.value.subscriptions.contains(where: { $0.id == item.id && $0.url == item.url }),
      pending.insert(item.id).inserted
    else { return }
    if !automatic { manual = item.id }
    page?.render()
    defer {
      if !automatic { manual = nil }
      pending.remove(item.id)
      page?.render()
    }
    do {
      let result = try await service.updateSubscription(id: item.id, url: item.url)
      guard !finished,
        let i = document.value.subscriptions.firstIndex(where: {
          $0.id == item.id && $0.url == item.url
        })
      else { return }
      let formatter = ISO8601DateFormatter()
      formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
      var changed = document.value.subscriptions[i]
      changed.updatedAt = formatter.string(from: Date())
      changed.expiresAt =
        result.expire.map { formatter.string(from: Date(timeIntervalSince1970: TimeInterval($0))) }
        ?? ""
      changed.proxyCount = Int(result.count)
      changed.lastError = nil
      document.value.subscriptions[i] = changed
      if !automatic {
        let suffix =
          result.skipped > 0
          ? localized("，已跳过 \(result.skipped) 个不支持的节点", ", skipped \(result.skipped) unsupported")
          : ""
        panel?.message(
          localized("已更新 \(result.count) 个节点", "Updated \(result.count) nodes") + suffix)
      }
      if activate && changed.proxyCount > 0 {
        choose(changed)
      } else if document.value.activeSubscriptionId == changed.id {
        page?.restart()
        refreshMenu()
      }
    } catch {
      guard !finished,
        let i = document.value.subscriptions.firstIndex(where: {
          $0.id == item.id && $0.url == item.url
        })
      else { return }
      if automatic {
        document.value.subscriptions[i].lastError = error.localizedDescription
      } else {
        report(error)
      }
    }
  }
  func edit(_ item: Subscription?) {
    guard let panel, !switching else { return }
    let source = item ?? Subscription()
    let title =
      item == nil ? localized("添加订阅", "Add Subscription") : localized("编辑订阅", "Edit Subscription")
    let delete: (() -> Void)? =
      document.value.subscriptions.count > 1
      ? item.map { item in { [weak self] in self?.confirmRemove(item) } } : nil
    panel.form(
      title,
      fields: [
        Field(
          localized("订阅名称", "Subscription Name"), source.name,
          placeholder: localized("默认为订阅链接域名", "Defaults to subscription URL domain"),
          suggest: { values in
            guard
              let host = URL(string: values[1].trimmingCharacters(in: .whitespacesAndNewlines))?
                .host
            else { return nil }
            let parts = host.split(separator: ".")
            return parts.isEmpty ? nil : String(parts[max(0, parts.count - 2)])
          }),
        Field(
          localized("订阅链接", "Subscription URL"), source.url,
          placeholder: localized("订阅 URL 或 Clash YAML URL", "Subscription URL or Clash YAML URL")),
      ], delete: delete,
      submit: { [weak self] values in
        guard let self else { return nil }
        if pending.contains(source.id) || switching {
          return localized("正在更新订阅", "Updating subscription")
        }
        let creating = item == nil
        var result = self.document.value.subscriptions.first { $0.id == source.id } ?? source
        result.url = values[1].trimmingCharacters(in: .whitespacesAndNewlines)
        result.name = values[0].trimmingCharacters(in: .whitespacesAndNewlines)
        if creating {
          self.document.value.subscriptions.append(result)
        } else if let i = self.document.value.subscriptions.firstIndex(where: { $0.id == result.id }
        ) {
          self.document.value.subscriptions[i] = result
        } else {
          return nil
        }
        page?.render()
        schedule(immediate: false)
        if !result.url.isEmpty {
          Task { [weak self] in await self?.update(result, activate: creating) }
        }
        return nil
      })
  }
  func choose(_ source: Subscription) {
    guard source.proxyCount > 0 else {
      edit(source)
      return
    }
    guard document.value.activeSubscriptionId != source.id else { return }
    activate(source.id)
  }
  private func confirmRemove(_ item: Subscription) {
    panel?.dialog(
      localized("删除订阅", "Delete Subscription"),
      localized("确定删除「\(item.title)」？", "Delete “\(item.title)”?"),
      confirmTitle: localized("删除", "Delete")
    ) { [weak self] _ in
      guard let self, !self.pending.contains(item.id) else { return }
      let options = self.document.value
      guard let next = options.subscriptions.first(where: { $0.id != item.id }) else { return }
      self.activate(
        options.activeSubscriptionId == item.id ? next.id : options.activeSubscriptionId,
        removing: item.id)
    }
  }
  private func activate(_ id: String, removing old: String? = nil) {
    guard !finishing, !finished, document.value.subscriptions.contains(where: { $0.id == id })
    else { return }
    switching = true
    Task { [self] in
      defer { switching = false }
      do {
        try await service.chooseSubscription(id: id, remove: old)
        if let old { document.value.subscriptions.removeAll { $0.id == old } }
        document.value.activeSubscriptionId = id
        if !finished {
          page?.restart()
          refreshMenu()
          if old != nil { schedule(immediate: false) }
        }
        try await document.commit()
      } catch { report(error) }
    }
  }
  func refreshMenu() {
    menuRevision &+= 1
    guard state.enabled, document.value.menubarVisible, !finished else {
      menuGroup = nil
      panel?.menuChanged?()
      return
    }
    Task { [weak self, service, menuRevision] in
      let group = try? await service.groups().first
      guard let self, self.menuRevision == menuRevision, !self.finished else { return }
      self.menuGroup = group
      self.panel?.menuChanged?()
    }
  }
  func menu() -> [NSMenuItem] {
    let options = document.value
    guard options.menubarVisible else { return [] }
    let open: () -> Void = { [weak self] in self?.panel?.present("proxy") }
    var items: [NSMenuItem] = [MenuAction(localized("打开扩展", "Open Extension"), perform: open)]
    if let latest, latest.hasUpdate {
      items.append(
        MenuAction(
          localized("更新内核（\(latest.latest)）", "Update Core (\(latest.latest))"), perform: open))
    }
    let label = state.enabled ? localized("已连接", "Connected") : localized("开启代理", "Enable Proxy")
    items.append(
      MenuAction(
        label, checked: state.enabled,
        perform: { [weak self] in
          guard let self else { return }
          if self.state.enabled
            || (self.document.value.tunConfirmed && self.core?.downloaded == true)
          {
            self.toggle()
          } else {
            open()
          }
        }))
    func submenu(_ label: String) -> NSMenu {
      let item = NSMenuItem(title: label, action: nil, keyEquivalent: "")
      let choices = NSMenu()
      item.submenu = choices
      items.append(item)
      return choices
    }
    let subs = options.subscriptions.filter { $0.proxyCount > 0 }
    if subs.count > 1 {
      let active = options.activeSubscriptionId
      let label =
        subs.first(where: { $0.id == active }).map {
          localized("订阅：\($0.title)", "Subscription: \($0.title)")
        } ?? localized("订阅", "Subscriptions")
      let choices = submenu(label)
      for sub in subs {
        choices.addItem(
          MenuAction(
            sub.title, checked: sub.id == active,
            perform: { [weak self, id = sub.id] in
              guard let self,
                let current = self.document.value.subscriptions.first(where: { $0.id == id }),
                current.proxyCount > 0
              else { return }
              self.choose(current)
            }))
      }
    }
    if state.enabled, let group = menuGroup, !group.nodes.isEmpty {
      let label =
        group.selected.isEmpty
        ? localized("节点", "Nodes") : localized("节点：\(group.selected)", "Node: \(group.selected)")
      let choices = submenu(label)
      for node in group.nodes {
        choices.addItem(
          MenuAction(
            node.name, checked: node.name == group.selected,
            perform: {
              [weak self, menuRevision, name = group.name, target = node.name] in
              guard let self, self.menuRevision == menuRevision, self.state.enabled else { return }
              self.select(name, target)
            }))
      }
    }
    return items
  }
  func select(_ group: String, _ name: String) {
    Task { [weak self, service] in
      do {
        try await service.select(group: group, name: name)
        self?.refreshMenu()
        self?.page?.selected(name, within: group)
      } catch {
        self?.report(error)
        self?.page?.loadGroups()
      }
    }
  }
}
