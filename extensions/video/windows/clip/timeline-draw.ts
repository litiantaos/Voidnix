//! 剪辑时间轴绘制与几何：纯函数（canvas + 状态入参），不依赖 Vue 响应式。
//!
//! 几何（segLayouts / segmentAtX / nearestBoundary）绘制与命中共用同一份累计宽度，
//! 杜绝两套游标漂移；drawTimeline 只读状态、不写回，颜色全部取自主题 token。

import {
  formatTimecode,
  frameToUs,
  segSourceUs,
  segVirtualUs,
  type FrameRate,
  type TimelineSegment,
} from './clip-logic'
import type { LoadedClip } from './clip-types'
import { formatSpeed, shortenSourceName, sourceNameOf } from './clip-display'

/** 标尺带高度（时间刻度 + 擦洗区），与 drawTimeline 同源。 */
export const RULER_H = 15
export const TRACK_TOP = RULER_H + 4
/** 段块最小可瞄准宽度（px）：低于它的块人手无法稳定点中，命中按中心就近容差。 */
export const MIN_SEG_PX = 8

export interface SegLayout {
  x0: number
  w: number
  centerX: number
}

/** 段块布局：绘制与命中共用同一份累计几何（宽度 ∝ 虚拟时长，杜绝两套游标漂移）。 */
export function segLayouts(
  totalUs: number,
  segments: TimelineSegment[],
  width: number,
): SegLayout[] {
  if (totalUs <= 0) return []
  let cursor = 0
  return segments.map((seg) => {
    const len = segVirtualUs(seg)
    const x0 = (cursor / totalUs) * width
    const w = (len / totalUs) * width
    cursor += len
    return { x0, w, centerX: x0 + w / 2 }
  })
}

/** 轨道区命中。宽块（≥ MIN_SEG_PX）按包含命中，点到即所得；窄块常成串出现（去停顿
 * 碎段仅几像素），包含命中对瞄准误差零容忍，改按 ±MIN_SEG_PX 窗口内中心就近——
 * 宽块不参与就近（其中心可能很远，会抢走本想点中的贴邻窄块）。 */
export function segmentAtX(x: number, layout: SegLayout[]): number {
  let contained = -1
  for (let i = 0; i < layout.length; i++) {
    const { x0, w } = layout[i]
    if (x >= x0 && x < x0 + w) {
      contained = i
      break
    }
  }
  if (contained >= 0 && layout[contained].w >= MIN_SEG_PX) return contained
  let best = contained
  let bestDist = contained >= 0 ? Math.abs(x - layout[contained].centerX) : Infinity
  for (let i = 0; i < layout.length; i++) {
    if (layout[i].w >= MIN_SEG_PX) continue
    const dist = Math.abs(x - layout[i].centerX)
    if (dist <= MIN_SEG_PX && dist < bestDist) {
      best = i
      bestDist = dist
    }
  }
  return best
}

/** 拖拽插入边界：最邻近指针 x 的段边界（k = 插到原列表第 k 位之前，n = 末尾）。 */
export function nearestBoundary(x: number, layout: SegLayout[], width: number): number {
  let best = 0
  let bestDist = Infinity
  for (let k = 0; k <= layout.length; k++) {
    const bx = k < layout.length ? layout[k].x0 : width
    const dist = Math.abs(bx - x)
    if (dist < bestDist) {
      best = k
      bestDist = dist
    }
  }
  return best
}

export interface TimelineDrawState {
  totalUs: number
  segments: TimelineSegment[]
  clips: LoadedClip[]
  selectedSegment: number
  playheadUs: number
  inMarkUs: number | null
  outMarkUs: number | null
  hoverUs: number | null
  hoverOnTrack: boolean
  dragSegIndex: number
  dragPointerX: number
  dropBoundary: number
  pendingRanges: Array<{ startUs: number; endUs: number }>
  playFps: FrameRate
  scrubbing: boolean
}

function cssVar(name: string, fallback: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  return value || fallback
}

export function resizeCanvas(canvas: HTMLCanvasElement): void {
  const dpr = window.devicePixelRatio || 1
  const width = canvas.clientWidth
  const height = canvas.clientHeight
  if (canvas.width !== Math.round(width * dpr) || canvas.height !== Math.round(height * dpr)) {
    canvas.width = Math.round(width * dpr)
    canvas.height = Math.round(height * dpr)
  }
}

/** 段内源时间 → 该段精灵图帧号（无精灵返回 -1）。 */
function spriteFrameOf(clip: LoadedClip, sourceUs: number): number {
  if (!clip.timeline) return -1
  const { count, intervalUs } = clip.timeline
  const index = Math.floor(sourceUs / Math.max(1, intervalUs))
  return Math.min(count - 1, Math.max(0, index))
}

export function drawTimeline(canvas: HTMLCanvasElement, state: TimelineDrawState): void {
  resizeCanvas(canvas)
  const ctx = canvas.getContext('2d')
  if (!ctx) return
  const dpr = window.devicePixelRatio || 1
  const width = canvas.clientWidth
  const height = canvas.clientHeight
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
  ctx.clearRect(0, 0, width, height)

  const accent = cssVar('--color-accent', '#3d82f0')
  const warning = cssVar('--color-warning', '#d9891a')
  const track = cssVar('--color-fill-4', 'rgba(120,120,130,0.18)')
  const muted = cssVar('--color-text-muted', 'rgba(110,120,145,0.72)')

  const trackTop = TRACK_TOP
  const trackBottom = height - 4
  const trackH = Math.max(28, trackBottom - trackTop)
  const guideTop = RULER_H - 2
  const guideBottom = trackBottom

  // 轨道底（圆角槽）
  ctx.fillStyle = track
  ctx.beginPath()
  ctx.roundRect(0, trackTop, width, trackH, 8)
  ctx.fill()

  const total = state.totalUs
  const usToX = (us: number) => (total > 0 ? (us / total) * width : 0)
  const segs = state.segments

  if (total > 0 && segs.length) {
    ctx.save()
    ctx.beginPath()
    ctx.roundRect(0, trackTop, width, trackH, 8)
    ctx.clip()

    // ── 段块：宽度 ∝ 虚拟时长；每块圆角裁剪 + 细边框（选中的画 accent 边框，
    //     在覆盖层之后单独画）；缩略图按源时间采样铺块（几何与命中共用 segLayouts） ──
    const layout = segLayouts(state.totalUs, state.segments, width)
    segs.forEach((seg, index) => {
      const { x0, w } = layout[index]
      const dragging = index === state.dragSegIndex
      if (dragging) ctx.globalAlpha = 0.55
      ctx.save()
      ctx.beginPath()
      ctx.roundRect(x0, trackTop, w, trackH, 6)
      ctx.clip()
      const clip = state.clips[seg.sourceIndex]
      if (clip?.sprite && clip.timeline) {
        const sourceIn = frameToUs(seg.inFrame, seg.fps)
        const sourceLen = segSourceUs(seg)
        const { frameWidth, frameHeight } = clip.timeline
        const cell = Math.max(24, w / 12) // 每块最多 ~12 格，避免巨块逐帧铺
        for (let x = 0; x < w; x += cell) {
          const t = sourceIn + (x / w) * sourceLen
          const frame = spriteFrameOf(clip, t)
          if (frame >= 0) {
            ctx.drawImage(
              clip.sprite!,
              frame * frameWidth,
              0,
              frameWidth,
              frameHeight,
              x0 + x,
              trackTop,
              Math.min(cell + 1, w - x),
              trackH,
            )
          }
        }
      } else {
        ctx.fillStyle = cssVar('--color-fill-5', 'rgba(120,120,130,0.1)')
        ctx.fillRect(x0, trackTop, w, trackH)
      }
      // 倍速角标（≠1 时）
      if (seg.speed !== 1) {
        ctx.fillStyle = accent
        ctx.font = '600 9px ui-monospace, monospace'
        ctx.fillText(formatSpeed(seg.speed), Math.min(x0 + w - 20, x0 + 3), trackTop + 10)
      }
      ctx.restore()
      // 默认细边框（块自身周界，取代旧的段间分隔线；选中的块不画，由覆盖层后的
      // accent 边框接管）
      if (index !== state.selectedSegment) {
        ctx.strokeStyle = cssVar('--color-divider', 'rgba(120,120,160,0.35)')
        ctx.lineWidth = 1
        ctx.beginPath()
        ctx.roundRect(x0 + 0.5, trackTop + 0.5, Math.max(2, w - 1), trackH - 1, 6)
        ctx.stroke()
      }
      ctx.globalAlpha = 1
    })

    // ── 去停顿审阅：待删区间（源级映射到虚拟时间线） ──
    if (state.pendingRanges.length > 0) {
      ctx.fillStyle = cssVar('--color-danger-soft', 'rgba(236,106,110,0.2)')
      for (const range of state.pendingRanges) {
        ctx.fillRect(
          usToX(range.startUs),
          trackTop,
          usToX(range.endUs) - usToX(range.startUs),
          trackH,
        )
      }
    }

    // ── 打点区间（warning 浅染） ──
    if (state.inMarkUs != null && state.outMarkUs != null && state.outMarkUs > state.inMarkUs) {
      ctx.fillStyle = cssVar('--color-warning-soft', 'rgba(217,137,26,0.12)')
      ctx.fillRect(
        usToX(state.inMarkUs),
        trackTop,
        Math.max(2, usToX(state.outMarkUs) - usToX(state.inMarkUs)),
        trackH,
      )
    }
    ctx.restore()

    // ── 选中段描边（窄块最小可视宽度：居中扩展、可压邻块；圆角与轨道槽同心；
    //     选中 = 播放头所在段（派生）） ──
    if (state.selectedSegment >= 0 && state.selectedSegment < segs.length) {
      const sel = layout[state.selectedSegment]
      const drawW = Math.max(MIN_SEG_PX + 2, sel.w)
      ctx.strokeStyle = accent
      ctx.lineWidth = 1.5
      ctx.beginPath()
      ctx.roundRect(sel.centerX - drawW / 2 + 0.75, trackTop + 0.75, drawW - 1.5, trackH - 1.5, 7)
      ctx.stroke()
    }

    // ── 拖拽插入线：accent 竖线 + 顶部旗标（与段卡插入线同语义） ──
    if (state.dropBoundary >= 0 && state.dropBoundary <= segs.length) {
      const bx = state.dropBoundary < segs.length ? layout[state.dropBoundary].x0 : width
      ctx.strokeStyle = accent
      ctx.lineWidth = 2
      ctx.beginPath()
      ctx.moveTo(bx - 0.5, guideTop)
      ctx.lineTo(bx - 0.5, trackBottom)
      ctx.stroke()
      ctx.fillStyle = accent
      ctx.beginPath()
      ctx.moveTo(bx - 4, guideTop)
      ctx.lineTo(bx + 3, guideTop)
      ctx.lineTo(bx, guideTop + 6)
      ctx.closePath()
      ctx.fill()
    }

    // ── 拖拽幽灵块：跟随指针居中（钳制轨道内；原块原地半透明，插入线标落点） ──
    if (state.dragSegIndex >= 0 && state.dragSegIndex < segs.length && state.dragPointerX >= 0) {
      const src = layout[state.dragSegIndex]
      const gx = Math.min(width - src.w, Math.max(0, state.dragPointerX - src.w / 2))
      ctx.globalAlpha = 0.75
      ctx.fillStyle = cssVar('--color-fill-5', 'rgba(120,120,130,0.18)')
      ctx.beginPath()
      ctx.roundRect(gx, trackTop, src.w, trackH, 6)
      ctx.fill()
      ctx.strokeStyle = accent
      ctx.lineWidth = 1.5
      ctx.beginPath()
      ctx.roundRect(gx + 0.75, trackTop + 0.75, Math.max(2, src.w - 1.5), trackH - 1.5, 6)
      ctx.stroke()
      ctx.globalAlpha = 1
    }

    // ── I/O 标记：竖线 + 标尺位旗标字母 ──
    const drawMarker = (us: number, label: string) => {
      const x = usToX(us)
      ctx.strokeStyle = warning
      ctx.lineWidth = 1.5
      ctx.beginPath()
      ctx.moveTo(x, guideTop)
      ctx.lineTo(x, trackBottom)
      ctx.stroke()
      ctx.fillStyle = warning
      ctx.font = '700 9px ui-monospace, monospace'
      ctx.fillText(label, Math.min(width - 8, Math.max(2, x + 3)), RULER_H - 3)
    }
    if (state.inMarkUs != null) drawMarker(state.inMarkUs, 'I')
    if (state.outMarkUs != null) drawMarker(state.outMarkUs, 'O')

    // ── 播放头：accent 竖线 + 顶部手柄 ──
    const headX = Math.min(width, Math.max(0, usToX(state.playheadUs)))
    ctx.strokeStyle = accent
    ctx.lineWidth = 1.5
    ctx.beginPath()
    ctx.moveTo(headX, guideTop)
    ctx.lineTo(headX, guideBottom)
    ctx.stroke()
    ctx.fillStyle = accent
    ctx.beginPath()
    ctx.roundRect(headX - 4, 1, 8, 11, 3)
    ctx.fill()

    // ── 标尺刻度 + 时间标签 ──
    const seconds = total / 1_000_000
    const step = seconds <= 15 ? 1 : seconds <= 60 ? 5 : seconds <= 300 ? 30 : 60
    ctx.font = '9px ui-monospace, monospace'
    for (let sec = 0; sec <= seconds; sec += step) {
      const x = (sec / seconds) * width
      if (x > width - 26) break
      ctx.fillStyle = muted
      ctx.fillText(formatClock(sec), x + 2, 9)
      ctx.strokeStyle = cssVar('--color-divider', 'rgba(120,120,160,0.1)')
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.moveTo(x + 0.5, 10)
      ctx.lineTo(x + 0.5, 14)
      ctx.stroke()
    }

    // ── 悬停指示：muted 虚线 + 深色实底时间码气泡（擦洗时气泡跟随指针，虚线省略——
    //     播放头已在指针处，虚线与之重合没有信息量） ──
    if (state.hoverUs != null) {
      const x = Math.min(width, Math.max(0, usToX(state.hoverUs)))
      if (!state.scrubbing) {
        ctx.strokeStyle = cssVar('--color-text-muted', muted)
        ctx.lineWidth = 1
        ctx.setLineDash([3, 3])
        ctx.beginPath()
        ctx.moveTo(x + 0.5, guideTop)
        ctx.lineTo(x + 0.5, guideBottom)
        ctx.stroke()
        ctx.setLineDash([])
      }
      const label = formatTimecode(state.hoverUs, state.playFps)
      // 轨道区悬停附段信息行（窄块辨认：序号 + 源名）
      let segLine = ''
      if (state.hoverOnTrack) {
        const idx = segmentAtX(x, layout)
        const seg = idx >= 0 ? segs[idx] : null
        if (seg)
          segLine = `${idx + 1}·${shortenSourceName(sourceNameOf(state.clips, seg.sourceIndex))}`
      }
      ctx.font = '9px ui-monospace, monospace'
      const tw = Math.max(ctx.measureText(label).width, ctx.measureText(segLine).width)
      const bh = segLine ? 27 : 14
      const bx = Math.min(width - tw - 12, Math.max(2, x - tw / 2 - 4))
      // 气泡贴轨道底部浮在缩略图上：深色实底（浮在任意明暗缩略图上恒可读——
      // 监视器行业惯例，主题无关，同媒体井例外）
      const by = trackBottom - bh - 4
      ctx.fillStyle = '#24262b'
      ctx.strokeStyle = 'rgba(255,255,255,0.14)'
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.roundRect(bx + 0.5, by + 0.5, tw + 7, bh - 1, 4)
      ctx.fill()
      ctx.stroke()
      ctx.fillStyle = 'rgba(255,255,255,0.92)'
      ctx.fillText(label, bx + 4, by + 10)
      if (segLine) {
        ctx.fillStyle = 'rgba(255,255,255,0.6)'
        ctx.fillText(segLine, bx + 4, by + 21)
      }
    }
  }
}

function formatClock(totalSeconds: number): string {
  const m = Math.floor(totalSeconds / 60)
  const s = Math.floor(totalSeconds % 60)
  return `${m}:${s < 10 ? '0' : ''}${s}`
}
