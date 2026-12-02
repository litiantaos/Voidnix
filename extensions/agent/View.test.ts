import { describe, it, expect, beforeAll, beforeEach, afterEach, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { defineComponent, h, KeepAlive, nextTick, ref } from 'vue'
import type { AgentMessage } from '@/types/agent'
import { CMD } from '@/commands'
import { pinyinReady } from '@/utils/fuzzy'

// 斜杠命令 / 文件粘贴的 View 层行为：
// - `/` 前缀 → 命令菜单；↑↓/Enter/Esc 由输入区接管
// - 命令复用顶栏动作（modelMenuTick / historyMenuTick），不新增业务实现
// - Finder 文件粘贴 → Rust 读粘贴板路径后插入路径文本；纯文本粘贴不拦截
const mocks = vi.hoisted(() => {
  const holder: {
    invoke: ReturnType<typeof vi.fn>
    agentApi?: {
      messages: { value: AgentMessage[] }
      isGenerating: { value: boolean }
      sendMessage: ReturnType<typeof vi.fn>
      abort: ReturnType<typeof vi.fn>
      newConversation: ReturnType<typeof vi.fn>
    }
    modelMenuTick?: { value: number }
    historyMenuTick?: { value: number }
    appStore: Record<string, unknown>
  } = {
    invoke: vi.fn(),
    appStore: {
      activeExtId: 'agent',
      activeSubview: null,
      isDialogOpen: false,
      setActiveExtension: vi.fn(),
    },
  }
  return holder
})

// isTauri 在模块求值期定格：文件粘贴路径要先于 import 打开（hoisted 先于 import 执行）
vi.hoisted(() => {
  ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {}
})

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/plugin-shell', () => ({ open: vi.fn() }))
vi.mock('@/stores/app', () => ({
  useAppStore: () => mocks.appStore,
}))
vi.mock('./config', async () => {
  const { computed } = await import('vue')
  return { isAgentProviderReady: computed(() => true) }
})
vi.mock('./agent', async () => {
  const { ref } = await import('vue')
  const messages = ref<AgentMessage[]>([])
  const isGenerating = ref(false)
  const agentApi = {
    messages,
    isGenerating,
    sendMessage: vi.fn(),
    abort: vi.fn(),
    newConversation: vi.fn(async () => {
      messages.value = []
    }),
  }
  const focusInputTick = ref(0)
  const modelMenuTick = ref(0)
  const historyMenuTick = ref(0)
  mocks.agentApi = agentApi
  mocks.modelMenuTick = modelMenuTick
  mocks.historyMenuTick = historyMenuTick
  return { useAgentChat: () => agentApi, focusInputTick, modelMenuTick, historyMenuTick }
})

import './locales'
import View from './View.vue'

// 斜杠命令拼音匹配复用搜索的 pinyin-pro（运行时 main.ts prewarm）
beforeAll(async () => {
  await pinyinReady()
})

function mountView(): VueWrapper {
  return mount(View, { attachTo: document.body })
}

function textarea(wrapper: VueWrapper) {
  return wrapper.find('textarea')
}

function slashItems(wrapper: VueWrapper) {
  return wrapper.findAll('.agent-slash-item')
}

/** 构造带 clipboardData 的 paste 事件（happy-dom 无系统剪贴板，事件对象直接注入数据） */
function pasteEvent(payload: {
  types: string[]
  files?: { name: string }[]
  text?: string
}): Event {
  const event = new Event('paste', { bubbles: true, cancelable: true })
  Object.defineProperty(event, 'clipboardData', {
    value: {
      types: payload.types,
      files: payload.files ?? [],
      getData: () => payload.text ?? '',
    },
  })
  return event
}

describe('agent View 斜杠命令', () => {
  let wrapper: VueWrapper | null = null

  beforeEach(() => {
    mocks.invoke.mockReset()
    mocks.invoke.mockResolvedValue(undefined)
    mocks.agentApi?.sendMessage.mockClear()
    mocks.agentApi?.newConversation.mockClear()
    if (mocks.agentApi) mocks.agentApi.messages.value = []
    if (mocks.modelMenuTick) mocks.modelMenuTick.value = 0
    if (mocks.historyMenuTick) mocks.historyMenuTick.value = 0
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
  })

  it('输入 / 打开命令菜单（三项，与顶栏动作一致）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/')
    await nextTick()

    const items = slashItems(wrapper)
    expect(items).toHaveLength(3)
    expect(items.map((i) => i.find('.agent-slash-label').text())).toEqual([
      '新会话',
      '切换模型',
      '历史消息',
    ])
    // 选项名后常显英文名
    expect(items.map((i) => i.find('.agent-slash-en').text())).toEqual([
      '· New chat',
      '· Switch model',
      '· History',
    ])
  })

  it('关键字过滤候选（/mod → 仅切换模型）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/mod')
    await nextTick()

    expect(slashItems(wrapper)).toHaveLength(1)
    expect(slashItems(wrapper)[0]?.find('.agent-slash-label').text()).toBe('切换模型')
  })

  it('拼音过滤候选（/moxing、/xh → 命中中文命令）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/moxing')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)
    expect(slashItems(wrapper)[0]?.find('.agent-slash-label').text()).toBe('切换模型')

    await textarea(wrapper).setValue('/xh')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)
    expect(slashItems(wrapper)[0]?.find('.agent-slash-label').text()).toBe('新会话')
  })

  it('短查询 /h 默认选中历史消息，不误执行破坏性的新会话', async () => {
    mocks.agentApi?.messages.value.push({
      id: 'm1',
      role: 'user',
      parts: [{ type: 'text', text: '保留我' }],
    })
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/h')
    await nextTick()

    // 历史消息英文前缀得分最高排首位；新会话/切换模型只作为弱候选排后
    expect(slashItems(wrapper)[0]?.find('.agent-slash-label').text()).toBe('历史消息')

    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await nextTick()

    expect(mocks.historyMenuTick?.value).toBe(1)
    expect(mocks.agentApi?.newConversation).not.toHaveBeenCalled()
    expect(mocks.agentApi?.messages.value).toHaveLength(1)
  })

  it('光标移出文本末尾 / 点击中间编辑时收起菜单（token 只在末尾有效）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('hi /mod')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)

    // ← 移光标：收起菜单、放行光标移动
    await textarea(wrapper).trigger('keydown', { key: 'ArrowLeft' })
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(0)
    expect(textarea(wrapper).element.value).toBe('hi /mod')

    // 回焦到末尾 → 菜单恢复
    await textarea(wrapper).trigger('focus')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)

    // 点击文本中间（光标不在末尾）→ 收起
    const el = textarea(wrapper).element as HTMLTextAreaElement
    el.setSelectionRange(0, 0)
    await textarea(wrapper).trigger('click')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(0)
  })

  it('词中斜杠 / token 后空白不触发菜单', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('etc/hosts')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(0)

    await textarea(wrapper).setValue('/model ')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(0)
  })

  it('Enter 执行选中命令：只消费命令 token 并请求顶栏打开模型下拉（不发送消息）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/model')
    await nextTick()
    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await nextTick()

    expect(mocks.modelMenuTick?.value).toBe(1)
    expect(textarea(wrapper).element.value).toBe('')
    expect(slashItems(wrapper)).toHaveLength(0)
    expect(mocks.agentApi?.sendMessage).not.toHaveBeenCalled()
  })

  it('已输入草稿后空白 + / 触发；执行只消费命令 token，草稿保留且不误发送', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('帮我看看 /mod')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)

    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await nextTick()

    expect(mocks.modelMenuTick?.value).toBe(1)
    expect(textarea(wrapper).element.value).toBe('帮我看看')
    expect(mocks.agentApi?.sendMessage).not.toHaveBeenCalled()
  })

  it('Shift+Enter 不执行命令（保留换行语义）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/model')
    await nextTick()

    const ev = new KeyboardEvent('keydown', {
      key: 'Enter',
      shiftKey: true,
      bubbles: true,
      cancelable: true,
    })
    textarea(wrapper).element.dispatchEvent(ev)

    expect(ev.defaultPrevented).toBe(false)
    expect(mocks.modelMenuTick?.value).toBe(0)
  })

  it('↑↓ 移动选中项后 Enter 执行', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/')
    await nextTick()
    // 首项新会话 → ↓ 到切换模型
    await textarea(wrapper).trigger('keydown', { key: 'ArrowDown' })
    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await nextTick()

    expect(mocks.modelMenuTick?.value).toBe(1)
    expect(mocks.agentApi?.newConversation).not.toHaveBeenCalled()
  })

  it('点击候选执行（mousedown 不夺焦）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/new')
    await nextTick()

    await slashItems(wrapper)[0]?.trigger('click')
    await flushPromises()

    expect(mocks.agentApi?.newConversation).toHaveBeenCalledTimes(1)
    expect(textarea(wrapper).element.value).toBe('')
  })

  it('Esc 收起菜单但保留文本，继续输入重新打开（不冒泡到全局导航）', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(3)

    // 全局导航（useResultNavigation）在 document 上监听 Escape；菜单打开时必须被 stopPropagation 拦住
    const docKeys: string[] = []
    const onDocKey = (e: KeyboardEvent) => docKeys.push(e.key)
    document.addEventListener('keydown', onDocKey)
    await textarea(wrapper).trigger('keydown', { key: 'Escape' })
    document.removeEventListener('keydown', onDocKey)
    await nextTick()

    expect(docKeys).not.toContain('Escape')
    expect(slashItems(wrapper)).toHaveLength(0)
    expect(textarea(wrapper).element.value).toBe('/')

    // 重新聚焦 → 菜单恢复（不必再敲键）
    await textarea(wrapper).trigger('focus')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(3)

    // 继续输入 → 候选过滤
    await textarea(wrapper).setValue('/mo')
    await nextTick()
    expect(slashItems(wrapper)).toHaveLength(1)
  })

  it('/history 无历史消息时提示，不开空浮层', async () => {
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/history')
    await nextTick()
    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await flushPromises()

    expect(mocks.historyMenuTick?.value).toBe(0)
    expect(mocks.invoke).toHaveBeenCalledWith(CMD.showToast, expect.objectContaining({}))
    expect(textarea(wrapper).element.value).toBe('')
  })

  it('有历史消息时 /history 请求打开历史浮层', async () => {
    mocks.agentApi?.messages.value.push({
      id: 'm1',
      role: 'user',
      parts: [{ type: 'text', text: '第一条' }],
    })
    wrapper = mountView()
    await flushPromises()

    await textarea(wrapper).setValue('/history')
    await nextTick()
    await textarea(wrapper).trigger('keydown', { key: 'Enter' })
    await nextTick()

    expect(mocks.historyMenuTick?.value).toBe(1)
  })
})

describe('agent View 文件粘贴', () => {
  let wrapper: VueWrapper | null = null

  beforeEach(() => {
    mocks.invoke.mockReset()
    mocks.invoke.mockResolvedValue(undefined)
    mocks.agentApi?.sendMessage.mockClear()
    if (mocks.agentApi) mocks.agentApi.messages.value = []
  })

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
  })

  it('粘贴 Finder 文件：拦截默认行为，插入反引号路径并补尾随空格', async () => {
    mocks.invoke.mockImplementation(async (cmd: string) =>
      cmd === CMD.agentClipboardFilePaths ? ['/tmp/a.pdf', '/tmp/b c.txt'] : undefined,
    )
    wrapper = mountView()
    await flushPromises()

    const event = pasteEvent({ types: ['Files'], files: [{ name: 'a.pdf' }] })
    textarea(wrapper).element.dispatchEvent(event)
    await flushPromises()
    await nextTick()

    expect(event.defaultPrevented).toBe(true)
    expect(mocks.invoke).toHaveBeenCalledWith(CMD.agentClipboardFilePaths)
    expect(textarea(wrapper).element.value).toBe('`/tmp/a.pdf` `/tmp/b c.txt` ')
  })

  it('路径读取失败时回退粘贴板纯文本', async () => {
    mocks.invoke.mockRejectedValue(new Error('no pasteboard'))
    wrapper = mountView()
    await flushPromises()

    const event = pasteEvent({
      types: ['Files'],
      files: [{ name: 'a.pdf' }],
      text: 'a.pdf',
    })
    textarea(wrapper).element.dispatchEvent(event)
    await flushPromises()
    await nextTick()

    expect(textarea(wrapper).element.value).toBe('a.pdf')
  })

  it('纯文本粘贴不拦截（保留原生粘贴行为）', async () => {
    wrapper = mountView()
    await flushPromises()

    const event = pasteEvent({ types: ['text/plain'], text: 'hello' })
    textarea(wrapper).element.dispatchEvent(event)
    await nextTick()

    expect(event.defaultPrevented).toBe(false)
    expect(mocks.invoke).not.toHaveBeenCalledWith(CMD.agentClipboardFilePaths)
  })

  it('在光标处插入路径并保留前后文本（选中区替换）', async () => {
    mocks.invoke.mockImplementation(async (cmd: string) =>
      cmd === CMD.agentClipboardFilePaths ? ['/tmp/a.txt'] : undefined,
    )
    wrapper = mountView()
    await flushPromises()

    const el = textarea(wrapper).element as HTMLTextAreaElement
    const ref = '`/tmp/a.txt` '
    await textarea(wrapper).setValue('AB')
    el.setSelectionRange(1, 1)

    el.dispatchEvent(pasteEvent({ types: ['Files'], files: [{ name: 'a.txt' }] }))
    await flushPromises()
    await nextTick()

    // 前面是非空白（A）→ 补一个前导空格，路径与前后文都隔开
    expect(el.value).toBe(`A ${ref}B`)
    expect(el.selectionStart).toBe(1 + 1 + ref.length)

    // 有选区时替换选区；插入点在开头 → 不加前导空格
    await textarea(wrapper).setValue('XYZ')
    el.setSelectionRange(0, 1)
    el.dispatchEvent(pasteEvent({ types: ['Files'], files: [{ name: 'a.txt' }] }))
    await flushPromises()
    await nextTick()

    expect(el.value).toBe(`${ref}YZ`)
  })

  it('前导空格：已有空白不重复、开头不加、非空白才补', async () => {
    mocks.invoke.mockImplementation(async (cmd: string) =>
      cmd === CMD.agentClipboardFilePaths ? ['/tmp/a.txt'] : undefined,
    )
    wrapper = mountView()
    await flushPromises()

    const el = textarea(wrapper).element as HTMLTextAreaElement
    const ref = '`/tmp/a.txt` '
    const paste = async (value: string, start: number, end = start) => {
      // 闭包内 TS 不再保留 wrapper 的 mount 后收窄，显式断言非空
      await textarea(wrapper!).setValue(value)
      el.setSelectionRange(start, end)
      el.dispatchEvent(pasteEvent({ types: ['Files'], files: [{ name: 'a.txt' }] }))
      await flushPromises()
      await nextTick()
    }

    // 前一个字符是空格 → 直接粘
    await paste('请看 ', 3)
    expect(el.value).toBe(`请看 ${ref}`)

    // 前一个字符是换行 → 同样视为空白，不重复补
    await paste('第一行\n', 4)
    expect(el.value).toBe(`第一行\n${ref}`)

    // 前面是文字 → 补一个空格
    await paste('请看', 2)
    expect(el.value).toBe(`请看 ${ref}`)

    // 初始位置 → 不加前导空格
    await paste('abc', 0)
    expect(el.value).toBe(`${ref}abc`)
  })
})

describe('agent View 激活聚焦', () => {
  let wrapper: VueWrapper | null = null
  /** 模拟主搜索框：进入扩展前焦点所在（happy-dom blur 后 activeElement 为 null，会使 hasFocus 误判） */
  let searchAnchor: HTMLInputElement | null = null

  afterEach(() => {
    wrapper?.unmount()
    wrapper = null
    searchAnchor?.blur()
    searchAnchor?.remove()
    searchAnchor = null
    vi.restoreAllMocks()
  })

  it('窗口内再进入（KeepAlive 重激活）聚焦输入框', async () => {
    // 复刻 ContentView 的 KeepAlive：切走停用（DOM 移入缓存容器）、再进入重激活。
    // 窗口已 key 时没有 window-focused，缓存命中也不再 mount——聚焦只能由 onActivated 补。
    const show = ref(true)
    const Host = defineComponent({
      setup: () => () => h(KeepAlive, () => (show.value ? h(View) : null)),
    })
    wrapper = mount(Host, { attachTo: document.body })
    await flushPromises()

    const el = wrapper.find('textarea').element as HTMLTextAreaElement
    // 进入扩展前焦点在主搜索框，模拟从最近使用 / 工具列表选中进入
    searchAnchor = document.createElement('input')
    document.body.appendChild(searchAnchor)
    searchAnchor.focus()
    expect(document.activeElement).toBe(searchAnchor)

    show.value = false
    await nextTick()
    show.value = true
    await nextTick()
    await nextTick()

    expect(document.activeElement).toBe(el)
  })

  it('窗口未聚焦（隐藏态唤起中）不抢焦，交由 window-focused 补', async () => {
    // 隐藏窗口里聚焦可编辑元素会触发 WebKit 抢前台，mount / onActivated 都必须保留 hasFocus 守卫
    vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    const show = ref(true)
    const Host = defineComponent({
      setup: () => () => h(KeepAlive, () => (show.value ? h(View) : null)),
    })
    wrapper = mount(Host, { attachTo: document.body })
    await flushPromises()

    searchAnchor = document.createElement('input')
    document.body.appendChild(searchAnchor)
    searchAnchor.focus()

    show.value = false
    await nextTick()
    show.value = true
    await nextTick()
    await nextTick()

    expect(document.activeElement).toBe(searchAnchor)
  })
})
