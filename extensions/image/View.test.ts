import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { nextTick } from 'vue'
import type { VueWrapper } from '@vue/test-utils'

// View 契约（与 video 同构，见 docs/design.md「处理态」）：
// - 「通用」组两项（模式 / 图片文件），处理态任务行已撤销；
// - 图片文件行标题 = 当前模式（移除背景 / 拼接长图）；副标题 = 移除背景引擎 / 拼接不足两张提示，
//   行尾 = 未选「选择文件」/ 移除背景已选「开始」（批量未出结果的图）· 复制 / 保存（有结果）/
//   拼接凑够两张才出复制 / 保存（不足两张不渲染操作）/ 处理中不定进度；
// - 已选图片面板（soft-card）：数量 + 行清单（尺寸 / 大小 / 格式 / 结果勾）+ 清空 / 添加 / 移除
//   （拼接附上移下移），行点选切换当前张，处理态标题切为任务名 + `i/n` + 阶段后缀；
// - 移除背景为批量队列（逐张串行），复制当前张结果、保存全部结果。

interface PendingRun {
  onProgress: { onmessage: (msg: string) => void }
  resolve: (v: unknown) => void
  reject: (e: unknown) => void
}

const { runs, invokeMock, pickResult } = vi.hoisted(() => ({
  runs: [] as PendingRun[],
  invokeMock: vi.fn(),
  pickResult: [] as string[],
}))

vi.mock('@tauri-apps/api/core', () => {
  class Channel<T = unknown> {
    onmessage: ((msg: T) => void) | null = null
  }
  return { invoke: invokeMock, Channel }
})

import '@/locales'
import { useAppStore } from '@/stores/app'
import View from './View.vue'
import { pendingInputPaths } from './index'

const META: Record<string, unknown> = {
  '/tmp/a.png': { width: 1920, height: 1080, sizeBytes: 2097152, format: 'PNG' },
  '/tmp/b.jpg': { width: 800, height: 600, sizeBytes: 1048576, format: 'JPEG' },
  '/tmp/c.heic': { width: 4032, height: 3024, sizeBytes: 4194304, format: 'HEIC' },
}

/** 后端结果只认临时文件（预览经 image_read_preview 按需读取）。 */
const resultOf = (name: string) => ({
  tempPath: `/tmp/bg-${name}.png`,
  width: 10,
  height: 10,
  sizeBytes: 100,
})

let wrapper: VueWrapper | null = null

/** 挂载并记录：失败用例也不泄漏组件实例（其 pendingInputPaths 监听会抢投递） */
function mountView() {
  wrapper = mount(View, { attachTo: document.body })
  return wrapper
}

afterEach(() => {
  wrapper?.unmount()
  wrapper = null
})

beforeEach(() => {
  setActivePinia(createPinia())
  runs.length = 0
  pickResult.length = 0
  invokeMock.mockReset()
  invokeMock.mockImplementation((cmd: string, args: Record<string, unknown>) => {
    switch (cmd) {
      case 'image_read_preview':
        // 路径唯一 → 预览 src 唯一（断言切换画面时可比对）
        return Promise.resolve(`data:image/png;base64,${String(args.inputPath)}`)
      case 'image_probe':
        return Promise.resolve(META[String(args.inputPath)] ?? null)
      case 'pick_files':
        return Promise.resolve([...pickResult])
      case 'image_remove_bg':
      case 'image_stitch':
        return new Promise((resolve, reject) => {
          runs.push({
            onProgress: (args.onProgress ?? args.on_progress) as PendingRun['onProgress'],
            resolve,
            reject,
          })
        })
      default:
        return Promise.resolve(undefined)
    }
  })
  pendingInputPaths.value = []
})

async function flush(times = 6) {
  for (let i = 0; i < times; i++) await nextTick()
  await flushPromises()
}

/** 经跨扩展投递选中图片（finder-ext 同路径）。 */
async function deliver(paths: string[]) {
  pendingInputPaths.value = paths
  await flush()
}

function sourceRow(wrapper: ReturnType<typeof mount>) {
  return wrapper.find('#si-source')
}

function panel(wrapper: ReturnType<typeof mount>) {
  return wrapper.find('section.soft-card')
}

function panelRows(wrapper: ReturnType<typeof mount>) {
  return panel(wrapper).findAll('.py-1')
}

function rowTitles(wrapper: ReturnType<typeof mount>) {
  return panelRows(wrapper).map((row) => row.findAll('span')[0]!.text())
}

function sourceButtons(wrapper: ReturnType<typeof mount>) {
  return sourceRow(wrapper)
    .findAll('button')
    .map((b) => b.text())
}

/** 文件行标题（BaseListItem 标题层 `text="sm"`；副标题走 `text="xs"`，避免文案重复导致误判） */
function sourceTitle(wrapper: ReturnType<typeof mount>) {
  return sourceRow(wrapper).find('[text="sm"]').text()
}

function previewSrc(wrapper: ReturnType<typeof mount>) {
  const img = wrapper.find('.preview-layer')
  return img.exists() ? (img.attributes('src') ?? '') : ''
}

/** 结算第 i 个处理任务（批量队列按顺序逐个发起）。 */
async function settleRun(i: number, name = String(i)) {
  runs[i]!.resolve(resultOf(name))
  await flush()
}

/** 用添加按钮把图片追加进清单（移除背景模式，保持模式不变）。 */
async function addImages(paths: string[]) {
  pickResult.push(...paths)
  await panel(wrapper!)
    .findAll('button')
    .find((b) => b.text() === '添加')!
    .trigger('click')
  await flush()
}

describe('image 通用组与已选图片面板', () => {
  it('通用组两行：模式 + 图片文件；未选图无面板、行尾仅选择文件', async () => {
    const wrapper = mountView()
    await flush()

    expect(wrapper.findAll('[id^="si-"]').map((r) => r.attributes('id'))).toEqual([
      'si-tool',
      'si-source',
      'si-outputDir',
    ])
    expect(wrapper.findAll('.group-header').map((h) => h.text())).toEqual(['通用', '输出'])
    // 文件行标题 = 模式名；副标题 = 移除背景引擎（核心状态）
    expect(sourceTitle(wrapper)).toBe('移除背景')
    expect(sourceRow(wrapper).text()).toContain('移除背景引擎：系统 Vision（本地）')
    expect(sourceButtons(wrapper)).toEqual(['选择文件'])
    expect(panel(wrapper).exists()).toBe(false)
  })

  it('投递单张：面板 = 文件名 + 三列元数据，当前行 accent，行尾切为开始', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])

    expect(panel(wrapper).text()).toContain('已选图片')
    expect(rowTitles(wrapper)).toEqual(['a.png'])
    // 尺寸 / 大小 / 格式三列固定宽，跨行纵向对齐
    expect(
      panelRows(wrapper)[0]!
        .findAll('.file-meta span')
        .map((s) => s.text()),
    ).toEqual(['1920×1080', '2 MB', 'PNG'])
    expect(panelRows(wrapper)[0]!.findAll('span')[0]!.classes()).toContain('text-accent')
    expect(sourceButtons(wrapper)).toEqual(['开始'])
    // 副标题不换成文件元数据；选图后焦点落在文件行（回车即主操作）
    expect(wrapper.find('.list-focus-row').text()).toContain('移除背景引擎')
    expect(sourceRow(wrapper).text()).toContain('移除背景引擎')
    expect(sourceRow(wrapper).text()).not.toContain('1920×1080')
    // 预览画布随当前张就位（交叉淡入的当前层 = 原图）
    expect(previewSrc(wrapper)).toContain('/tmp/a.png')
  })

  it('输出目录行与 video / archive 同表现：输出目录 + 与源文件相同 / 同目录 + 选择', async () => {
    const wrapper = mountView()
    await flush()
    const { config } = await import('./config')
    const row = () => wrapper.find('#si-outputDir')

    expect(row().text()).toContain('输出目录')
    expect(row().text()).toContain('与源文件相同')
    expect(
      row()
        .findAll('button')
        .map((b) => b.text()),
    ).toEqual(['选择'])

    config.outputDir = '/Users/me/Desktop/out'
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
  })

  it('面板「清空」：清空全部已选与结果，行尾回到选择文件', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])

    const clear = panel(wrapper)
      .findAll('button')
      .find((b) => b.text() === '清空')
    expect(clear).toBeTruthy()
    await clear!.trigger('click')
    await flush()

    expect(panel(wrapper).exists()).toBe(false)
    expect(sourceButtons(wrapper)).toEqual(['选择文件'])
  })

  it('移除背景：批量队列逐张处理，面板 i/n + 阶段，完成闪处理完成后换结果操作', async () => {
    const wrapper = mountView()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])

    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    // 只处理未出结果的图（当前 2 张全待处理）
    expect(invokeMock.mock.calls.filter(([c]) => c === 'image_remove_bg')).toHaveLength(1)
    expect(panel(wrapper).text()).toContain('正在移除背景')
    expect(panel(wrapper).text()).toContain('1/2')
    expect(panel(wrapper).text()).toContain('正在抠图…')
    expect(sourceRow(wrapper).find('[role="progressbar"]').attributes('aria-valuenow')).toBe(
      undefined,
    )
    // 图片链路不可取消，且处理中不提供任何按钮；清单锁定
    expect(sourceRow(wrapper).findAll('button')).toHaveLength(0)
    expect(panel(wrapper).find('button[title="移除图片"]').exists()).toBe(false)
    expect(
      panel(wrapper)
        .findAll('button')
        .some((b) => b.text() === '添加'),
    ).toBe(false)

    runs[0]!.onProgress.onmessage('uploading')
    await flush()
    expect(panel(wrapper).text()).toContain('上传并处理中…')

    await settleRun(0, 'a')
    // 第一张完成 → 行状态勾 + 队列推进到第二张
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(1)
    expect(panel(wrapper).text()).toContain('2/2')
    expect(runs).toHaveLength(2)

    await settleRun(1, 'b')
    expect(panel(wrapper).text()).toContain('处理完成')
    expect(sourceRow(wrapper).find('[role="progressbar"]').attributes('aria-valuenow')).toBe('100')
    expect(spy).toHaveBeenCalledWith('已完成 2 张')
    // 完成闪现期清单锁定：清空 / 添加 / 移除全隐藏，输出目录按钮禁用
    expect(panel(wrapper).findAll('button')).toHaveLength(0)
    const outputButton = wrapper.find('#si-outputDir button')
    expect(outputButton.attributes('disabled')).toBeDefined()

    await new Promise((r) => setTimeout(r, 700))
    await flush()
    expect(panel(wrapper).text()).toContain('已选图片')
    expect(sourceButtons(wrapper)).toEqual(['复制', '保存'])
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(2)
    expect(wrapper.find('#si-outputDir button').attributes('disabled')).toBeUndefined()
  })

  it('批量失败：跳过失败项继续下一张，结束汇总，未完成项保留开始', async () => {
    const wrapper = mountView()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])

    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    runs[0]!.reject('模型失败')
    await flush()
    // 失败不中断队列
    expect(runs).toHaveLength(2)
    await settleRun(1, 'b')

    expect(spy).toHaveBeenCalledWith('完成 1/2，1 张失败', expect.anything())
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(1)
    await new Promise((r) => setTimeout(r, 700))
    await flush()
    // 仍有未出结果的图 → 开始常驻；已有结果 → 复制 + 保存（当前张 b 有结果）
    expect(sourceButtons(wrapper)).toEqual(['开始', '复制', '保存'])
    expect(sourceRow(wrapper).findAll('button')[1]!.attributes('disabled')).toBeUndefined()

    // 切到失败的 a：无结果 → 复制禁用，预览回到原图
    await panelRows(wrapper)[0]!.trigger('click')
    await flush()
    expect(sourceRow(wrapper).findAll('button')[1]!.attributes('disabled')).toBeDefined()
    expect(previewSrc(wrapper)).toContain('/tmp/a.png')
  })

  it('单张失败：面板复位空闲态 + 原文案 toast，行尾回到开始', async () => {
    const wrapper = mountView()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await deliver(['/tmp/a.png'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()

    runs[0]!.reject('模型失败')
    await flush()
    expect(panel(wrapper).text()).toContain('已选图片')
    expect(sourceButtons(wrapper)).toEqual(['开始'])
    expect(spy).toHaveBeenCalledWith('处理失败：模型失败', expect.anything())
  })

  it('点选面板行切换当前张与预览；复制当前张、保存全部结果', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    await settleRun(1, 'b')
    await new Promise((r) => setTimeout(r, 700))
    await flush()
    // 当前张 = 后添加的 b：预览 = b 的结果
    expect(previewSrc(wrapper)).toContain('/tmp/bg-b.png')

    // 点选第一行 = 切换当前张（accent 跟随）→ 预览切到 a 的结果
    await panelRows(wrapper)[0]!.trigger('click')
    await flush()
    expect(panelRows(wrapper)[0]!.findAll('span')[0]!.classes()).toContain('text-accent')
    expect(previewSrc(wrapper)).toContain('/tmp/bg-a.png')

    // 复制 = 当前张结果
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '复制')!
      .trigger('click')
    await flush()
    const copy = invokeMock.mock.calls.find(([c]) => c === 'image_copy_to_clipboard')
    expect((copy![1] as { tempPath: string }).tempPath).toBe('/tmp/bg-a.png')

    // 保存 = 全部结果（逐张复用临时文件）
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '保存')!
      .trigger('click')
    await flush()
    const saves = invokeMock.mock.calls.filter(([c]) => c === 'image_save_result')
    expect(saves.map(([, a]) => (a as { outputPath: string }).outputPath)).toEqual([
      '/tmp/a.nobg.png',
      '/tmp/b.nobg.png',
    ])
  })

  it('再添加图片：只处理新增项（已出结果的复用）', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    await new Promise((r) => setTimeout(r, 700))
    await flush()
    expect(sourceButtons(wrapper)).toEqual(['复制', '保存'])

    await addImages(['/tmp/c.heic'])
    // 追加项未出结果 → 开始回归
    expect(sourceButtons(wrapper)).toEqual(['开始', '复制', '保存'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    const calls = invokeMock.mock.calls.filter(([c]) => c === 'image_remove_bg')
    expect(calls).toHaveLength(2)
    expect((calls[1]![1] as { inputPath: string }).inputPath).toBe('/tmp/c.heic')
  })

  it('处理期间引擎变更：整批结果作废，开始回归', async () => {
    const { config } = await import('./config')
    const wrapper = mountView()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    // 处理中改引擎：本轮沿用发起时快照，不中途清结果
    config.removeBgEngine = 'bria'
    await flush()
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(1)
    await settleRun(1, 'b')
    await flush()

    expect(spy).toHaveBeenCalledWith('处理期间引擎已变更，结果已作废', expect.anything())
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(0)
    expect(sourceButtons(wrapper)).toEqual(['开始'])
    config.removeBgEngine = 'vision'
    config.briaToken = ''
    await flush()
  })

  it('结果预览读取失败：画布占位「无法预览」，不残留上一张', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    await settleRun(1, 'b')
    await new Promise((r) => setTimeout(r, 700))
    await flush()

    invokeMock.mockImplementation((cmd: string) =>
      cmd === 'image_read_preview' ? Promise.reject(new Error('gone')) : Promise.resolve(undefined),
    )
    await panelRows(wrapper)[0]!.trigger('click')
    await flush()
    expect(wrapper.find('.preview-layer').exists()).toBe(false)
    expect(wrapper.text()).toContain('无法预览')
  })

  it('移除当前张：结果一并清除，顺序接管下一张', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await addImages(['/tmp/b.jpg'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    await settleRun(1, 'b')
    await new Promise((r) => setTimeout(r, 700))
    await flush()
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(2)

    // 移除当前张 b（第二行）：a 接管，b 的行状态勾消失
    await panelRows(wrapper)[1]!.find('button[title="移除图片"]').trigger('click')
    await flush()
    expect(rowTitles(wrapper)).toEqual(['a.png'])
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(1)
    expect(previewSrc(wrapper)).toContain('/tmp/bg-a.png')

    await panelRows(wrapper)[0]!.find('button[title="移除图片"]').trigger('click')
    await flush()
    expect(panel(wrapper).exists()).toBe(false)
    expect(sourceButtons(wrapper)).toEqual(['选择文件'])
  })

  it('拼接：模式行 + 参数行齐全，复制 / 保存惰性生成，处理态标题归面板', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png', '/tmp/b.jpg'])

    expect(wrapper.findAll('[id^="si-"]').map((r) => r.attributes('id'))).toEqual([
      'si-tool',
      'si-source',
      'si-direction',
      'si-resize',
      'si-gap',
      'si-outputDir',
    ])
    expect(wrapper.findAll('.group-header').map((h) => h.text())).toEqual(['通用', '参数', '输出'])
    // 多张投递切拼接后焦点落在文件行
    expect(wrapper.find('.list-focus-row').text()).toContain('拼接长图')
    // 拼接面板行：上移 / 下移 / 移除（边界上移禁用）
    expect(panel(wrapper).findAll('button[title="上移"]')).toHaveLength(2)
    expect(panel(wrapper).findAll('button[title="下移"]')).toHaveLength(2)
    expect(panel(wrapper).findAll('button[title="移除图片"]')).toHaveLength(2)
    expect(sourceButtons(wrapper)).toEqual(['复制', '保存'])

    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '保存')!
      .trigger('click')
    await flush()
    expect(panel(wrapper).text()).toContain('正在拼接长图')
    expect(panel(wrapper).text()).toContain('正在拼接…')
    expect(sourceRow(wrapper).find('[role="progressbar"]').exists()).toBe(true)

    runs[0]!.resolve(resultOf('stitch'))
    await flush()
    expect(panel(wrapper).text()).toContain('处理完成')
    const save = invokeMock.mock.calls.find(([c]) => c === 'image_save_result')
    expect((save![1] as { outputPath: string }).outputPath).toMatch(/a\.stitch\.png$/)
  })

  it('拼接：面板上移 / 下移改顺序，复制按新顺序拼接', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png', '/tmp/b.jpg', '/tmp/c.heic'])
    expect(rowTitles(wrapper)).toEqual(['a.png', 'b.jpg', 'c.heic'])

    await panelRows(wrapper)[0]!.find('button[title="下移"]').trigger('click')
    await flush()
    expect(rowTitles(wrapper)).toEqual(['b.jpg', 'a.png', 'c.heic'])

    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '复制')!
      .trigger('click')
    await flush()
    const call = invokeMock.mock.calls.find(([c]) => c === 'image_stitch')
    expect((call![1] as { inputPaths: string[] }).inputPaths).toEqual([
      '/tmp/b.jpg',
      '/tmp/a.png',
      '/tmp/c.heic',
    ])
  })

  it('多张投递整体替换共享集合（旧结果一并作废）', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await deliver(['/tmp/b.jpg', '/tmp/c.heic'])

    expect(rowTitles(wrapper)).toEqual(['b.jpg', 'c.heic'])
    expect(panel(wrapper).text()).toContain('2')
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(0)
  })

  it('引擎副标题仅移除背景模式展示：切到拼接后换成拼接条件提示', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    expect(sourceRow(wrapper).text()).toContain('移除背景引擎')

    await deliver(['/tmp/b.jpg', '/tmp/c.heic'])
    expect(sourceRow(wrapper).text()).not.toContain('移除背景引擎')
    expect(sourceTitle(wrapper)).toBe('拼接长图')
    // 凑够两张：不再占副标题（行退化为单行）
    expect(sourceRow(wrapper).text()).not.toContain('至少需要两张图片')
  })

  it('拼接不足两张：副标题提示至少需要两张，行尾不渲染操作；凑够后出复制 / 保存', async () => {
    const wrapper = mountView()
    await deliver(['/tmp/b.jpg', '/tmp/c.heic'])
    expect(sourceTitle(wrapper)).toBe('拼接长图')
    expect(sourceRow(wrapper).text()).not.toContain('至少需要两张图片')
    expect(sourceButtons(wrapper)).toEqual(['复制', '保存'])

    // 移除一张：不足两张 → 提示 + 行尾无操作（选择入口归面板「添加」）
    await panelRows(wrapper)[0]!.find('button[title="移除图片"]').trigger('click')
    await flush()
    expect(sourceRow(wrapper).text()).toContain('至少需要两张图片')
    expect(sourceButtons(wrapper)).toEqual([])

    // 清空到零张：仍提示至少两张，行尾回到选择文件
    await panelRows(wrapper)[0]!.find('button[title="移除图片"]').trigger('click')
    await flush()
    expect(panel(wrapper).exists()).toBe(false)
    expect(sourceRow(wrapper).text()).toContain('至少需要两张图片')
    expect(sourceButtons(wrapper)).toEqual(['选择文件'])
  })

  it('首次选择按文件名升序，后续添加按选择顺序追加', async () => {
    const wrapper = mountView()
    await flush()

    pickResult.push('/tmp/c.heic', '/tmp/a.png', '/tmp/b.jpg')
    await sourceRow(wrapper).findAll('button')[0]!.trigger('click')
    await flush()
    const pick = invokeMock.mock.calls.find(([c]) => c === 'pick_files')
    // Tauri 命令参数无默认值：漏传 canChooseDirectories 会在运行期参数校验失败
    expect(pick?.[1]).toMatchObject({ allowsMultiple: true, canChooseDirectories: false })
    expect(rowTitles(wrapper)).toEqual(['a.png', 'b.jpg', 'c.heic'])

    pickResult.length = 0
    pickResult.push('/tmp/z.png', '/tmp/y.png')
    await panel(wrapper)
      .findAll('button')
      .find((b) => b.text() === '添加')!
      .trigger('click')
    await flush()
    expect(rowTitles(wrapper)).toEqual(['a.png', 'b.jpg', 'c.heic', 'z.png', 'y.png'])
  })

  it('引擎变更：既有结果失效，开始回归', async () => {
    const { config } = await import('./config')
    const wrapper = mountView()
    await deliver(['/tmp/a.png'])
    await sourceRow(wrapper)
      .findAll('button')
      .find((b) => b.text() === '开始')!
      .trigger('click')
    await flush()
    await settleRun(0, 'a')
    await new Promise((r) => setTimeout(r, 700))
    await flush()
    expect(sourceButtons(wrapper)).toEqual(['复制', '保存'])

    config.removeBgEngine = 'bria'
    await flush()
    // 旧引擎结果作废 → 勾消失、开始回归（当前张回到原图预览）
    expect(panel(wrapper).findAll('.i-ri-check-line')).toHaveLength(0)
    expect(sourceButtons(wrapper)).toEqual(['开始'])
    config.removeBgEngine = 'vision'
    await flush()
  })

  it('Bria 未配 Token：副标题提示前置依赖', async () => {
    const { config } = await import('./config')
    config.removeBgEngine = 'bria'
    config.briaToken = ''
    const wrapper = mountView()
    await flush()

    expect(sourceRow(wrapper).text()).toContain('使用前需配置 Bria API Token')
    config.removeBgEngine = 'vision'
  })
})
