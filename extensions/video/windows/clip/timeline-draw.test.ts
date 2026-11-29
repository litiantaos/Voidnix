import { describe, expect, it } from 'vitest'
import { nearestBoundary, segLayouts, segmentAtX } from './timeline-draw'
import type { TimelineSegment } from './clip-logic'

function seg(id: string, inFrame: number, outFrame: number, speed = 1): TimelineSegment {
  return {
    id,
    sourceIndex: 0,
    inFrame,
    outFrame,
    fps: { num: 30, den: 1 },
    speed,
  }
}

describe('timeline-draw geometry', () => {
  it('段宽按虚拟时长比例铺满画布', () => {
    // 30fps: 300 帧 = 10s；600 帧 = 20s；倍速 2 的 600 帧 = 10s → 总 40s
    const segments = [seg('a', 0, 300), seg('b', 0, 600), seg('c', 0, 600, 2)]
    const layout = segLayouts(40_000_000, segments, 800)
    expect(layout.map((l) => Math.round(l.w))).toEqual([200, 400, 200])
    expect(layout[0].x0).toBe(0)
    expect(layout[2].x0 + layout[2].w).toBeCloseTo(800, 6)
  })

  it('空时间线不产生布局', () => {
    expect(segLayouts(0, [seg('a', 0, 300)], 800)).toEqual([])
    expect(segLayouts(1_000_000, [], 800)).toEqual([])
  })

  it('宽块包含命中优先，窄块按中心就近容差', () => {
    const layout = segLayouts(
      1_000_000,
      [seg('wide', 0, 900), seg('narrow-1', 0, 3), seg('narrow-2', 0, 3)],
      1000,
    )
    // 宽块 90% 宽：落在块内即命中，不参与就近
    expect(segmentAtX(10, layout)).toBe(0)
    expect(segmentAtX(890, layout)).toBe(0)
    // 窄块各 ~3px，按中心 ±8px 就近；点在两者之间仍取更近的一个
    const c1 = layout[1].centerX
    const c2 = layout[2].centerX
    expect(segmentAtX(c1, layout)).toBe(1)
    expect(segmentAtX(c2, layout)).toBe(2)
    expect(segmentAtX((c1 + c2) / 2 - 0.1, layout)).toBe(1)
  })

  it('远离所有窄块时不误选', () => {
    const layout = segLayouts(1_000_000, [seg('a', 0, 3)], 1000)
    expect(segmentAtX(500, layout)).toBe(-1)
  })

  it('插入边界取最近段边界（含末尾）', () => {
    const layout = segLayouts(40_000_000, [seg('a', 0, 300), seg('b', 0, 300)], 800)
    expect(nearestBoundary(0, layout, 800)).toBe(0)
    expect(nearestBoundary(layout[0].w / 2 + 1, layout, 800)).toBe(1)
    expect(nearestBoundary(799, layout, 800)).toBe(2)
  })
})
