import AppKit
import Bindings
import Launcher

struct Options: Codable, Sendable {
  var target = "zh"
  var appKey = "", appSecret = ""
  var selections = [String]()
  var prompt = ""
  var youdao: Bool { !appKey.isEmpty && !appSecret.isEmpty }
}

struct Answer {
  let engine: String
  var text = ""
  var loading = true
  var failed = false
}

@MainActor package final class Feature: NativeExtension {
  package weak var models: (any ModelSource)?
  private weak var page: TranslationPage?
  let config: Document<Options>
  private var selection: Task<Void, Never>?
  private var jobs = [WorkTask]()
  private var generation = 0
  private var pending: String?
  private var speaker: WorkTask?
  private(set) var speaking: Int?
  private(set) var answers = [Answer]()
  private(set) var text = ""
  var running: Bool { answers.contains(where: \.loading) }
  var choices: [ModelChoice] { models?.choices ?? [] }
  var selected: [ModelChoice] {
    let all = choices
    var used = Set<String>()
    return config.value.selections.compactMap { id in
      guard used.insert(id).inserted else { return nil }
      return all.first { $0.id == id }
    }
  }
  var configured: Bool { config.value.youdao || !selected.isEmpty }

  package init(directory: URL) throws {
    config = try Document(directory.appendingPathComponent("config.json"), initial: Options())
  }
  package var tool: Tool {
    Tool(
      id: "translate", order: 20, name: localized("翻译", "Translate"),
      description: localized("选中文字，马上翻译", "Translate selected text instantly"), icon: "translate-2",
      aliases: ["translate", "翻译", "翻譯", "fanyi", "youdao", "有道"], height: .fit,
      screens: [
        Screen(
          "config", localized("设置", "Settings"))
      ],
      shortcut: Shortcut("translate", "Alt+T", invoke: { [weak self] in self?.invoke($0) }),
      receive: { [weak self] _, screen, input in
        guard screen == nil, case .text(let source) = input, !source.isEmpty else { return .reject }
        self?.pending = source
        return .show
      },
      page: { [self] panel, _ in
        let view = TranslationPage(panel, self)
        page = view
        consume()
        return view
      })
  }
  package func connect(_ panel: Panel, desktop: Desktop) {
    config.failure = { [weak panel] in panel?.message($0, error: true) }
  }
  package func finish() {
    selection?.cancel()
    cancel()
    config.finish()
  }
  private func invoke(_ panel: Panel) {
    if let selection {
      selection.cancel()
      self.selection = nil
      return
    }
    if panel.isVisible {
      if panel.currentTool == "translate" { panel.dismiss() } else { panel.present("translate") }
      return
    }
    selection = Task { [weak self, weak panel] in
      guard let panel else { return }
      let text = await SelectedText.read(panel.pasteboard)?.trimmingCharacters(
        in: .whitespacesAndNewlines)
      guard let self, !Task.isCancelled else { return }
      selection = nil
      guard !panel.isVisible else { return }
      if let text, !text.isEmpty {
        _ = panel.open("translate", input: .text(text), remember: false)
      }
      panel.present("translate")
    }
  }
  func consume() {
    guard let pending else { return }
    text = pending
    guard configured else { return }
    self.pending = nil
    page?.fill(text)
    start()
  }
  func edit(_ value: String) {
    text = value
    pending = nil
    guard value.isEmpty else { return }
    cancel()
    page?.render(reset: true)
  }
  private func cancel() {
    generation &+= 1
    stopSpeaking()
    for task in jobs { task.cancel() }
    jobs.removeAll(keepingCapacity: true)
    answers.removeAll(keepingCapacity: true)
  }
  func start() {
    let value = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !value.isEmpty else { return }
    cancel()
    let options = config.value
    if options.youdao {
      run(
        value, localized("有道翻译", "Youdao Translate"),
        .youdao(appKey: options.appKey, appSecret: options.appSecret))
    }
    for item in selected {
      guard let key = models?.credentials(for: item.id), key.model == item.model else { continue }
      run(
        value, item.title,
        .model(endpoint: key.endpoint, apiKey: key.apiKey, model: key.model, prompt: options.prompt)
      )
    }
    page?.render(reset: true)
  }
  private func run(_ text: String, _ label: String, _ source: TranslationSource) {
    let task = startTranslation(text: text, target: config.value.target, source: source)
    let index = answers.count
    jobs.append(task)
    answers.append(Answer(engine: label))
    Task { [weak self, generation] in
      while let event = await task.next(), let self, generation == self.generation {
        answers[index].text = event.detail
        answers[index].failed = event.state == .failed
        answers[index].loading = event.state == .running
        page?.update(index)
        if event.state != .running {
          if !running { jobs.removeAll(keepingCapacity: true) }
          break
        }
      }
    }
  }
  func stopSpeaking() {
    speaker?.cancel()
    speaker = nil
    let previous = speaking
    speaking = nil
    if let previous { page?.update(previous) }
  }
  func speak(_ index: Int) {
    let stopping = speaking == index
    stopSpeaking()
    guard !stopping, answers.indices.contains(index) else { return }
    let result = answers[index]
    guard !result.loading, !result.failed, !result.text.isEmpty else { return }
    let task = speakTranslation(text: result.text)
    speaker = task
    speaking = index
    page?.update(index)
    Task { [weak self] in
      while let event = await task.next(), let self, task === speaker {
        if event.state != .running {
          stopSpeaking()
          if event.state == .failed { page?.speechFailed() }
          break
        }
      }
    }
  }
}
