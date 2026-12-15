import { describe, it, expect, beforeEach, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { h } from 'vue'
import BaseSettingsList from './BaseSettingsList.vue'
import BaseInput from './BaseInput.vue'
import type { SettingItem } from '@/types/settings'

const item: SettingItem = { id: 'name', title: '名称', type: 'custom' }
let wrapper: ReturnType<typeof mount> | null = null

beforeEach(() => {
  setActivePinia(createPinia())
})

afterEach(() => {
  wrapper?.unmount()
  wrapper = null
})

function mountList() {
  wrapper = mount(BaseSettingsList, {
    attachTo: document.body,
    props: { items: [item] },
    slots: { 'trailing-name': () => h(BaseInput, { modelValue: 'x' }) },
  })
  return wrapper
}

function pressEnter() {
  document.dispatchEvent(
    new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }),
  )
}

describe('BaseSettingsList 行内输入框', () => {
  it('行回车聚焦输入框，输入框内回车只失焦、不触发行级 execute', async () => {
    const w = mountList()
    const input = w.find('#si-name input').element as HTMLInputElement
    let focusCount = 0
    input.addEventListener('focus', () => focusCount++)

    pressEnter()
    await flushPromises()
    expect(document.activeElement).toBe(input)
    expect(focusCount).toBe(1)

    await w.find('#si-name input').trigger('keydown', { key: 'Enter' })
    await flushPromises()
    expect(document.activeElement).not.toBe(input)
    expect(focusCount).toBe(1)

    // 失焦后列表键盘恢复：再回车重新聚焦输入框
    pressEnter()
    await flushPromises()
    expect(document.activeElement).toBe(input)
    expect(focusCount).toBe(2)
  })
})
