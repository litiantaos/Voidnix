//! 时间轴指针交互：标尺带擦洗 / 轨道区点击定位 / 播放头抓手 / 段拖拽排序。
//!
//! 纵向分区：y ≤ TRACK_TOP 为标尺带（擦洗）；轨道区内指针落在播放头线附近抓指针线，
//! 其余按下后位移超阈值才是拖拽排序，未越阈值按点击定位（选中由播放头派生）。
//! 交互只做命中与回调，播放引擎与编辑动作由窗口注入。

import { ref, type Ref } from 'vue'
import { nearestBoundary, segLayouts, segmentAtX, TRACK_TOP } from './timeline-draw'
import type { TimelineSegment } from './clip-logic'

/** 点选与拖拽的位移判定阈值（px；头部拖动同阈值复用）。 */
export const DRAG_THRESHOLD_PX = 4
/** 播放头手柄命中宽度（px）：指针落在播放头线两侧该范围内 = 抓指针线而非片段。 */
const PLAYHEAD_GRAB_PX = 8

export function useTimelineInteraction(opts: {
  canvas: Ref<HTMLCanvasElement | null>
  segments: () => TimelineSegment[]
  totalUs: () => number
  playheadUs: () => number
  isPlaying: () => boolean
  seek: (us: number, keepPlaying?: boolean) => void
  moveSegment: (from: number, to: number) => void
  scheduleDraw: () => void
  /** 擦洗抬手：窗口负责续播与预滚重定位（交互层不依赖播放引擎）。 */
  onScrubEnd: () => void
}) {
  const {
    canvas,
    segments,
    totalUs,
    playheadUs,
    isPlaying,
    seek,
    moveSegment,
    scheduleDraw,
    onScrubEnd,
  } = opts

  let scrubbing = false
  /** 轨道区段拖拽进行中（悬停反馈让位）。 */
  let draggingSeg = false
  const hoverUs = ref<number | null>(null)
  /** 悬停是否在轨道区（气泡是否附段信息行）。 */
  const hoverOnTrack = ref(false)
  /** 拖拽排序插入边界（0..n：插到原列表第 k 位之前；-1 = 无 / 原位 no-op）。 */
  const dropBoundary = ref(-1)
  /** 画布拖拽中的段（块半透明指示；选中已派生，不承担拖拽标识）。 */
  const dragSegIndex = ref(-1)
  /** 画布拖拽中指针 x（canvas 坐标；-1 = 无）——幽灵块跟随。 */
  const dragPointerX = ref(-1)

  function ratioToVirtual(target: HTMLCanvasElement, clientX: number): number {
    const rect = target.getBoundingClientRect()
    const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width))
    return ratio * totalUs()
  }

  function onTimelinePointerDown(event: PointerEvent) {
    const target = canvas.value
    if (!target || !segments().length) return
    event.preventDefault() // 拦截拖拽手势的默认选择行为（同段卡把手）
    if (event.clientY - target.getBoundingClientRect().top <= TRACK_TOP) {
      startTimelineScrub(target, event)
      return
    }
    startSegmentGrab(target, event)
  }

  /** 标尺带擦洗（原全幅行为）：按下即 seek，抬手统一续播 + 重定位预滚。气泡跟随
   * 指针（拖动擦洗也要看得见时间码与段信息）。 */
  function startTimelineScrub(target: HTMLCanvasElement, event: PointerEvent) {
    scrubbing = true
    updateScrubHover(target, event)
    seek(ratioToVirtual(target, event.clientX), isPlaying())
    const onMove = (move: PointerEvent) => {
      updateScrubHover(target, move)
      seek(ratioToVirtual(target, move.clientX), isPlaying())
    }
    const onUp = () => {
      scrubbing = false
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
      // 擦洗期间 seeked 不续播：抬手统一续播 + 重定位预滚
      onScrubEnd()
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
  }

  /** 擦洗期间同步悬停指示：气泡随指针移动，轨道区内仍附段信息行。 */
  function updateScrubHover(target: HTMLCanvasElement, event: PointerEvent) {
    hoverUs.value = ratioToVirtual(target, event.clientX)
    hoverOnTrack.value = event.clientY - target.getBoundingClientRect().top > TRACK_TOP
    scheduleDraw()
  }

  /** 轨道区按下：指针落在播放头线 ±PLAYHEAD_GRAB_PX 内 = 抓指针线擦洗；其余位置
   * 点击（未越阈值）= 移动播放指针（选中随播放头派生），拖过阈值 = 拖拽排序（插入线
   * 随最近段边界，drop 复用 moveSegment 纯列表变换，涟漪由列表语义承载；拖动全程
   * 播放头不动）。窄块命中由 segmentAtX 容差保障。 */
  function startSegmentGrab(target: HTMLCanvasElement, event: PointerEvent) {
    const rect = target.getBoundingClientRect()
    const total = totalUs()
    const headX = total > 0 ? (playheadUs() / total) * target.clientWidth : 0
    if (Math.abs(event.clientX - rect.left - headX) <= PLAYHEAD_GRAB_PX) {
      startTimelineScrub(target, event) // 抓播放头手柄：拖指针线，不碰片段
      return
    }
    const index = segmentAtX(
      event.clientX - rect.left,
      segLayouts(total, segments(), target.clientWidth),
    )
    if (index < 0) {
      startTimelineScrub(target, event) // 防御：无段可拖时退化为擦洗
      return
    }
    const startX = event.clientX
    const startY = event.clientY
    let dragging = false
    const onMove = (move: PointerEvent) => {
      if (!dragging) {
        if (Math.hypot(move.clientX - startX, move.clientY - startY) < DRAG_THRESHOLD_PX) return
        dragging = true
        draggingSeg = true
        dragSegIndex.value = index
        hoverUs.value = null
      }
      if (dragging) {
        dragPointerX.value = move.clientX - target.getBoundingClientRect().left
      }
      const k = nearestBoundary(
        move.clientX - target.getBoundingClientRect().left,
        segLayouts(totalUs(), segments(), target.clientWidth),
        target.clientWidth,
      )
      // 原位边界（index / index+1）是 no-op：不画线，不产生「拖了没反应」的错觉
      dropBoundary.value = k !== index && k !== index + 1 ? k : -1
      scheduleDraw()
    }
    const onUp = () => {
      window.removeEventListener('pointermove', onMove)
      window.removeEventListener('pointerup', onUp)
      draggingSeg = false
      dragSegIndex.value = -1
      dragPointerX.value = -1
      const k = dropBoundary.value
      dropBoundary.value = -1
      // 点击（未越阈值）= 移动播放指针；拖动 = 只排序片段，播放头全程不动
      if (dragging) {
        if (k >= 0) moveSegment(index, k > index ? k - 1 : k)
      } else {
        seek(ratioToVirtual(target, startX), isPlaying())
      }
      scheduleDraw()
    }
    window.addEventListener('pointermove', onMove)
    window.addEventListener('pointerup', onUp)
  }

  function onTimelineHover(event: PointerEvent) {
    const target = canvas.value
    if (!target || scrubbing || draggingSeg || !segments().length) return
    hoverUs.value = ratioToVirtual(target, event.clientX)
    hoverOnTrack.value = event.clientY - target.getBoundingClientRect().top > TRACK_TOP
    scheduleDraw()
  }

  function onTimelineLeave() {
    if (hoverUs.value == null) return
    hoverUs.value = null
    hoverOnTrack.value = false
    scheduleDraw()
  }

  return {
    hoverUs,
    hoverOnTrack,
    dropBoundary,
    dragSegIndex,
    dragPointerX,
    isScrubbing: () => scrubbing,
    onTimelinePointerDown,
    onTimelineHover,
    onTimelineLeave,
  }
}
