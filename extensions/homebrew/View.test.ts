import { describe, it, expect, beforeEach, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { KeepAlive, defineComponent, h, nextTick, ref } from 'vue'

// View.vue 的 onActivated 恢复流依赖 Tauri invoke / 事件监听 / app store，全部 mock。
// 场景核心：升级中退出（KeepAlive LRU 驱逐 → 组件销毁）后重进，
// brew_run_state 返回 Some 时应渲染列表 + 恢复运行态，而非阻断为加载态等操作结束。
const mocks = vi.hoisted(() => {
  const listeners = new Map<string, (e: { payload: unknown }) => void>()
  return {
    listeners,
    invoke: vi.fn(),
    listen: vi.fn(async (event: string, handler: (e: { payload: unknown }) => void) => {
      listeners.set(event, handler)
      return () => listeners.delete(event)
    }),
    showStatus: vi.fn(),
    openSubview: vi.fn(),
  }
})

vi.mock('@tauri-apps/api/core', () => ({
  invoke: mocks.invoke,
  Channel: class {
    onmessage: unknown = null
  },
}))
vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }))
vi.mock('@/utils/tauri', () => ({ isTauri: true }))
vi.mock('@/stores/app', () => ({
  useAppStore: () => ({
    searchQuery: '',
    showStatus: mocks.showStatus,
    openSubview: mocks.openSubview,
  }),
}))

import '@/locales'
import './locales'
import View from './View.vue'

interface BrewStatusPayload {
  version: string
  packages: {
    name: string
    kind: string
    desc: string
    version: string
    new_version: string
  }[]
  has_update: boolean
  refreshing: boolean
}

let runState: { operation: string; step: string } | null = null
let brewStatus: () => Promise<BrewStatusPayload> = () => Promise.resolve(statusPayload())

function statusPayload(): BrewStatusPayload {
  return {
    version: '4.4.0',
    packages: [
      {
        name: 'git',
        kind: 'formula',
        desc: 'Distributed VCS',
        version: '2.40.0',
        new_version: '2.43.0',
      },
    ],
    has_update: true,
    refreshing: false,
  }
}

function mountHost() {
  const show = ref(true)
  const wrapper = mount(
    defineComponent({
      setup: () => () => h(KeepAlive, () => (show.value ? h(View) : null)),
    }),
  )
  return { wrapper, show }
}

async function flush(times = 10) {
  for (let i = 0; i < times; i++) await nextTick()
}

beforeEach(() => {
  mocks.listeners.clear()
  mocks.invoke.mockReset()
  mocks.invoke.mockImplementation((cmd: string) => {
    if (cmd === 'brew_run_state') return Promise.resolve(runState)
    if (cmd === 'brew_status') return brewStatus()
    if (cmd === 'brew_services') return Promise.resolve([])
    return Promise.resolve(null)
  })
  runState = null
  brewStatus = () => Promise.resolve(statusPayload())
})

describe('homebrew View 运行态恢复', () => {
  it('空闲进入：拉数据渲染列表，无运行态', async () => {
    const { wrapper } = mountHost()
    await flush()

    expect(wrapper.text()).toContain('git')
    expect(wrapper.text()).not.toContain('加载中')
    expect(wrapper.text()).not.toContain('升级中')
    // 卸载清理：BaseList 的 document 级回车监听（执行即消费）泄漏会吞掉后续用例的回车
    wrapper.unmount()
  })

  it('升级中退出后重进：列表保持可浏览 + 按钮恢复当前步骤，不阻断为加载态', async () => {
    // 第一阶段：空闲进入（列表已拉取）
    const first = mountHost()
    await flush()
    first.wrapper.unmount()

    // 第二阶段：后台升级仍在进行，重进（全新实例，模拟 KeepAlive LRU 驱逐卸载）
    runState = { operation: 'update_upgrade', step: 'upgrade' }
    const second = mountHost()
    await flush()

    const text = second.wrapper.text()
    // 列表与状态行保持渲染（可浏览），按钮恢复显示当前步骤（逐包集不跨实例回落步骤名）
    expect(text).toContain('git')
    expect(text).toContain('Homebrew')
    expect(text).toContain('升级中')
    // 无独立进度卡
    expect(second.wrapper.find('.soft-card').exists()).toBe(false)
    expect(text).not.toContain('加载中')
    // 运行中禁用更新按钮，防重复触发
    expect(second.wrapper.html()).toContain('disabled')
    second.wrapper.unmount()
  })

  it('一键更新：逐包行尾进度条并行显示，按钮只报完成计数，完成后回常态', async () => {
    let resolveRun: () => void = () => {}
    const runPromise = new Promise<void>((r) => (resolveRun = r))
    const outdatedPayload: BrewStatusPayload = {
      version: '4.4.0',
      packages: [
        { name: 'git', kind: 'formula', desc: '', version: '2.40.0', new_version: '2.43.0' },
        { name: 'curl', kind: 'formula', desc: '', version: '8.4.0', new_version: '8.5.0' },
        { name: 'firefox', kind: 'cask', desc: '', version: '120.0', new_version: '121.0' },
      ],
      has_update: true,
      refreshing: false,
    }
    let currentPayload: BrewStatusPayload = outdatedPayload
    let fetchGate: Promise<BrewStatusPayload> | null = null
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') return fetchGate ?? Promise.resolve(currentPayload)
      if (cmd === 'brew_services') return Promise.resolve([])
      if (cmd === 'brew_run') return runPromise
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()

    const updateBtn = wrapper.findAll('button').find((b) => b.text() === '更新')
    expect(updateBtn?.exists()).toBe(true)
    await updateBtn!.trigger('click')
    await flush()

    // 点击即运行态：旋转 + 占位文案，无独立进度卡
    expect(wrapper.find('i.animate-spin').exists()).toBe(true)
    expect(wrapper.find('.soft-card').exists()).toBe(false)

    // 从 brew_run 调用参数捕获 Channel，模拟 Rust 流式事件
    const runCall = mocks.invoke.mock.calls.find((c) => c[0] === 'brew_run')
    const onEvent = (runCall?.[1] as { onEvent: { onmessage: unknown } })?.onEvent
    const fire = onEvent?.onmessage as (e: { kind: string; text: string }) => void
    const progressBars = () => wrapper.findAll('[role="progressbar"]')
    const buttonWith = (label: string) => wrapper.findAll('button').find((b) => b.text() === label)

    fire({ kind: 'step', text: 'update' })
    await flush()
    expect(wrapper.text()).toContain('刷新列表')

    fire({ kind: 'step', text: 'upgrade' })
    fire({ kind: 'line', text: '==> Upgrading 3 outdated packages:' })
    await flush()
    // 表头行不误判为包名：逐包集仍空，按钮回落步骤名、无行尾条
    expect(buttonWith('升级中')?.exists()).toBe(true)
    expect(progressBars()).toHaveLength(0)

    // 下载队列汇总表头：一行点亮全部在途包（并行下载——各行同时不定进度），
    // 按钮只显示完成计数，不出现包名
    fire({ kind: 'line', text: '==> Fetching downloads for: git, curl and firefox' })
    await flush()
    expect(progressBars()).toHaveLength(3)
    expect(progressBars().every((b) => b.attributes('aria-valuenow') === undefined)).toBe(true)
    expect(buttonWith('0/3')?.exists()).toBe(true)

    // 下载完成行（✔︎ Bottle）与旧式 Downloading/Pouring 行：同包重复点亮不新增条、
    // 不冒充完成（仍不定进度）
    fire({ kind: 'line', text: '✔︎ Bottle git (2.43.0)' })
    fire({
      kind: 'line',
      text: '==> Downloading https://ghcr.io/v2/homebrew/core/curl/blobs/sha256:9f2c',
    })
    fire({ kind: 'line', text: '==> Pouring curl--8.5.0.arm64_sonoma.bottle.tar.gz' })
    await flush()
    expect(progressBars()).toHaveLength(3)
    expect(progressBars().every((b) => b.attributes('aria-valuenow') === undefined)).toBe(true)
    // line 事件不产生任何终端输出
    expect(wrapper.text()).not.toContain('Pouring')

    // 新式 formula 🍺 行（Cellar 路径）→ git 完成即撤条脱离置顶组，以新版本回当前组正常位，
    // 按钮计数 +1、状态行待更新数递减，curl/firefox 仍在置顶组跑马
    fire({ kind: 'line', text: '🍺  /opt/homebrew/Cellar/git/2.43.0: 212 files, 12.3MB' })
    await flush()
    expect(buttonWith('1/3')?.exists()).toBe(true)
    expect(progressBars()).toHaveLength(2)
    expect(progressBars().every((b) => b.attributes('aria-valuenow') === undefined)).toBe(true)
    expect(wrapper.text()).toContain('2 项可更新')
    expect(wrapper.text()).not.toContain('2.40.0 ->')
    expect(wrapper.text().indexOf('firefox')).toBeLessThan(wrapper.text().indexOf('git'))

    // cask 完成行（🍺 <name> was successfully upgraded!）首 token 取名，同样撤条回正常位
    fire({ kind: 'line', text: '==> Upgrading Cask firefox' })
    fire({ kind: 'line', text: '🍺  firefox was successfully upgraded!' })
    await flush()
    expect(buttonWith('2/3')?.exists()).toBe(true)
    expect(progressBars()).toHaveLength(1)

    // 旧式 formula 🍺 行（🍺 <name> <old> -> <new>）同样首 token 取名；全部完成时
    // 置顶组与待更新摘要一并消失，仅剩按钮计数（计数口径为原始总数）
    fire({ kind: 'line', text: '🍺  curl 8.4.0 -> 8.5.0 (123 files)' })
    await flush()
    expect(buttonWith('3/3')?.exists()).toBe(true)
    expect(progressBars()).toHaveLength(0)
    expect(wrapper.text()).not.toContain('可更新')

    // 完成：invoke 返回后先等状态重拉落盘——fetch 在途期间按钮保持计数旋转态，不得先闪「更新」
    currentPayload = {
      ...outdatedPayload,
      packages: outdatedPayload.packages.map((p) => ({ ...p, new_version: '' })),
      has_update: false,
    }
    let resolveFetch: (v: BrewStatusPayload) => void = () => {}
    fetchGate = new Promise<BrewStatusPayload>((r) => (resolveFetch = r))
    resolveRun()
    await flush()
    expect(buttonWith('更新')).toBeUndefined()
    expect(buttonWith('3/3')?.exists()).toBe(true)
    resolveFetch(currentPayload)
    await flush()
    expect(wrapper.text()).not.toContain('升级中')
    expect(progressBars()).toHaveLength(0)
    expect(mocks.showStatus).toHaveBeenCalledWith('更新完成')
    wrapper.unmount()
  })

  it('一键更新：Bottle Manifest 行点亮在途、tap 全限定名 🍺 归一化短名匹配列表行', async () => {
    let resolveRun: () => void = () => {}
    const runPromise = new Promise<void>((r) => (resolveRun = r))
    const payload: BrewStatusPayload = {
      version: '7.0.20',
      packages: [
        { name: 'git', kind: 'formula', desc: '', version: '2.40.0', new_version: '2.43.0' },
        { name: 'node', kind: 'formula', desc: '', version: '21.6.2', new_version: '22.11.0' },
      ],
      has_update: true,
      refreshing: false,
    }
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') return Promise.resolve(payload)
      if (cmd === 'brew_services') return Promise.resolve([])
      if (cmd === 'brew_run') return runPromise
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '更新')!
      .trigger('click')
    await flush()

    const runCall = mocks.invoke.mock.calls.find((c) => c[0] === 'brew_run')
    const onEvent = (runCall?.[1] as { onEvent: { onmessage: unknown } })?.onEvent
    const fire = onEvent?.onmessage as (e: { kind: string; text: string }) => void
    const progressBars = () => wrapper.findAll('[role="progressbar"]')
    const buttonWith = (label: string) => wrapper.findAll('button').find((b) => b.text() === label)

    fire({ kind: 'step', text: 'upgrade' })
    // Bottle Manifest 行：类型两段词，name 段须取第三 token 的包名（非 "Manifest"）
    fire({ kind: 'line', text: '✔︎ Bottle Manifest node (22.11.0)' })
    await flush()
    expect(progressBars()).toHaveLength(1)
    expect(buttonWith('0/2')?.exists()).toBe(true)

    // tap 全限定名 🍺 行：首 token 含 user/tap 前缀，归一化短名后命中 node 行，
    // 完成即撤条脱离置顶组（旧版本行消失）
    fire({ kind: 'line', text: '🍺  user/tap/node 21.6.2 -> 22.11.0' })
    await flush()
    expect(buttonWith('1/2')?.exists()).toBe(true)
    expect(progressBars()).toHaveLength(0)
    expect(wrapper.text()).not.toContain('21.6.2 ->')

    resolveRun()
    await flush()
    expect(progressBars()).toHaveLength(0)
    wrapper.unmount()
  })

  it('一键更新：下载进度百分比——行尾确定进度条 + 数字、按钮字节聚合，✔︎ 撤百分比回跑马', async () => {
    let resolveRun: () => void = () => {}
    const runPromise = new Promise<void>((r) => (resolveRun = r))
    const payload: BrewStatusPayload = {
      version: '7.0.20',
      packages: [
        { name: 'git', kind: 'formula', desc: '', version: '2.40.0', new_version: '2.43.0' },
        { name: 'node', kind: 'formula', desc: '', version: '21.6.2', new_version: '22.11.0' },
      ],
      has_update: true,
      refreshing: false,
    }
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') return Promise.resolve(payload)
      if (cmd === 'brew_services') return Promise.resolve([])
      if (cmd === 'brew_run') return runPromise
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()
    await wrapper
      .findAll('button')
      .find((b) => b.text() === '更新')!
      .trigger('click')
    await flush()

    const runCall = mocks.invoke.mock.calls.find((c) => c[0] === 'brew_run')
    const onEvent = (runCall?.[1] as { onEvent: { onmessage: unknown } })?.onEvent
    const fire = onEvent?.onmessage as (e: {
      kind: string
      text: string
      progress?: {
        name: string
        percent: number | null
        fetched: number | null
        total: number | null
        phase: string
      }
    }) => void
    const progressBars = () => wrapper.findAll('[role="progressbar"]')

    fire({ kind: 'step', text: 'upgrade' })
    // 下载队列表头点亮全部在途；progress 事件无尺寸首见（percent null）→ 跑马
    fire({ kind: 'line', text: '==> Fetching downloads for: git and node' })
    fire({
      kind: 'progress',
      text: '⠋ Bottle git (2.43.0)',
      progress: { name: 'git', percent: null, fetched: null, total: null, phase: '' },
    })
    await flush()
    expect(progressBars()).toHaveLength(2)
    expect(progressBars().every((b) => b.attributes('aria-valuenow') === undefined)).toBe(true)

    // 下载进度事件（Rust 解析 brew TTY 下载行）：行尾确定进度条 + 百分比数字
    fire({
      kind: 'progress',
      text: '⠚ Bottle git (2.43.0)  ##  Downloading  40.0MB/100.0MB',
      progress: {
        name: 'git',
        percent: 40,
        fetched: 40_000_000,
        total: 100_000_000,
        phase: 'Downloading',
      },
    })
    fire({
      kind: 'progress',
      text: '⠚ Bottle node (22.11.0)  Downloading  10.0MB/ 20.0MB',
      progress: {
        name: 'node',
        percent: 50,
        fetched: 10_000_000,
        total: 20_000_000,
        phase: 'Downloading',
      },
    })
    await flush()
    // 按钮字节聚合：(40+10)MB/(100+20)MB = 41%
    expect(
      wrapper
        .findAll('button')
        .find((b) => b.text() === '41%')
        ?.exists(),
    ).toBe(true)
    // 行序即列表序（置顶组 git、node）：git 40%、node 50%
    const bars = progressBars()
    expect(bars[0]?.attributes('aria-valuenow')).toBe('40')
    expect(bars[1]?.attributes('aria-valuenow')).toBe('50')
    expect(wrapper.text()).toContain('40%')
    expect(wrapper.text()).toContain('50%')

    // ✔︎ 下载完成行：撤该包百分比条目回跑马（pour 阶段），其字节并入累计——按钮聚合
    // 单调不回跳，(40+10)/(100+20) 仍为 41%；git 行跑马、node 保持确定进度
    fire({ kind: 'line', text: '✔︎ Bottle git (2.43.0)' })
    await flush()
    const afterBars = progressBars()
    expect(afterBars[0]?.attributes('aria-valuenow')).toBeUndefined()
    expect(afterBars[1]?.attributes('aria-valuenow')).toBe('50')
    expect(
      wrapper
        .findAll('button')
        .find((b) => b.text() === '41%')
        ?.exists(),
    ).toBe(true)

    // 🍺 git 完成（脱离置顶组）+ node 下载完成撤百分比：在途条目清空 → 聚合回落
    // null → 按钮回落完成计数；全跑马
    fire({ kind: 'line', text: '🍺  /opt/homebrew/Cellar/git/2.43.0: 100 files' })
    fire({ kind: 'line', text: '✔︎ Bottle node (22.11.0)' })
    await flush()
    expect(progressBars()).toHaveLength(1)
    expect(progressBars()[0]?.attributes('aria-valuenow')).toBeUndefined()
    expect(
      wrapper
        .findAll('button')
        .find((b) => b.text() === '1/2')
        ?.exists(),
    ).toBe(true)

    // 步骤切换（cleanup）：下载残留与累计字节一并清零，聚合不跨步骤
    fire({ kind: 'step', text: 'cleanup' })
    await flush()
    expect(wrapper.findAll('button').find((b) => b.text() === '41%')).toBeUndefined()

    resolveRun()
    await flush()
    expect(progressBars()).toHaveLength(0)
    wrapper.unmount()
  })

  it('后台操作完成：brew-run-done 清运行态并重拉最新状态', async () => {
    runState = { operation: 'update_upgrade', step: 'upgrade' }
    const { wrapper } = mountHost()
    await flush()
    expect(wrapper.text()).toContain('升级中')

    runState = null
    const fresh = statusPayload()
    fresh.packages[0].new_version = ''
    fresh.has_update = false
    brewStatus = () => Promise.resolve(fresh)
    mocks.listeners.get('brew-run-done')?.({ payload: { operation: 'update_upgrade', step: '' } })
    await flush()

    expect(wrapper.text()).not.toContain('升级中')
    expect(wrapper.text()).not.toContain('2.43.0')
    wrapper.unmount()
  })

  it('查询返回过期 Some（done 事件先于响应到达）：丢弃运行态恢复，不卡死', async () => {
    runState = { operation: 'update_upgrade', step: 'upgrade' }
    // brew_run_state 响应挂起：期间 done 事件先到（事件与 invoke 响应投递通道不同，无顺序保证）
    let resolveState: (v: unknown) => void = () => {}
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return new Promise((r) => (resolveState = r))
      if (cmd === 'brew_status') return brewStatus()
      if (cmd === 'brew_services') return Promise.resolve([])
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()

    // 操作结束：done 先于查询响应到达，监听器已清态并重拉
    runState = null
    mocks.listeners.get('brew-run-done')?.({ payload: null })
    await flush()

    // 过期的 Some 响应此时才到达：不得恢复运行态
    resolveState({ operation: 'update_upgrade', step: 'upgrade' })
    await flush()

    expect(wrapper.text()).toContain('git')
    expect(wrapper.text()).not.toContain('升级中')
    wrapper.unmount()
  })

  it('恢复态拉取与完成重拉并发：过期响应不覆盖最新结果', async () => {
    runState = { operation: 'update_upgrade', step: 'upgrade' }
    // 第一轮（onActivated 恢复态拉取）挂起不返回
    let resolveFirst: (v: BrewStatusPayload) => void = () => {}
    const first = new Promise<BrewStatusPayload>((r) => {
      resolveFirst = r
    })
    brewStatus = () => first
    const { wrapper } = mountHost()
    await flush()

    // 完成事件在第一轮在途时触发第二轮（最新数据）
    runState = null
    const fresh = statusPayload()
    fresh.version = '4.5.0'
    brewStatus = () => Promise.resolve(fresh)
    mocks.listeners.get('brew-run-done')?.({ payload: null })
    await flush()
    expect(wrapper.text()).toContain('4.5.0')

    // 过期的第一轮此时才返回：旧数据不得落盘
    resolveFirst(statusPayload())
    await flush()
    expect(wrapper.text()).toContain('4.5.0')
    expect(wrapper.text()).not.toContain('加载中')
    wrapper.unmount()
  })

  it('后台元数据刷新完成：fetch 在途按钮保持旋转不闪消失，落盘新状态后恢复更新按钮', async () => {
    // 时间线：进入视图时元数据陈旧（旧元数据下无 outdated）→ 后台 brew update
    // → done → 重拉返回新元数据（有 outdated）。fetch 在途期间按钮保持「刷新列表」
    // 旋转态（不先闪「更新」也不消失），落盘 has_update=true 后按钮为「更新」。
    let doneFired = false
    let resolveFresh: (v: BrewStatusPayload) => void = () => {}
    const freshStatusPromise = new Promise<BrewStatusPayload>((r) => {
      resolveFresh = r
    })
    const stalePayload: BrewStatusPayload = {
      version: '4.4.0',
      packages: [{ name: 'git', kind: 'formula', desc: '', version: '2.40.0', new_version: '' }],
      has_update: false,
      refreshing: true,
    }
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_services') return Promise.resolve([])
      if (cmd === 'brew_status') {
        if (!doneFired) return Promise.resolve(stalePayload)
        return freshStatusPromise
      }
      return Promise.resolve(null)
    })

    const { wrapper } = mountHost()
    await flush()
    // 后台刷新中：按钮旋转显示「刷新列表」
    expect(wrapper.text()).toContain('刷新列表')

    // 后台 update 完成：done 触发重拉但运行态不清（fetch 在途按钮不闪消失、不闪「更新」）
    doneFired = true
    mocks.listeners.get('brew-run-done')?.({ payload: null })
    await flush()
    expect(wrapper.text()).toContain('刷新列表')
    expect(wrapper.findAll('button').some((b) => b.text() === '更新')).toBe(false)

    // 新元数据落盘：有 outdated → 按钮必须恢复为「更新」
    resolveFresh({
      version: '4.4.0',
      packages: [
        { name: 'git', kind: 'formula', desc: '', version: '2.40.0', new_version: '2.43.0' },
      ],
      has_update: true,
      refreshing: false,
    })
    await flush()
    // 精确断言按钮文案（「可更新」分组也含「更新」子串，须用按钮元素文本反证）
    const updateBtn = wrapper.findAll('button').find((b) => b.text() === '更新')
    expect(updateBtn?.exists()).toBe(true)
    wrapper.unmount()
  })

  it('详情返回列表（KeepAlive 重激活）：重拉在途保留缓存列表，不闪 spinner', async () => {
    let hang = false
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') {
        if (!hang) return Promise.resolve(statusPayload())
        return new Promise<BrewStatusPayload>(() => {})
      }
      if (cmd === 'brew_services') return Promise.resolve([])
      return Promise.resolve(null)
    })
    const { wrapper, show } = mountHost()
    await flush()
    expect(wrapper.text()).toContain('git')

    // 模拟进详情（列表 deactivate）再返回：重拉挂起在途，缓存列表应保持可见
    show.value = false
    await flush()
    hang = true
    show.value = true
    await flush()
    expect(wrapper.text()).toContain('git')
    wrapper.unmount()
  })
})

describe('homebrew View 界面', () => {
  it('服务行无左侧图标、启停按钮为正常按钮组件；有更新的包名不带强调色', async () => {
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') return Promise.resolve(statusPayload())
      if (cmd === 'brew_services') return Promise.resolve([{ name: 'redis', status: 'started' }])
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()

    // 服务行左侧图标已移除
    expect(wrapper.html()).not.toContain('i-ri-flashlight-line')
    expect(wrapper.html()).not.toContain('i-ri-shut-down-line')
    // 右侧按钮走正常按钮组件（soft-chip 面，非 ghost 覆写），图标同为满幅圆形线稿（视觉等大）
    const stop = wrapper.find('[title="停止"]')
    expect(stop.exists()).toBe(true)
    expect(stop.classes()).toContain('soft-chip')
    expect(stop.classes()).not.toContain('ui-btn-ghost')
    expect(stop.classes()).not.toContain('!w-7')
    expect(stop.find('i').classes()).toContain('i-ri-stop-circle-line')
    expect(wrapper.find('[title="重启"] i').classes()).toContain('i-ri-restart-line')
    // 有更新的包名标题不带 accent 色，版本号告警色保留
    const gitTitle = wrapper.findAll('div').find((d) => d.text() === 'git')
    expect(gitTitle?.classes()).not.toContain('text-accent')
    expect(wrapper.html()).toContain('text-warning')
    wrapper.unmount()
  })

  it('服务行回车：进入包详情，不触发启停', async () => {
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status') return Promise.resolve(statusPayload())
      if (cmd === 'brew_services')
        return Promise.resolve([
          { name: 'redis', status: 'started' },
          { name: 'postgresql@16', status: 'stopped' },
        ])
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()

    // 选中下移两步到首个服务行（redis，不在包列表中 → formula 兜底；
    // 中间隔置顶「可更新」组的 git 行）后回车
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))
    await flush()
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await flush()

    expect(mocks.openSubview).toHaveBeenCalledWith('detail', false)
    expect(JSON.parse(sessionStorage.getItem('homebrew:detail') ?? '{}')).toMatchObject({
      name: 'redis',
      kind: 'formula',
    })
    expect(mocks.invoke).not.toHaveBeenCalledWith('brew_run', expect.anything())
    wrapper.unmount()
  })

  it('有更新的包置顶成组：紧跟状态行，不重复留在 formula/cask 组', async () => {
    mocks.invoke.mockImplementation((cmd: string) => {
      if (cmd === 'brew_run_state') return Promise.resolve(null)
      if (cmd === 'brew_status')
        return Promise.resolve<BrewStatusPayload>({
          version: '4.4.0',
          packages: [
            { name: 'a-shell', kind: 'formula', desc: '', version: '1.0.0', new_version: '' },
            {
              name: 'git',
              kind: 'formula',
              desc: 'Distributed VCS',
              version: '2.40.0',
              new_version: '2.43.0',
            },
            { name: 'zebra', kind: 'cask', desc: '', version: '3.0', new_version: '3.1' },
          ],
          has_update: true,
          refreshing: false,
        })
      if (cmd === 'brew_services') return Promise.resolve([{ name: 'redis', status: 'started' }])
      return Promise.resolve(null)
    })
    const { wrapper } = mountHost()
    await flush()

    // 顺序：状态行 → 可更新组（git、zebra，formula→cask 保持原相对序）→ 服务组（redis）→ Formulae（a-shell）
    const text = wrapper.text()
    expect(text.indexOf('可更新')).toBeLessThan(text.indexOf('git'))
    expect(text.indexOf('git')).toBeLessThan(text.indexOf('zebra'))
    expect(text.indexOf('zebra')).toBeLessThan(text.indexOf('redis'))
    expect(text.indexOf('redis')).toBeLessThan(text.indexOf('a-shell'))
    // 不重复：git 仅出现一次（不在 Formulae 组再出现）
    expect(text.split('git').length - 1).toBe(1)
    wrapper.unmount()
  })
})
