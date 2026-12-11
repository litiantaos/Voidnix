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
  // 自适应：卡面板行高（智谱 147/行）随 Key 数伸缩，固定 600 短时空洞、多 Key 仍要滚；
  // auto 下限 520 兜空态、上限屏高 90% 天花板，超出走列表内部滚动
  windowHeight: 'auto',
  mainView: AiProvidersView,
  searchBarAccessory: AiProvidersActions,

  async setup() {
    await setupAiProvidersSync()
  },
})
