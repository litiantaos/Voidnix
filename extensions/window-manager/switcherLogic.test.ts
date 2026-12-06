import { describe, it, expect } from 'vitest'
import { clampIndex, rowTarget, step, type TilePos } from './switcherLogic'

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

describe('clampIndex', () => {
  it('区间内原样，越界钳到首 / 末项', () => {
    expect(clampIndex(1, 5)).toBe(1)
    expect(clampIndex(-1, 5)).toBe(0)
    expect(clampIndex(99, 5)).toBe(4)
  })

  it('空列表恒 0', () => {
    expect(clampIndex(3, 0)).toBe(0)
  })
})

/** 6 列网格的瓦片位置：行距 140、列距 184 */
function grid(n: number): TilePos[] {
  return Array.from({ length: n }, (_, i) => ({
    top: Math.floor(i / 6) * 140,
    left: (i % 6) * 184,
  }))
}

describe('rowTarget', () => {
  it('取上 / 下一行中水平最近的瓦片（末行不满时对齐最近列）', () => {
    const pos = grid(8) // 两行：0-5 / 6-7
    expect(rowTarget(pos, 2, 1)).toBe(7)
    expect(rowTarget(pos, 7, -1)).toBe(1)
    expect(rowTarget(pos, 0, 1)).toBe(6)
  })

  it('首尾行环形', () => {
    const pos = grid(8)
    expect(rowTarget(pos, 0, -1)).toBe(6)
    expect(rowTarget(pos, 6, 1)).toBe(0)
  })

  it('单行退化为环形步进', () => {
    const pos = grid(4)
    expect(rowTarget(pos, 2, 1)).toBe(3)
    expect(rowTarget(pos, 0, -1)).toBe(3)
  })

  it('下标越界 / 空列表钳回合法区间', () => {
    expect(rowTarget([], 0, 1)).toBe(0)
    expect(rowTarget(grid(3), 9, 1)).toBe(2)
  })
})
