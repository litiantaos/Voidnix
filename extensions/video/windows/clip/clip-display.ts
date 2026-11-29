//! 剪辑窗口展示辅助：纯格式化，不持有状态（panel / 时间轴 / 窗口共用）。

import { formatBytes, joinMeta } from '@/utils/format'
import { formatTimecode, frameToUs, segSourceUs, type TimelineSegment } from './clip-logic'
import type { LoadedClip } from './clip-types'

export function formatSpeed(speed: number): string {
  return `${speed}×`
}

/** 段源区间文案：源时长 < 1h 时剥掉前导 00: 时段（窄卡不被截断）。 */
export function segmentRangeText(seg: TimelineSegment): string {
  const underHour = segSourceUs(seg) < 3_600_000_000
  const fmt = (us: number) => {
    const text = formatTimecode(us, seg.fps)
    return underHour ? text.replace(/^00:/, '') : text
  }
  return `${fmt(frameToUs(seg.inFrame, seg.fps))} → ${fmt(frameToUs(seg.outFrame, seg.fps))}`
}

export function sourceNameOf(clips: LoadedClip[], index: number): string {
  const path = clips[index]?.meta.path ?? ''
  return path.split('/').pop() ?? ''
}

/** 悬停气泡段信息行的源名截断（窄块辨认行保持气泡紧凑）。 */
export function shortenSourceName(name: string, max = 14): string {
  return name.length > max ? `${name.slice(0, max - 1)}…` : name
}

/** 素材行次行元数据（分辨率 · 帧率 · 体积——常态远短于行宽，不产生省略号）。 */
export function sourceMetaText(clip: LoadedClip): string {
  const meta = clip.meta
  const fps = meta.fpsNum / meta.fpsDen
  const fpsText = Number.isInteger(fps) ? `${fps}fps` : `${fps.toFixed(2)}fps`
  return joinMeta([
    `${meta.displayWidth}×${meta.displayHeight}`,
    fpsText,
    formatBytes(meta.sizeBytes, { compact: true }),
  ])
}
