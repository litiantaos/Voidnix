import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'
import BaseErrorNotice from './BaseErrorNotice.vue'

describe('BaseErrorNotice', () => {
  it('渲染说明文案；无 detail 时只有一行说明', () => {
    const wrapper = mount(BaseErrorNotice, { props: { message: '网络连接失败' } })

    expect(wrapper.text()).toContain('网络连接失败')
    expect(wrapper.findAll('p')).toHaveLength(1)
  })

  it('detail 存在时以下层技术文本呈现，原文保留', () => {
    const raw = 'error sending request for url (https://example.com/a/b)'
    const wrapper = mount(BaseErrorNotice, {
      props: { message: '更新失败', detail: raw },
    })

    const paragraphs = wrapper.findAll('p')
    expect(paragraphs).toHaveLength(2)
    expect(paragraphs[0].text()).toBe('更新失败')
    expect(paragraphs[1].text()).toBe(raw)
  })

  it('说明与详情均可任意断行，长 URL 不撑破容器', () => {
    const wrapper = mount(BaseErrorNotice, {
      props: { message: '更新失败', detail: 'https://example.com/very/long/path' },
    })

    for (const p of wrapper.findAll('p')) {
      expect(p.attributes()).toHaveProperty('wrap-anywhere')
    }
  })
})
