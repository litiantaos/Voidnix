import { describe, expect, it } from 'vitest'
import {
  displayPath,
  fileNameFromPath,
  formatBytes,
  formatDuration,
  formatMetaColumns,
} from './logic'

describe('video logic', () => {
  it('path helpers', () => {
    expect(fileNameFromPath('/Users/me/Movies/a.mp4')).toBe('a.mp4')
    expect(displayPath('/Users/me/Movies/a.mp4')).toBe('~/Movies/a.mp4')
  })

  it('formatDuration / formatBytes', () => {
    expect(formatDuration(65)).toBe('1:05')
    expect(formatDuration(3661)).toBe('1:01:01')
    expect(formatBytes(1536)).toBe('1.5 KB')
    expect(formatBytes(5 * 1024 * 1024)).toBe('5 MB')
    expect(formatBytes(0)).toBe('—')
  })

  it('formatMetaColumns', () => {
    expect(
      formatMetaColumns({
        durationSecs: 90,
        width: 1920,
        height: 1080,
        videoCodec: 'h264',
        sizeBytes: 10 * 1024 * 1024,
      }),
    ).toEqual({
      resolution: '1920×1080',
      duration: '1:30',
      codec: 'h264',
      size: '10 MB',
    })
    // 未探测 / 缺失字段统一占位，保证表格列不缺格
    expect(
      formatMetaColumns({
        durationSecs: 0,
        width: 0,
        height: 0,
        videoCodec: '',
        sizeBytes: 0,
      }),
    ).toEqual({ resolution: '—', duration: '—', codec: '—', size: '—' })
  })
})
