import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import BaseProgressGroup from './BaseProgressGroup.vue'

describe('BaseProgressGroup', () => {
  it('渲染进度条与百分比', () => {
    const wrapper = mount(BaseProgressGroup, { props: { value: 45, percent: 45 } })
    expect(wrapper.find('[role="progressbar"]').attributes('aria-valuenow')).toBe('45')
    expect(wrapper.find('span').text()).toBe('45%')
    wrapper.unmount()
  })

  it('inline 布局：百分比缺失时保留固定宽度槽位（不塌陷，不推挤右邻按钮）', () => {
    const wrapper = mount(BaseProgressGroup, { props: { value: null, percent: null } })
    const slot = wrapper.find('span')
    expect(slot.exists()).toBe(true)
    expect(slot.text()).toBe('')
    expect(slot.classes()).toContain('w-8')
    expect(wrapper.find('[role="progressbar"]').attributes('aria-valuenow')).toBeUndefined()
    wrapper.unmount()
  })

  it('inline 布局：轨道固定 10rem + 行内垂直居中', () => {
    const wrapper = mount(BaseProgressGroup, { props: { value: 45, percent: 45 } })
    const bar = wrapper.find('[role="progressbar"]').element.parentElement as HTMLElement
    expect(bar.classList.contains('w-40')).toBe(true)
    expect(wrapper.classes()).toContain('items-center')
    wrapper.unmount()
  })

  it('compact 布局：112px 槽，百分比恒占（左）条宽固定（无分母期不跳变）', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: { value: 42, percent: 42, layout: 'compact' },
    })
    const bar = wrapper.find('[role="progressbar"]').element.parentElement as HTMLElement
    expect(bar.classList.contains('flex-1')).toBe(true)
    expect(bar.classList.contains('w-40')).toBe(false)
    const slot = wrapper.find('span')
    expect(slot.classes()).toEqual(expect.arrayContaining(['w-8', 'text-right']))
    expect(slot.text()).toBe('42%')
    // 百分比在条左侧（DOM 顺序）
    expect(wrapper.element.firstElementChild).toBe(slot.element)

    // 无分母期：槽位仍占位（空文本），条保持 flex（宽度不变）
    const empty = mount(BaseProgressGroup, {
      props: { value: null, percent: null, layout: 'compact' },
    })
    const emptySlot = empty.find('span')
    expect(emptySlot.exists()).toBe(true)
    expect(emptySlot.text()).toBe('')
    expect(empty.find('.progress-indeterminate').exists()).toBe(true)
    empty.unmount()
    wrapper.unmount()
  })

  it('stacked 布局：条吃满整行，说明行在条下方（左大小 / 右百分比）', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: { value: 42, percent: 42, layout: 'stacked', label: '1.2/2.4 MB' },
    })
    const bar = wrapper.find('[role="progressbar"]').element.parentElement as HTMLElement
    expect(bar.classList.contains('w-40')).toBe(false)
    expect(wrapper.classes()).toContain('flex-col')
    const caption = wrapper.find('.progress-caption')
    expect(caption.exists()).toBe(true)
    const spans = caption.findAll('span')
    expect(spans[0].text()).toBe('1.2/2.4 MB')
    expect(spans[1].text()).toBe('42%')
    // 说明行在条之后（视觉在条下方）
    expect(wrapper.element.lastElementChild).toBe(caption.element)
    wrapper.unmount()
  })

  it('stacked 布局：只有大小（百分比未到）时说明行照常渲染', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: { value: null, percent: null, layout: 'stacked', label: '0/2.4 MB' },
    })
    const caption = wrapper.find('.progress-caption')
    expect(caption.exists()).toBe(true)
    expect(caption.findAll('span')[0].text()).toBe('0/2.4 MB')
    expect(caption.findAll('span')[1].text()).toBe('')
    expect(wrapper.find('.progress-indeterminate').exists()).toBe(true)
    wrapper.unmount()
  })

  it('stacked 布局：无大小无百分比时不渲染说明行（不留空行）', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: { value: null, percent: null, layout: 'stacked' },
    })
    expect(wrapper.find('.progress-caption').exists()).toBe(false)
    expect(wrapper.find('.progress-indeterminate').exists()).toBe(true)
    wrapper.unmount()
  })

  it('百分比文字类由根节点承载并继承到数字', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: { value: 100, percent: 100, textClass: 'text-xs text-muted font-mono' },
    })
    expect(wrapper.classes()).toEqual(
      expect.arrayContaining(['text-xs', 'text-muted', 'font-mono']),
    )
    expect(wrapper.find('span').text()).toBe('100%')
    wrapper.unmount()
  })
})
