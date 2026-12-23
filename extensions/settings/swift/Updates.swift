import AppKit
import Bindings
import Launcher

/// 对话框关闭不打断下载，扩展退出才回收任务与临时文件。
@MainActor package final class Updates {
  private let current =
    Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
  private var release: NativeRelease?
  private var checking = false
  private var installing = false
  private var failure: String?
  private var job: WorkTask?
  private var token: Task<Void, Never>?
  private var directory: URL?
  private var packageURL: URL?
  private weak var card: Canvas?
  private weak var panel: Panel?
  private lazy var progress = ProgressTrack(width: UpdateCard.width)
  private lazy var percent = NSTextField.caption(
    "", size: 12, color: Style.muted, alignment: .right)
  private lazy var size = NSTextField.caption("", size: 12, color: Style.muted)
  var changed: (() -> Void)?
  package var install: (@MainActor (URL, NativeRelease) async throws -> Void)?
  private var startup: Task<Void, Never>?
  private var lastCheck: Date?
  package func start() {
    startup?.cancel()
    startup = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(3)) } catch { return }
      self?.poll()
    }
  }
  package func poll() {
    guard !busy, release == nil, lastCheck.map({ Date().timeIntervalSince($0) >= 6 * 3600 }) ?? true
    else { return }
    check()
  }
  package func cancelInstall() {
    installing = false
    render()
  }
  func badge(_ panel: Panel) {
    guard release != nil else { return }
    let title = localized("发现新版本，点击查看", "New version available, click to view")
    guard panel.trailingAction?.toolTip != title else { return }
    let button = Button("arrow-up-circle-line", hint: title) { [weak self, weak panel] in
      if let panel { self?.show(panel) }
    }
    button.color = Style.accent
    panel.trailingAction = button
  }
  #if VERIFY
    package var downloaded: Bool { packageURL != nil }
    package var dialogHeight: CGFloat? { card?.frame.height }
    package var lastError: String? { failure }
  #endif
  package var availableVersion: String? { release?.version() }
  package var busy: Bool { checking || job != nil || installing }
  var icon: String { packageURL == nil ? "refresh-line" : "arrow-up-circle-line" }
  var title: String {
    if checking { return localized("检查中…", "Checking…") }
    if job != nil { return localized("下载中…", "Downloading…") }
    if packageURL != nil { return localized("安装新版本", "Install Update") }
    return release == nil
      ? localized("检查更新", "Check for Updates") : localized("下载并安装", "Download & Install")
  }
  var subtitle: String {
    guard let release else { return "v" + current }
    return "→ " + release.version() + "（v" + current + "）"
  }

  package func show(_ panel: Panel) {
    if self.panel === panel, card != nil { return }
    guard !panel.modal else { return }
    self.panel = panel
    let view = Canvas()
    card = view
    if busy || release != nil { render() } else { check() }
    withExtendedLifetime(view) {}
  }

  private func check() {
    lastCheck = Date()
    checking = true
    failure = nil
    render()
    token = Task { [weak self, current] in
      do {
        let offer = try await checkNativeRelease(current: current)
        if Task.isCancelled { return }
        self?.release = offer
      } catch {
        self?.failure = error.localizedDescription
      }
      self?.checking = false
      self?.render()
    }
  }
  private func confirm() {
    guard let panel else { return }
    guard !installing, job == nil else { return }
    if checking {
      panel.closeOverlay()
      return
    }
    if let release {
      if let packageURL { installRelease(packageURL, release) } else { download(release) }
    } else if failure != nil {
      check()
    } else {
      panel.closeOverlay()
    }
  }
  private func download(_ release: NativeRelease) {
    do {
      let folder = try FileManager.default.temporaryDirectory
        .appendingPathComponent("Voidnix-Update-" + UUID().uuidString, isDirectory: true)
        .privateDirectory()
      cleanup()
      directory = folder
      failure = nil
      progress.fraction = nil
      size.stringValue = ""
      percent.stringValue = ""
      let work = release.download(directory: folder.path)
      self.job = work
      render()
      token = Task { [weak self] in
        let result = await work.wait { state in
          guard let self, self.job === work, let count = Int64(state.detail) else { return }
          self.transfer(state.fraction, bytes: count)
        }
        guard let self, job === work, !Task.isCancelled else { return }
        job = nil
        token = nil
        do {
          let url = try result.outputURL
          packageURL = url
          let attributes = try? FileManager.default.attributesOfItem(atPath: url.path)
          if let n = attributes?[.size] as? NSNumber { transfer(1, bytes: n.int64Value) }
        } catch {
          cleanup()
          failure = error.localizedDescription
        }
        render()
      }
    } catch {
      failure = error.localizedDescription
      render()
    }
  }
  private func installRelease(_ url: URL, _ release: NativeRelease) {
    guard let install else {
      failure = localized("独立预览不替换现有安装。", "Preview builds cannot replace the installed app.")
      render()
      return
    }
    failure = nil
    installing = true
    render()
    token = Task { [weak self] in
      do { try await install(url, release) } catch {
        self?.installing = false
        self?.failure = error.localizedDescription
        self?.render()
      }
    }
  }
  private func cleanup() {
    if let directory { try? FileManager.default.removeItem(at: directory) }
    directory = nil
    packageURL = nil
  }
  func stop() -> Task<Void, Never> {
    startup?.cancel()
    token?.cancel()
    return Task { [job] in
      await job?.shutdown()
      cleanup()
    }
  }
  private func transfer(_ fraction: Double?, bytes: Int64) {
    progress.fraction = fraction
    let old = size.stringValue.isEmpty && percent.stringValue.isEmpty
    if let fraction, fraction > 0 {
      size.stringValue = formatBytesPair(bytes, Int64((Double(bytes) / fraction).rounded()))
      percent.stringValue = "\(Int((fraction*100).rounded()))%"
    } else {
      size.stringValue = bytes > 0 ? formatBytes(bytes) : ""
      percent.stringValue = ""
    }
    if old && !(size.stringValue.isEmpty && percent.stringValue.isEmpty) { render() }
  }

  private func render() {
    changed?()
    guard let panel, let view = card else { return }
    for child in view.subviews { child.removeFromSuperview() }
    let width = UpdateCard.width
    let start = DialogLayout.inset
    var y = DialogLayout.top
    var ok = localized("好的", "OK")
    if checking {
      view.place(
        NSTextField.caption(
          localized("正在检查更新…", "Checking for updates…"), size: 12, color: Style.secondary), start,
        y,
        width, 16
      )
      view.place(progress, start, y + 22, width, 6)
      y += 28
      ok = localized("取消", "Cancel")
    } else if let release {
      y = UpdateCard.version(view, current, release.version())
      let notes = release.notes().split(whereSeparator: \.isWhitespace).joined(separator: " ")
      if !notes.isEmpty {
        let label = UpdateCard.text(notes)
        view.place(label, start, y + 12, width, label.frame.height)
        y += 12 + label.frame.height
      }
      if job != nil || packageURL != nil {
        view.place(progress, start, y + 12, width, 6)
        y += 18
        if !(size.stringValue.isEmpty && percent.stringValue.isEmpty) {
          view.place(size, start, y + 4, width - 50, 16)
          view.place(percent, start + width - 50, y + 4, 50, 16)
          y += 20
        }
      }
      ok =
        installing
        ? localized("安装中…", "Installing…")
        : packageURL != nil ? localized("立即安装并重启", "Install & Restart") : self.title
    } else if failure == nil {
      let label = NSTextField.caption(
        localized("当前版本 v\(current) 已是最新版本。", "Version v\(current) is up to date."), size: 12,
        color: Style.secondary)
      view.place(label, start, y, width, 16)
      y += 16
    } else {
      ok = localized("重试", "Retry")
    }
    if let failure {
      if release != nil { y += 12 }
      let error = UpdateCard.error(failure)
      view.place(error, start, y, width, error.frame.height)
      y += error.frame.height
    }
    view.frame.size = NSSize(
      width: DialogSize.small.width, height: y + DialogLayout.bottom + Style.spacing)
    let button = Button.action(ok, primary: true, icon: installing ? "loader-4-line" : "") {
      [weak self] in self?.confirm()
    }
    button.enabled = !installing && job == nil
    let layout = DialogLayout(view.bounds)
    layout.heading(localized("检查更新", "Check for Updates"), in: view)
    var cancel: Button?
    if release != nil || failure != nil {
      let text = release == nil ? localized("取消", "Cancel") : localized("稍后", "Later")
      cancel = Button.action(text) { [weak panel] in panel?.closeOverlay() }
    }
    button.autoresizingMask = .minYMargin
    cancel?.autoresizingMask = .minYMargin
    layout.buttons(in: view, confirm: button, cancel: cancel)
    panel.sheet(
      view, submit: { [weak self] in self?.confirm() },
      onCancel: { [weak self] in self?.card = nil })
  }
}
