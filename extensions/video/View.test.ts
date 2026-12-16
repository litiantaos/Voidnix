import { describe, it, expect, vi, beforeEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'

// View 契约：
// - 「通用」组仅两行（模式 / 视频文件），处理态任务行已撤销；
// - 视频文件行标题 = 当前模式；副标题始终是核心版本（同 proxy），行尾未选「选择文件」/
//   已选「开始」/ 进度 + 取消，完成后满进度闪现 600ms 再清空；
// - 已选视频面板（soft-card）在列表上方，支持清空 / 添加 / 逐项移除。
// 另覆盖终态双投递（Channel + 全局 video-job-event）只弹一次 toast。

const { handlers, jobSnapshot, coreStatus, pickResult } = vi.hoisted(() => ({
  handlers: {} as Record<string, (e: { payload: unknown }) => void>,
  jobSnapshot: { busy: false, lastOutput: null, lastError: null, lastPercent: 0 },
  coreStatus: { available: true, source: 'test', version: '7.1', downloading: false },
  pickResult: [] as string[],
}))

vi.mock('@tauri-apps/api/core', () => {
  // Channel 仅承载 onmessage 回调（组件赋值后测试直接调用即 Channel 投递）
  class Channel<T = unknown> {
    onmessage: ((msg: T) => void) | null = null
  }
  return { invoke: vi.fn(), Channel }
})
vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (name: string, cb: (e: { payload: unknown }) => void) => {
    handlers[name] = cb
    return () => {}
  }),
}))
// 配置存储不可用（纯单测环境）：避免 config 加载走真实 invoke 报错刷屏
vi.mock('@tauri-apps/plugin-store', () => ({
  load: vi.fn().mockRejectedValue(new Error('no store')),
}))

import { useAppStore } from '@/stores/app'

beforeEach(() => {
  setActivePinia(createPinia())
  vi.clearAllMocks()
  for (const k of Object.keys(handlers)) delete handlers[k]
  jobSnapshot.busy = false
  jobSnapshot.lastPercent = 0
  coreStatus.available = true
  coreStatus.version = '7.1'
  coreStatus.downloading = false
  pickResult.length = 0
  vi.resetModules()
})

/** 重置模块注册表后加载全新模块状态（st 模块级 reactive 跨测试隔离）。 */
async function setup() {
  // resetModules 后重新注册框架文案（本文件 beforeEach 会重置模块注册表）
  await import('@/locales')
  const { invoke } = await import('@tauri-apps/api/core')
  const { default: View } = await import('./View.vue')
  const { pendingInputPaths } = await import('./index')
  const invokeMock = vi.mocked(invoke)
  invokeMock.mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'video_core_status':
      case 'video_ensure_core':
        // 返回新对象（真实 IPC 每次反序列化新值）：同引用回填不会触发 Vue 更新
        return { ...coreStatus }
      case 'video_probe':
        return {
          path: '',
          durationSecs: 60,
          width: 1920,
          height: 1080,
          videoCodec: 'h264',
          audioCodec: 'aac',
          sizeBytes: 1048576,
          container: 'mp4',
        }
      case 'video_job_status':
        return jobSnapshot
      case 'pick_files':
        return pickResult
      case 'pick_directory':
        return '/Users/me/Desktop/out'
      default:
        return undefined
    }
  })
  const wrapper = mount(View, { attachTo: document.body })
  await flush()
  return { wrapper, invokeMock, pendingInputPaths }
}

async function flush(times = 6) {
  for (let i = 0; i < times; i++) await nextTick()
  await flushPromises()
}

/** 经跨扩展投递选中文件（finder-ext 同路径）。 */
async function selectFiles(ctx: Awaited<ReturnType<typeof setup>>, paths: string[]) {
  ctx.pendingInputPaths.value = paths
  await flush()
}

function sourceRow(ctx: Awaited<ReturnType<typeof setup>>) {
  return ctx.wrapper.find('#si-source')
}

function panel(ctx: Awaited<ReturnType<typeof setup>>) {
  return ctx.wrapper.find('section.soft-card')
}

/** 选文件并点开始，返回 video_run 捕获的 Channel（模拟 Rust 侧事件源）。 */
async function startRun(ctx: Awaited<ReturnType<typeof setup>>): Promise<(ev: unknown) => void> {
  await selectFiles(ctx, ['/tmp/a.mp4'])
  const start = sourceRow(ctx)
    .findAll('button')
    .find((b) => b.text() === '开始')
  expect(start).toBeTruthy()
  await start!.trigger('click')
  await flush()
  const call = ctx.invokeMock.mock.calls.find(([c]) => c === 'video_run')
  const channel = (call![1] as { onEvent: { onmessage: (ev: unknown) => void } }).onEvent
  return (ev) => channel.onmessage(ev)
}

describe('video 已选视频面板与通用组', () => {
  it('通用组两行：模式 + 视频文件；未选文件无面板、无开始', async () => {
    const ctx = await setup()

    const rows = ctx.wrapper.findAll('[role="option"]')
    expect(rows).toHaveLength(7) // 模式 / 视频文件 / 质量 / 分辨率 / 格式 / 输出目录 / 剪辑
    expect(rows[0]!.text()).toContain('模式')
    expect(rows[1]!.text()).toContain('压缩体积')
    // 原「任务 / 通用 / 文件」三组合并为单一「通用」（任务行与文件组不再出现）
    expect(ctx.wrapper.findAll('.group-header').map((h) => h.text())).toEqual([
      '通用',
      '参数',
      '输出',
      '高级',
    ])
    expect(panel(ctx).exists()).toBe(false)

    const buttons = sourceRow(ctx).findAll('button')
    expect(buttons.map((b) => b.text())).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })

  it('模式三项文案：压缩体积 / 转换格式 / 提取音频，文件行标题跟随', async () => {
    const ctx = await setup()
    expect(sourceRow(ctx).text()).toContain('压缩体积')

    /** 展开模式下拉并按文案选中（真实交互，覆盖选项文案与 update 联动） */
    async function chooseMode(label: string) {
      await ctx.wrapper.find('#si-mode [role="combobox"]').trigger('mousedown')
      await flush()
      const dropdown = document.querySelector('[data-select-dropdown]')
      expect(dropdown).toBeTruthy()
      const option = Array.from(dropdown!.querySelectorAll('.menu-item')).find(
        (row) => row.textContent?.trim() === label,
      ) as HTMLElement | undefined
      expect(option, `缺少模式选项：${label}`).toBeTruthy()
      option!.click()
      await flush()
      expect(sourceRow(ctx).text()).toContain(label)
    }

    await chooseMode('转换格式')
    await chooseMode('提取音频')
    await chooseMode('压缩体积')
    ctx.wrapper.unmount()
  })

  it('投递后回车落到文件行：直接开始处理，不再命中模式行', async () => {
    const ctx = await setup()
    await selectFiles(ctx, ['/tmp/a.mp4'])
    expect(ctx.wrapper.find('.list-focus-row').text()).toContain('核心版本：FFmpeg 7.1')

    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await flush()
    expect(ctx.invokeMock.mock.calls.some(([c]) => c === 'video_run')).toBe(true)
    ctx.wrapper.unmount()
  })

  it('剪辑入口未选文件时走 pick_files：只允许文件（canChooseDirectories: false）', async () => {
    const ctx = await setup()
    pickResult.push('/tmp/clip.mp4')

    const clipBtn = ctx.wrapper.find('#si-clip button')
    expect(clipBtn.exists()).toBe(true)
    await clipBtn.trigger('click')
    await flush()

    // Tauri 命令参数无默认值：漏传 canChooseDirectories 会在运行期参数校验失败
    const pick = ctx.invokeMock.mock.calls.find(([c]) => c === 'pick_files')
    expect(pick?.[1]).toMatchObject({ allowsMultiple: true, canChooseDirectories: false })
    // 选到文件后先隐藏主窗再开独立剪辑窗
    expect(ctx.invokeMock.mock.calls.some(([c]) => c === 'hide_window')).toBe(true)
    expect(ctx.invokeMock.mock.calls.some(([c]) => c === 'video_clip_open')).toBe(true)
    ctx.wrapper.unmount()
  })

  it('副标题始终显示核心版本（已选文件后也不换成文件元数据）', async () => {
    const ctx = await setup()
    expect(sourceRow(ctx).text()).toContain('核心版本：FFmpeg 7.1')

    await selectFiles(ctx, ['/tmp/a.mp4', '/tmp/b.mp4'])
    // 选文件后焦点落在文件行（回车即主操作）
    expect(ctx.wrapper.find('.list-focus-row').text()).toContain('核心版本：FFmpeg 7.1')
    expect(sourceRow(ctx).text()).toContain('核心版本：FFmpeg 7.1')
    expect(sourceRow(ctx).text()).not.toContain('1920×1080')
    // 文件元数据归面板清单：无行首图标，四列固定结构（分辨率 / 时长 / 编码 / 大小）
    expect(panel(ctx).text()).toContain('a.mp4')
    expect(panel(ctx).text()).toContain('1920×1080')
    expect(panel(ctx).find('.i-ri-video-line').exists()).toBe(false)
    const metaRows = panel(ctx).findAll('.file-meta')
    expect(metaRows).toHaveLength(2)
    expect(metaRows[0]!.findAll('span').map((s) => s.text())).toEqual([
      '1920×1080',
      '1:00',
      'h264',
      '1 MB',
    ])
    ctx.wrapper.unmount()
  })

  it('面板支持添加（去重）与逐项移除，清空后面板消失', async () => {
    const ctx = await setup()
    await selectFiles(ctx, ['/tmp/a.mp4'])

    pickResult.push('/tmp/a.mp4', '/tmp/b.mp4')
    const add = panel(ctx)
      .findAll('button')
      .find((b) => b.text() === '添加')
    await add!.trigger('click')
    await flush()
    expect(ctx.invokeMock.mock.calls.filter(([c]) => c === 'pick_files')).toHaveLength(1)
    expect(panel(ctx).text()).toContain('a.mp4')
    expect(panel(ctx).text()).toContain('b.mp4')
    // 去重：重复投递同一路径不再追加
    expect(panel(ctx).findAll('button[title="移除视频"]')).toHaveLength(2)

    const remove = panel(ctx).findAll('button[title="移除视频"]')
    await remove[0]!.trigger('click')
    await flush()
    expect(panel(ctx).text()).not.toContain('a.mp4')
    expect(panel(ctx).text()).toContain('b.mp4')

    await panel(ctx).findAll('button[title="移除视频"]')[0]!.trigger('click')
    await flush()
    expect(panel(ctx).exists()).toBe(false)
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })

  it('输出目录行与 image / archive 同表现：输出目录 + 与源文件相同 / 同目录 + 选择', async () => {
    const ctx = await setup()
    const { config } = await import('./config')
    const row = () => ctx.wrapper.find('#si-outputDir')

    expect(row().text()).toContain('输出目录')
    expect(row().text()).toContain('与源文件相同')
    expect(
      row()
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择'])

    // 自定义目录：路径家目录缩写 + 「同目录」重置
    await row()
      .findAll('button')
      .find((b) => b.text() === '选择')!
      .trigger('click')
    await flush()
    expect(row().text()).toContain('~/Desktop/out')
    expect(
      row()
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['同目录', '选择'])

    await row()
      .findAll('button')
      .find((b) => b.text() === '同目录')!
      .trigger('click')
    await flush()
    expect(row().text()).toContain('与源文件相同')
    expect(config.outputDir).toBe('')
    ctx.wrapper.unmount()
  })

  it('面板「清空」：一次清空全部已选，行尾回到「选择文件」', async () => {
    const ctx = await setup()
    await selectFiles(ctx, ['/tmp/a.mp4', '/tmp/b.mp4'])

    // 已选后追加归面板「添加」，文件行尾只剩主操作「开始」
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['开始'])

    const clear = panel(ctx)
      .findAll('button')
      .find((b) => b.text() === '清空')
    expect(clear).toBeTruthy()
    await clear!.trigger('click')
    await flush()

    expect(panel(ctx).exists()).toBe(false)
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })

  it('清单限高后追加滚到新增行，替换选择回顶', async () => {
    const ctx = await setup()
    await selectFiles(ctx, [
      '/tmp/a.mp4',
      '/tmp/b.mp4',
      '/tmp/c.mp4',
      '/tmp/d.mp4',
      '/tmp/e.mp4',
      '/tmp/f.mp4',
    ])
    const list = panel(ctx).find('.max-h-48').element as HTMLElement
    Object.defineProperty(list, 'scrollHeight', { value: 400, configurable: true })

    // 追加：滚到新增行（限高后新行在滚动区外）
    list.scrollTop = 0
    pickResult.push('/tmp/g.mp4')
    await panel(ctx)
      .findAll('button')
      .find((b) => b.text() === '添加')!
      .trigger('click')
    await flush()
    expect(list.scrollTop).toBe(400)

    // 替换（跨扩展投递）：新清单回顶
    list.scrollTop = 300
    await selectFiles(ctx, ['/tmp/new.mp4'])
    expect(list.scrollTop).toBe(0)
    ctx.wrapper.unmount()
  })

  it('行回车 = 未选文件先选择，已选文件后开始处理', async () => {
    const ctx = await setup()
    pickResult.push('/tmp/a.mp4')

    await sourceRow(ctx).trigger('dblclick')
    await flush()
    const pick = ctx.invokeMock.mock.calls.find(([c]) => c === 'pick_files')
    // Tauri 命令参数无默认值：漏传 canChooseDirectories 会在运行期参数校验失败
    expect(pick?.[1]).toMatchObject({ allowsMultiple: true, canChooseDirectories: false })
    expect(panel(ctx).text()).toContain('a.mp4')

    await sourceRow(ctx).trigger('dblclick')
    await flush()
    expect(ctx.invokeMock.mock.calls.some(([c]) => c === 'video_run')).toBe(true)
    expect(panel(ctx).text()).toContain('正在压缩')
    ctx.wrapper.unmount()
  })
})

describe('video 处理态与终态双投递去重', () => {
  it('取消：Channel 终态收束后，迟到的全局同名终态不再弹 toast', async () => {
    const ctx = await setup()
    const emitChannel = await startRun(ctx)
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    const ev = { type: 'error', message: '已取消' }
    emitChannel(ev)
    handlers['video-job-event']({ payload: ev })

    expect(spy).toHaveBeenCalledTimes(1)
    expect(spy).toHaveBeenCalledWith('已取消')
    // 取消保留清单可重试
    expect(panel(ctx).text()).toContain('a.mp4')
    ctx.wrapper.unmount()
  })

  it('完成：done 终态双投递只弹一次，满进度闪现 600ms 后清空选择', async () => {
    const ctx = await setup()
    const emitChannel = await startRun(ctx)
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    const ev = { type: 'done', outputPath: '/tmp/out.mp4', sizeBytes: 1 }
    emitChannel(ev)
    handlers['video-job-event']({ payload: ev })

    await flush()
    expect(spy).toHaveBeenCalledTimes(1)
    expect(spy).toHaveBeenCalledWith('处理完成')
    // 完成闪现：面板标题切「处理完成」+ 行尾满进度；面板操作与取消全部隐藏
    expect(panel(ctx).text()).toContain('处理完成')
    expect(sourceRow(ctx).find('[role="progressbar"]').attributes('aria-valuenow')).toBe('100')
    expect(sourceRow(ctx).findAll('button')).toHaveLength(0)
    expect(panel(ctx).findAll('button')).toHaveLength(0)

    await new Promise((r) => setTimeout(r, 700))
    await flush()
    expect(panel(ctx).exists()).toBe(false)
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })

  it('处理中：面板标题=任务名，视频文件行尾进度 + 取消，副标题仍是核心版本', async () => {
    const ctx = await setup()
    const emitChannel = await startRun(ctx)
    emitChannel({ type: 'progress', percent: 45, timeSecs: 10, speed: '2x' })
    await flush()

    expect(panel(ctx).text()).toContain('正在压缩')
    const row = sourceRow(ctx)
    expect(row.text()).toContain('核心版本：FFmpeg 7.1')
    expect(row.find('[role="progressbar"]').attributes('aria-valuenow')).toBe('45')
    expect(row.findAll('button').map((b) => b.text())).toEqual(['取消'])
    // 处理中删除入口隐藏（面板行是队列索引基准），添加入口同样隐藏
    expect(panel(ctx).find('button[title="移除视频"]').exists()).toBe(false)
    expect(
      panel(ctx)
        .findAll('button')
        .some((b) => b.text() === '添加'),
    ).toBe(false)
    ctx.wrapper.unmount()
  })

  it('处理中批量计数只显示 i/n，不显示“第 / 个”', async () => {
    const ctx = await setup()
    await selectFiles(ctx, ['/tmp/a.mp4', '/tmp/b.mp4'])
    const start = sourceRow(ctx)
      .findAll('button')
      .find((b) => b.text() === '开始')
    await start!.trigger('click')
    await flush()

    expect(panel(ctx).text()).toContain('正在压缩')
    expect(panel(ctx).text()).toContain('1/2')
    expect(panel(ctx).text()).not.toContain('第')
    expect(panel(ctx).text()).not.toContain('个')
    ctx.wrapper.unmount()
  })

  it('核心下载态：按钮内百分比 → 解压中，ready 后副标题更新为核心版本（同 proxy）', async () => {
    coreStatus.available = false
    coreStatus.version = ''
    coreStatus.downloading = true
    const ctx = await setup()

    expect(sourceRow(ctx).text()).toContain('正在下载 FFmpeg…')
    const button = () => sourceRow(ctx).find('button')
    expect(button().text()).toBe('下载中…')

    handlers['video-core-progress']({ payload: { received: 50, total: 100 } })
    await flush()
    expect(button().text()).toBe('50%')

    handlers['video-core-progress']({ payload: { received: 100, total: 100 } })
    await flush()
    expect(button().text()).toBe('解压中')

    coreStatus.available = true
    coreStatus.version = '7.1'
    coreStatus.downloading = false
    handlers['video-core-ready']({ payload: null })
    await flush()
    expect(sourceRow(ctx).text()).toContain('核心版本：FFmpeg 7.1')
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })

  it('核心未就绪：副标题提示 + 下载按钮（回车同触发）', async () => {
    coreStatus.available = false
    coreStatus.version = ''
    const ctx = await setup()

    expect(sourceRow(ctx).text()).toContain('使用前需先下载 FFmpeg')
    const buttons = sourceRow(ctx).findAll('button')
    expect(buttons.map((b) => b.text())).toEqual(['下载 FFmpeg'])

    await sourceRow(ctx).trigger('dblclick')
    await flush()
    expect(ctx.invokeMock.mock.calls.some(([c]) => c === 'video_ensure_core')).toBe(true)
    ctx.wrapper.unmount()
  })

  it('孤儿观察不受影响：busy 由快照置起，进度/取消常驻，全局事件照常驱动并反馈一次', async () => {
    jobSnapshot.busy = true
    jobSnapshot.lastPercent = 10
    const ctx = await setup()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    // 孤儿态 paths 为空但 busy 置起：面板不渲染，行尾只剩进度 + 取消
    expect(panel(ctx).exists()).toBe(false)
    const opsButtons = sourceRow(ctx).findAll('button')
    expect(opsButtons).toHaveLength(1)
    expect(opsButtons[0]!.text()).toBe('取消')

    handlers['video-job-event']({
      payload: { type: 'progress', percent: 50, timeSecs: 30, speed: '2x' },
    })
    handlers['video-job-event']({ payload: { type: 'error', message: 'boom' } })
    await flush()

    expect(spy).toHaveBeenCalledTimes(1)
    expect(spy).toHaveBeenCalledWith('失败：boom', expect.anything())
    // 孤儿观察结束后回到空闲行（无文件 → 仅选择文件）
    expect(
      sourceRow(ctx)
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择文件'])
    ctx.wrapper.unmount()
  })
})
