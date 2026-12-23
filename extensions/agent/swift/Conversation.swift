import AppKit
import Bindings
import Launcher

struct Message: Codable, Sendable {
  struct Part: Codable, Sendable, Equatable {
    enum Kind: String, Codable { case text, reasoning, tool, notice, error }
    var kind: Kind
    var text = ""
    var id = ""
    var name = ""
    var arguments = ""
    var ok: Bool?
    var detail: String {
      guard
        let raw = try? JSONSerialization.jsonObject(with: Data(arguments.utf8)) as? [String: Any]
      else {
        return arguments
      }
      if let query = raw["query"] as? String { return query }
      guard let command = raw["cmd"] as? String else { return arguments }
      return ([command] + (raw["args"] as? [String] ?? [])).map {
        if !$0.isEmpty && $0.allSatisfy({ $0.isLetter || $0.isNumber || "_./+=:@,-".contains($0) })
        {
          return $0
        }
        return "'" + $0.replacingOccurrences(of: "'", with: "'\\''") + "'"
      }.joined(separator: " ")
    }
  }
  var id = UUID()
  var user: Bool
  var parts: [Part]
  var streaming = false
  var text: String { parts.filter { $0.kind == .text }.map(\.text).joined() }
  var turn: AgentTurn {
    let tools = parts.filter { $0.kind == .tool }.map {
      AgentToolHistory(id: $0.id, name: $0.name, arguments: $0.arguments, output: $0.text)
    }
    return AgentTurn(user: user, text: text, tools: tools)
  }

  mutating func append(_ kind: Part.Kind, _ value: String) {
    if parts.last?.kind == kind {
      parts[parts.count - 1].text += value
    } else {
      parts.append(Part(kind: kind, text: value))
    }
  }
  mutating func finish(_ notice: String? = nil, error: Bool = false) {
    guard streaming else { return }
    for i in parts.indices where parts[i].kind == .tool && parts[i].ok == nil {
      parts[i].ok = false
    }
    if let notice { parts.append(Part(kind: error ? .error : .notice, text: notice)) }
    streaming = false
  }
}

struct Chat: Codable, Sendable {
  private static func instructions(_ commandRule: String) -> String {
    """
    你是全能的 AI Agent，运行在用户的 macOS 上。你的职责是帮助用户完成日常任务：回答问题、查找信息、操作文件、执行命令。

    # 工具使用规则

    你有两个工具可用：
    - `web_search(query)`: 联网搜索。当用户问事实性/时事性问题、或需要外部知识时使用。不要对能从上下文推断答案的问题使用。
    - `run_command(cmd, args)`: 在用户 macOS 上执行 shell 命令（不经过 shell，参数数组传递）。可用于浏览文件、查询系统信息、编辑文件、git 操作等。

    工具调用原则：
    - 简单问题直接回答，不要为了“用工具”而用工具
    - 复杂任务可以连续多次调用工具（每次拿到结果后判断是否需要下一步）
    - 工具结果可能被净化（secret 替换为 [REDACTED]），这是正常的安全防护

    # 安全约束

    - \(commandRule)
    - 不要执行破坏性操作（如 `rm -rf /`），这类命令会被断路器拦截
    - 不要读取或外泄用户敏感数据（API key、SSH key、密码等），输出会被自动打码

    # 输出风格

    - 简洁直接，避免冗长铺垫
    - 代码/命令用 markdown 代码块包裹
    - 中文为主（除非用户用英文提问）
    - 尽量少用 emoji
    """
  }

  // 只认完整的旧内置提示，不按关键词猜测用户有没有编辑过。
  static let previousPrompt = instructions(
    "命令分两类：只读类（ls、cat、grep、git status 等查看与查询）可直接执行，无需询问；写类（创建/修改/删除/移动文件、安装/卸载软件、结束进程、修改系统设置、git commit/push 等改变本机或远端状态的操作）执行前必须先把完整命令告知用户并征得明确同意，同意后才执行，否则改用其他方式或说明原因"
  )

  var defaultPrompt: String {
    Self.instructions(
      requireApproval
        ? "每次调用 `run_command`，程序都会展示命令并逐条征得用户同意，包括只读命令。无需重复询问，用户拒绝后不要原样重试。"
        : "命令执行审批已关闭，调用 `run_command` 会直接执行。只执行用户授权范围内的命令，超出范围先征得同意。")
  }
  private var prompt: String?
  var systemPrompt: String {
    get { prompt ?? defaultPrompt }
    set { prompt = newValue == defaultPrompt ? nil : newValue }
  }
  var model = ""
  var searchKey = ""
  var requireApproval = true
  var messages = [Message]()
  private static let defaults = agentDefaultLimits()
  private var maxTurns: UInt32?
  private var maxCpuSeconds: UInt64?
  private var maxMemoryMb: UInt64?
  private var maxOpenFiles: UInt64?
  private var executionTimeout: UInt64?
  private var maxOutputBytes: UInt32?

  var limits: AgentLimits {
    let defaults = Self.defaults
    return AgentLimits(
      maxTurns: maxTurns ?? defaults.maxTurns,
      maxCpuSeconds: maxCpuSeconds ?? defaults.maxCpuSeconds,
      maxMemoryMb: maxMemoryMb ?? defaults.maxMemoryMb,
      maxOpenFiles: maxOpenFiles ?? defaults.maxOpenFiles,
      executionTimeout: executionTimeout ?? defaults.executionTimeout,
      maxOutputBytes: maxOutputBytes ?? defaults.maxOutputBytes)
  }

  init() {}

  init(from decoder: Decoder) throws {
    let values = try decoder.container(keyedBy: CodingKeys.self)
    func custom<T: Decodable & Equatable>(_ key: CodingKeys, _ standard: T) throws -> T? {
      let value = try values.decodeIfPresent(T.self, forKey: key)
      return value == standard ? nil : value
    }
    model = try values.decode(String.self, forKey: .model)
    searchKey = try values.decode(String.self, forKey: .searchKey)
    requireApproval = try values.decode(Bool.self, forKey: .requireApproval)
    messages = try values.decode([Message].self, forKey: .messages)
    prompt = try custom(.prompt, Self.previousPrompt)
    let defaults = Self.defaults
    maxTurns = try custom(.maxTurns, defaults.maxTurns)
    maxCpuSeconds = try custom(.maxCpuSeconds, defaults.maxCpuSeconds)
    maxMemoryMb = try custom(.maxMemoryMb, defaults.maxMemoryMb)
    maxOpenFiles = try custom(.maxOpenFiles, defaults.maxOpenFiles)
    executionTimeout = try custom(.executionTimeout, defaults.executionTimeout)
    maxOutputBytes = try custom(.maxOutputBytes, defaults.maxOutputBytes)
  }

  mutating func prune(_ measured: inout [UUID: NSSize]) {
    if messages.count > 100 {
      for m in messages.prefix(messages.count - 100) { measured[m.id] = nil }
      messages.removeFirst(messages.count - 100)
    }
    var remaining = 400_000
    for i in messages.indices.reversed() {
      for j in messages[i].parts.indices.reversed() {
        let part = messages[i].parts[j]
        remaining -= part.text.utf16.count
        if remaining < 0 && i < messages.count - 1 && part.kind == .tool
          && part.text.utf16.count > 1500
        {
          measured[messages[i].id] = nil
          messages[i].parts[j].text = String(part.text.prefix(1500)) + "\n…"
        }
      }
    }
  }
}

/// 会话是任务的唯一消费者。页面可随时移除，不持有跨语言的等待者。
@MainActor final class Conversation {
  weak var panel: Panel?
  weak var page: AgentPage?
  weak var models: (any ModelSource)?
  let document: Document<Chat>
  var savedOffset: CGFloat?
  var draft = ""
  var measured: [UUID: NSSize] = [:]
  private var generation: UInt64 = 0
  private var operation: Task<Void, Never>?
  private var job: AgentJob?
  private(set) var approval: String?
  var busy: Bool { operation != nil }
  var messages: [Message] { document.value.messages }
  var selectedModel: ModelChoice? {
    guard let choices = models?.choices else { return nil }
    // 只有新对话可以默认首项。已发送或导入的上下文不能自动转交其他提供商。
    return choices.first { $0.id == document.value.model }
      ?? (messages.isEmpty ? choices.first : nil)
  }

  init(directory: URL) async throws {
    document = try await Document(
      preferences: directory, initial: Chat(), credentials: ["searchKey": \.searchKey])
    for i in messages.indices where messages[i].streaming {
      document.value.messages[i].finish(localized("已停止", "Stopped"))
    }
    document.failure = { [weak self] reason in self?.panel?.message(reason) }
  }

  func send(_ text: String) -> Bool {
    guard !busy, !text.isEmpty, let model = selectedModel,
      let credentials = models?.credentials(for: model.id)
    else { return false }
    #if VERIFY
      guard
        let port = ProcessInfo.processInfo.environment["VOIDNIX_AGENT_PORT"].flatMap(UInt16.init),
        credentials.endpoint == "http://127.0.0.1:\(port)/v1"
      else { return false }
    #endif
    draft = ""
    if document.value.model != model.id { document.value.model = model.id }
    let state = document.value
    let user = Message(user: true, parts: [.init(kind: .text, text: text)])
    let turns = state.messages.filter { !$0.streaming }.map(\.turn) + [user.turn]
    let request = AgentRequest(
      endpoint: credentials.endpoint, apiKey: credentials.apiKey, model: credentials.model,
      messages: turns, prompt: state.systemPrompt, searchKey: state.searchKey,
      requireApproval: state.requireApproval, limits: state.limits)
    document.value.messages += [user, Message(user: false, parts: [], streaming: true)]
    generation &+= 1
    let run = generation
    operation = Task { [weak self] in
      let task = await Task.detached(priority: .userInitiated) { AgentJob(request: request) }.value
      guard let self, !Task.isCancelled, run == generation else {
        _ = task.cancel()
        return
      }
      job = task
      await withTaskCancellationHandler {
        var sequence: UInt64 = 0
        while !Task.isCancelled, let batch = await task.next() {
          guard generation == run else { return }
          sequence += 1
          guard sequence == batch.sequence else {
            _ = task.cancel()
            end(localized("消息顺序异常", "Unexpected stream order"), error: true)
            return
          }
          for change in batch.changes { apply(change) }
          if operation == nil { return }
          page?.render()
          // 文字按显示帧合并。审批与完成到达本批时已同步处理。
          try? await Task.sleep(for: .milliseconds(12))
        }
        if generation == run && operation != nil { end(localized("已停止", "Stopped")) }
      } onCancel: {
        _ = task.cancel()
      }
    }
    page?.render()
    return true
  }

  private func apply(_ change: AgentDelta) {
    guard let i = messages.indices.last, messages[i].streaming else { return }
    func update(_ id: String, _ body: (inout Message.Part) -> Void) {
      if let j = messages[i].parts.lastIndex(where: { $0.id == id && $0.kind == .tool }) {
        body(&document.value.messages[i].parts[j])
      }
    }
    switch change {
    case .text(let text): document.value.messages[i].append(.text, text)
    case .reasoning(let text): document.value.messages[i].append(.reasoning, text)
    case .start(let id, let name):
      document.value.messages[i].parts.append(.init(kind: .tool, id: id, name: name))
    case .arguments(let id, let json): update(id) { $0.arguments += json }
    case .approval(let id):
      guard let part = messages[i].parts.last(where: { $0.id == id && $0.kind == .tool }),
        let panel
      else {
        _ = job?.approve(id: id, approved: false)
        return
      }
      approval = id
      let run = generation
      panel.dialog(
        localized("确认执行命令", "Confirm Command"), part.detail,
        confirmTitle: localized("允许", "Allow"), cancelTitle: localized("拒绝", "Deny"),
        onCancel: { [weak self] in self?.decide(run, id, false) },
        save: { [weak self] _ in self?.decide(run, id, true) })
    case .output(let id, let value): update(id) { $0.text += value }
    case .result(let id, let ok): update(id) { $0.ok = ok }
    case .limit(let rounds):
      document.value.messages[i].append(
        .notice,
        localized(
          "已达到 \(rounds) 轮工具调用上限，以下回答仅基于现有结果（回复「继续」可接着执行）",
          "Reached the \(rounds)-round tool-call limit."))
    case .complete: end()
    case .cancelled: end(localized("已停止", "Stopped"))
    case .failure(let message): end(message, error: true)
    }
  }
  private func decide(_ run: UInt64, _ id: String, _ allow: Bool) {
    guard run == generation && approval == id else { return }
    approval = nil
    _ = job?.approve(id: id, approved: allow)
  }
  private func end(_ text: String? = nil, error: Bool = false) {
    generation &+= 1
    if approval != nil {
      approval = nil
      panel?.closeOverlay()
    }
    job = nil
    operation = nil
    if let i = messages.indices.last { document.value.messages[i].finish(text, error: error) }
    document.value.prune(&measured)
    document.save()
    page?.render()
    if error, let text { panel?.message(text, error: true) }
  }
  @discardableResult func cancel() -> Task<Void, Never>? {
    guard let operation else { return nil }
    operation.cancel()
    end(localized("已停止", "Stopped"))
    return operation
  }
  func clear() {
    cancel()
    document.value.messages.removeAll()
    measured.removeAll()
    savedOffset = nil
    document.save()
    page?.render()
  }
}
