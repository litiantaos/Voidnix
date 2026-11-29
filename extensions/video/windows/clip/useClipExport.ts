//! 剪辑导出状态机：Channel 事件 → 进度/结果/错误；取消与窗口卸载收尾。
//!
//! 运行期错误只经 Channel 回报（Rust 侧 Error 事件后返回 Ok），invoke reject 仅剩
//! 启动前置错误（空片段 / 任务占用）。

import { computed, ref, type Ref } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { showToast } from '@/composables/useToast'
import { t } from '@/runtime/i18n'
import { frameToUs, type TimelineSegment } from './clip-logic'
import type { ExportResult, LoadedClip } from './clip-types'

type ClipExportEvent =
  | { type: 'started'; totalUs: number; segments: number }
  | { type: 'progress'; percent: number; stage: string }
  | { type: 'done'; outputPath: string; sizeBytes: number; durationUs: number }
  | { type: 'error'; message: string }

export function useClipExport(segments: Ref<TimelineSegment[]>, clips: Ref<LoadedClip[]>) {
  const exporting = ref(false)
  const exportPercent = ref(0)
  const exportStage = ref('')
  const exportResult = ref<ExportResult | null>(null)
  /** 用户已请求取消：错误回报按「已取消导出」呈现（取消竞态下仍可能 done，done 时复位）。 */
  let cancelRequested = false

  const exportResultName = computed(() => {
    const path = exportResult.value?.outputPath ?? ''
    return path.split('/').pop() ?? path
  })

  async function onExport() {
    if (exporting.value || !segments.value.length) return
    exportResult.value = null
    exporting.value = true
    exportPercent.value = 0
    exportStage.value = ''
    cancelRequested = false
    const channel = new Channel<ClipExportEvent>()
    channel.onmessage = (event) => {
      switch (event.type) {
        case 'started':
          exportStage.value = ''
          break
        case 'progress':
          exportPercent.value = event.percent
          exportStage.value = event.stage
          break
        case 'done':
          exporting.value = false
          exportPercent.value = 100
          cancelRequested = false
          exportResult.value = {
            outputPath: event.outputPath,
            sizeBytes: event.sizeBytes,
            durationUs: event.durationUs,
          }
          void showToast(t('video.clip.exported'))
          break
        case 'error':
          exporting.value = false
          exportPercent.value = 0
          if (cancelRequested) {
            cancelRequested = false
            void showToast(t('video.clip.exportCanceled'))
          } else {
            void showToast(`${t('video.clip.exportFailed')}：${event.message}`, {
              kind: 'error',
              duration: 4000,
            })
          }
          break
        default:
          break
      }
    }
    // 导出计划 = 时间线段原样（含倍速），交给重编码 + 拼接管线
    const request = {
      segments: segments.value.map((seg) => ({
        path: clips.value[seg.sourceIndex]?.meta.path ?? '',
        inUs: frameToUs(seg.inFrame, seg.fps),
        outUs: frameToUs(seg.outFrame, seg.fps),
        speed: seg.speed,
      })),
      outputPath: null,
      mode: 'precise',
      targetHeight: 0,
    }
    // 运行期错误只经 Channel 回报（Rust 侧 Error 事件后返回 Ok），invoke reject 仅剩
    // 启动前置错误（空片段 / 任务占用）
    await invoke(CMD.videoClipExport, { request, onEvent: channel }).catch((err: unknown) => {
      exporting.value = false
      exportPercent.value = 0
      void showToast(`${t('video.clip.exportFailed')}：${err}`, { kind: 'error', duration: 4000 })
    })
  }

  async function cancelExport() {
    cancelRequested = true
    await invoke(CMD.videoClipCancel).catch(() => {})
  }

  async function revealResult() {
    const path = exportResult.value?.outputPath
    if (!path) return
    await invoke(CMD.revealInFinder, { path }).catch(() => {})
  }

  /** 窗口卸载：导出中则请求取消（窗口 Destroyed 钩子是 Rust 侧权威取消点，这里只是尽力）。 */
  function cancelOnUnmount() {
    if (exporting.value) void invoke(CMD.videoClipCancel).catch(() => {})
  }

  return {
    exporting,
    exportPercent,
    exportStage,
    exportResult,
    exportResultName,
    onExport,
    cancelExport,
    revealResult,
    cancelOnUnmount,
  }
}
