import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { CMD } from '@/commands'

/** Rust search_apps/search_files 返回的原始结构（serde 形状，手写） */
export interface RawSearchResult {
  id: string
  title: string
  path: string
  kind: string
  icon: string | null
  last_used: string | null
  score: number | null
  use_count: number | null
  parent: string | null
}

/** 隐藏主窗（可等待）：先派发前端预隐藏通知，再 invoke；返回 Rust 隐藏完成 Promise。
 *  需要「隐藏完成后再继续」的编排（video 剪辑交接）用，调用方负责 catch。 */
export function hideWindowAsync(auto = false): Promise<void> {
  // 通知 ContentView 释放 KeepAlive 缓存的扩展视图 DOM + compositing layer
  window.dispatchEvent(new CustomEvent('window-hiding'))
  return auto ? invoke<void>(CMD.hideWindow, { auto: true }) : invoke<void>(CMD.hideWindow)
}

/** 隐藏主窗（fire-and-forget，错误静默）。 */
export function hideWindow(auto = false) {
  hideWindowAsync(auto).catch(() => {})
}

/** 显示主窗口（从隐藏呼出：先切视图再 show，避免渲染旧视图闪现）。
 *  waitForPaint=false：视图未切换（同一界面续显），跳过双帧等待直接 show，守住唤起延迟。 */
export async function showWindow(opts: { waitForPaint?: boolean } = {}) {
  // NSWindow.isVisible 区分两种状态（JS 事件循环 / IPC 不受窗口冻结影响，仅 rAF 被停摆）：
  //  - 从未 orderFront（WKWebView 冻结，rAF 不执行）→ false：直接 invoke 解冻，
  //    首帧无旧 bitmap 不会闪现。
  //  - show-then-hide（hide 不 orderOut，alpha=0 仍 ordered-in）→ true：两层 rAF
  //    等 Vue 视图切换 + paint 完成再 show，避免 orderFront 合成上一帧旧视图闪现。
  if (
    opts.waitForPaint !== false &&
    (await getCurrentWindow()
      .isVisible()
      .catch(() => false))
  ) {
    requestAnimationFrame(() => {
      requestAnimationFrame(() => {
        invoke(CMD.showWindow).catch(() => {})
      })
    })
  } else {
    invoke(CMD.showWindow).catch(() => {})
  }
}

export const isTauri =
  typeof window !== 'undefined' &&
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ !== undefined
