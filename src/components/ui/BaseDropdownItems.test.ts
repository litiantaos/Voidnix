import { describe, it, expect, afterEach } from 'vitest'
import { mount } from '@vue/test-utils'
import { h, nextTick, ref, type Ref } from 'vue'

import BaseDropdownItems from './BaseDropdownItems.vue'
import type { PanelItem } from './BaseDropdownItems.vue'

const ITEMS: PanelItem[] = [
  { type: 'item', key: 'a', label: 'A' },
  { type: 'divider' },
  { type: 'item', key: 'b', label: 'B' },
  { type: 'item', key: 'c', label: 'C', disabled: true },
] as const

const wrappers: ReturnType<typeof mount>[] = []

afterEach(() => {
  while (wrappers.length) wrappers.pop()!.unmount()
})

function mountItems(props: Record<string, unknown> = {}) {
  const wrapper = mount(BaseDropdownItems, {
    props: { items: ITEMS, ...props },
    attachTo: document.body,
  })
  wrappers.push(wrapper)
  return wrapper
}

/** 响应式宿主：驱动 activeIndex / items 变化 */
function host(activeIndex: Ref<number>, items?: Ref<PanelItem[]>) {
  return {
    setup: () => () =>
      h(BaseDropdownItems, { items: items?.value ?? ITEMS, activeIndex: activeIndex.value }),
  }
}

/** placeIndicator 不在 expose 上：经 setupState 直接重落位建立确定性基线（挂载先于几何 mock） */
function replaceIndicator(wrapper: ReturnType<typeof mount>) {
  ;(
    wrapper.findComponent(BaseDropdownItems).vm.$ as unknown as {
      setupState: { placeIndicator: (a: boolean) => void }
    }
  ).setupState.placeIndicator(false)
}

/** happy-dom 无布局：按行序写死几何（分隔符占 9px） */
function mockGeometry(wrapper: ReturnType<typeof mount>) {
  let y = 0
  for (const row of wrapper.findAll('.menu-item')) {
    Object.defineProperty(row.element, 'offsetTop', { value: y, configurable: true })
    Object.defineProperty(row.element, 'offsetHeight', { value: 32, configurable: true })
    y += 41
  }
}

describe('BaseDropdownItems 选中滑层', () => {
  it('挂载即瞬时落位 activeIndex 行，行保留 ui-active 且背景让位滑块', async () => {
    const wrapper = mountItems({ activeIndex: 2 })
    mockGeometry(wrapper)
    replaceIndicator(wrapper)

    const indicator = wrapper.get('.selection-indicator')
    expect(indicator.attributes('style')).toContain('translateY(41px)')
    expect(indicator.attributes('style')).toContain('height: 32px')
    const rows = wrapper.findAll('.menu-item')
    expect(rows[1].classes()).toContain('menu-focus-row')
    expect(rows[1].classes()).toContain('ui-active')
    expect(rows[0].classes()).not.toContain('menu-focus-row')
  })

  it('activeIndex 切换：滑层跟随新行（键盘 / 悬停同路径）', async () => {
    const activeIndex = ref(0)
    const wrapper = mount(host(activeIndex), { attachTo: document.body })
    wrappers.push(wrapper)
    mockGeometry(wrapper)
    replaceIndicator(wrapper)

    // 动画路径契约：仅写 transform / height，不读 offsetHeight 触发强制同步布局
    //（瞬时路径才有）；探测行经 own 属性遮蔽原型 getter 计数
    let layoutReads = 0
    Object.defineProperty(wrapper.get('.selection-indicator').element, 'offsetHeight', {
      get: () => {
        layoutReads++
        return 0
      },
      configurable: true,
    })
    activeIndex.value = 2
    await nextTick()
    const indicator = wrapper.get('.selection-indicator')
    expect(indicator.attributes('style')).toContain('translateY(41px)')
    expect(layoutReads).toBe(0)
    expect(wrapper.findAll('.menu-item')[1].classes()).toContain('menu-focus-row')
  })

  it('activeIndex 指向禁用项或越界：滑层隐藏；回到可用行瞬时重现', async () => {
    const activeIndex = ref(0)
    const wrapper = mount(host(activeIndex), { attachTo: document.body })
    wrappers.push(wrapper)

    activeIndex.value = 3
    await nextTick()
    expect(wrapper.get('.selection-indicator').attributes('style')).toContain('display: none')

    activeIndex.value = -1
    await nextTick()
    expect(wrapper.get('.selection-indicator').attributes('style')).toContain('display: none')

    // 隐藏态 → 可用行：经 animated 入口仍走瞬时分支（不从过期位置滑来）
    activeIndex.value = 2
    await nextTick()
    const style = wrapper.get('.selection-indicator').attributes('style')
    expect(style).not.toContain('display: none')
    expect(style).toContain('translateY(0px)')
  })

  it('items 替换：按当前几何瞬时重落位', async () => {
    const items = ref<PanelItem[]>([...ITEMS])
    const wrapper = mount(host(ref(0), items), { attachTo: document.body })
    wrappers.push(wrapper)
    mockGeometry(wrapper)
    replaceIndicator(wrapper)

    const first = wrapper.findAll('.menu-item')[0]!.element
    Object.defineProperty(first, 'offsetTop', { value: 120, configurable: true })
    items.value = [{ type: 'item', key: 'a', label: 'A' }, ...ITEMS.slice(1)]
    await nextTick()
    // 同 key 复用元素，几何变化后取新值；transition 已复位（非 none）供后续移动起滑
    const indicator = wrapper.get('.selection-indicator')
    expect(indicator.attributes('style')).toContain('translateY(120px)')
    expect(indicator.attributes('style')).not.toContain('transition: none')
  })
})
