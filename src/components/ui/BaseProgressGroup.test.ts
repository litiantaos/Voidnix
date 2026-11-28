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

  it('百分比缺失时保留固定宽度槽位（不塌陷，不推挤进度条）', () => {
    const wrapper = mount(BaseProgressGroup, { props: { value: null, percent: null } })
    const slot = wrapper.find('span')
    expect(slot.exists()).toBe(true)
    expect(slot.text()).toBe('')
    expect(slot.classes()).toContain('w-8')
    expect(wrapper.find('[role="progressbar"]').attributes('aria-valuenow')).toBeUndefined()
    wrapper.unmount()
  })

  it('支持自定义轨道宽度与百分比文字样式', () => {
    const wrapper = mount(BaseProgressGroup, {
      props: {
        value: 100,
        percent: 100,
        barClass: 'flex-1 min-w-0',
        textClass: 'text-xs text-muted font-mono',
      },
    })
    const bar = wrapper.find('[role="progressbar"]').element.parentElement as HTMLElement
    expect(bar.classList.contains('flex-1')).toBe(true)
    expect(wrapper.find('span').classes()).toEqual(
      expect.arrayContaining(['w-8', 'text-xs', 'text-muted', 'font-mono']),
    )
    expect(wrapper.find('span').text()).toBe('100%')
    wrapper.unmount()
  })
})
