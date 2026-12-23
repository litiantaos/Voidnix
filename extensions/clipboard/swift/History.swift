import AppKit
import Bindings
import Launcher

@MainActor package final class HistoryPage: Page {
  private unowned let panel: Panel
  private let service: ClipboardService
  package let body = NSView()
  private let scroll = NSScrollView(frame: NSRect(origin: .zero, size: Style.size))
  private lazy var list = HistoryList(scroll: scroll, db: service.db)
  private let star = Button("star-line", hint: localized("收藏", "Favorite"))
  private lazy var gear = panel.settingsButton()
  package private(set) lazy var accessory = makeAccessory()
  private let kinds = [
    ("all", localized("全部", "All")), ("text", localized("文本", "Text")),
    ("image", localized("图片", "Image")),
    ("file", localized("文件", "File")),
  ]
  private var favorites = false, type = 0, revision = 0
  private var settings: SettingsView?
  private var lastQuery = ""
  private var ticket: Ticket?
  private var busy = false
  package var loading: Bool { busy || list.loading }
  #if VERIFY
    package func focusedRow(in view: NSView) -> NSRect? {
      guard !list.isHiddenOrHasHiddenAncestor, let rect = list.focusedRect else { return nil }
      return list.convert(rect, to: view)
    }
    package var rowHeights: [CGFloat] { list.rowHeights }
  #endif
  package var count: Int { list.ids.count }
  package var selectedCount: Int { list.selected.count }
  private var restore: (id: Int64?, offset: NSPoint)?
  init(panel: Panel, service: ClipboardService, resume: Bool) {
    self.panel = panel
    self.service = service
    body.addSubview(list.scroll)
    if resume, let saved = service.bookmark {
      type = saved.type
      favorites = saved.favorites
      updateStar()
      restore = (saved.item, saved.offset)
    }
    list.failed = { [weak self] in self?.loadFailed() }
    list.click = { [weak self] menu in self?.choose(menu) }
    star.click = { [weak self] in
      guard let self else { return }
      favorites.toggle()
      updateStar()
      reload(reset: true)
    }
  }
  private func updateStar() {
    star.symbol = favorites ? "star-fill" : "star-line"
    star.color = favorites ? Style.warning : Style.secondary
  }
  private func makeAccessory() -> NSView {
    let options = kinds.enumerated().map { ($0.offset, $0.element.1) }
    let filter = Button.select(panel, type, options) { [weak self] index in
      guard let self else { return }
      type = index
      accessory = makeAccessory()
      panel.refreshAccessory()
      reload(reset: true)
    }
    filter.toolTip = localized("筛选类型", "Filter by type")
    filter.setAccessibilityLabel(filter.toolTip)
    return .toolbar(filter, star, gear)
  }
  package func configure(_ screen: String?) {
    let enabled = screen == Screen.settingsID
    settings?.removeFromSuperview()
    settings = nil
    list.scroll.isHidden = enabled
    ticket?.cancel()
    revision += 1
    guard enabled else { return }
    let view = SettingsView()
    body.addSubview(view)
    settings = view
    renderSettings(view)
  }
  private func renderSettings(_ view: SettingsView) {
    let db = service.db
    let days = (try? db.retention()).map { policy in
      let periods = policy.periods.map { value -> (Int32, String) in
        if value == 0 {
          let count = policy.limit.formatted(
            .number.locale(Locale(identifier: localized("zh_CN", "en_US"))))
          return (value, localized("最近 \(count) 条", "Latest \(count)"))
        }
        return (value, localized("\(value) 天", "\(value) days"))
      }
      return Button.select(panel, policy.days, periods) { [weak self] value in
        if value != policy.days { self?.retain(value) }
      }
    }
    if days == nil {
      panel.message(localized("未能读取保留时长", "Could not read retention period"), error: true)
    }
    view.update(
      panel: panel, id: "clipboard", clearName: localized("清空未收藏记录", "Clear Unfavorited"),
      extra: days.map { (localized("记录保留时长", "Retention Period"), $0) }
    ) { [weak self] in
      self?.panel.dialog(
        localized("清空剪贴板记录", "Clear Clipboard History"),
        localized("确定要清空所有未收藏的剪贴板记录吗？", "Clear all non-favorited clipboard records?")
      ) { [weak self] _ in
        self?.change { try db.clear() }
      }
    }
  }
  private func retain(_ days: Int32, confirmed: Int64 = 0) {
    Task { [weak self, db = service.db] in
      do {
        let count = try await Task.detached(priority: .userInitiated) {
          try db.retainDays(days: days, confirmed: confirmed)
        }.value
        guard let self, let settings, panel.activePage === self else { return }
        guard count > 0 else {
          renderSettings(settings)
          return
        }
        guard !panel.modal else { return }
        panel.dialog(
          localized("更改记录保留时长", "Change Retention Period"),
          localized(
            "将立即删除 \(count) 条未收藏的记录，且无法撤销。收藏的记录会保留。",
            "This permanently deletes \(count) non-favorite items. Favorites will be kept."),
          confirmTitle: localized("删除并更改", "Delete and Change")
        ) { [weak self] _ in self?.retain(days, confirmed: count) }
      } catch {
        self?.panel.message(localized("未能更改保留时长", "Could not change retention period"), error: true)
      }
    }
  }
  package func input(_ query: String) {
    if let settings {
      settings.filter(query)
      return
    }
    let reset = query != lastQuery
    lastQuery = query
    reload(reset: reset)
  }
  private func reload(reset: Bool) {
    guard settings == nil else { return }
    ticket?.cancel()
    revision += 1
    busy = true
    let current = revision
    let ticket = Ticket()
    self.ticket = ticket
    let q = lastQuery
    let kind = kinds[type].0
    let english = Language.english
    let fav = favorites
    let db = service.db
    Task { [weak self] in
      do {
        let ids = try await Task.detached(priority: .userInitiated) {
          try db.history(query: q, kind: kind, favorites: fav, english: english, ticket: ticket)
        }.value
        guard let self, current == revision else { return }
        list.update(ids, reset: reset, bookmark: restore)
        restore = nil
        busy = false
      } catch {
        guard let self, current == revision else { return }
        loadFailed()
        busy = false
      }
    }
  }
  private func loadFailed() {
    panel.message(localized("加载失败", "Failed to load"))
  }
  package func deactivate() {
    ticket?.cancel()
    revision += 1
    busy = false
    if let id = list.focusedID {
      service.bookmark = (type, favorites, id, scroll.contentView.bounds.origin)
    }
    // 先卸下行，再复位滚动位置，避免隐藏时重新解码顶部的图片。
    list.update(nil, reset: true)
  }
  package func key(_ event: NSEvent) -> Bool {
    if let settings { return settings.key(event) }
    switch event.keyCode {
    case 125, 126:
      list.move(event.keyCode == 125 ? 1 : -1, extend: event.modifierFlags.contains(.shift))
    case 36, 76: choose(event.modifierFlags.contains(.command))
    case 53:
      guard !list.selected.isEmpty else { return false }
      list.clearSelection()
    case 0:
      guard !event.modifierFlags.intersection([.command, .control]).isEmpty else { return false }
      list.all()
    default: return false
    }
    return true
  }
  private func change(_ run: @escaping @Sendable () throws -> Void) {
    Task { [weak self] in
      do {
        try await Task.detached(priority: .userInitiated, operation: run).value
        guard let self else { return }
        if let settings {
          renderSettings(settings)
        } else {
          reload(reset: false)
        }
      } catch {
        self?.panel.message(localized("操作失败，记录可能已失效", "This record may no longer be available"))
      }
    }
  }
  private func choose(_ menu: Bool) {
    guard !busy, let clip = list.current else { return }
    let batch = !list.selected.isEmpty
    let ids = batch ? list.selected : [clip.id]
    if !menu {
      service.paste(ids, in: panel)
      return
    }
    var options = [Choice]()
    let db = service.db
    let id = clip.id
    if !batch {
      if clip.kind != "file" {
        options.append(
          Choice(localized("预览", "Preview"), "eye-line") { [weak self] in self?.read(id, .preview) }
        )
      }
      if clip.kind == "image" {
        options.append(
          Choice(localized("钉图", "Pin Image"), "pushpin-line") { [weak self] in self?.read(id, .pin)
          })
      }
      options.append(
        Choice(
          clip.favorite ? localized("取消收藏", "Unfavorite") : localized("收藏", "Favorite"),
          clip.favorite ? "star-fill" : "star-line"
        ) {
          [weak self] in
          self?.change { try db.favorite(id: id) }
        })
      if clip.kind == "text" {
        options.append(
          Choice(localized("编辑", "Edit"), "edit-line") { [weak self] in self?.read(id, .edit) })
      }
    }
    options.append(
      Choice(
        batch
          ? localized("删除 \(ids.count) 条", "Delete \(ids.count) item(s)")
          : localized("删除", "Delete"),
        "delete-bin-line", danger: true
      ) { [weak self] in
        self?.panel.dialog(
          localized("删除剪贴板记录", "Delete Clipboard Record"),
          batch
            ? localized(
              "确定要删除 \(ids.count) 条记录吗？", "Are you sure you want to delete \(ids.count) record(s)?")
            : localized("确定要删除这条记录吗？", "Are you sure you want to delete this record?")
        ) {
          [weak self] _ in
          self?.list.clearSelection()
          self?.change { try db.delete(ids: ids) }
        }
      })
    panel.menu(options)
  }
  private weak var preview: ClipImage?
  private enum Action { case preview, edit, pin }
  private func read(_ id: Int64, _ action: Action) {
    guard !loading else { return }
    busy = true
    let db = service.db
    let current = revision
    // 预览已交还焦点但仍可能在淡出。避免在上一张位图离开窗口前又分配一份原图。
    if action == .pin, let preview, preview.window != nil {
      preview.afterRemoval = { [weak self] in
        guard let self, current == revision else { return }
        busy = false
        read(id, .pin)
      }
      return
    }
    let size = panel.frame.insetBy(dx: Style.inset, dy: Style.inset).size
    let pixelWidth = size.width * panel.backingScaleFactor
    Task { [weak self] in
      let (item, bitmap) = await Task.detached(priority: .userInitiated) {
        () -> (Clip?, CGImage?) in
        guard let item = try? db.fetch(ids: [id]).first else { return (nil, nil) }
        guard item.kind == "image" else { return (item, nil) }
        if action == .pin { return (item, item.bitmap()) }
        let w = CGFloat(max(1, item.width))
        let h = CGFloat(max(1, item.height))
        // 预览按宽度解码。长图的高度交给滚动视图，不参与降采样。
        return (item, item.bitmap(maxPixels: Int(ceil(pixelWidth * max(w, h) / w))))
      }.value
      guard let self, current == revision else { return }
      busy = false
      guard !panel.modal else { return }
      guard let item else {
        loadFailed()
        return
      }
      if action == .edit {
        panel.dialog(localized("编辑文本", "Edit Text"), "", edit: item.content) { [weak self] value in
          self?.change { try db.edit(id: id, text: value) }
        }
      } else if item.kind == "image" {
        guard let bitmap else {
          loadFailed()
          return
        }
        if action == .pin {
          service.pin(bitmap)
        } else {
          let height = size.width * CGFloat(bitmap.height) / CGFloat(bitmap.width)
          let image = ClipImage(
            frame: NSRect(x: 0, y: 0, width: size.width, height: max(size.height, ceil(height))))
          image.bitmap = bitmap
          let scroll = NSScrollView.plain(image)
          scroll.horizontalScrollElasticity = .none
          preview = image
          panel.preview(scroll)
        }
      } else {
        let view = NSScrollView.textPreview(item.content, in: NSRect(origin: .zero, size: size))
        panel.preview(view)
      }
    }
  }
}
