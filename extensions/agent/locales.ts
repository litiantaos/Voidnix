import { registerMessages } from '@/runtime/i18n'

registerMessages({
  // ─── View ──────────────────────────────────
  'agent.setupTitle': {
    'zh-CN': '请先配置 AI 提供商',
    en: 'Please configure an AI provider first',
  },
  'agent.emptyTitle': { 'zh-CN': '问我点什么吧', en: 'Ask me anything' },
  'agent.emptyHint': {
    'zh-CN': '日常问题、查资料、跑命令…',
    en: 'Questions, research, running commands…',
  },
  'agent.scrollBottom': { 'zh-CN': '滚到底部', en: 'Scroll to bottom' },
  'agent.stopShortcut': { 'zh-CN': '停止（Ctrl+C）', en: 'Stop (Ctrl+C)' },
  'agent.stop': { 'zh-CN': '停止生成', en: 'Stop generating' },
  'agent.placeholder': { 'zh-CN': '聊点什么…', en: 'Chat about anything…' },
  'agent.toolTurnsExhausted': {
    'zh-CN': '已达到 {rounds} 轮工具调用上限，以下回答仅基于现有结果（回复「继续」可接着执行）',
    en: 'Reached the {rounds}-round tool-call limit — the answer below uses the results so far (reply “continue” to keep going)',
  },

  // ─── 流式 step ──────────────────────────────
  'agent.thinking': { 'zh-CN': '思考', en: 'Thinking' },
  'agent.copyFailed': { 'zh-CN': '复制失败', en: 'Copy failed' },

  // ─── 命令审批 ────────────────────────────────
  'agent.approvalDialog': { 'zh-CN': '确认执行命令', en: 'Confirm Command' },
  'agent.approve': { 'zh-CN': '允许', en: 'Allow' },
  'agent.deny': { 'zh-CN': '拒绝', en: 'Deny' },

  // ─── 工具语义 label ─────────────────────────
  'agent.tool.search': { 'zh-CN': '搜索', en: 'Search' },
  'agent.tool.command': { 'zh-CN': '命令', en: 'Command' },
  'agent.tool.default': { 'zh-CN': '工具', en: 'Tool' },

  // ─── Settings ───────────────────────────────
  'agent.editSearchProvider': { 'zh-CN': '编辑搜索提供商', en: 'Edit Search Provider' },
  'agent.systemPrompt': { 'zh-CN': '系统提示词', en: 'System Prompt' },
  'agent.systemPromptPlaceholder': {
    'zh-CN': '设定它的角色和做事规则',
    en: 'Define its role and how it should work',
  },
  'agent.reset': { 'zh-CN': '重置', en: 'Reset' },
  'agent.notSet': { 'zh-CN': '未设置', en: 'Not set' },
  'agent.approvalTitle': { 'zh-CN': '命令执行审批', en: 'Command approval' },
  'agent.approvalSubtitle': {
    'zh-CN': '执行命令前先征求你的同意，关闭后直接执行',
    en: 'Ask before running commands; when off, run directly',
  },
  'agent.configureInAiProviders': {
    'zh-CN': '在「AI 提供商」中配置',
    en: 'Configure in "AI Providers"',
  },
  'agent.configured': { 'zh-CN': '已配置', en: 'Configured' },
  'agent.notConfigured': { 'zh-CN': '未配置', en: 'Not configured' },
  'agent.group.provider': { 'zh-CN': '提供商', en: 'Provider' },
  'agent.group.advanced': { 'zh-CN': '高级', en: 'Advanced' },

  // ─── agent.ts notice messages ───────────────
  'agent.noProviderConfigured': {
    'zh-CN': '请先在「AI 提供商」配置提供商（endpoint / API Key / 模型）。',
    en: 'Please configure a provider (endpoint / API Key / model) in "AI Providers" first.',
  },
  'agent.aborted': { 'zh-CN': '已停止', en: 'Stopped' },

  // ─── 斜杠菜单（输入区）──────────────────────
  'agent.slash.title': { 'zh-CN': '斜杠命令', en: 'Slash commands' },
  'agent.slash.model': { 'zh-CN': '切换模型', en: 'Switch model' },
  'agent.slash.hintNew': { 'zh-CN': '清空当前对话', en: 'Clear the conversation' },
  'agent.slash.hintModel': { 'zh-CN': '选择提供商与模型', en: 'Pick a provider and model' },
  'agent.slash.hintHistory': { 'zh-CN': '跳到某条历史消息', en: 'Jump to a past message' },
  'agent.slash.noHistory': { 'zh-CN': '暂无历史消息', en: 'No history yet' },

  // ─── Actions.vue ────────────────────────────
  'agent.history': { 'zh-CN': '历史消息', en: 'History' },
  'agent.newChat': { 'zh-CN': '新会话', en: 'New chat' },
  'agent.settings': { 'zh-CN': '设置', en: 'Settings' },
  'agent.closeSettings': { 'zh-CN': '关闭设置', en: 'Close settings' },
})
