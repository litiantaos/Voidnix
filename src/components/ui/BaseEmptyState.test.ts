import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'
import BaseEmptyState from './BaseEmptyState.vue'

describe('BaseEmptyState', () => {
  it('渲染标题与描述；默认 muted 色调', () => {
    const wrapper = mount(BaseEmptyState, {
      props: { title: '暂无内容', description: '补充说明' },
    })

    expect(wrapper.text()).toContain('暂无内容')
    expect(wrapper.text()).toContain('补充说明')
    expect(wrapper.classes()).toContain('text-muted')
  })

  it('tone=danger：图标与标题染 danger，描述保持 muted', () => {
    const wrapper = mount(BaseEmptyState, {
      props: {
        icon: 'i-ri-error-warning-line',
        title: '读取失败',
        description: '请检查权限',
        tone: 'danger',
      },
    })

    expect(wrapper.classes()).toContain('text-danger')
    expect(wrapper.classes()).not.toContain('text-muted')
    // 描述补说明不受错误色污染（attributify 文字色，非 class）
    const description = wrapper.findAll('div').at(-1)!
    expect(description.attributes('text')).toContain('muted')
  })

  it('标题/描述可任意断行并限宽：长 URL 不撑破容器', () => {
    const wrapper = mount(BaseEmptyState, {
      props: {
        title: 'error sending request for url (https://example.com/a/b)',
        description: '请检查网络',
        tone: 'danger',
      },
    })

    const title = wrapper.findAll('div').at(-2)!
    const description = wrapper.findAll('div').at(-1)!
    for (const el of [title, description]) {
      expect(el.attributes()).toHaveProperty('wrap-anywhere')
    }
  })
})
