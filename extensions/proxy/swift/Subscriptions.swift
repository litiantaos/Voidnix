import AppKit
import Bindings
import Launcher

extension ProxySubscriptionResult {
  fileprivate func updated(_ item: Subscription) -> Subscription {
    let formatter = ISO8601DateFormatter()
    formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
    var next = item
    next.updatedAt = formatter.string(from: Date())
    next.expiresAt =
      expire.map { formatter.string(from: Date(timeIntervalSince1970: TimeInterval($0))) } ?? ""
    next.proxyCount = Int(count)
    next.lastError = nil
    return next
  }

  @MainActor fileprivate var message: String {
    let suffix =
      skipped > 0
      ? localized("，已跳过 \(skipped) 个不支持的节点", ", skipped \(skipped) unsupported") : ""
    return localized("已更新 \(count) 个节点", "Updated \(count) nodes") + suffix
  }
}

@MainActor final class AddressEdit: ProxySubscriptionEdit {
  weak var feature: Feature?
  let original, proposed: Subscription
  private var committing = false

  init(_ feature: Feature, _ original: Subscription, _ proposed: Subscription) {
    self.feature = feature
    self.original = original
    self.proposed = proposed
  }
  // 下载可随时放弃。开始试载后仍等待提交或回退结束。
  func cancel() {
    if !committing, feature?.addressEdit === self { feature?.addressEdit = nil }
    feature = nil
  }
  func current() async -> Bool {
    guard let feature, !feature.finished, feature.addressEdit === self,
      feature.document.value.subscriptions.contains(where: {
        $0.id == original.id && $0.url == original.url
      })
    else { return false }
    committing = true
    return true
  }
  func save(result: ProxySubscriptionResult) async -> String? {
    do {
      try await commit(result)
      return nil
    } catch { return error.localizedDescription }
  }
  func commit(_ result: ProxySubscriptionResult?) async throws {
    guard await current(), let feature else { throw CocoaError(.userCancelled) }
    var next = result?.updated(proposed) ?? original
    next.name = proposed.name
    if original.url != proposed.url && result == nil {
      next = Subscription(id: original.id, name: proposed.name)
    }
    try await feature.document.commit { options in
      guard let index = options.subscriptions.firstIndex(where: { $0.id == next.id }) else {
        return
      }
      options.subscriptions[index] = next
    }
  }
}

extension Feature {
  package func saveSelection(id: String) async -> String? {
    guard let change = subscriptionChange, !finished,
      document.value.activeSubscriptionId == change.current, id != change.removing,
      document.value.subscriptions.contains(where: { $0.id == id })
    else { return CocoaError(.userCancelled).localizedDescription }
    do {
      try await document.commit { options in
        if let old = change.removing { options.subscriptions.removeAll { $0.id == old } }
        options.activeSubscriptionId = id
      }
      return nil
    } catch {
      return error.localizedDescription
    }
  }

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
      let changed = result.updated(document.value.subscriptions[i])
      document.value.subscriptions[i] = changed
      if !automatic { panel?.message(result.message) }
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
    var request: AddressEdit?
    let remove: (@MainActor () async -> String?)? =
      document.value.subscriptions.count > 1
      ? item.map { item in
        { @MainActor [weak self] in
          self?.panel?.closeOverlay()
          self?.confirmRemove(item)
          return nil
        }
      } : nil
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
      ], remove: remove, onCancel: { request?.cancel() },
      submit: { [weak self] values in
        guard let self, !finished else { return nil }
        if pending.contains(source.id) || switching {
          return localized("正在更新订阅", "Updating subscription")
        }
        var next = source
        next.url = values[1].trimmingCharacters(in: .whitespacesAndNewlines)
        next.name = values[0].trimmingCharacters(in: .whitespacesAndNewlines)
        if item == nil {
          document.value.subscriptions.append(next)
          page?.render()
          schedule(immediate: false)
          if !next.url.isEmpty {
            Task { [weak self] in await self?.update(next, activate: true) }
          }
          return nil
        }
        guard let saved = document.value.subscriptions.first(where: { $0.id == source.id }),
          saved.url == source.url
        else { return localized("订阅已更改，请重新打开", "Subscription changed. Reopen it to edit.") }
        let changed = next.url != saved.url
        if changed && next.url.isEmpty && saved.proxyCount > 0 {
          return localized("已有节点的订阅不能清空链接", "A subscription with nodes needs a URL.")
        }
        if !changed && next.name == saved.name { return nil }
        let edit = AddressEdit(self, saved, next)
        request = edit
        addressEdit = edit
        defer { if self.addressEdit === edit { self.addressEdit = nil } }
        do {
          if changed && !next.url.isEmpty {
            let result = try await service.editSubscription(id: next.id, url: next.url, edit: edit)
            if !finished && edit.feature != nil { self.panel?.message(result.message) }
          } else {
            try await edit.commit(nil)
          }
          guard !finished else { return nil }
          if changed { schedule(immediate: false) }
          if changed && document.value.activeSubscriptionId == next.id {
            page?.restart()
          } else {
            page?.render()
          }
          refreshMenu()
          return nil
        } catch { return error.localizedDescription }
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
      guard let self, !pending.contains(item.id) else { return }
      activate(document.value.activeSubscriptionId, removing: item.id)
    }
  }
  private func activate(_ id: String, removing old: String? = nil) {
    let options = document.value
    guard !finishing, !finished, options.subscriptions.contains(where: { $0.id == id })
    else { return }
    subscriptionChange = (options.activeSubscriptionId, old)
    Task { [self] in
      defer { subscriptionChange = nil }
      do {
        var warning: String?
        if let old {
          let remaining = options.subscriptions.filter { $0.id != old }
          guard !remaining.isEmpty, remaining.count == options.subscriptions.count - 1 else {
            return
          }
          let candidates = remaining.filter { $0.proxyCount > 0 }.map(\.id)
          warning = try await service.removeSubscription(
            id: old, active: id, candidates: candidates,
            draft: candidates.isEmpty ? remaining.first?.id : nil, selection: self)
        } else {
          try await service.chooseSubscription(id: id, selection: self)
        }
        guard !finished else { return }
        if old == nil || old == id {
          page?.restart()
        } else {
          page?.render()
        }
        refreshMenu()
        if old != nil { schedule(immediate: false) }
        if let warning {
          panel?.message(
            localized("订阅已删除，清理缓存失败", "Subscription deleted, but cache cleanup failed")
              + " · " + warning, error: true, seconds: 4)
        }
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
