import { describe, expect, it } from 'vitest'
import { formatSpeed, segmentRangeText, shortenSourceName, sourceNameOf } from './clip-display'
import type { TimelineSegment } from './clip-logic'
import type { LoadedClip } from './clip-types'

function seg(inFrame: number, outFrame: number): TimelineSegment {
  return {
    id: 's',
    sourceIndex: 0,
    inFrame,
    outFrame,
    fps: { num: 30, den: 1 },
    speed: 1,
  }
}

function clip(path: string): LoadedClip {
  return {
    meta: {
      path,
      durationUs: 1_000_000,
      width: 0,
      height: 0,
      displayWidth: 0,
      displayHeight: 0,
      fpsNum: 30,
      fpsDen: 1,
      videoCodec: '',
      codecTag: '',
      pixFmt: '',
      rotation: 0,
      hasAudio: false,
      audioCodec: '',
      sampleRate: 0,
      channels: 0,
      sizeBytes: 0,
      container: '',
      previewable: true,
    },
    url: '',
    sprite: null,
    timeline: null,
  }
}

describe('clip-display', () => {
  it('倍速文案', () => {
    expect(formatSpeed(1)).toBe('1×')
    expect(formatSpeed(0.5)).toBe('0.5×')
  })

  it('源时长不足 1h 时区间省略前导 00:', () => {
    expect(segmentRangeText(seg(0, 90))).toBe('00:00:00 → 00:03:00')
  })

  it('源名取 basename，缺省为空串', () => {
    expect(sourceNameOf([clip('/a/b/demo.mp4')], 0)).toBe('demo.mp4')
    expect(sourceNameOf([], 0)).toBe('')
  })

  it('长源名按上限截断', () => {
    expect(shortenSourceName('abcdefghij', 5)).toBe('abcd…')
    expect(shortenSourceName('abc', 5)).toBe('abc')
  })
})
