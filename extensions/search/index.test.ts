import { describe, it, expect, vi, beforeEach } from 'vitest'

const h = vi.hoisted(() => ({ showToast: vi.fn() }))

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => () => {}) }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }))
vi.mock('@/composables/useToast', () => ({ showToast: h.showToast }))
vi.mock('@/utils/tauri', () => ({ isTauri: true }))

import { invoke } from '@tauri-apps/api/core'
import { registerMessages } from '@/runtime/i18n'
import ext from './index'

// 失败路径会 console.error 技术细节（不展示给用户），测试里静音
vi.spyOn(console, 'error').mockImplementation(() => {})

registerMessages({ 'search.launchFailed': { 'zh-CN': '打开 {name} 失败' } })

const appResult = {
  id: 'app-1',
  title: 'WorkBuddy',
  data: { path: '/Applications/WorkBuddy.app' },
} as never

describe('search 启动失败提示', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  it('成功：调用 launch_app，不弹提示', async () => {
    await ext.onExecute!(appResult)
    expect(invoke).toHaveBeenCalledWith('launch_app', { path: '/Applications/WorkBuddy.app' })
    expect(h.showToast).not.toHaveBeenCalled()
  })

  it('open 失败：错误 toast 且吞掉异常（不打断关窗）', async () => {
    vi.mocked(invoke).mockRejectedValueOnce(new Error('open exited 1: boom'))
    await expect(ext.onExecute!(appResult)).resolves.toBeUndefined()
    // 主窗随后隐藏：toast 是独立原生 NSPanel，隐藏后仍可见
    expect(h.showToast).toHaveBeenCalledWith('打开 WorkBuddy 失败', {
      kind: 'error',
      duration: 4000,
    })
  })

  it('结果无 path：不调命令', async () => {
    await ext.onExecute!({ id: 'x', title: 'x', data: {} } as never)
    expect(invoke).not.toHaveBeenCalled()
  })
})
