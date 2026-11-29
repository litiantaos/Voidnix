//! 一键去停顿：源级静音分析 → 虚拟时间线高亮审阅 → 应用为区间删除。
//!
//! 审阅态只持有源坐标系废段；绘制时按该源的每一段实例映射到虚拟时间线。

import { computed, ref, type ComputedRef, type Ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { showToast } from '@/composables/useToast'
import { t } from '@/runtime/i18n'
import {
  applySourceCuts,
  formatDuration,
  frameToUs,
  segStartUs,
  type TimelineSegment,
} from './clip-logic'
import type { LoadedClip } from './clip-types'

/** 气口保留：静音段两端各留 150ms，避免切掉呼吸/齿音。 */
const GAP_US = 150_000
/** 短于此值的删减不值得切（叠加气口后收益太小）。 */
const MIN_CUT_US = 120_000

export function useClipSilence(opts: {
  segments: Ref<TimelineSegment[]>
  playSource: ComputedRef<LoadedClip | null>
  playSeg: ComputedRef<TimelineSegment | null>
  playheadUs: Ref<number>
  scheduleDraw: () => void
  syncAfterEdit: (atUs: number) => void
}) {
  const { segments, playSource, playSeg, playheadUs, scheduleDraw, syncAfterEdit } = opts

  const analyzing = ref(false)
  /** 审阅中的废段（源坐标系微秒）与所属源。 */
  const pendingCuts = ref<Array<{ startUs: number; endUs: number }>>([])
  let pendingCutsSourceIndex = -1

  const silenceSummary = computed(() => {
    if (!pendingCuts.value.length) return ''
    const total = pendingCuts.value.reduce((sum, cut) => sum + (cut.endUs - cut.startUs), 0)
    return t('video.clip.silenceSummary', {
      n: pendingCuts.value.length,
      duration: formatDuration(total),
      gap: GAP_US / 1000,
    })
  })

  /** 源级废段 → 虚拟时间线区间（映射进该源的每一段实例）。 */
  function pendingVirtualRanges(): Array<{ startUs: number; endUs: number }> {
    // 无审阅态直接返回：drawTimeline 每帧构建状态，避免无谓遍历段列表
    if (!pendingCuts.value.length || pendingCutsSourceIndex < 0) return []
    const out: Array<{ startUs: number; endUs: number }> = []
    segments.value.forEach((seg) => {
      if (seg.sourceIndex !== pendingCutsSourceIndex) return
      const segIn = frameToUs(seg.inFrame, seg.fps)
      const segOut = frameToUs(seg.outFrame, seg.fps)
      const base = segStartUs(segments.value, segments.value.indexOf(seg))
      for (const cut of pendingCuts.value) {
        const start = Math.max(cut.startUs, segIn)
        const end = Math.min(cut.endUs, segOut)
        if (end <= start) continue
        out.push({
          startUs: base + (start - segIn) / seg.speed,
          endUs: base + (end - segIn) / seg.speed,
        })
      }
    })
    return out
  }

  async function analyzeSilence() {
    const source = playSource.value
    const seg = playSeg.value
    if (!source || !seg || analyzing.value) return
    if (!source.meta.hasAudio) {
      void showToast(t('video.clip.noAudio'), { kind: 'error' })
      return
    }
    analyzing.value = true
    pendingCuts.value = []
    try {
      const ranges = await invoke<Array<{ startUs: number; endUs: number }>>(CMD.videoClipAnalyze, {
        path: source.meta.path,
      })
      const cuts = ranges
        .map((range) => ({
          startUs: range.startUs + GAP_US,
          endUs: range.endUs - GAP_US,
        }))
        .filter((cut) => cut.endUs - cut.startUs >= MIN_CUT_US)
      if (!cuts.length) {
        void showToast(t('video.clip.noSilence'))
        return
      }
      pendingCutsSourceIndex = seg.sourceIndex
      pendingCuts.value = cuts
      scheduleDraw()
    } catch (err) {
      void showToast(`${t('video.clip.silenceFailed')}：${err}`, { kind: 'error', duration: 4000 })
    } finally {
      analyzing.value = false
    }
  }

  function applySilence() {
    if (!pendingCuts.value.length || pendingCutsSourceIndex < 0) return
    const cuts = pendingCuts.value
    const n = cuts.length
    segments.value = applySourceCuts(segments.value, pendingCutsSourceIndex, cuts)
    pendingCuts.value = []
    pendingCutsSourceIndex = -1
    void showToast(t('video.clip.silenceApplied', { n }))
    syncAfterEdit(playheadUs.value)
  }

  function cancelSilence() {
    pendingCuts.value = []
    pendingCutsSourceIndex = -1
    scheduleDraw()
  }

  return {
    analyzing,
    pendingCuts,
    silenceSummary,
    pendingVirtualRanges,
    analyzeSilence,
    applySilence,
    cancelSilence,
  }
}
