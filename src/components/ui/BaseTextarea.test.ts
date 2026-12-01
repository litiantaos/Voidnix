import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'

import BaseTextarea from './BaseTextarea.vue'

// 回车提交契约：组件先 emit keydown 让消费者接管（命令菜单等），再判断是否提交。
// 消费者在 keydown 中 preventDefault 即视为已处理，组件不得再发 submit（否则命令执行与草稿发送并发）。
describe('BaseTextarea 回车提交', () => {
  it('Enter 且消费者未接管 → emit submit', async () => {
    const wrapper = mount(BaseTextarea, { props: { modelValue: '' } })

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' })

    expect(wrapper.emitted('submit')).toHaveLength(1)
    wrapper.unmount()
  })

  it('消费者在 keydown 中 preventDefault → 不再 emit submit（斜杠命令菜单接管回车）', async () => {
    const wrapper = mount(BaseTextarea, {
      props: {
        modelValue: '/model',
        onKeydown: (e: KeyboardEvent) => e.preventDefault(),
      },
    })

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' })

    expect(wrapper.emitted('submit')).toBeUndefined()
    wrapper.unmount()
  })

  it('Shift+Enter 不提交（输入换行）', async () => {
    const wrapper = mount(BaseTextarea, { props: { modelValue: '' } })

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter', shiftKey: true })

    expect(wrapper.emitted('submit')).toBeUndefined()
    wrapper.unmount()
  })

  it('submitOnEnter=false 时 Enter 不提交', async () => {
    const wrapper = mount(BaseTextarea, { props: { modelValue: '', submitOnEnter: false } })

    await wrapper.find('textarea').trigger('keydown', { key: 'Enter' })

    expect(wrapper.emitted('submit')).toBeUndefined()
    wrapper.unmount()
  })
})
