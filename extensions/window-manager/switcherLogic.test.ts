import { describe, it, expect } from 'vitest'
import { cycleWindow, flatten, moveGroup, selectionAt, step } from './switcherLogic'
import type { SwitcherGroup, SwitcherWindow } from './switcherLogic'

function win(id: number, title: string, focused = false): SwitcherWindow {
  return { id, title, minimized: false, fullscreen: false, focused }
}

function sample(): SwitcherGroup[] {
  return [
    { pid: 1, app: 'Safari', windows: [win(10, 'GitHub - Voidnix', true), win(11, '文档')] },
    { pid: 2, app: 'Finder', windows: [win(20, '文稿')] },
    { pid: 3, app: 'Terminal', windows: [win(30, 'zsh'), win(31, 'ssh'), win(32, 'vim')] },
  ]
}

describe('flatten', () => {
  it('按分组顺序平铺', () => {
    expect(flatten(sample()).map((w) => w.id)).toEqual([10, 11, 20, 30, 31, 32])
  })
})

describe('selectionAt', () => {
  it('平铺下标映射到卡片内坐标', () => {
    expect(selectionAt(sample(), 0)).toEqual({ gi: 0, wi: 0 })
    expect(selectionAt(sample(), 1)).toEqual({ gi: 0, wi: 1 })
    expect(selectionAt(sample(), 2)).toEqual({ gi: 1, wi: 0 })
    expect(selectionAt(sample(), 5)).toEqual({ gi: 2, wi: 2 })
  })

  it('越界钳到首 / 末项，空列表归零', () => {
    expect(selectionAt(sample(), -1)).toEqual({ gi: 0, wi: 0 })
    expect(selectionAt(sample(), 99)).toEqual({ gi: 2, wi: 2 })
    expect(selectionAt([], 0)).toEqual({ gi: 0, wi: 0 })
  })
})

describe('step', () => {
  it('环形步进', () => {
    expect(step(0, 3, 1)).toBe(1)
    expect(step(2, 3, 1)).toBe(0)
    expect(step(0, 3, -1)).toBe(2)
    expect(step(1, 3, -1)).toBe(0)
  })

  it('空列表恒 0', () => {
    expect(step(5, 0, 1)).toBe(0)
  })
})

describe('moveGroup', () => {
  it('环形切换应用卡片并回到首窗口', () => {
    expect(moveGroup(sample(), { gi: 2, wi: 2 }, 1)).toEqual({ gi: 0, wi: 0 })
    expect(moveGroup(sample(), { gi: 0, wi: 1 }, -1)).toEqual({ gi: 2, wi: 0 })
  })
})

describe('cycleWindow', () => {
  it('卡片内环形切换', () => {
    expect(cycleWindow(sample(), { gi: 2, wi: 2 }, 1)).toEqual({ gi: 2, wi: 0 })
    expect(cycleWindow(sample(), { gi: 2, wi: 0 }, -1)).toEqual({ gi: 2, wi: 2 })
  })

  it('单窗口卡片返回 null（调用方回退到切换应用）', () => {
    expect(cycleWindow(sample(), { gi: 1, wi: 0 }, 1)).toBeNull()
  })
})
