import { watch, onMounted, onUnmounted, onDeactivated, nextTick, type Ref } from 'vue'
import {
  computePosition,
  autoUpdate,
  offset as offsetMiddleware,
  flip,
  shift,
  size,
  type Placement,
} from '@floating-ui/dom'

interface UseFloatingOptions {
  isOpen: Ref<boolean>
  placement?: Placement
  offset?: number
  padding?: number
  matchWidth?: boolean
}

/**
 * 定位 + 进出场动画时序内聚 + 瞬态生命周期收口（窗口隐藏 / KeepAlive 停用即收起）。
 *
 * 跳变根因：Transition 的进场动画（rAF 驱动）与 computePosition 的 resolve（microtask）
 * 竞态——元素可能在位置精确前就开始变可见。治本：让进场动画等到定位完成之后才开始。
 *
 * - 位置直接写入 floating DOM（不经响应式 :style，避开 Vue patch 与 paint 的二次竞态）
 * - onEnter：挂载即 opacity:0 → await 定位（含 flip）→ 淡入；位移方向随 dropUp
 * - 消费者：v-if + <Transition :css="false" @enter @leave>，无需 :style / dropUp
 */
export function useFloating(
  referenceRef: Ref<HTMLElement | null>,
  floatingRef: Ref<HTMLElement | null>,
  options: UseFloatingOptions,
) {
  let cleanup: (() => void) | null = null
  // 进场方向（dropUp）由 flip 决定，update 写入；hooks 在 update 之后读，时序保证
  let dropUp = false

  function update(): Promise<void> {
    const reference = referenceRef.value
    const floating = floatingRef.value
    if (!reference || !floating) return Promise.resolve()
    const padding = options.padding ?? 12
    return computePosition(reference, floating, {
      placement: options.placement ?? 'bottom-start',
      middleware: [
        offsetMiddleware(options.offset ?? 4),
        flip({ padding }),
        shift({ padding }),
        size({
          padding,
          apply({ availableHeight, elements }) {
            Object.assign(elements.floating.style, {
              maxHeight: `${Math.max(availableHeight, 0)}px`,
              overflowY: 'auto',
            })
          },
        }),
      ],
    }).then(({ x, y, placement: p }) => {
      dropUp = p.startsWith('top')
      floating.style.position = 'fixed'
      floating.style.top = `${y}px`
      floating.style.left = `${x}px`
      floating.style.zIndex = '9999'
      if (options.matchWidth) floating.style.minWidth = `${reference.offsetWidth}px`
    })
  }

  // 进场：元素挂载即不可见，定位（含 flip）完成后再淡入——首帧可见即精确位置、方向正确
  function onEnter(el: Element, done: () => void) {
    const node = el as HTMLElement
    node.style.opacity = '0'
    nextTick(async () => {
      const reference = referenceRef.value
      if (!reference) {
        settle(node, done)
        return
      }
      cleanup?.()
      cleanup = autoUpdate(reference, node, update)
      await update()
      // 定位完成，淡入：设初始偏移 → 强制 reflow 生效 → 设终态触发过渡
      node.style.transform = `translateY(${dropUp ? '4px' : '-4px'}) scale(.95)`
      void node.offsetHeight
      node.style.transition =
        'opacity var(--duration-fast) var(--ease-out), transform var(--duration-fast) var(--ease-out)'
      node.style.opacity = '1'
      node.style.transform = ''
      settle(node, done)
    })
  }

  function onLeave(el: Element, done: () => void) {
    const node = el as HTMLElement
    cleanup?.()
    cleanup = null
    node.style.transition = 'opacity 100ms var(--ease-in), transform 100ms var(--ease-in)'
    node.style.opacity = '0'
    node.style.transform = `translateY(${dropUp ? '4px' : '-4px'}) scale(.95)`
    settle(node, done)
  }

  // transitionend 取首次 + 超时兜底（防 transition 被中断致 done 永不触发）
  function settle(node: HTMLElement, done: () => void) {
    let called = false
    const finish = () => {
      if (called) return
      called = true
      done()
    }
    node.addEventListener('transitionend', finish, { once: true })
    setTimeout(finish, 220)
  }

  watch(options.isOpen, (open) => {
    if (!open) {
      cleanup?.()
      cleanup = null
    }
  })

  /**
   * 视口/宿主生命周期收口（与 useActionPanel 同一范式）：浮层是瞬态 UI，
   * KeepAlive 切屏（主快捷键回主界面 / 换扩展 / 进出子视图）或窗口隐藏即收起。
   *
   * - window-hiding：前端 hideWindow 隐藏前的同步通知（主流路径）
   * - window-hidden：Rust hide_main 隐藏后的权威广播（video 剪辑交接 / 剪贴板粘贴 /
   *   截图 / clean-mode / finder-ext 等不经前端 hideWindow 的直调路径）
   *
   * 两者都只做浮层收起，不把 window-hidden 并入 window-hiding——直调路径未做（也不
   * 应在此补做）前端隐藏前的 compositing 释放 / 搜索作废 / 剪贴板归位等时序敏感编排。
   * Teleport 到 body 的面板不随宿主 deactivate 移除，isOpen 残留会让它在下一屏出现
   * ——锚点已随实例移入缓存容器，Floating UI 重算 rect 塌到视口左上角。
   * 消费者只声明 isOpen，生命周期收口由本 composable 统一承担。
   */
  function dismiss() {
    options.isOpen.value = false
  }

  onDeactivated(dismiss)
  onMounted(() => {
    window.addEventListener('window-hiding', dismiss)
    window.addEventListener('window-hidden', dismiss)
  })
  onUnmounted(() => {
    window.removeEventListener('window-hiding', dismiss)
    window.removeEventListener('window-hidden', dismiss)
    cleanup?.()
    cleanup = null
  })

  return { onEnter, onLeave }
}
