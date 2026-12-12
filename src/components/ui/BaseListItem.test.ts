import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'
import { defineComponent, h, ref, nextTick } from 'vue'
import BaseListItem from './BaseListItem.vue'

// 动态 slot 存在性翻转：`<template v-if #trailing>` 经编译为父 render 期决定 slots
// 集合项（条件不在 slot 函数内），slot 集合形态不参与响应式、由父 render 驱动同步。
// BaseListItem 的空判定因此必须在 render 期求值——computed 缓存在 slot 函数内的
// 响应式读取失效后重算为 false，缺席分支依赖集为空，false 永久锁死，slot 再度传入
// 也不恢复（brew 更新按钮「刷新列表」完成后消失且不回来的根因）。
describe('BaseListItem 动态 slot 翻转', () => {
  /** 行体 = 壳（行高过渡 root）内 measure 层：布局类全部在此层（壳零样式） */
  const row = (wrapper: ReturnType<typeof mount>) =>
    wrapper.element.firstElementChild as HTMLElement

  it('默认：标题列占满，行尾槽按内容收放', () => {
    const wrapper = mount(BaseListItem, {
      props: { title: '归档名称' },
      slots: { trailing: () => h('div', { class: 'ti' }) },
    })
    const [content, trailing] = Array.from(row(wrapper).children) as HTMLElement[]
    expect(content.className).toContain('flex-1')
    expect(trailing.className).toContain('flex-none')
    wrapper.unmount()
  })

  it('标题 prop 路径：包装层截断，垂直居中由标题列 self-stretch 承担', () => {
    const wrapper = mount(BaseListItem, { props: { title: '归档名称' } })
    expect(row(wrapper).className).toContain('items-start')
    const content = row(wrapper).children[0] as HTMLElement
    expect(content.className).toContain('self-stretch')
    expect(content.children[0].className).toContain('truncate')
    wrapper.unmount()
  })

  it('无副标题的标题行：标题列 self-stretch 撑满行高，单行标题在图标井行内垂直居中', () => {
    // 回归：列不拉伸时 justify-center 无从生效，无副标题行（行高由 42px 井决定）的
    // 标题钉在行顶部（视觉靠上）。修复 = 列 self-stretch + justify-center 居中文字栈
    const wrapper = mount(BaseListItem, {
      props: { icon: 'i-ri-folder-line' },
      slots: { title: () => h('span', { class: 'tt' }, '单行标题') },
    })
    expect(row(wrapper).className).toContain('items-start')
    const column = row(wrapper).children[1] as HTMLElement
    expect(column.className).toContain('self-stretch')
    expect(column.querySelector('.tt')).toBeTruthy()
    wrapper.unmount()
  })

  it('副标题默认单行截断；subtitleTitle 提供悬停全文', () => {
    const wrapper = mount(BaseListItem, {
      props: { title: '网关', subtitle: '绑定失败：error sending request…' },
    })
    const subtitle = wrapper.find('.flex-1.min-w-0.truncate')
    expect(subtitle.attributes('title')).toBeUndefined()

    const withTooltip = mount(BaseListItem, {
      props: {
        title: '网关',
        subtitle: '绑定失败：error sending request…',
        subtitleTitle: 'error sending request for url (https://example.com)',
      },
    })
    expect(withTooltip.find('.flex-1.min-w-0.truncate').attributes('title')).toContain(
      'https://example.com',
    )
    wrapper.unmount()
    withTooltip.unmount()
  })

  it('标题 slot 路径：根顶对齐、包装层不截断（内容自管），行尾自居中', () => {
    const wrapper = mount(BaseListItem, {
      slots: {
        title: () => h('div', { class: 'tt' }, '多行标题'),
        trailing: () => h('div', { class: 'ti' }),
      },
    })
    expect(row(wrapper).className).toContain('items-start')
    const [content, trailing] = Array.from(row(wrapper).children) as HTMLElement[]
    expect(content.className).toContain('self-stretch')
    expect(content.children[0].className).not.toContain('truncate')
    expect(trailing.className).toContain('self-center')
    wrapper.unmount()
  })

  it('attr 透传落壳层根（单根组件，非 fragment）：外部 id 定位不受行高过渡壳影响', () => {
    const wrapper = mount(BaseListItem, {
      props: { title: 't' },
      attrs: { id: 'si-x', 'data-test': 'row' },
    })
    expect(wrapper.element.id).toBe('si-x')
    expect(wrapper.element.dataset.test).toBe('row')
    wrapper.unmount()
  })

  it('trailing slot 消失后再出现，容器与内容必须恢复渲染', async () => {
    // slot 函数内的响应式读取：模拟真实消费（brew 按钮读 running/runningStep），
    // 使 computed 依赖非空、具备失效途径——这是锁死 false 的必要条件
    const touch = ref(0)
    const show = ref(true)
    const wrapper = mount(
      defineComponent({
        setup: () => () =>
          h(
            BaseListItem,
            { title: 't' },
            show.value
              ? {
                  trailing: () => {
                    void touch.value
                    return h('button', { class: 'tb' }, 'x')
                  },
                }
              : {},
          ),
      }),
    )
    expect(wrapper.find('.tb').exists()).toBe(true)

    // 先令 slot 内依赖失效（对应 brew 运行态清空），再撤掉 slot（对应 v-if 翻 false）
    touch.value++
    show.value = false
    await nextTick()
    expect(wrapper.find('.tb').exists()).toBe(false)

    // slot 再度传入（对应新状态 has_update=true）：必须恢复
    show.value = true
    await nextTick()
    expect(wrapper.find('.tb').exists()).toBe(true)
    wrapper.unmount()
  })
})
