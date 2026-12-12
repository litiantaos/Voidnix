import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { KeepAlive, defineComponent, h, ref } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

// 用量是实时数据：每次进入扩展（KeepAlive 首挂载/重进均触发 activated）拉最新，
// 窗口唤起获焦（window-focused，回调自带 activeExtId 激活判断）补刷，失活期跳过；
// 配置指纹变化（改 Key / 端点）同样重拉。回归起点：断网进入失败后联网重进，
// 错误驻留缓存永不刷新。
const mocks = vi.hoisted(() => {
  const memStore = new Map<string, unknown>()
  return {
    storeGet: vi.fn((k: string) => Promise.resolve(memStore.get(k))),
    storeSet: vi.fn((k: string, v: unknown) => {
      memStore.set(k, v)
      return Promise.resolve()
    }),
    storeSave: vi.fn(() => Promise.resolve()),
    storeOnChange: vi.fn(() => Promise.resolve(() => {})),
    invoke: vi.fn(),
  }
})

vi.mock('@tauri-apps/plugin-store', () => ({
  load: () =>
    Promise.resolve({
      get: mocks.storeGet,
      set: mocks.storeSet,
      save: mocks.storeSave,
      onChange: mocks.storeOnChange,
    }),
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))

import '@/locales'
import './locales'
import { useAppStore } from '@/stores/app'
import { config, type AiProvider } from '@/runtime/ai-providers'
import View from './View.vue'

/** 可切换的配额拉取结果：reject 模拟断网，resolve 模拟联网成功 */
let quota: () => Promise<unknown> = () => Promise.resolve(quotaPayload())

function quotaPayload() {
  const reset = Date.now() + 2 * 3_600_000
  return {
    level: 'MAX',
    fiveHour: { percentage: 61, nextResetTime: reset },
    weekly: { percentage: 24, nextResetTime: reset + 5 * 86_400_000 },
    totalCalls: 10,
    totalTokens: 1_200_000,
    tokensSeries: [1, 2, 3],
    error: null,
  }
}

const zhipuProvider: AiProvider = {
  id: 'zp',
  name: '',
  chatEndpoint: 'https://open.bigmodel.cn/api/coding/paas/v4',
  responsesEndpoint: '',
  anthropicEndpoint: '',
  models: ['glm-5.3'],
  keys: [{ id: 'k1', label: '默认', apiKey: 'sk-zhipu-key' }],
  usageKind: '',
}

const deepseekProvider: AiProvider = {
  id: 'ds',
  name: 'DeepSeek',
  chatEndpoint: 'https://api.deepseek.com/v1',
  responsesEndpoint: '',
  anthropicEndpoint: '',
  models: ['deepseek-chat'],
  keys: [{ id: 'd1', label: '主号', apiKey: 'sk-deepseek-key' }],
  usageKind: '',
}

/** 无用量监控（OpenAI 兼容等）：副标题 = 脱敏 Key 单独行（与改版前一致），无加载态 */
const plainProvider: AiProvider = {
  id: 'oa',
  name: 'OpenRouter',
  chatEndpoint: 'https://openrouter.ai/api/v1',
  responsesEndpoint: '',
  anthropicEndpoint: '',
  models: ['gpt-5'],
  keys: [{ id: 'o1', label: '聚合 Key', apiKey: 'sk-zhipu-key' }],
  usageKind: '',
}

/** KeepAlive 宿主 + activeExtId 同步（真实 app 中 MainView 激活扩展时两者一体变化） */
const mountedHosts: { wrapper: ReturnType<typeof mount> }[] = []

function mountHost() {
  const appStore = useAppStore()
  const show = ref(true)
  appStore.activeExtId = 'ai-providers'
  const wrapper = mount(
    defineComponent({
      setup: () => () => h(KeepAlive, () => (show.value ? h(View) : null)),
    }),
  )
  const leave = () => {
    show.value = false
    appStore.activeExtId = null
  }
  const reenter = () => {
    appStore.activeExtId = 'ai-providers'
    show.value = true
  }
  const host = { wrapper, leave, reenter }
  mountedHosts.push(host)
  return host
}

beforeEach(() => {
  setActivePinia(createPinia())
  mocks.invoke.mockReset()
  mocks.invoke.mockImplementation((cmd: string) => {
    if (cmd === 'ai_providers_zhipu_quota') return quota()
    return Promise.resolve(null)
  })
  config.providers.splice(0, config.providers.length, structuredClone(zhipuProvider))
  quota = () => Promise.resolve(quotaPayload())
})

afterEach(() => {
  // 断言失败也卸载，防泄漏组件的指纹 watch 看到共享 config 变更虚增后续用例的 invoke 计数
  while (mountedHosts.length) mountedHosts.pop()!.wrapper.unmount()
})

describe('ai-providers View 每次进入拉最新', () => {
  it('断网拉取失败后联网重进（KeepAlive 激活，不重挂载）重拉自愈', async () => {
    quota = () => Promise.reject('网络不可达')
    const { wrapper, leave, reenter } = mountHost()
    await flushPromises()
    expect(wrapper.text()).toContain('网络不可达')
    expect(mocks.invoke).toHaveBeenCalledTimes(1)

    quota = () => Promise.resolve(quotaPayload())
    leave()
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledTimes(1)
    reenter()
    await flushPromises()

    expect(mocks.invoke).toHaveBeenCalledTimes(2)
    expect(wrapper.text()).not.toContain('网络不可达')
    expect(wrapper.text()).toContain('MAX')
    expect(wrapper.text()).toContain('61%')
  })

  it('智谱失败态与 DeepSeek 同款行内：传输类长错误收敛短语 + 原文 tooltip，无卡面板占位', async () => {
    const raw =
      '请求失败: error sending request for url (https://open.bigmodel.cn/api/monitor/usage/quota/limit)'
    quota = () => Promise.reject(raw)
    const { wrapper } = mountHost()
    await flushPromises()

    const row = wrapper.find('[role="option"]')
    // 统一行内形态：无卡、无档位标签，key 段 + danger 错误段同一 BaseMeta 行
    expect(row.find('.usage-card').exists()).toBe(false)
    expect(row.find('.plan-tag').exists()).toBe(false)
    expect(row.find('.usage-error').exists()).toBe(true)
    expect(row.find('.usage-error').text()).toBe('网络请求失败')
    expect(row.find('.usage-error').attributes('title')).toBe(raw)
  })

  it('短错误原文直显（不做前缀收敛）', async () => {
    quota = () => Promise.resolve({ level: 'unknown', error: 'API Key 无效' })
    const { wrapper } = mountHost()
    await flushPromises()
    expect(wrapper.find('.usage-error').text()).toBe('API Key 无效')
  })

  it('用量卡片：5h/7d 阈值卡 + 30d 计数曲线卡，无动作键帽遮罩', async () => {
    const { wrapper } = mountHost()
    await flushPromises()

    const row = wrapper.find('[role="option"]')
    expect(row.find('.plan-tag').text()).toBe('MAX')
    expect(row.find('.usage-key').text()).toBe('sk-zhi…-key')

    // 三张卡：5h / 周 / 30d；前两张带阈值条，30d 卡是计数 + 曲线
    const cards = row.findAll('.usage-card')
    expect(cards).toHaveLength(3)
    expect(cards[0]!.find('[role="progressbar"]').attributes('aria-valuenow')).toBe('61')
    expect(cards[1]!.find('[role="progressbar"]').attributes('aria-valuenow')).toBe('24')
    expect(cards[2]!.find('[role="progressbar"]').exists()).toBe(false)
    expect(cards[0]!.text()).toContain('5h')
    expect(cards[1]!.text()).toContain('7d')
    // 数值与单位同档同行（全卡统一副标题 12px 档，% 紧贴、词型单位自然词距）
    expect(cards[0]!.find('.usage-card-value').text()).toBe('61%')
    expect(cards[2]!.find('.usage-card-value').text()).toBe('1.2M tokens')
    expect(cards[2]!.attributes('title')).toContain('10 次')
    // 紧凑倒计时 caption（时钟图标 + 短值，无「…后重置」长文案）
    expect(cards[0]!.find('.usage-card-caption').text()).toBe('2h')
    expect(cards[1]!.find('.usage-card-caption').text()).toBe('5.1d')
    expect(row.find('.usage-card-chart svg').exists()).toBe(true)

    // Cmd+Enter 键帽恢复常挂（键帽为悬浮层，scrim 模糊行尾，内容不预留车道）
    expect(wrapper.find('.action-menu-hint').exists()).toBe(true)
  })

  it('缺重置时间：倒计时 caption 落横杠空态（卡不塌陷、无时钟图标）', async () => {
    quota = () =>
      Promise.resolve({
        level: 'MAX',
        fiveHour: { percentage: 61, nextResetTime: 0 },
        totalTokens: 1_200_000,
        tokensSeries: [1, 2, 3],
        error: null,
      })
    const { wrapper } = mountHost()
    await flushPromises()

    const card = wrapper.find('[role="option"]')!.find('.usage-card')
    expect(card.exists()).toBe(true)
    const caption = card.find('.usage-card-caption')
    expect(caption.exists()).toBe(true)
    expect(caption.text()).toBe('—')
    expect(caption.find('i').exists()).toBe(false)
  })

  it('窗口部分缺失：网格列随实际卡数收缩不留空洞；仅 30d 数据也能出卡', async () => {
    // 周窗口缺失：两卡两列，30d 卡自然落在第 2 列（无 gridColumn 定位、无空洞）
    quota = () =>
      Promise.resolve({
        level: 'MAX',
        fiveHour: { percentage: 61, nextResetTime: Date.now() + 3_600_000 },
        totalCalls: 10,
        totalTokens: 1_200_000,
        tokensSeries: [1, 2, 3],
        error: null,
      })
    const { wrapper } = mountHost()
    await flushPromises()

    let row = wrapper.find('[role="option"]')
    let cards = row.findAll('.usage-card')
    expect(cards).toHaveLength(2)
    expect(cards[1]!.classes()).toContain('usage-card-30d')
    const gridStyle = row.find('.usage-cards').attributes('style') ?? ''
    expect(gridStyle).toContain('minmax(0, 1fr)')
    expect(gridStyle).toContain('minmax(0, 1.35fr)')
    expect(gridStyle.match(/minmax/g)).toHaveLength(2)

    // 两个窗口全缺但 30d 用量在：单卡满宽（此前该形态副标题整行落空、数据被丢弃）
    quota = () =>
      Promise.resolve({
        level: 'unknown',
        totalCalls: 5,
        totalTokens: 240_000,
        tokensSeries: [1, 2, 3],
        error: null,
      })
    window.dispatchEvent(new Event('window-focused'))
    await flushPromises()
    row = wrapper.find('[role="option"]')
    cards = row.findAll('.usage-card')
    expect(cards).toHaveLength(1)
    expect(cards[0]!.classes()).toContain('usage-card-30d')
    expect(cards[0]!.find('.usage-card-value').text()).toBe('240K tokens')
    expect((row.find('.usage-cards').attributes('style') ?? '').match(/minmax/g)).toHaveLength(1)

    // 空配额响应（无窗口也无用量）：行内只剩 key 段（无卡无状态段）
    quota = () => Promise.resolve({ level: 'unknown', error: null })
    window.dispatchEvent(new Event('window-focused'))
    await flushPromises()
    row = wrapper.find('[role="option"]')
    expect(row.find('.usage-card').exists()).toBe(false)
    expect(row.find('.usage-state').exists()).toBe(false)
  })

  it('首次拉取无缓存：加载态 → 数据到达原地替换', async () => {
    let resolveQuota!: (value: unknown) => void
    quota = () =>
      new Promise((resolve) => {
        resolveQuota = resolve
      })
    const { wrapper } = mountHost()
    await flushPromises()
    expect(wrapper.text()).toContain('获取中…')

    resolveQuota(quotaPayload())
    await flushPromises()
    expect(wrapper.text()).not.toContain('获取中…')
    expect(wrapper.text()).toContain('MAX')
    expect(wrapper.findAll('[role="progressbar"]')).toHaveLength(2)
  })

  it('DeepSeek：行内余额（BaseMeta 分段，货币符号与数字同款）；余额不足 danger 段，拆分进 tooltip', async () => {
    config.providers.splice(0, config.providers.length, structuredClone(deepseekProvider))
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'ai_providers_deepseek_balance') {
        return Promise.resolve({
          isAvailable: false,
          balanceInfos: [
            {
              currency: 'CNY',
              totalBalance: '0.00',
              grantedBalance: '0.00',
              toppedUpBalance: '0.00',
            },
          ],
        })
      }
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flushPromises()

    const row = wrapper.find('[role="option"]')
    // 单值不做卡面板：BaseMeta 行内分段，分隔点由规范机制生成
    expect(row.find('.usage-card').exists()).toBe(false)
    const meta = row.find('.meta-line')
    expect(meta.exists()).toBe(true)
    // 金额整体同款（符号不再弱化分段）
    expect(row.find('.usage-balance-main').text()).toBe('¥0.00')
    expect(row.find('.usage-balance-symbol').exists()).toBe(false)
    expect(row.find('.usage-balance-status').text()).toBe('余额不足')
    // 充值 / 赠送拆分不在行内，悬停 tooltip 承载（状态段 + 拆分）
    expect(meta.attributes('title')).toContain('余额不足')
    expect(meta.attributes('title')).toContain('充值')
    expect(row.find('[role="progressbar"]').exists()).toBe(false)
    expect(row.find('svg').exists()).toBe(false)
  })

  it('无用量提供商：副标题 = 脱敏 Key 单独行，零网络请求零加载态', async () => {
    config.providers.splice(0, config.providers.length, structuredClone(plainProvider))
    const { wrapper } = mountHost()
    await flushPromises()

    const row = wrapper.find('[role="option"]')
    expect(row.find('.usage-key').text()).toBe('sk-zhi…-key')
    expect(row.find('.usage-card').exists()).toBe(false)
    expect(row.find('.usage-state').exists()).toBe(false)
    expect(wrapper.text()).not.toContain('获取中')
    // 无监控端点不派发用量命令
    expect(mocks.invoke).not.toHaveBeenCalled()
  })

  it('窗口唤起获焦（视图保持激活）补刷拉最新；失活期获焦跳过', async () => {
    const { wrapper, leave } = mountHost()
    await flushPromises()
    expect(wrapper.text()).toContain('MAX')
    expect(mocks.invoke).toHaveBeenCalledTimes(1)

    window.dispatchEvent(new Event('window-focused'))
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledTimes(2)

    // 失活期（其它界面获焦）：监听常驻但激活判断跳过
    leave()
    await flushPromises()
    window.dispatchEvent(new Event('window-focused'))
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledTimes(2)
  })

  it('配置指纹变化（改 Key）重拉', async () => {
    const { wrapper } = mountHost()
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledTimes(1)

    config.providers[0]!.keys[0]!.apiKey = 'sk-2'
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledTimes(2)
    expect(wrapper.text()).toContain('MAX')
  })
})
