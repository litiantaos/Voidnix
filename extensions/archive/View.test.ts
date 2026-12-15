import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises, type BaseWrapper } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'

import '@/locales'

// 文件行 + 已选清单回归（docs/design.md「处理态」）：
// 文件行标题 = 当前模式（解压 / 压缩，无副标题），主操作 / 进度 / 取消归其行尾，任务名归面板标题；
// 完成 = 满进度 + 完成文案 600ms 后揭晓并关窗、清空选择回空态；失败保留清单可重试。

interface PendingRun {
  onEvent: { onmessage: (ev: unknown) => void }
  resolve: (v: unknown) => void
  reject: (e: unknown) => void
}

const { runs, invokeMock, pickResult } = vi.hoisted(() => ({
  runs: [] as PendingRun[],
  invokeMock: vi.fn(),
  /** pick_files 返回值（各用例按需设置，默认取消） */
  pickResult: [] as string[],
}))

vi.mock('@tauri-apps/api/core', () => {
  class Channel<T = unknown> {
    onmessage: ((msg: T) => void) | null = null
  }
  return { invoke: invokeMock, Channel }
})

const ARCHIVE_INFO = {
  path: '/tmp/pkg.zip',
  format: 'zip',
  entries: [{ path: 'a.txt', kind: 'file', size: 10 }],
  totalSize: 10,
  encrypted: false,
  truncated: false,
}
/** archive_inspect 返回值（各用例可覆盖，如加密包） */
let inspectInfo = { ...ARCHIVE_INFO }

import { useAppStore } from '@/stores/app'
import BaseSelect from '@/components/ui/BaseSelect.vue'
import View from './View.vue'
import { pendingInputPaths } from './index'

/** 记录 archive_compress / archive_extract 的 Channel 与 deferred（测试驱动终态）。 */
function pendingInvoke(args: { onEvent: PendingRun['onEvent'] }) {
  return new Promise((resolve, reject) => {
    runs.push({ onEvent: args.onEvent, resolve, reject })
  })
}

beforeEach(() => {
  setActivePinia(createPinia())
  runs.length = 0
  invokeMock.mockReset()
  invokeMock.mockImplementation((cmd: string, args: Record<string, unknown>) => {
    switch (cmd) {
      case 'archive_inspect':
        return Promise.resolve({ ...inspectInfo })
      case 'archive_compress':
      case 'archive_extract':
        return pendingInvoke(args as { onEvent: PendingRun['onEvent'] })
      case 'pick_files':
        return Promise.resolve(pickResult)
      case 'pick_directory':
        return Promise.resolve('/Users/test/out')
      default:
        return Promise.resolve(undefined)
    }
  })
  pendingInputPaths.value = []
  pickResult.length = 0
  inspectInfo = { ...ARCHIVE_INFO }
})

const mounted: ReturnType<typeof mount>[] = []

async function mountWith(paths: string[]) {
  // Teleport 打桩：BaseDialog 挂 body，内联渲染才能在 wrapper 内查询并 setValue
  const wrapper = mount(View, { attachTo: document.body, global: { stubs: { teleport: true } } })
  mounted.push(wrapper)
  pendingInputPaths.value = paths
  await flushPromises()
  return wrapper
}

function mountCompress(paths = ['/tmp/报告.pdf', '/tmp/图/截图.png']) {
  return mountWith(paths)
}

// 失败用例中途抛出时也要卸载：残留实例的 pending watch 会抢消费下一用例的投递
afterEach(() => {
  for (const w of mounted) w.unmount()
  mounted.length = 0
})

function buttonByText(root: BaseWrapper<Element>, text: string) {
  return root.findAll('button').find((b) => b.text() === text)
}

describe('archive 文件行 + 已选清单', () => {
  it('压缩：清单面板承载已选文件，主操作 / 进度 / 取消全在文件行尾', async () => {
    const wrapper = await mountCompress()

    // 面板：标题 + 数量 + 清单 + 清空 / 添加（清单顺序即入包顺序）
    const panel = wrapper.find('.soft-card')
    expect(panel.exists()).toBe(true)
    expect(panel.text()).toContain('已选文件')
    expect(panel.text()).toContain('报告.pdf')
    expect(panel.text()).toContain('截图.png')
    expect(buttonByText(panel, '清空')).toBeTruthy()
    expect(buttonByText(panel, '添加')).toBeTruthy()
    // 通用组：名称在模式行下方、目录在文件行（开始项）下方；参数 / 过滤组随来源展开（不再单设输出组）
    expect(wrapper.find('#si-name').exists()).toBe(true)
    const compressRows = wrapper.findAll('[role="option"]').map((r) => r.text())
    expect(compressRows[1]).toContain('归档名称')
    expect(compressRows[2]).toContain('压缩')
    expect(compressRows[3]).toContain('输出目录')
    expect(wrapper.findAll('.group-header').map((g) => g.text())).toEqual(['通用', '参数', '过滤'])
    expect(wrapper.find('#si-format').exists()).toBe(true)
    expect(wrapper.find('#si-destDir').exists()).toBe(true)
    expect(wrapper.find('#si-junkFilter').exists()).toBe(true)
    // 文件行尾：已选后只剩主操作「开始」（追加归面板「添加」）
    const source = wrapper.find('#si-source')
    expect(source.text()).toContain('压缩')
    // 副标题已去掉（标题层之外不再有 xs 说明行）
    expect(source.find('[text="xs"]').exists()).toBe(false)
    // 选完来源焦点落在文件行：回车即主操作
    expect(wrapper.find('.list-focus-row').text()).toContain('压缩')
    expect(buttonByText(source, '选择文件')).toBeUndefined()
    expect(buttonByText(source, '开始')).toBeTruthy()

    // 开始 → 行尾进度组（无分母时不定进度）+ 取消，面板标题切任务名
    await buttonByText(source, '开始')!.trigger('click')
    await flushPromises()
    const busyRow = wrapper.find('#si-source')
    expect(buttonByText(busyRow, '选择文件')).toBeUndefined()
    expect(buttonByText(busyRow, '开始')).toBeUndefined()
    expect(busyRow.find('[role="progressbar"]').attributes('aria-valuenow')).toBeUndefined()
    expect(buttonByText(busyRow, '取消')).toBeTruthy()
    expect(wrapper.find('.soft-card').text()).toContain('正在压缩')
    // 处理中清单是任务输入基准：移除位置保留占位，不再挂按钮
    expect(wrapper.find('.soft-card').findAll('button')).toHaveLength(0)

    runs[0].onEvent.onmessage({ type: 'progress', percent: 45 })
    await flushPromises()
    expect(wrapper.find('#si-source [role="progressbar"]').attributes('aria-valuenow')).toBe('45')

    await buttonByText(wrapper.find('#si-source'), '取消')!.trigger('click')
    await flushPromises()
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_cancel')).toBe(true)

    // 取消终态（Rust 以 Channel error「已取消」收尾）：行尾复位、清单保留、toast 已取消
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    runs[0].onEvent.onmessage({ type: 'error', message: '已取消' })
    await flushPromises()
    expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeTruthy()
    expect(buttonByText(wrapper.find('#si-source'), '取消')).toBeUndefined()
    expect(wrapper.find('.soft-card').text()).toContain('报告.pdf')
    expect(spy).toHaveBeenCalledWith('已取消')
  })

  it('输出目录行与 video / image 同表现：输出目录 + 与源文件相同 / 同目录 + 选择', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])
    const row = () => wrapper.find('#si-destDir')

    expect(row().text()).toContain('输出目录')
    expect(row().text()).toContain('与源文件相同')
    expect(buttonByText(row(), '选择')).toBeTruthy()
    expect(buttonByText(row(), '同目录')).toBeUndefined()

    await buttonByText(row(), '选择')!.trigger('click')
    await flushPromises()
    expect(row().text()).toContain('~/out')
    expect(buttonByText(row(), '同目录')).toBeTruthy()

    await buttonByText(row(), '同目录')!.trigger('click')
    await flushPromises()
    expect(row().text()).toContain('与源文件相同')
  })

  it('面板「清空」：清空全部已选，参数组收起回到空态', async () => {
    const wrapper = await mountCompress()
    await buttonByText(wrapper.find('.soft-card'), '清空')!.trigger('click')
    await flushPromises()

    expect(wrapper.find('.soft-card').exists()).toBe(false)
    expect(wrapper.find('#si-format').exists()).toBe(false)
    expect(buttonByText(wrapper.find('#si-source'), '选择文件')).toBeTruthy()
    expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeUndefined()
  })

  it('归档名称行回车聚焦输入框，输入框内再次回车仅失焦、不触发压缩', async () => {
    const wrapper = await mountCompress()
    const input = wrapper.find('#si-name input')
    // 选完来源焦点在文件行，上一行即归档名称行
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true, cancelable: true }),
    )
    await flushPromises()
    expect(wrapper.find('.list-focus-row').text()).toContain('归档名称')

    // 行回车 → 聚焦行尾输入框（不启动任务）
    document.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
    )
    await flushPromises()
    expect(document.activeElement).toBe(input.element)
    expect(runs).toHaveLength(0)

    // 输入框内回车 → 仅失焦，不触发压缩
    await input.trigger('keydown', { key: 'Enter' })
    await flushPromises()
    expect(document.activeElement).not.toBe(input.element)
    expect(runs).toHaveLength(0)
    expect(wrapper.find('.soft-card').text()).toContain('已选文件')
  })

  it('压缩失败：行尾复位 + toast，清单保留可重试', async () => {
    const wrapper = await mountCompress()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    runs[0].onEvent.onmessage({ type: 'error', message: '磁盘已满' })
    await flushPromises()

    // 失败不落常驻错误行：行尾回到「开始」，清单与参数保持现场
    const source = wrapper.find('#si-source')
    expect(buttonByText(source, '开始')).toBeTruthy()
    expect(buttonByText(source, '取消')).toBeUndefined()
    expect(wrapper.find('.soft-card').text()).toContain('已选文件')
    expect(wrapper.find('.soft-card').text()).toContain('报告.pdf')
    expect(wrapper.find('#si-error').exists()).toBe(false)
    expect(spy).toHaveBeenCalledWith('磁盘已满', expect.anything())

    // invoke reject 同报同一错误（双通道）：按消息去重，不二次 toast
    runs[0].reject('磁盘已满')
    await flushPromises()
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('压缩成功：满进度 + 完成文案 600ms → 揭晓并关窗，清空选择回空态', async () => {
    const wrapper = await mountCompress()
    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    runs[0].onEvent.onmessage({ type: 'progress', percent: 90 })
    runs[0].resolve({ outputPath: '/tmp/report.zip', fileCount: 3, skippedJunk: 0, sizeBytes: 42 })
    await flushPromises()

    // 完成闪现：面板标题「压缩完成」+ 满进度，取消入口消失
    expect(wrapper.find('.soft-card').text()).toContain('压缩完成')
    expect(wrapper.find('#si-source [role="progressbar"]').attributes('aria-valuenow')).toBe('100')
    expect(buttonByText(wrapper.find('#si-source'), '取消')).toBeUndefined()

    await new Promise((r) => setTimeout(r, 700))
    await flushPromises()
    expect(invokeMock.mock.calls.some(([c]) => c === 'reveal_in_finder')).toBe(true)
    expect(invokeMock.mock.calls.some(([c]) => c === 'hide_window')).toBe(true)
    // 清空选择：面板消失、参数组收起，回到「模式 + 文件行」空态
    expect(wrapper.find('.soft-card').exists()).toBe(false)
    expect(wrapper.find('#si-format').exists()).toBe(false)
    expect(buttonByText(wrapper.find('#si-source'), '选择文件')).toBeTruthy()
    expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeUndefined()
    expect(wrapper.findAll('.group-header')).toHaveLength(1)
  })

  it('解压：文件行标题 = 解压（无副标题），清单面板显示包元信息，文件行承载开始 / 进度', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])

    expect(wrapper.find('#si-source').text()).toContain('解压')
    // 文件行无副标题
    expect(wrapper.find('#si-source').find('[text="xs"]').exists()).toBe(false)
    expect(wrapper.find('.soft-card').text()).toContain('pkg.zip')
    expect(wrapper.find('.soft-card').text()).toContain('ZIP · 1 个条目 · 10 B')
    expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeTruthy()
    expect(wrapper.find('#si-destDir').text()).toContain('输出目录')
    expect(wrapper.find('#si-destDir').text()).toContain('与源文件相同')
    // 查看压缩包 = 流水线之外的跳转，收在「高级」组末位；输出目录并入通用组、文件行（开始项）下方。
    // 无名称行（解压只剩目录）：行序为模式 → 解压（文件行）→ 输出目录 → 查看压缩包
    expect(wrapper.find('#si-browse').exists()).toBe(true)
    const extractRows = wrapper.findAll('[role="option"]').map((r) => r.text())
    expect(extractRows[1]).toContain('解压')
    expect(extractRows[2]).toContain('输出目录')
    expect(wrapper.findAll('.group-header').map((g) => g.text())).toEqual(['通用', '高级'])

    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    expect(wrapper.find('.soft-card').text()).toContain('正在解压')
    runs[0].onEvent.onmessage({ type: 'progress', percent: 30 })
    await flushPromises()
    expect(wrapper.find('#si-source [role="progressbar"]').attributes('aria-valuenow')).toBe('30')
    runs[0].resolve({ outputDir: '/tmp/out', fileCount: 1, skippedUnsafe: 0, skippedSymlink: 0 })

    await new Promise((r) => setTimeout(r, 700))
    await flushPromises()
    expect(invokeMock.mock.calls.some(([c]) => c === 'reveal_in_finder')).toBe(true)
    expect(wrapper.find('.soft-card').exists()).toBe(false)
  })

  it('面板「添加」：解压追加压缩包并逐个 inspect', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])
    expect(wrapper.find('.soft-card').text()).toContain('pkg.zip')

    pickResult.push('/tmp/other.zip')
    await buttonByText(wrapper.find('.soft-card'), '添加')!.trigger('click')
    await flushPromises()

    // 追加（非替换）：清单保留两包 + 新包重新 inspect（面板元信息仍来自 inspect 结果）
    expect(wrapper.find('.soft-card').text()).toContain('pkg.zip')
    expect(wrapper.find('.soft-card').text()).toContain('other.zip')
    const inspectCalls = invokeMock.mock.calls.filter(([c]) => c === 'archive_inspect')
    expect(inspectCalls).toHaveLength(2)
    expect(inspectCalls.at(-1)?.[1]).toMatchObject({ path: '/tmp/other.zip' })
    expect(wrapper.find('#si-destDir').text()).toContain('与源文件相同')
  })

  it('解压多包：访达投递批量入清单，逐包串行解压，完成后汇总并揭晓', async () => {
    const wrapper = await mountWith(['/tmp/a.zip', '/tmp/b.zip'])
    const panel = wrapper.find('.soft-card')
    // 两包各自 inspect（面板行各自元信息）；多选无「查看压缩包」入口
    expect(panel.text()).toContain('a.zip')
    expect(panel.text()).toContain('b.zip')
    expect(panel.text()).toContain('ZIP · 1 个条目 · 10 B')
    expect(wrapper.find('#si-browse').exists()).toBe(false)
    expect(panel.findAll('button')).toHaveLength(4) // 清空 + 添加 + 两条移除
    expect(panel.text()).toContain('清空')
    expect(panel.text()).toContain('添加')

    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()

    // 逐包串行：首个包发起后等它终态才轮到下一个；面板标题接 i/n 后缀
    expect(wrapper.find('.soft-card').text()).toContain('正在解压')
    expect(wrapper.find('.soft-card').text()).toContain('1/2')
    expect(runs).toHaveLength(1)
    const extractCalls = () =>
      invokeMock.mock.calls.filter(([c]) => c === 'archive_extract').map(([, a]) => a)
    expect(extractCalls()[0]).toMatchObject({ request: { archivePath: '/tmp/a.zip' } })

    runs[0].onEvent.onmessage({ type: 'progress', percent: 40 })
    await flushPromises()
    expect(wrapper.find('#si-source [role="progressbar"]').attributes('aria-valuenow')).toBe('40')

    runs[0].resolve({ outputDir: '/tmp/a', fileCount: 2, skippedUnsafe: 0, skippedSymlink: 0 })
    await flushPromises()
    expect(runs).toHaveLength(2)
    expect(wrapper.find('.soft-card').text()).toContain('2/2')
    expect(extractCalls()[1]).toMatchObject({ request: { archivePath: '/tmp/b.zip' } })

    runs[1].resolve({ outputDir: '/tmp/b', fileCount: 3, skippedUnsafe: 0, skippedSymlink: 0 })
    await flushPromises()
    // 批量汇总 toast：包数 + 文件数合计
    expect(spy).toHaveBeenCalledWith('已解压 2 个压缩包（共 5 个文件）')
    // 完成闪现：满进度
    expect(wrapper.find('#si-source [role="progressbar"]').attributes('aria-valuenow')).toBe('100')

    await new Promise((r) => setTimeout(r, 700))
    await flushPromises()
    // 批量揭晓输出根目录（默认各包同目录 → 首包目录）
    expect(invokeMock.mock.calls.find(([c]) => c === 'reveal_in_finder')?.[1]).toMatchObject({
      path: '/tmp',
    })
    expect(invokeMock.mock.calls.some(([c]) => c === 'hide_window')).toBe(true)
    expect(wrapper.find('.soft-card').exists()).toBe(false)
  })

  it('解压多包：单包失败跳过其余，汇总保留清单可重试', async () => {
    const consoleError = vi.spyOn(console, 'error').mockImplementation(() => {})
    try {
      const wrapper = await mountWith(['/tmp/a.zip', '/tmp/b.zip'])
      const appStore = useAppStore()
      const spy = vi.spyOn(appStore, 'showStatus')

      await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
      await flushPromises()
      runs[0].reject('文件已损坏')
      await flushPromises()

      // 失败不中断批量：继续下一个包
      expect(runs).toHaveLength(2)
      runs[1].resolve({ outputDir: '/tmp/b', fileCount: 1, skippedUnsafe: 0, skippedSymlink: 0 })
      await flushPromises()

      expect(spy).toHaveBeenCalledWith('已解压 1/2 个压缩包，1 个失败（文件已损坏）', {
        duration: 5000,
        kind: 'error',
      })
      // 有失败：不揭晓关窗；已成功的 b.zip 从清单剪掉，只剩失败项可重试（不会重复解出「名 2」）
      const panel = wrapper.find('.soft-card')
      expect(panel.exists()).toBe(true)
      expect(panel.text()).toContain('a.zip')
      expect(panel.text()).not.toContain('b.zip')
      expect(invokeMock.mock.calls.some(([c]) => c === 'hide_window')).toBe(false)
      expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeTruthy()
    } finally {
      consoleError.mockRestore()
    }
  })

  it('解压多包：取消停止后续包，清单只留未完成项', async () => {
    const wrapper = await mountWith(['/tmp/a.zip', '/tmp/b.zip'])
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')
    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    expect(runs).toHaveLength(1)

    // 首包完成 → 自动进第二包，此时取消
    runs[0].resolve({ outputDir: '/tmp/a', fileCount: 1, skippedUnsafe: 0, skippedSymlink: 0 })
    await flushPromises()
    expect(runs).toHaveLength(2)
    await buttonByText(wrapper.find('#si-source'), '取消')!.trigger('click')
    await flushPromises()
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_cancel')).toBe(true)

    // 在途包以「已取消」收尾：整批停止，后续包不再发起；已完成的 a.zip 剪掉
    runs[1].reject('已取消')
    await flushPromises()
    expect(spy).toHaveBeenCalledWith('已取消')
    expect(runs).toHaveLength(2)
    const panel = wrapper.find('.soft-card')
    expect(panel.text()).toContain('b.zip')
    expect(panel.text()).not.toContain('a.zip')
    expect(buttonByText(wrapper.find('#si-source'), '开始')).toBeTruthy()
  })

  it('加密压缩包：开始弹密码，回车后带密码发起解压', async () => {
    inspectInfo = { ...ARCHIVE_INFO, encrypted: true }
    const wrapper = await mountWith(['/tmp/pkg.zip'])

    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    const dialog = wrapper.find('[role="dialog"]')
    expect(dialog.exists()).toBe(true)
    // 未输密码前不发起解压
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_extract')).toBe(false)

    // 回车确认：BaseInput 对 Enter 先 emit keydown 再失焦（弹窗 document 监听收不到原生事件）。
    // 输入后弹窗重渲染（teleport stub 换 DOM 节点），重取输入框再触发
    await dialog.find('input').setValue('secret')
    await wrapper.find('[role="dialog"] input').trigger('keydown', { key: 'Enter' })
    await flushPromises()

    const extractCall = invokeMock.mock.calls.find(([c]) => c === 'archive_extract')
    expect(extractCall?.[1]).toMatchObject({
      request: { archivePath: '/tmp/pkg.zip', password: 'secret' },
    })
  })

  it('完成收尾：停留在查看压缩包子视图时先收束子视图，再关窗清空', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])
    const appStore = useAppStore()
    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()

    // 处理中进二级界面（查看压缩包 = action 行，双击执行，不经过列表 execute）
    const browse = wrapper.findAll('[role="option"]')[3]!
    expect(browse.text()).toContain('查看压缩包')
    await browse.trigger('dblclick')
    await flushPromises()
    expect(appStore.activeSubview).toBe('entries')

    runs[0].resolve({ outputDir: '/tmp/out', fileCount: 1, skippedUnsafe: 0, skippedSymlink: 0 })
    await flushPromises()
    // 完成闪现起点（仍在可见帧）即收束子视图，避免隐藏窗口上回焦
    expect(appStore.activeSubview).toBeNull()
    // 闪现期重开被拦住：否则收尾清空后仍会留下陈旧子视图
    await browse.trigger('dblclick')
    await flushPromises()
    expect(appStore.activeSubview).toBeNull()

    await new Promise((r) => setTimeout(r, 700))
    await flushPromises()
    // 收尾后不留陈旧子视图（避免最近使用恢复成空条目树），且包信息已清空
    expect(appStore.activeSubview).toBeNull()
    expect(wrapper.find('.soft-card').exists()).toBe(false)
  })

  it('后台完成（窗口已隐藏）保留子视图现场：隐藏窗上回焦有自我激活风险', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])
    const appStore = useAppStore()
    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    await wrapper.findAll('[role="option"]')[3]!.trigger('dblclick')
    await flushPromises()
    expect(appStore.activeSubview).toBe('entries')

    // 模拟窗口已在后台（blur 隐藏）：完成收尾不得在此刻收起子视图触发回焦
    const focusSpy = vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    try {
      runs[0].resolve({ outputDir: '/tmp/out', fileCount: 1, skippedUnsafe: 0, skippedSymlink: 0 })
      await flushPromises()
      expect(appStore.activeSubview).toBe('entries')
      await new Promise((r) => setTimeout(r, 700))
      await flushPromises()
      expect(appStore.activeSubview).toBe('entries')
    } finally {
      focusSpy.mockRestore()
    }
  })

  it('模式切换：含非归档文件拒绝切解压并留在压缩', async () => {
    const wrapper = await mountCompress()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    const modeSelect = wrapper.findComponent(BaseSelect)
    modeSelect.vm.$emit('update:modelValue', 'extract')
    await flushPromises()

    expect(spy).toHaveBeenCalledWith('解压仅支持压缩包文件', expect.anything())
    expect(wrapper.findComponent(BaseSelect).props('modelValue')).toBe('compress')
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_inspect')).toBe(false)
    // 已选清单与参数组保持压缩现场
    expect(wrapper.find('.soft-card').text()).toContain('报告.pdf')
    expect(wrapper.find('#si-format').exists()).toBe(true)
  })

  it('模式切换：压缩模式选入多个压缩包后可整体切解压', async () => {
    const wrapper = await mountWith([])
    // 空态切压缩 → 选入两个压缩包（压缩模式选源恒允许追加）
    wrapper.findComponent(BaseSelect).vm.$emit('update:modelValue', 'compress')
    await flushPromises()
    pickResult.push('/tmp/a.zip', '/tmp/b.zip')
    await buttonByText(wrapper.find('#si-source'), '选择文件')!.trigger('click')
    await flushPromises()
    expect(wrapper.find('.soft-card').text()).toContain('a.zip')

    // 全归档：可就地切解压，逐个 inspect（多选无查看入口）
    wrapper.findComponent(BaseSelect).vm.$emit('update:modelValue', 'extract')
    await flushPromises()
    expect(wrapper.findComponent(BaseSelect).props('modelValue')).toBe('extract')
    expect(wrapper.find('.soft-card').text()).toContain('ZIP · 1 个条目 · 10 B')
    expect(invokeMock.mock.calls.filter(([c]) => c === 'archive_inspect')).toHaveLength(2)
    expect(wrapper.find('#si-browse').exists()).toBe(false)
  })
})
