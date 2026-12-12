import { onBeforeUnmount, onMounted, type Ref } from 'vue'

/// transitionend 兜底定时器：--duration-normal（200ms）+ 余量。WKWebView 隐藏期
/// 渲染时钟冻结、transitionend 可能不派发；JS 定时器不受冻结影响（0.01ms 弱化与
/// 冻结场景下仍释放回 auto，显式高度不滞留）
const BACKSTOP_MS = 350
/// 亚像素取整抖动容差（px）：不构成 retarget
const EPSILON = 0.5

/**
 * 列表项行高过渡：root（壳）在内容自然高度变化时显式驱动 height + CSS 过渡，
 * measure（内容层）保持自然流供 ResizeObserver 观察。
 *
 * 观察对象必须是内容而非壳自身：壳的显式高度在动画期间逐帧变化，RO 会读到动画
 * 中间值——retarget 追逐自身、过渡永不收敛；内容自然高度不受壳显式高度影响
 * （溢出被 overflow hidden 裁切，布局仍按内容计算），观察它无反馈环。
 *
 * - 挂载首帧只记录基准不动画（新行出现不生长）
 * - 动画中内容再变 → 平滑 retarget（CSS 过渡从当前计算值重定目标）
 * - 收尾只听 transitionend + JS 定时兜底：**不能监听 transitioncancel**——retarget
 *   时引擎对被中断的旧过渡派发 cancel（实测 Chromium/WebKit 如此），监听它会在
 *   重定目标的当帧误收尾清显式高度，平滑 retarget 退化为瞬时跳变；真实取消场景
 *   （display:none / content-visibility 冻结）下 end 缺席，由定时器释放回 auto
 *   （WKWebView 隐藏期渲染时钟冻结但 JS 定时器不受影响）
 * - 非 Tauri / happy-dom（无 ResizeObserver）零行为，测试经 stub 注入
 */
export function useHeightTransition(
  rootRef: Ref<HTMLElement | null | undefined>,
  measureRef: Ref<HTMLElement | null | undefined>,
): void {
  let root: HTMLElement | null = null
  /** 最近稳定自然高度（px）；0 = 尚未首帧记录 */
  let stable = 0
  let animating = false
  let ro: ResizeObserver | null = null
  let finishTimer: ReturnType<typeof setTimeout> | null = null

  function finish() {
    if (finishTimer) {
      clearTimeout(finishTimer)
      finishTimer = null
    }
    if (!root) return
    root.classList.remove('height-animating')
    root.style.height = ''
    animating = false
  }

  function onEnd(e: TransitionEvent) {
    if (e.target !== root || e.propertyName !== 'height') return
    finish()
  }

  function apply(target: number) {
    if (!root || target <= 0) return
    if (Math.abs(target - stable) < EPSILON) return
    if (stable === 0) {
      stable = target
      return
    }
    if (!animating) {
      // 锁定起始帧：先摘过渡类（auto→旧值显式化不被过渡捕获反向闪跳），
      // 显式高度落旧值并强制 layout，再挂类改目标值启动过渡
      root.classList.remove('height-animating')
      root.style.height = `${stable}px`
      void root.offsetHeight
      animating = true
    }
    root.classList.add('height-animating')
    root.style.height = `${target}px`
    stable = target
    if (finishTimer) clearTimeout(finishTimer)
    finishTimer = setTimeout(finish, BACKSTOP_MS)
  }

  onMounted(() => {
    root = rootRef.value ?? null
    const measure = measureRef.value
    if (!root || !measure || typeof ResizeObserver === 'undefined') return
    ro = new ResizeObserver(() => apply(measure.getBoundingClientRect().height))
    ro.observe(measure)
    root.addEventListener('transitionend', onEnd)
  })

  onBeforeUnmount(() => {
    finish()
    ro?.disconnect()
    ro = null
    if (root) root.removeEventListener('transitionend', onEnd)
    root = null
  })
}
