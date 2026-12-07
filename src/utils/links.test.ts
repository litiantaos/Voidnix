import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'

const state = vi.hoisted(() => ({ isTauri: true }))
const { invoke, showToast } = vi.hoisted(() => ({
  invoke: vi.fn(() => Promise.resolve()),
  showToast: vi.fn(),
}))

vi.mock('@/utils/tauri', () => ({
  get isTauri() {
    return state.isTauri
  },
}))
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
vi.mock('@/composables/useToast', () => ({ showToast }))

import { installGlobalLinkRouter } from './links'

// 文档级监听一次安装，全文件共享（happy-dom 的 document 随测试文件隔离）
installGlobalLinkRouter()

/// 派发真实冒泡点击；返回值即 dispatchEvent 语义：false = 被 preventDefault。
function clickAnchor(href: string): boolean {
  const a = document.createElement('a')
  a.href = href
  document.body.appendChild(a)
  const hit = a.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true }))
  a.remove()
  return hit
}

describe('utils/links 全局链接路由', () => {
  beforeEach(() => {
    invoke.mockClear()
    showToast.mockClear()
  })
  afterEach(() => {
    state.isTauri = true
  })

  it('http 链接：阻止默认导航 + 经系统浏览器打开', () => {
    const hit = clickAnchor('https://example.com/a')
    expect(hit).toBe(false)
    expect(invoke).toHaveBeenCalledWith('open_external', { url: 'https://example.com/a' })
  })

  it('打开失败：弹错误 toast（不再静默）', async () => {
    invoke.mockRejectedValueOnce(new Error('boom'))
    clickAnchor('https://example.com/a')
    await vi.waitFor(() => expect(showToast).toHaveBeenCalled())
  })

  it('mailto 等非 http(s) href 不拦截（保留默认行为）', () => {
    expect(clickAnchor('mailto:someone@example.com')).toBe(true)
    expect(invoke).not.toHaveBeenCalled()
  })

  it('浏览器预览（非 Tauri）不拦截', () => {
    state.isTauri = false
    expect(clickAnchor('https://example.com/a')).toBe(true)
    expect(invoke).not.toHaveBeenCalled()
  })
})
