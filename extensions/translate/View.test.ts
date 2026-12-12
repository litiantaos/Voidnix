import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { nextTick } from 'vue'

// View 层聚焦时序测试：快捷键唤起（窗口从隐藏 show）时 window-focused 事件先于
// WebKit 页面焦点状态翻转到达——document.hasFocus() 仍为 false。onWinFocused 若经
// maybeFocusInput 的 hasFocus 守卫会永久错过聚焦（输入框无焦，回车落到 body 被
// 结果列表执行 copyAndHide 误触关窗）。Tauri invoke / 事件 / 扩展状态全部 mock。
const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(async () => () => {}),
  appStore: {
    activeExtId: 'translate',
    activeSubview: null,
    fullscreenView: null,
    isDialogOpen: false,
    showStatus: vi.fn(),
  },
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: mocks.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: mocks.listen }))
vi.mock('./config', () => ({
  config: {
    configs: [{ type: 'youdao', appKey: 'k', appSecret: 's' }],
  },
  resolveAiTargets: () => [],
}))
vi.mock('@/stores/app', () => ({
  useAppStore: () => mocks.appStore,
  // ./index 顶层经 defineExtension 引用（快捷键 toggle 构造），仅注册不执行
  makeToggleHandler: () => () => {},
  copyAndHide: vi.fn(),
}))

import '@/locales'
import './locales'
import {
  isTranslating,
  inputText,
  pendingText,
  translateResults,
  type TranslateResult,
} from './index'
import { CMD } from '@/commands'
import View from './View.vue'

function mountView() {
  // attachTo：detached 树内 focus() 不改变 document.activeElement，需挂到 body
  return mount(View, { attachTo: document.body })
}

describe('translate View 聚焦', () => {
  let hasFocusSpy: ReturnType<typeof vi.spyOn> | null = null

  beforeEach(() => {
    vi.clearAllMocks()
    isTranslating.value = false
  })
  afterEach(() => {
    // 断言失败也恢复，防 mock 泄漏影响后续用例
    hasFocusSpy?.mockRestore()
    hasFocusSpy = null
  })

  it('window-focused 先于页面焦点翻转到达（hasFocus 仍 false）时仍聚焦输入框', async () => {
    hasFocusSpy = vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    const wrapper = mountView()
    // onMounted 异步链落定后 textarea 渲染
    await flushPromises()
    await nextTick()

    window.dispatchEvent(new Event('window-focused'))
    await nextTick()
    expect(document.activeElement?.tagName).toBe('TEXTAREA')

    wrapper.unmount()
  })

  it('翻译进行中（isTranslating）window-focused 不抢焦点（选词翻译让位语义）', async () => {
    isTranslating.value = true
    const wrapper = mountView()
    await flushPromises()
    await nextTick()

    window.dispatchEvent(new Event('window-focused'))
    await nextTick()
    expect(document.activeElement?.tagName).not.toBe('TEXTAREA')

    wrapper.unmount()
  })
})

describe('translate 动作菜单（右键 / Cmd+Enter，键盘启停朗读）', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    // mockReset：清实现（悬挂 promise 用例的 mockImplementation 不泄漏到后续用例）；
    // 再补默认 resolved 实现——无实现的 mock 返回 undefined，View 内 .then 链会崩
    mocks.invoke.mockReset()
    mocks.invoke.mockResolvedValue(undefined)
    isTranslating.value = false
    pendingText.value = ''
    inputText.value = ''
    translateResults.value = []
  })

  async function mountWithResults(results: TranslateResult[]) {
    translateResults.value = results
    const wrapper = mountView()
    await flushPromises()
    await nextTick()
    return wrapper
  }

  function menuEl(): HTMLElement | null {
    return document.querySelector('[role="menu"]')
  }

  function clickMenuItem(label: string) {
    const menu = menuEl()
    const row = [...(menu?.querySelectorAll('div') ?? [])].find((d) => d.textContent === label)
    row?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  }

  /// 右键首行弹面板：BaseList 选中行 + nextTick 延迟 emit → toggleOpen → openFor 全链
  async function openByRightClick(wrapper: ReturnType<typeof mountView>) {
    await wrapper.find('[role="option"]').trigger('contextmenu')
    await nextTick()
    await flushPromises()
    await nextTick()
  }

  it('右键译文行弹出面板：朗读译文 + 复制译文', async () => {
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    await openByRightClick(wrapper)
    const menu = menuEl()
    expect(menu).not.toBeNull()
    expect(menu!.textContent).toContain('朗读译文')
    expect(menu!.textContent).toContain('复制译文')
    wrapper.unmount()
  })

  it('面板执行朗读 → speak_text（语种按译文脚本推断）', async () => {
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    await openByRightClick(wrapper)
    clickMenuItem('朗读译文')
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledWith(CMD.speakText, { text: 'hello world', lang: 'en' })
    wrapper.unmount()
  })

  it('朗读中再开面板显示「停止朗读」，执行 → stop_speech', async () => {
    // speak_text 挂起不 resolve：朗读持续中，speakingIndex 保持
    mocks.invoke.mockImplementation((cmd: string) =>
      cmd === CMD.speakText ? new Promise(() => {}) : Promise.resolve(),
    )
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    await openByRightClick(wrapper)
    clickMenuItem('朗读译文')
    await flushPromises()
    // 动作后面板关闭；再右键同一行 → 该行朗读中 → 停止朗读
    expect(menuEl()).toBeNull()
    await openByRightClick(wrapper)
    expect(menuEl()!.textContent).toContain('停止朗读')
    clickMenuItem('停止朗读')
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledWith(CMD.stopSpeech)
    wrapper.unmount()
  })

  it('面板执行复制译文 → pasteboard_write_text + toast（不隐藏窗口）', async () => {
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    await openByRightClick(wrapper)
    clickMenuItem('复制译文')
    await flushPromises()
    expect(mocks.invoke).toHaveBeenCalledWith(CMD.pasteboardWriteText, { text: 'hello world' })
    expect(mocks.appStore.showStatus).toHaveBeenCalledWith('已复制')
    wrapper.unmount()
  })

  it('Esc 关闭面板回焦翻译输入框（不抢 readonly 主搜索框）', async () => {
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    await openByRightClick(wrapper)
    // 面板打开后焦点在面板；Esc 关闭 → refocus 回翻译 textarea
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))
    await nextTick()
    await flushPromises()
    await nextTick()
    expect(menuEl()).toBeNull()
    expect(document.activeElement?.tagName).toBe('TEXTAREA')
    wrapper.unmount()
  })

  it('Cmd+Enter 键盘打开面板', async () => {
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', metaKey: true }))
    await nextTick()
    await flushPromises()
    await nextTick()
    expect(menuEl()).not.toBeNull()
    wrapper.unmount()
  })

  it('加载中（无译文）的行不可开面板', async () => {
    const wrapper = await mountWithResults([
      { source: 'x', translation: '', engine: '有道翻译', loading: true },
    ])
    await openByRightClick(wrapper)
    expect(menuEl()).toBeNull()
    wrapper.unmount()
  })

  it('喇叭图标作 flex 子项渲染（结构契约：裸 <i> 图标无 display，块流父级下零尺寸不可见）', async () => {
    // UnoCSS 图标规则不声明 display：裸 <i> 在块流父级里计算为 inline、width/height 不生效
    // 即不可见（曾因包装层写成 flex-none/block 而图标消失）。happy-dom 无布局算不出尺寸，
    // 故单测锁「图标是 flex 容器的子项」这一产生盒子的结构条件；可见性本身由 e2e
    // （translate.spec 真实浏览器 toBeVisible）兜底
    const wrapper = await mountWithResults([
      { source: '你好世界', translation: 'hello world', engine: '有道翻译' },
    ])
    const icon = wrapper.find('[role="option"] [role="button"]')
    expect(icon.exists()).toBe(true)
    expect(icon.element.tagName).toBe('I')
    const wrap = icon.element.parentElement!
    expect(wrap.hasAttribute('flex')).toBe(true)
    expect(wrap.getAttribute('items')).toBe('center')
    // 作 meta 行末段值：分隔点由 .meta-line > * + *::before 生成在包装层
    expect(wrap.closest('.meta-line')).not.toBeNull()
    expect(wrap.previousElementSibling?.textContent).toBe('有道翻译')
    wrapper.unmount()
  })
})
