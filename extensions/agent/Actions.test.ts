import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { mount, type VueWrapper } from '@vue/test-utils'
import { nextTick } from 'vue'
import type { AgentMessage } from '@/types/agent'

// 斜杠命令 → 顶栏动作的集成：View 只自增 tick，开/关 UI 归 Actions。
// 这里验证 tick 被消费（模型下拉、历史浮层），以及历史跳转后焦点回归输入框。
const mocks = vi.hoisted(() => {
  const holder: {
    agentApi?: {
      messages: { value: AgentMessage[] }
    }
    modelMenuTick?: { value: number }
    historyMenuTick?: { value: number }
    focusInputTick?: { value: number }
    appStore: Record<string, unknown>
  } = {
    appStore: {
      activeSubview: null,
      closeSubview: vi.fn(),
      openSubview: vi.fn(),
    },
  }
  return holder
})

vi.mock('@/stores/app', () => ({
  useAppStore: () => mocks.appStore,
}))

vi.mock('./config', async () => {
  const { computed } = await import('vue')
  return {
    effectiveProviderModelKey: computed(() => 'p::k::m1'),
    modelSelectOptions: () => [{ label: 'm1', value: 'p::k::m1' }],
    setProviderModelKey: vi.fn(),
  }
})

vi.mock('./agent', async () => {
  const { ref } = await import('vue')
  const messages = ref<AgentMessage[]>([])
  const agentApi = { messages }
  const focusInputTick = ref(0)
  const modelMenuTick = ref(0)
  const historyMenuTick = ref(0)
  mocks.agentApi = agentApi
  mocks.modelMenuTick = modelMenuTick
  mocks.historyMenuTick = historyMenuTick
  mocks.focusInputTick = focusInputTick
  return { useAgentChat: () => agentApi, focusInputTick, modelMenuTick, historyMenuTick }
})

import './locales'
import Actions from './Actions.vue'

function mountActions(): VueWrapper {
  return mount(Actions, {
    attachTo: document.body,
    global: { stubs: { transition: false } },
  })
}

const findSelectPanel = () => document.querySelector('[data-select-dropdown]')
const findHistoryPanel = () => document.querySelector('[role="listbox"][aria-label="历史消息"]')

describe('agent Actions 斜杠命令集成', () => {
  let wrapper: VueWrapper | null = null

  beforeEach(() => {
    if (mocks.agentApi) mocks.agentApi.messages.value = []
    if (mocks.modelMenuTick) mocks.modelMenuTick.value = 0
    if (mocks.historyMenuTick) mocks.historyMenuTick.value = 0
    if (mocks.focusInputTick) mocks.focusInputTick.value = 0
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    // 下拉/历史浮层经 Teleport 挂 body，清掉防跨用例污染
    document.body.innerHTML = ''
  })

  it('/model tick 打开模型下拉', async () => {
    wrapper = mountActions()
    await nextTick()

    mocks.modelMenuTick!.value++
    await vi.waitFor(() => expect(findSelectPanel()).not.toBeNull(), { timeout: 2000 })
    expect(findHistoryPanel()).toBeNull()
  })

  it('/history tick 打开历史浮层，选中后请求输入框回焦', async () => {
    mocks.agentApi!.messages.value = [
      { id: 'm1', role: 'user', parts: [{ type: 'text', text: '第一条' }] },
    ]
    wrapper = mountActions()
    await nextTick()

    mocks.historyMenuTick!.value++
    await vi.waitFor(() => expect(findHistoryPanel()).not.toBeNull(), { timeout: 2000 })

    const panel = findHistoryPanel() as HTMLElement
    expect(panel.textContent).toContain('第一条')
    panel.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await nextTick()
    expect(mocks.focusInputTick!.value).toBe(1)
  })

  it('无历史消息时 /history tick 不打开空浮层', async () => {
    wrapper = mountActions()
    await nextTick()

    mocks.historyMenuTick!.value++
    await nextTick()
    expect(findHistoryPanel()).toBeNull()
  })
})
