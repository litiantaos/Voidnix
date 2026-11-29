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
    // 参数 / 输出 / 过滤组随来源展开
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
    // 查看压缩包 = 流水线之外的跳转，收在「高级」组末位
    expect(wrapper.find('#si-browse').exists()).toBe(true)
    expect(wrapper.findAll('.group-header').map((g) => g.text())).toEqual(['通用', '输出', '高级'])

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

  it('面板「选择文件」：解压替换单包并重新 inspect', async () => {
    const wrapper = await mountWith(['/tmp/pkg.zip'])
    expect(wrapper.find('.soft-card').text()).toContain('pkg.zip')

    pickResult.push('/tmp/other.zip')
    await buttonByText(wrapper.find('.soft-card'), '选择文件')!.trigger('click')
    await flushPromises()

    // 单包替换：清单换成新包 + 重新 inspect（面板元信息仍来自 inspect 结果）
    expect(wrapper.find('.soft-card').text()).toContain('other.zip')
    const inspectCalls = invokeMock.mock.calls.filter(([c]) => c === 'archive_inspect')
    expect(inspectCalls.at(-1)?.[1]).toMatchObject({ path: '/tmp/other.zip' })
    expect(wrapper.find('#si-destDir').text()).toContain('与源文件相同')
  })

  it('加密压缩包：开始先弹密码，确定后带密码发起解压', async () => {
    inspectInfo = { ...ARCHIVE_INFO, encrypted: true }
    const wrapper = await mountWith(['/tmp/pkg.zip'])

    await buttonByText(wrapper.find('#si-source'), '开始')!.trigger('click')
    await flushPromises()
    const dialog = wrapper.find('[role="dialog"]')
    expect(dialog.exists()).toBe(true)
    // 未输密码前不发起解压
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_extract')).toBe(false)

    await dialog.find('input').setValue('secret')
    await buttonByText(dialog, '确定')!.trigger('click')
    // 无 close-on-confirm=false：BaseDialog 走 200ms 离场过渡后 emit confirm
    await new Promise((r) => setTimeout(r, 250))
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

  it('模式切换：多文件拒绝切解压并留在压缩', async () => {
    const wrapper = await mountCompress()
    const appStore = useAppStore()
    const spy = vi.spyOn(appStore, 'showStatus')

    const modeSelect = wrapper.findComponent(BaseSelect)
    modeSelect.vm.$emit('update:modelValue', 'extract')
    await flushPromises()

    expect(spy).toHaveBeenCalledWith('解压仅支持单个压缩包', expect.anything())
    expect(wrapper.findComponent(BaseSelect).props('modelValue')).toBe('compress')
    expect(invokeMock.mock.calls.some(([c]) => c === 'archive_inspect')).toBe(false)
    // 已选清单与参数组保持压缩现场
    expect(wrapper.find('.soft-card').text()).toContain('报告.pdf')
    expect(wrapper.find('#si-format').exists()).toBe(true)
  })
})
