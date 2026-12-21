import AppKit
import Bindings
import Launcher

extension ProxyPage {
  func settings() -> [Item] {
    let subs = localized("订阅", "Subscriptions")
    let system = localized("系统", "System")
    let intervals = [1, 6, 12, 24, 72].map { ($0, localized("\($0) 小时", "\($0) h")) }
    var items = [
      Item(
        localized("在菜单栏中显示", "Show in menu bar"), group: localized("通用", "General"),
        control: Button.toggle(options.menubarVisible) { [weak self] value in
          self?.feature.document.value.menubarVisible = value
          self?.feature.refreshMenu()
          self?.render()
        }),
      Item(
        localized("自动更新订阅", "Auto-update Subscriptions"),
        localized("到了间隔自动在后台更新订阅", "Updates subscriptions in the background when due"), group: subs,
        control: Button.toggle(options.autoUpdateEnabled) { [weak self] value in
          self?.feature.document.value.autoUpdateEnabled = value
          self?.feature.schedule()
          self?.render()
        }),
      Item(
        localized("更新间隔", "Update Interval"), group: subs,
        control: Button.select(panel, options.autoUpdateIntervalHours, intervals) {
          [weak self] interval in
          self?.feature.document.value.autoUpdateIntervalHours = interval
          self?.feature.schedule()
          self?.render()
        }),
    ]
    guard let status = feature.core, !status.downloading, feature.operation != .download,
      feature.operation != .update
    else { return items }
    if status.daemonInstalled {
      items.append(
        Item(
          localized("重启核心", "Restart core"),
          localized(
            "结束 mihomo 进程并立即拉起（需管理员密码），代理开启时自动恢复",
            "Kill and relaunch the mihomo process (admin password required); an enabled proxy is restored automatically"
          ),
          group: system,
          control: Button.action(localized("重启", "Restart")) { [weak feature] in
            feature?.perform(.restart)
          }))
      items.append(
        Item(
          localized("停止核心", "Stop core"),
          localized(
            "停止 mihomo 并移除开机自启，下次开启代理时重新安装（需管理员密码）",
            "Stop mihomo and remove the launch item; reinstalled next time you enable proxy (admin password required)"
          ), group: system,
          control: Button.action(localized("停止", "Stop"), danger: true) { [weak feature] in
            feature?.perform(.stop)
          }))
    }
    if status.daemonInstalled || status.downloaded {
      items.append(
        Item(
          localized("完全卸载", "Full Uninstall"),
          localized(
            "移除 root 常驻进程、LaunchDaemon 与核心文件（需管理员密码）",
            "Remove the root process, LaunchDaemon and core files (admin password required)"),
          group: system,
          control: Button.action(localized("卸载", "Uninstall"), danger: true) { [weak self] in
            self?.panel.dialog(
              localized("完全卸载代理核心", "Full Uninstall"),
              localized(
                """
                将停止代理并以管理员身份移除：

                - `/Library/LaunchDaemons` 下的 mihomo LaunchDaemon（root 常驻、开机自启）
                - `/Library/PrivilegedHelperTools` 内的核心副本与 `/Library/Logs` 内的运行日志
                - 数据目录内的 mihomo 核心与全部运行文件

                订阅与端口配置保留，重新下载核心即可恢复使用。
                """,
                """
                This stops the proxy and removes with administrator privileges:

                - The mihomo LaunchDaemon in `/Library/LaunchDaemons` (persistent root process, starts at login)
                - The core in `/Library/PrivilegedHelperTools` and its log in `/Library/Logs`
                - The mihomo core and all runtime files in the data directory

                Subscriptions and port settings are kept. Download the core again to reuse.
                """), size: .large, markdown: true, confirmTitle: localized("卸载", "Uninstall")
            ) { [weak self] _ in self?.feature.perform(.uninstall) }
          }))
    }
    return items
  }
  func subscriptions() -> [Item] {
    var rows = [Item]()
    let add = localized("添加订阅", "Add Subscription")
    if match(add) {
      rows.append(
        Item(add, id: "add", group: localized("通用", "General")) { [weak feature] in
          feature?.edit(nil)
        })
    }
    for source in options.subscriptions where match(source.name) || match(source.url) {
      var control: Button?
      if feature.manual == source.id {
        control = Button("loader-4-line", width: 14)
        control?.plain = true
        control?.color = Style.muted
      }
      rows.append(
        Item(
          source.title, id: source.id, group: localized("订阅", "Subscriptions"),
          control: control,
          color: source.id == options.activeSubscriptionId ? Style.accent : Style.primary,
          metadata: source.information(list: true), hint: source.lastError
        ) { [weak feature] in feature?.choose(source) })
    }
    return rows
  }
  func context(_ id: String) {
    guard let source = options.subscriptions.first(where: { $0.id == id }) else { return }
    let disabled = source.url.isEmpty || feature.manual != nil || feature.pending.contains(id)
    panel.menu(
      [
        Choice(localized("更新订阅", "Update Subscription"), "refresh-line", disabled: disabled) {
          [weak feature] in
          Task { await feature?.update(source) }
        },
        Choice(localized("编辑订阅", "Edit Subscription"), "pencil-line") { [weak feature] in
          feature?.edit(source)
        },
      ], selected: disabled ? 1 : 0)
  }
}
