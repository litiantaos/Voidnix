import { describe, it, expect, vi } from 'vitest'
import { mount } from '@vue/test-utils'
import { nextTick } from 'vue'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

import '@/locales'
import '../locales'
import AnnotationPalette from './AnnotationPalette.vue'
import BaseButton from '@/components/ui/BaseButton.vue'

const COLORS = [
  '#ff3b30',
  '#ff9500',
  '#ffcc00',
  '#34c759',
  '#007aff',
  '#5856d6',
  '#af52de',
  '#ffffff',
  '#000000',
]

function mountPalette(overrides: Record<string, unknown> = {}) {
  return mount(AnnotationPalette, {
    props: {
      sel: { x: 100, y: 100, w: 400, h: 200 },
      activeTool: 'rect',
      color: '#ff3b30',
      lineWidth: 3,
      fontSize: 20,
      textBg: false,
      blurAmount: 16,
      blurMode: 'selection',
      screenHeight: 800,
      screenWidth: 1200,
      recordPrefs: { systemAudio: true, microphone: false, fps: 30, openClip: true },
      ...overrides,
    },
  })
}

function swatches(wrapper: ReturnType<typeof mountPalette>) {
  return wrapper
    .findAllComponents(BaseButton)
    .filter((btn) => COLORS.includes(btn.props('title') as string))
}

describe('AnnotationPalette 标注工具栏与录屏入口', () => {
  it('颜色触发器与色板色块统一为 ghost 按钮，选中色用 active 面', async () => {
    const wrapper = mountPalette()
    const trigger = wrapper.get('[title="颜色"]')

    expect(trigger.classes()).toContain('ui-btn-ghost')
    expect(trigger.classes()).not.toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('false')
    expect(trigger.attributes('aria-label')).toBe('颜色')
    expect(wrapper.get('[title="矩形"]').attributes('aria-pressed')).toBe('true')
    expect(wrapper.get('[title="直线"]').attributes('aria-pressed')).toBe('false')

    await trigger.trigger('click')
    await nextTick()

    const list = swatches(wrapper)
    expect(list).toHaveLength(COLORS.length)
    for (const btn of list) {
      expect(btn.props('variant')).toBe('ghost')
    }
    expect(trigger.classes()).toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('true')
    expect(list.find((btn) => btn.props('title') === '#ff3b30')?.classes()).toContain('ui-active')
    expect(list.find((btn) => btn.props('title') === '#ff3b30')?.attributes('aria-pressed')).toBe(
      'true',
    )
    expect(list.find((btn) => btn.props('title') === '#007aff')?.classes()).not.toContain(
      'ui-active',
    )
    expect(list.find((btn) => btn.props('title') === '#007aff')?.attributes('aria-pressed')).toBe(
      'false',
    )
  })

  it('点选色板色块：抛 color、收起面板并撤销触发器 active', async () => {
    const wrapper = mountPalette()
    const trigger = wrapper.get('[title="颜色"]')
    await trigger.trigger('click')
    await nextTick()

    await wrapper.get('[title="#007aff"]').trigger('click')
    await nextTick()

    expect(wrapper.emitted('color')).toEqual([['#007aff']])
    expect(swatches(wrapper)).toHaveLength(0)
    expect(trigger.classes()).not.toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('false')
  })

  it('录屏子面板展开期间触发按钮保持 active，再次点击收起', async () => {
    const wrapper = mountPalette()
    const trigger = wrapper.get('[title="录屏"]')

    expect(trigger.classes()).not.toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('false')

    await trigger.trigger('click')
    await nextTick()

    expect(wrapper.find('[title="录制系统声音"]').exists()).toBe(true)
    expect(trigger.classes()).toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('true')
    expect(wrapper.get('[title="录制系统声音"]').attributes('aria-pressed')).toBe('true')
    expect(wrapper.get('[title="录制麦克风"]').attributes('aria-pressed')).toBe('false')
    expect(wrapper.get('[title="录屏后打开剪辑"]').attributes('aria-pressed')).toBe('true')

    await trigger.trigger('click')
    await nextTick()

    expect(wrapper.find('[title="录制系统声音"]').exists()).toBe(false)
    expect(trigger.classes()).not.toContain('ui-active')
    expect(trigger.attributes('aria-expanded')).toBe('false')
  })

  it('帧率单按钮：值 + 切换箭头，点击在 30 / 60 间切换且不收起面板', async () => {
    const wrapper = mountPalette()
    await wrapper.get('[title="录屏"]').trigger('click')
    await nextTick()

    const fps = wrapper.get('[title="录制帧率"]')
    expect(fps.text()).toContain('30')
    expect(fps.find('i.i-ri-arrow-down-s-line').exists()).toBe(true)

    await fps.trigger('click')
    await nextTick()

    expect(wrapper.emitted('record-prefs')).toEqual([
      [{ systemAudio: true, microphone: false, fps: 60, openClip: true }],
    ])
    expect(fps.text()).toContain('60')
    expect(wrapper.find('[title="录制系统声音"]').exists()).toBe(true)
  })

  it('配置为非 30 / 60 的合法帧率时按钮直接显示当前值，点击归一', async () => {
    const wrapper = mountPalette({
      recordPrefs: { systemAudio: true, microphone: false, fps: 24, openClip: true },
    })
    await wrapper.get('[title="录屏"]').trigger('click')
    await nextTick()

    const fps = wrapper.get('[title="录制帧率"]')
    expect(fps.text()).toContain('24')

    await fps.trigger('click')
    await nextTick()

    expect(wrapper.emitted('record-prefs')).toEqual([
      [{ systemAudio: true, microphone: false, fps: 30, openClip: true }],
    ])
    expect(fps.text()).toContain('30')
  })

  it('文字样式 / 模糊模式图标与标题跟随当前状态，点击切回另一模式', async () => {
    const text = mountPalette({ activeTool: 'text', textBg: true })
    const textBtn = text.get('[title="底色模式"]')
    expect(textBtn.find('i.i-ri-input-method-fill').exists()).toBe(true)
    await textBtn.trigger('click')
    expect(text.emitted('text-bg')).toEqual([[false]])
    text.unmount()

    const blur = mountPalette({ activeTool: 'blur', blurMode: 'text' })
    const blurBtn = blur.get('[title="模糊选区内文本"]')
    expect(blurBtn.find('i.i-ri-t-box-line').exists()).toBe(true)
    await blurBtn.trigger('click')
    expect(blur.emitted('blur-mode')).toEqual([['selection']])
    blur.unmount()
  })

  it('文字样式 / 模糊模式为单按钮切换，带切换箭头并抛对应事件', async () => {
    const text = mountPalette({ activeTool: 'text' })
    const textBtn = text.get('[title="纯文本"]')
    expect(textBtn.find('i.i-ri-arrow-down-s-line').exists()).toBe(true)
    await textBtn.trigger('click')
    expect(text.emitted('text-bg')).toEqual([[true]])
    text.unmount()

    const blur = mountPalette({ activeTool: 'blur' })
    const blurBtn = blur.get('[title="模糊整个选区"]')
    expect(blurBtn.find('i.i-ri-arrow-down-s-line').exists()).toBe(true)
    await blurBtn.trigger('click')
    expect(blur.emitted('blur-mode')).toEqual([['text']])
    blur.unmount()
  })
})
