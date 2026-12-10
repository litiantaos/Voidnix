import { describe, it, expect } from 'vitest'
import { mount } from '@vue/test-utils'
import ResultItem from './ResultItem.vue'
import type { SearchResult } from '@/runtime/types'

function errorItem(data: Record<string, unknown> = {}): SearchResult {
  return {
    id: 'rates-err',
    extId: 'currency',
    title: '汇率获取失败',
    description: '网络错误，请稍后重试。',
    icon: 'i-ri-error-warning-line',
    data: { kind: 'extension', ...data },
  }
}

describe('ResultItem 错误结果行语义色', () => {
  it('data.tone=danger：仅副标题小字 danger，标题/图标保持常规色', () => {
    const wrapper = mount(ResultItem, { props: { item: errorItem({ tone: 'danger' }) } })

    // 标题与图标不染红（仍是普通结果行的主色/扩展 accent）
    expect(wrapper.find('span.block.truncate').classes()).not.toContain('text-danger')
    expect(wrapper.find('i').classes()).toContain('text-accent')
    expect(wrapper.find('i').classes()).not.toContain('text-danger')
    // 错误语义落在副标题小字
    expect(wrapper.find('span.flex-1.min-w-0.truncate').classes()).toContain('text-danger')
    wrapper.unmount()
  })

  it('普通扩展结果：副标题不染红；isHighlight 仍让标题走 accent', () => {
    const normal = mount(ResultItem, { props: { item: errorItem() } })
    expect(normal.find('span.block.truncate').classes()).not.toContain('text-danger')
    expect(normal.find('i').classes()).toContain('text-accent')
    expect(normal.find('span.flex-1.min-w-0.truncate').classes()).not.toContain('text-danger')
    normal.unmount()

    const highlighted = mount(ResultItem, {
      props: { item: errorItem({ isHighlight: true }) },
    })
    expect(highlighted.find('span.block.truncate').classes()).toContain('text-accent')
    highlighted.unmount()

    // 标题高亮与副标题错误色互不影响
    const both = mount(ResultItem, {
      props: { item: errorItem({ isHighlight: true, tone: 'danger' }) },
    })
    expect(both.find('span.block.truncate').classes()).toContain('text-accent')
    expect(both.find('span.flex-1.min-w-0.truncate').classes()).toContain('text-danger')
    both.unmount()
  })
})
