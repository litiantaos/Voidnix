import AppKit
import Bindings
import Launcher

@MainActor package final class Feature: NativeExtension {
  package var models: (any ModelSource)? {
    get { conversation.models }
    set { conversation.models = newValue }
  }
  let conversation: Conversation
  package init(directory: URL) async throws {
    conversation = try await Conversation(directory: directory)
  }
  package var tool: Tool {
    Tool(
      id: "agent", order: 30, name: "AI Agent",
      description: localized("能聊天、查资料、执行命令", "Chats, searches, and runs commands"),
      icon: "chat-ai-line",
      aliases: ["agent", "ai", "chat", "对话", "聊天", "助手", "assistant", "搜索"],
      height: .fixed(840), screens: [.settings()],
      shortcut: Shortcut("agent", "Alt+A"),
      page: { [conversation] panel, _ in AgentPage(panel: panel, session: conversation) })
  }
  package func connect(_ panel: Panel, desktop: Desktop) { conversation.panel = panel }
  package func finish() -> Task<Void, Never>? { conversation.cancel() }
}

#if VERIFY
  extension Feature {
    package var busy: Bool { conversation.busy }
    package var waiting: Bool { conversation.approval != nil }
    package var reply: String { conversation.messages.last?.text ?? "" }
    package var toolSucceeded: Bool? {
      conversation.messages.last?.parts.last { $0.kind == .tool }?.ok
    }
    package func stop() { conversation.cancel() }
  }
#endif
