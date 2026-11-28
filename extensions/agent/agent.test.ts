import { describe, it, expect, beforeEach, vi } from 'vitest'
import { nextTick } from 'vue'
import { setActivePinia, createPinia } from 'pinia'
import type { AgentEvent } from '@/types/agent'
import './locales'

const mocks = vi.hoisted(() => {
  type Handler = (e: AgentEvent) => void
  const channels: { onmessage: Handler | null }[] = []
  return {
    channels,
    // 返回类型放宽 boolean | undefined：agent_approve 回填（boolean）与其它命令（忽略返回值）共用
    invoke: vi.fn(async () => undefined as boolean | undefined),
    Channel: class {
      onmessage: Handler | null = null
      constructor() {
        mocks.channels.push(this)
      }
    },
  }
})

vi.mock('@tauri-apps/api/core', () => ({
  invoke: mocks.invoke,
  Channel: mocks.Channel,
}))

vi.mock('@tauri-apps/plugin-store', () => {
  const mem = new Map<string, unknown>()
  return {
    load: () =>
      Promise.resolve({
        get: (k: string) => Promise.resolve(mem.get(k)),
        set: (k: string, v: unknown) => {
          mem.set(k, v)
          return Promise.resolve()
        },
        save: () => Promise.resolve(),
        clear: () => {
          mem.clear()
          return Promise.resolve()
        },
        onChange: () => Promise.resolve(() => {}),
      }),
  }
})

vi.mock('@/utils/tauri', () => ({ isTauri: false }))

import { useAgentChat, restorePersistedSession } from './agent'
import { config as agentConfig, setProviderModelKey } from './config'
import { config as aiProvidersConfig } from '@/runtime/ai-providers'
import { useAppStore } from '@/stores/app'

beforeEach(async () => {
  setActivePinia(createPinia())
  mocks.channels.length = 0
  mocks.invoke.mockReset()
  mocks.invoke.mockResolvedValue(undefined)

  aiProvidersConfig.providers.splice(0, aiProvidersConfig.providers.length, {
    id: 'p1',
    name: '',
    chatEndpoint: 'https://api.example.com/v1',
    models: ['m1'],
    keys: [{ id: 'k1', label: '默认', apiKey: 'sk-test' }],
    usageKind: '',
    responsesEndpoint: '',
    anthropicEndpoint: '',
  })
  agentConfig.providerModelKey = ''
  setProviderModelKey('p1::k1::m1')

  const agent = useAgentChat()
  await agent.newConversation()
})

describe('useAgentChat session 守卫', () => {
  it('旧 run 的 completed 不踩踏新 run 的 sessionId', async () => {
    const agent = useAgentChat()

    await agent.sendMessage('one')
    expect(mocks.channels).toHaveLength(1)
    const ch1 = mocks.channels[0]!
    expect(agent.isGenerating.value).toBe(true)

    await agent.abort()
    expect(agent.isGenerating.value).toBe(false)

    await agent.sendMessage('two')
    expect(mocks.channels).toHaveLength(2)
    expect(agent.isGenerating.value).toBe(true)

    // 旧 channel 迟到 completed：不得清掉新 session 的 streaming
    ch1.onmessage?.({ type: 'completed' })
    expect(agent.isGenerating.value).toBe(true)

    mocks.channels[1]!.onmessage?.({ type: 'completed' })
    expect(agent.isGenerating.value).toBe(false)
    expect(agent.status.value).toBe('ready')
  })

  it('旧 run 的 error 不改写新 run 的 status，也不改写已收尾气泡', async () => {
    const agent = useAgentChat()

    await agent.sendMessage('one')
    const ch1 = mocks.channels[0]!
    await agent.abort()

    await agent.sendMessage('two')
    expect(agent.isGenerating.value).toBe(true)

    ch1.onmessage?.({ type: 'error', message: 'old fail' })
    expect(agent.isGenerating.value).toBe(true)
    expect(agent.status.value).toBe('streaming')

    // 旧气泡已 abort finalize：晚到 error 不得再写 notice
    const firstAssistant = agent.messages.value.find((m) => m.role === 'assistant')
    expect(firstAssistant?.parts.some((p) => p.type === 'notice' && p.kind === 'aborted')).toBe(
      true,
    )
    expect(
      firstAssistant?.parts.some(
        (p) => p.type === 'notice' && p.kind === 'error' && p.text.includes('old fail'),
      ),
    ).toBe(false)

    mocks.channels[1]!.onmessage?.({ type: 'completed' })
    expect(agent.status.value).toBe('ready')
  })

  it('本 run completed 清 session 并 ready', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!
    expect(agent.isGenerating.value).toBe(true)

    ch.onmessage?.({ type: 'textDelta', text: 'ok' })
    ch.onmessage?.({ type: 'completed' })
    expect(agent.isGenerating.value).toBe(false)
    expect(agent.status.value).toBe('ready')
  })

  it('reasoningDelta 累积成 reasoning part（不回灌 LLM）', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!

    ch.onmessage?.({ type: 'reasoningDelta', text: '分析' })
    ch.onmessage?.({ type: 'reasoningDelta', text: '问题' })
    ch.onmessage?.({ type: 'textDelta', text: '回答' })
    ch.onmessage?.({ type: 'completed' })

    const assistant = agent.messages.value.find((m) => m.role === 'assistant')
    const reasoning = assistant?.parts.find((p) => p.type === 'reasoning')
    expect(reasoning && reasoning.type === 'reasoning' && reasoning.text).toBe('分析问题')
    // reasoning 不进 LLM 上下文（toLlmMessages 只取 text）
    const { toLlmMessages } = await import('./logic')
    const llm = toLlmMessages(agent.messages.value)
    expect(llm.some((m) => m.content?.includes('分析问题'))).toBe(false)
    expect(llm.some((m) => m.content === '回答')).toBe(true)
  })

  it('web_search toolResult 成功时解析 answer 摘要', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('search')
    const ch = mocks.channels[0]!

    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'web_search' })
    ch.onmessage?.({
      type: 'toolCallArgs',
      id: 'c1',
      args: { query: 'void' },
    })
    ch.onmessage?.({
      type: 'toolResult',
      id: 'c1',
      ok: true,
      output: JSON.stringify({
        answer: 'A',
        hits: [{ title: 'T', url: 'https://x', snippet: 's' }],
      }),
    })

    const assistant = agent.messages.value.find((m) => m.role === 'assistant' && m.streaming)
    const part = assistant?.parts.find((p) => p.type === 'toolCall')
    expect(part && part.type === 'toolCall' && part.parsed).toBe('A')

    ch.onmessage?.({ type: 'completed' })
  })

  it('审批：runConfig 透传 requireApproval，approvalRequest 转 awaitApproval', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('run ls')

    // 配置默认开审批，随 agent_run 透传
    expect(mocks.invoke).toHaveBeenCalledWith(
      'agent_run',
      expect.objectContaining({ config: expect.objectContaining({ requireApproval: true }) }),
    )

    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls', args: ['-la'] } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })

    expect(agent.pendingApproval.value?.id).toBe('c1')
    ch.onmessage?.({ type: 'completed' })
  })

  it('审批：放行走 agent_approve 并转 running；拒绝转 failed 由 ToolResult 收尾', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('run ls')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls' } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })

    // agent_approve 回填送达（true）
    mocks.invoke.mockResolvedValue(true)
    await agent.respondApproval('c1', true)
    expect(mocks.invoke).toHaveBeenCalledWith('agent_approve', {
      sessionId: expect.any(String),
      callId: 'c1',
      approved: true,
    })
    expect(
      agent.pendingApproval.value === undefined &&
        agent.messages.value
          .find((m) => m.streaming)
          ?.parts.some((p) => p.type === 'toolCall' && p.state === 'running'),
    ).toBe(true)

    // 拒绝：乐观置 failed，随后 Rust ToolResult(ok=false) 带拒绝说明收尾
    ch.onmessage?.({ type: 'toolCallStart', id: 'c2', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c2', args: { cmd: 'rm' } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c2' })
    await agent.respondApproval('c2', false)
    expect(mocks.invoke).toHaveBeenCalledWith('agent_approve', {
      sessionId: expect.any(String),
      callId: 'c2',
      approved: false,
    })
    ch.onmessage?.({
      type: 'toolResult',
      id: 'c2',
      ok: false,
      output: '用户拒绝了本次命令执行。',
    })
    const parts = agent.messages.value.find((m) => m.streaming)?.parts
    expect(
      parts?.some(
        (p) =>
          p.type === 'toolCall' &&
          p.id === 'c2' &&
          p.state === 'failed' &&
          p.output?.includes('拒绝'),
      ),
    ).toBe(true)

    ch.onmessage?.({ type: 'completed' })
  })

  it('审批：非 awaitApproval 态不回填；abort 时等待审批的工具标 failed', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('run ls')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls' } })

    // 无 approvalRequest（免审批模式）时仍为 running，respondApproval no-op
    mocks.invoke.mockClear()
    await agent.respondApproval('c1', true)
    expect(mocks.invoke).not.toHaveBeenCalledWith('agent_approve', expect.anything())

    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })
    await agent.abort()
    const part = agent.messages.value
      .find((m) => m.role === 'assistant')
      ?.parts.find((p) => p.type === 'toolCall' && p.id === 'c1')
    expect(part && part.type === 'toolCall' && part.state).toBe('failed')
  })

  it('审批：回填未送达（delivered=false）不转 running，收尾 failed', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('run ls')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls' } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })

    // 等待项已消失（run 结束/决策已被消费）：默认 mock resolve undefined（非 true）
    // → 视为未送达，命令不会执行，收尾 failed 而非 running
    await agent.respondApproval('c1', true)
    const part = agent.messages.value
      .find((m) => m.streaming)
      ?.parts.find((p) => p.type === 'toolCall' && p.id === 'c1')
    expect(part && part.type === 'toolCall' && part.state).toBe('failed')
  })

  it('审批：approvalRequest 弹全局确认弹窗，放行回填 agent_approve', async () => {
    const agent = useAgentChat()
    const store = useAppStore()
    await agent.sendMessage('run ls')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls', args: ['-la'] } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })
    await nextTick()

    expect(store.isDialogOpen).toBe(true)
    expect(store.dialogOptions?.message).toBe('ls -la')
    expect(store.dialogOptions?.okLabel).toBe('允许')
    expect(store.dialogOptions?.cancelLabel).toBe('拒绝')

    mocks.invoke.mockResolvedValue(true)
    store.resolveConfirm(true)
    await vi.waitFor(() => {
      expect(mocks.invoke).toHaveBeenCalledWith('agent_approve', {
        sessionId: expect.any(String),
        callId: 'c1',
        approved: true,
      })
    })
    const part = agent.messages.value
      .find((m) => m.streaming)
      ?.parts.find((p) => p.type === 'toolCall' && p.id === 'c1')
    expect(part && part.type === 'toolCall' && part.state).toBe('running')

    ch.onmessage?.({ type: 'completed' })
  })

  it('审批：中止时收掉残留审批弹窗且不回填', async () => {
    const agent = useAgentChat()
    const store = useAppStore()
    await agent.sendMessage('run ls')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'toolCallStart', id: 'c1', name: 'run_command' })
    ch.onmessage?.({ type: 'toolCallArgs', id: 'c1', args: { cmd: 'ls' } })
    ch.onmessage?.({ type: 'approvalRequest', id: 'c1' })
    await nextTick()
    expect(store.isDialogOpen).toBe(true)

    await agent.abort()
    await nextTick()
    expect(store.isDialogOpen).toBe(false)
    expect(mocks.invoke).not.toHaveBeenCalledWith('agent_approve', expect.anything())
  })

  it('abort 写入 aborted notice 并结束 streaming', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'textDelta', text: 'partial' })

    await agent.abort()
    expect(agent.isGenerating.value).toBe(false)

    const assistant = agent.messages.value.find((m) => m.role === 'assistant')
    expect(assistant?.streaming).toBeFalsy()
    const notice = assistant?.parts.find((p) => p.type === 'notice')
    expect(notice && notice.type === 'notice' && notice.kind).toBe('aborted')
    expect(notice && notice.type === 'notice' && notice.text).toBe('已停止')
  })

  it('error 写入 error notice', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'error', message: 'boom' })

    expect(agent.status.value).toBe('error')
    const assistant = agent.messages.value.find((m) => m.role === 'assistant')
    const notice = assistant?.parts.find((p) => p.type === 'notice')
    expect(notice && notice.type === 'notice' && notice.kind).toBe('error')
    expect(notice && notice.type === 'notice' && notice.text).toBe('boom')
  })

  it('轮次预算耗尽：状态行 + 正常 completed（非错误）', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!

    ch.onmessage?.({ type: 'toolTurnsExhausted', rounds: 50 })
    ch.onmessage?.({ type: 'textDelta', text: '基于已有结果作答' })
    ch.onmessage?.({ type: 'completed' })

    expect(agent.status.value).toBe('ready')
    expect(agent.isGenerating.value).toBe(false)
    const assistant = agent.messages.value.find((m) => m.role === 'assistant')
    // 状态行在收尾回答之前：两段文本不会拼进同一个 text part
    expect(assistant?.parts[0]).toMatchObject({ type: 'notice', kind: 'limit' })
    expect(assistant?.parts[1]).toEqual({ type: 'text', text: '基于已有结果作答' })
    const notice = assistant?.parts.find((p) => p.type === 'notice')
    expect(notice?.type === 'notice' ? notice.text : '').toContain('50')
  })

  it('abort 后晚到 textDelta / tool 不写入气泡', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[0]!
    ch.onmessage?.({ type: 'textDelta', text: 'partial' })
    await agent.abort()

    ch.onmessage?.({ type: 'textDelta', text: ' after-abort' })
    ch.onmessage?.({ type: 'toolCallStart', id: 'late', name: 'run_command' })
    ch.onmessage?.({ type: 'error', message: 'late error' })

    const assistant = agent.messages.value.find((m) => m.role === 'assistant')
    expect(assistant?.parts).toHaveLength(2) // text + aborted notice
    expect(assistant?.parts[0]).toEqual({ type: 'text', text: 'partial' })
    expect(assistant?.parts[1]).toMatchObject({ type: 'notice', kind: 'aborted' })
    // 晚到 error 不得再加 notice；status 已 ready（非本 run）
    expect(agent.status.value).toBe('ready')
  })

  it('体积超限时截断旧 toolCall output 和 reasoning（保留最新一轮）', async () => {
    const agent = useAgentChat()
    await agent.newConversation()

    // 手动构造超体积历史：每项 300K，total ~900K 远超 400K 上限
    const big = 'x'.repeat(300_000)
    agent.messages.value.push(
      {
        id: 'm1',
        role: 'assistant',
        parts: [
          { type: 'reasoning', text: big },
          {
            type: 'toolCall',
            id: 't1',
            name: 'run_command',
            state: 'done',
            output: big,
          },
          { type: 'text', text: 'done1' },
        ],
      },
      {
        id: 'm2',
        role: 'assistant',
        parts: [
          {
            type: 'toolCall',
            id: 't2',
            name: 'web_search',
            state: 'done',
            output: big,
          },
          { type: 'text', text: 'done2' },
        ],
      },
    )

    // 触发 trimHistory（sendMessage 内部调用）
    await agent.sendMessage('next')
    await agent.abort()

    const m1 = agent.messages.value.find((m) => m.id === 'm1')
    // 旧 reasoning 被截断（最先处理，total 从 ~900K 降到 ~600K 仍超限）
    const r1 = m1?.parts.find((p) => p.type === 'reasoning')
    expect(r1 && r1.type === 'reasoning' && r1.text.includes('已截断')).toBe(true)
    expect(r1 && r1.type === 'reasoning' && r1.text.length < 1700).toBe(true)
    // 旧 toolCall output 也被截断（total 降到 ~300K 才停）
    const t1 = m1?.parts.find((p) => p.type === 'toolCall' && p.id === 't1')
    expect(t1 && t1.type === 'toolCall' && t1.output?.includes('已截断')).toBe(true)
    expect(t1 && t1.type === 'toolCall' && (t1.output?.length ?? 0) < 1700).toBe(true)
  })
})

describe('会话持久化与重载恢复', () => {
  it('消息与 sessionId 随 config 持久化（toRef 别名），新会话清空', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')

    expect(agentConfig.messages).toHaveLength(2) // user + streaming assistant
    expect(agentConfig.sessionId).not.toBe('')

    await agent.newConversation()
    expect(agentConfig.messages).toHaveLength(0)
    expect(agentConfig.sessionId).toBe('')
  })

  it('restorePersistedSession：终结残留 streaming 并 abort 孤儿 run', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[mocks.channels.length - 1]!
    ch.onmessage?.({ type: 'textDelta', text: 'partial' })

    const orphanId = agentConfig.sessionId
    await restorePersistedSession()

    // 孤儿 session 已 abort，sessionId 清空
    expect(mocks.invoke).toHaveBeenCalledWith('agent_abort', { sessionId: orphanId })
    expect(agentConfig.sessionId).toBe('')

    // 残留 streaming 消息收尾：partial 文本保留 + aborted notice
    const assistant = agentConfig.messages.find((m) => m.role === 'assistant')
    expect(assistant?.streaming).toBeFalsy()
    expect(assistant?.parts).toEqual([
      { type: 'text', text: 'partial' },
      { type: 'notice', kind: 'aborted', text: '已停止' },
    ])

    // 幂等：二次恢复不再 abort / 加 notice
    mocks.invoke.mockClear()
    await restorePersistedSession()
    expect(mocks.invoke).not.toHaveBeenCalledWith('agent_abort', expect.anything())
    expect(assistant?.parts).toHaveLength(2)
  })

  it('restorePersistedSession：无 sessionId 时也终结残留 streaming（completed 落盘竞态）', async () => {
    const agent = useAgentChat()
    await agent.sendMessage('hi')
    const ch = mocks.channels[mocks.channels.length - 1]!
    ch.onmessage?.({ type: 'textDelta', text: 'partial' })
    // 模拟竞态：completed 已清 sessionId 落盘，但 streaming 标记的旧快照先写盘
    agentConfig.sessionId = ''
    agentConfig.messages[agentConfig.messages.length - 1]!.streaming = true

    await restorePersistedSession()

    const assistant = agentConfig.messages.find((m) => m.role === 'assistant')
    expect(assistant?.streaming).toBeFalsy()
    expect(assistant?.parts.some((p) => p.type === 'notice' && p.kind === 'aborted')).toBe(true)
  })
})
