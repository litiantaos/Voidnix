import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { defineComponent, h, nextTick } from 'vue'
import { createPinia, setActivePinia } from 'pinia'

const listeners = vi.hoisted(() => new Map<string, (e: { payload: unknown }) => void>())

// Mock Tauri APIs：invoke 按命令分派最小返回；Channel/事件流仅需可构造
vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
    listeners.set(event, handler)
    return () => listeners.delete(event)
  }),
}))
// plugin-store 不可达：defineConfig 纯内存（backfill/持久化静默失败），config 单例可控
vi.mock('@tauri-apps/plugin-store', () => ({
  load: vi.fn().mockRejectedValue(new Error('no store')),
}))
// isTauri=false 跳过模块级 preload（preloaded 状态不受跨用例 invoke 影响）
vi.mock('@/utils/tauri', () => ({
  isTauri: false,
}))

import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { useAppStore } from '@/stores/app'
import { config } from './config'
import { useProxyPanel } from './useProxyPanel'

/// 累积 wrapper：afterEach 统一 unmount，清理 onMounted/onUnmounted 注册的 listener
const mountedWrappers: ReturnType<typeof mount>[] = []

/// mount 后等 onMounted 异步链（listen 注册 + is_proxy_enabled 权威复核）走完再返回，
/// 消除复核回写与 toggle 赋值的微任务交错（真实 app 中预加载启动早期已完成，无此交错）
async function mountPanel() {
  let panel!: ReturnType<typeof useProxyPanel>
  const TestComp = defineComponent({
    setup() {
      panel = useProxyPanel()
      return () => h('div')
    },
  })
  mountedWrappers.push(mount(TestComp))
  await flushPromises()
  return panel
}

function setProxyInvocations() {
  return vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === CMD.setProxyEnabled)
}

beforeEach(() => {
  listeners.clear()
})

describe('useProxyPanel toggleEnabled 首启确认（只弹一次）', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    config.tunConfirmed = false
    config.secret = 'test-secret'
    vi.mocked(invoke).mockImplementation((async (cmd: string) => {
      if (cmd === CMD.proxyGetProxies) return { proxies: {} }
      if (cmd === CMD.isProxyEnabled) return false
      return undefined
    }) as unknown as typeof invoke)
  })
  afterEach(() => {
    while (mountedWrappers.length) mountedWrappers.pop()!.unmount()
  })

  it('未确认时取消：不开启不置位，下次开启仍会弹', async () => {
    const appStore = useAppStore()
    const confirmSpy = vi.spyOn(appStore, 'showConfirm').mockResolvedValue(false)
    const panel = await mountPanel()

    await panel.toggleEnabled()
    await flushPromises()

    expect(confirmSpy).toHaveBeenCalledTimes(1)
    expect(setProxyInvocations()).toHaveLength(0)
    expect(config.tunConfirmed).toBe(false)
  })

  it('未确认时同意：弹一次确认，置位并调 setProxyEnabled', async () => {
    const appStore = useAppStore()
    const confirmSpy = vi.spyOn(appStore, 'showConfirm').mockResolvedValue(true)
    const panel = await mountPanel()

    await panel.toggleEnabled()
    await flushPromises()

    expect(confirmSpy).toHaveBeenCalledTimes(1)
    expect(config.tunConfirmed).toBe(true)
    expect(setProxyInvocations()).toHaveLength(1)
    expect(setProxyInvocations()[0]![1]).toMatchObject({ enabled: true })
  })

  it('已确认后开关：不再弹确认，直接走 setProxyEnabled', async () => {
    const appStore = useAppStore()
    const confirmSpy = vi.spyOn(appStore, 'showConfirm').mockResolvedValue(true)
    config.tunConfirmed = true
    const panel = await mountPanel()

    // 两次 toggle 必然一开一关（初始方向不依赖前序用例的 preloaded 残留）：
    // 已确认后全程零首启弹窗
    await panel.toggleEnabled()
    await flushPromises()
    await panel.toggleEnabled()
    await flushPromises()

    expect(confirmSpy).not.toHaveBeenCalled()
    expect(config.tunConfirmed).toBe(true)
    const dirs = setProxyInvocations().map(([, a]) => (a as { enabled: boolean }).enabled)
    expect(dirs).toHaveLength(2)
    expect(dirs).toContain(true)
    expect(dirs).toContain(false)
  })
})

describe('开启代理（主操作）', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    config.tunConfirmed = true
    config.secret = 'test-secret'
    vi.mocked(invoke).mockImplementation((async (cmd: string) => {
      if (cmd === CMD.proxyGetProxies) return { proxies: {} }
      if (cmd === CMD.isProxyEnabled) return false
      return undefined
    }) as unknown as typeof invoke)
  })
  afterEach(() => {
    while (mountedWrappers.length) mountedWrappers.pop()!.unmount()
  })

  it('有核心新版时回车仍开启代理，不触发核心更新', async () => {
    const panel = await mountPanel()
    panel.coreStatus.value = { downloaded: true, version: 'v1.19.7', downloading: false }
    panel.updateInfo.value = { hasUpdate: true, current: 'v1.19.7', latest: 'v1.19.9' }

    panel.onExecute({ type: 'enabled', group: '代理' })
    await flushPromises()

    expect(setProxyInvocations()).toHaveLength(1)
    expect(setProxyInvocations()[0]![1]).toMatchObject({ enabled: true })
    expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === CMD.proxyUpdateCore)).toBe(false)
  })
})

describe('菜单栏节点切换事件', () => {
  beforeEach(() => {
    setActivePinia(createPinia())
    vi.clearAllMocks()
    let getCalls = 0
    vi.mocked(invoke).mockImplementation((async (cmd: string) => {
      if (cmd === CMD.proxyGetProxies) {
        getCalls += 1
        // 首次返回节点列表；后续挂起，观察乐观选中不被立即回写
        if (getCalls === 1) {
          return {
            proxies: {
              节点选择: {
                name: '节点选择',
                type: 'Selector',
                all: ['HK-1', 'US-1'],
                now: 'HK-1',
              },
              'HK-1': { name: 'HK-1', type: 'Shadowsocks', history: [] },
              'US-1': { name: 'US-1', type: 'Vmess', history: [] },
            },
          }
        }
        return new Promise(() => {})
      }
      if (cmd === CMD.isProxyEnabled) return false
      if (cmd === CMD.proxyNodeDetails) return {}
      return undefined
    }) as unknown as typeof invoke)
  })
  afterEach(() => {
    while (mountedWrappers.length) mountedWrappers.pop()!.unmount()
  })

  it('proxy-node-selected 字符串 payload：乐观选中对应节点', async () => {
    const panel = await mountPanel()
    // isTauri=false 跳过预加载 → 用事件触发首次节点加载
    listeners.get('proxy-enabled')?.({ payload: true })
    await flushPromises()

    expect(panel.nodes.value.find((n) => n.name === 'HK-1')?.selected).toBe(true)

    // 菜单栏切节点：payload 为节点名字符串（Rust 侧同契约）；后续 GET 挂起，
    // 观察乐观标记本身而非等 loadProxies 回写
    listeners.get('proxy-node-selected')?.({ payload: 'US-1' })
    await nextTick()

    expect(panel.nodes.value.find((n) => n.name === 'US-1')?.selected).toBe(true)
    expect(panel.nodes.value.find((n) => n.name === 'HK-1')?.selected).toBe(false)
  })
})
