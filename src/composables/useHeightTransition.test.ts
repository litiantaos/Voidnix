import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { defineComponent, h, ref, nextTick } from 'vue'
import { useHeightTransition } from './useHeightTransition'

/** happy-dom 无 TransitionEvent 构造器：带 propertyName 的测试替身 */
class TestTransitionEvent extends Event {
  propertyName: string
  constructor(type: string, init: { propertyName: string }) {
    super(type)
    this.propertyName = init.propertyName
  }
}

/** 捕获实例的手工 RO：测试直接驱动回调（composable 回调内读元素测量值） */
class MockResizeObserver {
  static instances: MockResizeObserver[] = []
  callback: ResizeObserverCallback
  disconnected = false
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback
    MockResizeObserver.instances.push(this)
  }
  observe() {}
  disconnect() {
    this.disconnected = true
  }
}

function mountHost() {
  const Host = defineComponent({
    setup() {
      const rootRef = ref<HTMLElement | null>(null)
      const measureRef = ref<HTMLElement | null>(null)
      useHeightTransition(rootRef, measureRef)
      return () => h('div', { ref: rootRef }, [h('div', { ref: measureRef }, ['x'])])
    },
  })
  return mount(Host, { attachTo: document.body })
}

/** 驱动一次 RO 回调（measure 元素当前 mock 高度） */
function fireResize() {
  const ro = MockResizeObserver.instances.at(-1)!
  ro.callback([], ro as unknown as ResizeObserver)
}

function mockHeight(wrapper: ReturnType<typeof mountHost>, height: number) {
  const measure = wrapper.element.firstElementChild as HTMLElement
  vi.spyOn(measure, 'getBoundingClientRect').mockReturnValue({
    height,
    width: 100,
    top: 0,
    left: 0,
    right: 100,
    bottom: height,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  } as DOMRect)
}

function row(wrapper: ReturnType<typeof mountHost>) {
  return wrapper.element as HTMLElement
}

beforeEach(() => {
  MockResizeObserver.instances = []
  vi.stubGlobal('ResizeObserver', MockResizeObserver)
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('useHeightTransition', () => {
  it('挂载首帧只记录基准：无显式高度无过渡类（新行出现不生长）', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    expect(row(wrapper).style.height).toBe('')
    expect(row(wrapper).classList.contains('height-animating')).toBe(false)
    wrapper.unmount()
  })

  it('高度变化：锁旧值挂过渡类、目标落新值（壳显式驱动）', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()

    mockHeight(wrapper, 144)
    fireResize()
    const el = row(wrapper)
    expect(el.classList.contains('height-animating')).toBe(true)
    expect(el.style.height).toBe('144px')
    wrapper.unmount()
  })

  it('transitionend（height）收尾：摘类归 auto', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    mockHeight(wrapper, 144)
    fireResize()

    const el = row(wrapper)
    el.dispatchEvent(new TestTransitionEvent('transitionend', { propertyName: 'height' }))
    expect(el.classList.contains('height-animating')).toBe(false)
    expect(el.style.height).toBe('')
    wrapper.unmount()
  })

  it('非 height 属性的 transitionend 不收尾（他属性过渡不打断）', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    mockHeight(wrapper, 144)
    fireResize()

    const el = row(wrapper)
    el.dispatchEvent(new TestTransitionEvent('transitionend', { propertyName: 'opacity' }))
    expect(el.classList.contains('height-animating')).toBe(true)
    wrapper.unmount()
  })

  it('transitioncancel 不收尾：retarget 时引擎对被中断的旧过渡派发 cancel，误收尾清显式高度致跳变', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    mockHeight(wrapper, 144)
    fireResize()

    const el = row(wrapper)
    el.dispatchEvent(new TestTransitionEvent('transitioncancel', { propertyName: 'height' }))
    expect(el.classList.contains('height-animating')).toBe(true)
    expect(el.style.height).toBe('144px')
    wrapper.unmount()
  })

  it('动画中内容再变：retarget 平滑换目标（不重锁起始帧）', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    mockHeight(wrapper, 144)
    fireResize()

    // 动画进行中（未派发 transitionend）内容再变
    mockHeight(wrapper, 200)
    fireResize()
    expect(row(wrapper).style.height).toBe('200px')
    expect(row(wrapper).classList.contains('height-animating')).toBe(true)
    wrapper.unmount()
  })

  it('兜底定时器：transitionend 缺席（隐藏冻结等）仍释放回 auto', () => {
    vi.useFakeTimers()
    try {
      const wrapper = mountHost()
      mockHeight(wrapper, 64)
      fireResize()
      mockHeight(wrapper, 144)
      fireResize()
      expect(row(wrapper).classList.contains('height-animating')).toBe(true)

      vi.advanceTimersByTime(350)
      expect(row(wrapper).classList.contains('height-animating')).toBe(false)
      expect(row(wrapper).style.height).toBe('')
      wrapper.unmount()
    } finally {
      vi.useRealTimers()
    }
  })

  it('亚像素抖动（< 0.5px）不触发 retarget', () => {
    const wrapper = mountHost()
    mockHeight(wrapper, 64)
    fireResize()
    mockHeight(wrapper, 144)
    fireResize()
    // 收尾后基准为 144；144.3 的取整抖动不重新动画
    row(wrapper).dispatchEvent(new TestTransitionEvent('transitionend', { propertyName: 'height' }))

    mockHeight(wrapper, 144.3)
    fireResize()
    expect(row(wrapper).style.height).toBe('')
    expect(row(wrapper).classList.contains('height-animating')).toBe(false)
    wrapper.unmount()
  })

  it('卸载：断开 RO、移除监听、清兜底定时器', async () => {
    vi.useFakeTimers()
    try {
      const wrapper = mountHost()
      mockHeight(wrapper, 64)
      fireResize()
      mockHeight(wrapper, 144)
      fireResize()
      const ro = MockResizeObserver.instances.at(-1)!
      const el = row(wrapper)

      wrapper.unmount()
      expect(ro.disconnected).toBe(true)
      expect(el.classList.contains('height-animating')).toBe(false)
      // 卸载后兜底定时器已清（advance 不再触碰已卸载 DOM）
      vi.advanceTimersByTime(350)
      await nextTick()
      expect(el.style.height).toBe('')
    } finally {
      vi.useRealTimers()
    }
  })
})
