import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { computed, nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

// 订阅二级界面 UI 契约：顶部「通用」组（添加订阅行，无图标）+ 订阅列表、激活项 accent、
// 右键/Cmd+Enter 动作面板（更新/编辑）、搜索过滤与空态。动作细节见 useSubscriptions.test.ts。
const mocks = vi.hoisted(() => ({ invoke: vi.fn() }))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/plugin-store', () => ({
  load: vi.fn().mockRejectedValue(new Error('no store')),
}))
vi.mock('@/utils/tauri', () => ({ isTauri: false }))

import '@/locales'
import '../locales'
import { config } from '../config'
import { useAppStore } from '@/stores/app'
import { useRecentsStore } from '@/stores/recents'
import { SCREEN_CONTEXT_KEY } from '@/composables/useScreenSummary'
import SubscriptionsView from './SubscriptionsView.vue'

function sub(partial: Partial<{ id: string; name: string; url: string; proxyCount: number }> = {}) {
  return {
    id: partial.id ?? 'a',
    name: partial.name ?? '',
    url: partial.url ?? 'https://s.example/sub',
    updatedAt: '',
    expiresAt: '',
    proxyCount: partial.proxyCount ?? 1,
  }
}

beforeEach(() => {
  setActivePinia(createPinia())
  mocks.invoke.mockReset()
  mocks.invoke.mockResolvedValue(undefined)
  config.subscriptions = [
    sub({
      id: 'a',
      name: '机场 A',
      url: 'https://a.example/sub',
      proxyCount: 42,
    }),
    sub({
      id: 'b',
      name: '机场 B',
      url: 'https://b.example/sub',
      proxyCount: 88,
    }),
  ]
  config.subscriptions[0]!.expiresAt = '2030-01-01T12:00:00.000Z'
  config.activeSubscriptionId = 'a'
})

const wrappers: ReturnType<typeof mount>[] = []
afterEach(() => {
  while (wrappers.length) wrappers.pop()!.unmount()
})

async function mountView() {
  const screenContext = computed(() => ({ extId: 'proxy', subview: 'subscriptions' }))
  const wrapper = mount(SubscriptionsView, {
    global: { provide: { [SCREEN_CONTEXT_KEY]: screenContext } },
  })
  wrappers.push(wrapper)
  await flushPromises()
  return wrapper
}

describe('proxy SubscriptionsView', () => {
  it('顶部「通用」组 + 订阅列表：添加订阅无图标且独占一组', async () => {
    const wrapper = await mountView()

    const headers = wrapper.findAll('.group-header')
    expect(headers).toHaveLength(2)
    expect(headers[0]!.text()).toContain('通用')
    expect(headers[1]!.text()).toContain('订阅')
    expect(headers[1]!.find('button').exists()).toBe(false)

    const rows = wrapper.findAll('[role="option"]')
    expect(rows).toHaveLength(3)
    // 添加订阅：置顶独立动作行，无图标
    expect(rows[0]!.text()).toContain('添加订阅')
    expect(rows[0]!.find('.i-ri-add-line').exists()).toBe(false)
    expect(rows[0]!.find('.fill-mist').exists()).toBe(false)
    // 其下为订阅列表
    expect(rows[1]!.text()).toContain('机场 A')
    expect(rows[1]!.text()).toContain('42 节点')
    expect(rows[1]!.text()).toContain('2030-01-01 到期')
    expect(rows[1]!.find('.text-accent').exists()).toBe(true)
    // 非激活订阅不强调
    expect(rows[2]!.find('.text-accent').exists()).toBe(false)
    // 行内不再有更新 / 编辑按钮（收敛到动作面板）
    expect(rows[2]!.find('button[title="更新订阅"]').exists()).toBe(false)
    expect(rows[2]!.find('button[title="编辑订阅"]').exists()).toBe(false)
  })

  it('右键 / Cmd+Enter 打开动作面板：更新 + 编辑；编辑进弹窗', async () => {
    const wrapper = await mountView()

    // 右键订阅行：面板弹出（Teleport 到 body）
    const rows = wrapper.findAll('[role="option"]')
    await rows[2]!.trigger('contextmenu')
    await flushPromises()
    let menu = document.querySelector('[role="menu"]')
    expect(menu?.textContent).toContain('更新订阅')
    expect(menu?.textContent).toContain('编辑订阅')

    // Esc 关闭后 Cmd+Enter 同入口重开（选中行即右键行）
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))
    await nextTick()
    expect(document.querySelector('[role="menu"]')).toBeNull()
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', metaKey: true, bubbles: true }),
    )
    await flushPromises()
    menu = document.querySelector('[role="menu"]')
    expect(menu?.textContent).toContain('编辑订阅')

    // 选中「编辑」项：打开编辑弹窗，面板收起
    const editItem = [...menu!.querySelectorAll('.menu-item')].find((el) =>
      el.textContent?.includes('编辑订阅'),
    )!
    editItem.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    await flushPromises()
    expect(document.querySelector('[role="dialog"]')?.textContent).toContain('订阅链接')
    expect(document.querySelector('[role="menu"]')).toBeNull()
  })

  it('更新中行尾 spinner：面板收起后仍有进行中反馈', async () => {
    let resolveUpdate!: (value: unknown) => void
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'proxy_update_subscription') {
        return new Promise((resolve) => {
          resolveUpdate = resolve
        })
      }
      return Promise.resolve(undefined)
    })
    const wrapper = await mountView()
    const rows = wrapper.findAll('[role="option"]')
    await rows[2]!.trigger('contextmenu')
    await flushPromises()

    const menu = document.querySelector('[role="menu"]')!
    const updateItem = [...menu.querySelectorAll('.menu-item')].find((el) =>
      el.textContent?.includes('更新订阅'),
    )!
    updateItem.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    await flushPromises()

    // 面板已收起；进行中状态由行尾 spinner 承载（原行内按钮 loading 态）
    expect(document.querySelector('[role="menu"]')).toBeNull()
    expect(rows[2]!.find('.i-ri-loader-4-line').exists()).toBe(true)

    resolveUpdate({ count: 1, expire: null, skipped: 0 })
    await flushPromises()
    expect(rows[2]!.find('.i-ri-loader-4-line').exists()).toBe(false)
  })

  it('最近使用副标题：订阅总数 + 当前激活订阅名', async () => {
    useRecentsStore().clear()
    await mountView()

    const appStore = useAppStore()
    appStore.setActiveExtension('proxy')
    appStore.openSubview('subscriptions')
    appStore.setActiveExtension(null)

    expect(useRecentsStore().views[0]).toMatchObject({
      extId: 'proxy',
      subview: 'subscriptions',
      summary: '2 个订阅 · 机场 A',
    })
  })

  it('搜索过滤命中名称/链接/添加行；无结果空态', async () => {
    const wrapper = await mountView()
    const appStore = useAppStore()

    appStore.setSearchQuery('b.example')
    await nextTick()
    let rows = wrapper.findAll('[role="option"]')
    expect(rows).toHaveLength(1)
    expect(rows[0]!.text()).toContain('机场 B')
    expect(wrapper.findAll('.group-header').map((h) => h.text())).toEqual(['订阅'])

    appStore.setSearchQuery('添加')
    await nextTick()
    rows = wrapper.findAll('[role="option"]')
    expect(rows).toHaveLength(1)
    expect(rows[0]!.text()).toContain('添加订阅')
    expect(wrapper.findAll('.group-header').map((h) => h.text())).toEqual(['通用'])

    appStore.setSearchQuery('nothing-here')
    await nextTick()
    expect(wrapper.findAll('[role="option"]')).toHaveLength(0)
    expect(wrapper.text()).toContain('无结果')
  })

  it('自动更新失败标记作为统一元信息片段（不在业务侧写间距）', async () => {
    config.subscriptions[1]!.lastError = 'timeout'
    const wrapper = await mountView()

    const marker = wrapper.findAll('span').find((el) => el.text() === '自动更新失败')!
    expect(marker.exists()).toBe(true)
    // 分隔点与间距统一由 BaseMeta（.meta-line）生成，业务标记不再携带 ml/mx 手工间距
    expect(marker.attributes('ml')).toBeUndefined()
    expect(marker.element.closest('.meta-line')).not.toBeNull()
  })

  it('添加订阅行双击打开新建弹窗（不预创建订阅项）', async () => {
    const wrapper = await mountView()
    const before = config.subscriptions.length

    const addRow = wrapper.findAll('[role="option"]').find((r) => r.text().includes('添加订阅'))!
    await addRow.trigger('dblclick')
    await nextTick()

    expect(document.querySelector('[role="dialog"]')?.textContent).toContain('添加订阅')
    expect(config.subscriptions).toHaveLength(before)
  })
})
