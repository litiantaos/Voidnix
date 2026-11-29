import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'

import BaseButton from './BaseButton.vue'

describe('BaseButton 禁用态', () => {
  it('默认可用：不挂 disabled / ui-disabled', () => {
    const wrapper = mount(BaseButton, { slots: { default: '保存' } })

    expect(wrapper.attributes('disabled')).toBeUndefined()
    expect(wrapper.classes()).not.toContain('ui-disabled')
    expect(wrapper.attributes('aria-busy')).toBeUndefined()
  })

  it('disabled：原生 disabled + ui-disabled', () => {
    const wrapper = mount(BaseButton, {
      props: { disabled: true },
      slots: { default: '保存' },
    })

    expect(wrapper.attributes('disabled')).toBeDefined()
    expect(wrapper.classes()).toContain('ui-disabled')
    expect(wrapper.text()).toContain('保存')
  })

  it('loading：禁用交互 + spinner + aria-busy，主钮面色降级类同时生效', () => {
    const wrapper = mount(BaseButton, {
      props: { loading: true, variant: 'primary' },
      slots: { default: '处理中' },
    })

    expect(wrapper.attributes('disabled')).toBeDefined()
    expect(wrapper.attributes('aria-busy')).toBe('true')
    expect(wrapper.classes()).toContain('ui-disabled')
    expect(wrapper.classes()).toContain('ui-loading')
    expect(wrapper.classes()).toContain('ui-btn-primary')
    expect(wrapper.find('i.i-ri-loader-4-line').exists()).toBe(true)
  })

  it('loading 与 icon 互斥：优先渲染 spinner，避免尺寸跳变', () => {
    const wrapper = mount(BaseButton, {
      props: { loading: true, icon: 'i-ri-save-line' },
    })

    expect(wrapper.find('i.i-ri-loader-4-line').exists()).toBe(true)
    expect(wrapper.find('i.i-ri-save-line').exists()).toBe(false)
  })
})
