//! 无标题栏剪辑窗口的头部手势：拖动 / 双击缩放 / 关闭。
//!
//! 拖动必须位移越阈值才 startDragging——首次按下即拖动会让系统拖拽会话吞掉后续鼠标事件。
//! 双击用 mousedown 手动计时（WKWebView 的 mousedown event.detail 恒为 1、dblclick 合成
//! 不可靠）；缩放底层走 AppKit 原生 zoom（tao 对可缩放窗口直调 NSWindow.zoom）。

import { invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { CMD } from '@/commands'
import { DRAG_THRESHOLD_PX } from './useTimelineInteraction'

export function useWindowChrome() {
  let lastHeaderDownMs = 0

  function onHeaderDrag(event: MouseEvent) {
    if (event.button !== 0) return
    if ((event.target as HTMLElement).closest('button')) return
    event.preventDefault() // 拦截拖拽手势的默认选择行为
    const now = performance.now()
    if (now - lastHeaderDownMs < 400) {
      lastHeaderDownMs = 0
      zoom()
      return // 双击不进拖动
    }
    lastHeaderDownMs = now
    const startX = event.clientX
    const startY = event.clientY
    let dragging = false
    const onMove = (move: PointerEvent) => {
      if (!dragging) {
        if (Math.hypot(move.clientX - startX, move.clientY - startY) < DRAG_THRESHOLD_PX) return
        dragging = true
        cleanup()
        void getCurrentWindow()
          .startDragging()
          .catch(() => {})
      }
    }
    const cleanup = () => {
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', cleanup)
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', cleanup)
  }

  function zoom() {
    void invoke(CMD.videoClipZoom).catch(() => {})
  }

  function closeWindow() {
    // 关闭走 Rust 命令：销毁前清理媒体服务/临时素材（窗口 Destroyed 钩子）。
    void invoke(CMD.videoClipClose).catch(() => {})
  }

  return { onHeaderDrag, closeWindow }
}
