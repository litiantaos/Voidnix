import { describe, it, expect, vi } from 'vitest'
import { mount } from '@vue/test-utils'

import BaseInput from './BaseInput.vue'

// 回车契约：原生 keydown 被组件 stopPropagation（弹窗 document 监听收不到），
// 消费方（归档名称回车开始、密码弹窗回车确认）依赖组件先 emit keydown 再失焦。

describe('BaseInput 回车', () => {
  it('Enter：先 emit keydown（含事件对象），再失焦', async () => {
    const onKeydown = vi.fn()
    const wrapper = mount(BaseInput, {
      props: { modelValue: 'x', onKeydown },
      attachTo: document.body,
    })

    await wrapper.find('input').trigger('keydown', { key: 'Enter' })

    expect(onKeydown).toHaveBeenCalledTimes(1)
    expect((onKeydown.mock.calls[0][0] as KeyboardEvent).key).toBe('Enter')
    // 失焦提交：输入框不再是 activeElement
    expect(document.activeElement).not.toBe(wrapper.find('input').element)
    wrapper.unmount()
  })

  it('非 Enter 键同样经 emit 上抛', async () => {
    const onKeydown = vi.fn()
    const wrapper = mount(BaseInput, { props: { modelValue: '', onKeydown } })

    await wrapper.find('input').trigger('keydown', { key: 'ArrowDown' })

    expect(onKeydown).toHaveBeenCalledTimes(1)
    expect((onKeydown.mock.calls[0][0] as KeyboardEvent).key).toBe('ArrowDown')
  })
})
