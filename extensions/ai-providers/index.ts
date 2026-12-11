import { defineExtension } from '@/runtime/extension-registry'
import './locales'
import AiProvidersView from './View.vue'
import AiProvidersActions from './Actions.vue'
import { setupAiProvidersSync } from './sync'

export default defineExtension({
  meta: {
    id: 'ai-providers',
    name: { 'zh-CN': 'AI 提供商', en: 'AI Providers' },
    description: {
      'zh-CN': '统一管理 AI 接口与 Key',
      en: 'Manage AI endpoints and keys in one place',
    },
    icon: 'i-ri-key-2-line',
    keywords: [
      'ai',
      'provider',
      'api',
      'key',
      'openai',
      'llm',
      '模型',
      '密钥',
      '提供商',
      'opencode',
      'grok',
    ],
    order: 35,
  },

  disableSearchInput: true,
  // 卡片式配额面板（每 Key 一行 5h/7d/30d 卡）比纯文本行高，窗口默认 520 会截断最后一组
  windowHeight: 600,
  mainView: AiProvidersView,
  searchBarAccessory: AiProvidersActions,

  async setup() {
    await setupAiProvidersSync()
  },
})
