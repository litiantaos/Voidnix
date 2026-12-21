import AppKit
import Launcher

extension Workspace {
  func makeMenu(preview: @escaping () -> [NSMenuItem] = { [] }) -> StatusMenu {
    let status = StatusMenu { [weak self] alternate in
      guard let self else { return [] }
      let offer = settings.updates.availableVersion
      let title =
        offer.map { localized("更新到版本 \($0)", "Update to \($0)") }
        ?? localized("检查更新", "Check for Updates")
      var items: [NSMenuItem] = [
        MenuAction(
          localized("打开 Voidnix", "Open Voidnix"),
          perform: { [weak panel = self.panel] in
            panel?.present(panel?.currentTool)
          }),
        MenuAction(
          title,
          perform: { [weak self] in
            guard let self else { return }
            panel.present(panel.currentTool)
            settings.updates.show(panel)
          }),
      ]
      for section in menuSections {
        let rows = section.build()
        guard !rows.isEmpty else { continue }
        let header = NSMenuItem(title: section.title, action: nil, keyEquivalent: "")
        header.isEnabled = false
        items += [.separator(), header]
        items += rows
      }
      if !settings.system.production && alternate {
        let actions = preview()
        if !actions.isEmpty { items += [.separator()] + actions }
      }
      items += [
        .separator(),
        MenuAction(
          localized("退出", "Quit"),
          perform: { [weak settings = self.settings] in settings?.system.quit() }),
      ]
      return items
    }
    panel.menuChanged = { [weak status] in status?.refresh() }
    return status
  }
}
