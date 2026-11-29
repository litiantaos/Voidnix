import { describe, it, expect, afterEach, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { defineComponent, h, KeepAlive, nextTick, ref } from 'vue'

import BaseSelect from './BaseSelect.vue'

const PROPS = {
  modelValue: 'a',
  options: [
    { label: 'A', value: 'a' },
    { label: 'B', value: 'b' },
  ],
}

// 下拉经 Teleport 挂 body：真实 Transition 才能验证离场后的节点清理
const MOUNT_OPTS = {
  attachTo: document.body,
  global: { stubs: { transition: false } },
}

function findPanel() {
  return document.querySelector('[data-select-dropdown]')
}

async function openDropdown(wrapper: ReturnType<typeof mount>) {
  await wrapper.find('[role="combobox"]').trigger('mousedown')
  await vi.waitFor(() => expect(findPanel()).not.toBeNull(), { timeout: 2000 })
}

async function expectPanelClosed() {
  // 离场过渡（onLeave settle 220ms 兜底）结束后 Teleport 节点才移除
  await vi.waitFor(() => expect(findPanel()).toBeNull(), { timeout: 2000 })
}

const wrappers: ReturnType<typeof mount>[] = []

function mountSelect(component: Parameters<typeof mount>[0], props?: Record<string, unknown>) {
  const wrapper = mount(component, { ...(props ? { props } : {}), ...MOUNT_OPTS })
  wrappers.push(wrapper)
  return wrapper
}

afterEach(() => {
  while (wrappers.length) wrappers.pop()!.unmount()
  // Teleport 面板 / KeepAlive 存储容器可能残留在 body，防跨用例污染
  document.body.innerHTML = ''
})

describe('BaseSelect 下拉生命周期', () => {
  it('点击触发器展开下拉，选中后写回并收起', async () => {
    const wrapper = mountSelect(BaseSelect, PROPS)
    await openDropdown(wrapper)
    expect(findPanel()).not.toBeNull()

    const items = findPanel()!.querySelectorAll(':scope > div')
    expect(items.length).toBe(2)
    ;(items[1] as HTMLElement).click()
    await nextTick()
    expect(wrapper.emitted('update:modelValue')?.at(-1)).toEqual(['b'])

    await expectPanelClosed()
  })

  // 回归：下拉展开时隐藏窗口，再次唤起会重置回主界面，Teleport 到 body 的面板
  // 若随 isOpen 残留，会以缓存容器内塌陷的锚点定位显示在视口左上角
  it('window-hiding 收起展开中的下拉', async () => {
    const wrapper = mountSelect(BaseSelect, PROPS)
    await openDropdown(wrapper)
    expect(findPanel()).not.toBeNull()

    window.dispatchEvent(new CustomEvent('window-hiding'))
    await nextTick()
    expect(wrapper.find('[role="combobox"]').attributes('aria-expanded')).toBe('false')

    await expectPanelClosed()
  })

  // 回归：Rust hide_main 直调隐藏（video 剪辑交接 / 剪贴板粘贴 / 截图等）没有前端
  // window-hiding，隐藏后经 window-hidden 广播收口
  it('window-hidden 收起展开中的下拉', async () => {
    const wrapper = mountSelect(BaseSelect, PROPS)
    await openDropdown(wrapper)
    expect(findPanel()).not.toBeNull()

    window.dispatchEvent(new CustomEvent('window-hidden'))
    await nextTick()
    expect(wrapper.find('[role="combobox"]').attributes('aria-expanded')).toBe('false')

    await expectPanelClosed()
  })

  // 回归：KeepAlive 切走（主快捷键重置回主界面 / 快捷键换扩展）即收面板；
  // 停用后再激活不得复活
  it('KeepAlive 停用收起展开中的下拉，再激活不复活', async () => {
    const show = ref(true)
    const Host = defineComponent({
      setup: () => () =>
        h(KeepAlive, null, {
          default: () => (show.value ? h(BaseSelect, PROPS) : null),
        }),
    })
    const wrapper = mountSelect(Host)
    await nextTick()
    await openDropdown(wrapper)
    expect(findPanel()).not.toBeNull()

    show.value = false
    await nextTick()
    await expectPanelClosed()

    show.value = true
    await nextTick()
    await nextTick()
    expect(findPanel()).toBeNull()
  })
})

describe('BaseSelect 禁用态', () => {
  it('disabled：退出 Tab 序列、标记 aria-disabled，点击/键盘都不展开', async () => {
    const wrapper = mountSelect(BaseSelect, { ...PROPS, disabled: true })
    const trigger = wrapper.find('[role="combobox"]')

    expect(trigger.attributes('tabindex')).toBe('-1')
    expect(trigger.attributes('aria-disabled')).toBe('true')

    await trigger.trigger('mousedown')
    await trigger.trigger('keydown', { key: 'Enter' })
    await nextTick()
    expect(findPanel()).toBeNull()
  })

  it('默认可用：tabindex=0 且无 aria-disabled', () => {
    const wrapper = mountSelect(BaseSelect, PROPS)
    const trigger = wrapper.find('[role="combobox"]')

    expect(trigger.attributes('tabindex')).toBe('0')
    expect(trigger.attributes('aria-disabled')).toBeUndefined()
  })

  it('disabled 时 mousedown 不残留 suppressClickToggle，重新启用后 click 仍可展开', async () => {
    const disabled = ref(true)
    const Host = defineComponent({
      setup: () => () => h(BaseSelect, { ...PROPS, disabled: disabled.value }),
    })
    const wrapper = mountSelect(Host)
    await nextTick()

    await wrapper.find('[role="combobox"]').trigger('mousedown')
    disabled.value = false
    await nextTick()
    await wrapper.find('[role="combobox"]').trigger('click')

    await vi.waitFor(() => expect(findPanel()).not.toBeNull(), { timeout: 2000 })
  })
})
