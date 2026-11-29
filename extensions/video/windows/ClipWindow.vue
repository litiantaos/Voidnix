<template>
  <!-- 剪辑窗口：普通应用窗口（overlay 标题栏），工作台视觉遵循应用设计规范（软面/卡片/主题双轨） -->
  <div class="text-primary bg-canvas flex flex-col h-screen w-screen overflow-hidden">
    <!-- 加载 / 错误 -->
    <div v-if="phase !== 'ready'" class="p-6 flex flex-1 items-center justify-center">
      <BaseEmptyState
        :loading="phase !== 'error'"
        :icon="phase === 'error' ? 'i-ri-error-warning-line' : undefined"
        :title="statusText"
        :description="phase !== 'error' ? loadingDescription : undefined"
      >
        <template v-if="phase === 'error'" #action>
          <BaseButton @click="closeWindow">{{ t('video.clip.exit') }}</BaseButton>
        </template>
      </BaseEmptyState>
    </div>

    <template v-else>
      <!-- 顶部拖动带：overlay 红绿灯安全区（32px），空白 mousedown 拖动窗口 / 双击缩放。
           原生 NSView 叠加方案不可行（WKWebView 独占 hit-test，外来视图收不到事件或
           破坏层级连红绿灯一起吞掉），手势判定只能在 web 层做 -->
      <div class="pb-3 shrink-0 h-8 select-none" @mousedown="onHeaderDrag" />

      <!-- 主体：监视器 + 时间线段面板。间距两档：模块 12（px-3 外距 / pb-3 行距 / gap-3 卡距 / 卡内 p-3）、
           元素 8（gap-2：按钮组 / 卡片间隙与卡内边距） -->
      <div class="px-3 pb-3 flex flex-1 gap-3 min-h-0">
        <!-- 监视器：媒体井 + 传输控制一体卡 -->
        <section class="soft-card flex flex-1 flex-col min-w-0 overflow-hidden">
          <div class="clip-media flex flex-1 min-h-0 items-center justify-center relative">
            <!-- 双解码槽：live 可见承载当前段，stage 隐藏（opacity，不用 display ——
                 保留解码优先级）预滚下一段，刀口处同任务换层（详见播放引擎节） -->
            <video
              ref="videoARef"
              class="clip-layer"
              :class="{ 'is-live': liveIsA }"
              playsinline
              disablepictureinpicture
              preload="auto"
              @loadedmetadata="onSlotMeta"
              @seeked="onSlotSeeked"
              @error="onSlotError"
            />
            <video
              ref="videoBRef"
              class="clip-layer"
              :class="{ 'is-live': !liveIsA }"
              playsinline
              disablepictureinpicture
              preload="auto"
              @loadedmetadata="onSlotMeta"
              @seeked="onSlotSeeked"
              @error="onSlotError"
            />
            <div
              v-if="previewError"
              class="p-6 flex items-center inset-0 justify-center absolute"
              style="background: var(--color-smoke)"
            >
              <p class="text-sm text-white text-center max-w-md">{{ previewError }}</p>
            </div>
          </div>

          <!-- 传输控制条：监视器内底栏。ghost 24px 图标钮与 mark-chip 等高成一条基线；
               播放键 accent 着色为焦点 -->
          <div class="px-3 border-t border-divider flex shrink-0 h-10 items-center">
            <div class="flex flex-1 gap-1.5 min-w-0 items-center">
              <span class="text-xs font-medium font-mono tabular-nums">
                {{ formatTimecode(playheadUs, playFps) }}
              </span>
              <span class="text-xs text-muted font-mono tabular-nums"
                >/ {{ formatTimecode(totalUs, playFps) }}</span
              >
            </div>
            <div class="flex shrink-0 gap-1.5 items-center">
              <BaseButton
                variant="ghost"
                icon="i-ri-skip-left-line"
                :title="t('video.clip.prevFrame')"
                class="!h-6 !w-6"
                @click="stepFrames(-1)"
              />
              <BaseButton
                variant="ghost"
                :icon="isPlaying ? 'i-ri-pause-fill' : 'i-ri-play-fill'"
                :title="isPlaying ? t('video.clip.pause') : t('video.clip.play')"
                class="!text-accent !h-6 !w-6"
                @click="togglePlay"
              />
              <BaseButton
                variant="ghost"
                icon="i-ri-skip-right-line"
                :title="t('video.clip.nextFrame')"
                class="!h-6 !w-6"
                @click="stepFrames(1)"
              />
            </div>
            <div class="flex flex-1 gap-2 min-w-0 items-center justify-end">
              <BaseButton
                variant="ghost"
                icon="i-ri-pulse-line"
                :disabled="analyzing"
                :loading="analyzing"
                :title="t('video.clip.removeSilence')"
                class="!h-6 !w-6"
                @click="analyzeSilence"
              />
              <span class="mark-chip" :class="inMarkUs != null ? 'mark-set' : ''">
                <span class="mark-key">I</span>{{ markText(inMarkUs) }}
              </span>
              <span class="mark-chip" :class="outMarkUs != null ? 'mark-set' : ''">
                <span class="mark-key">O</span>{{ markText(outMarkUs) }}
              </span>
            </div>
          </div>
        </section>

        <ClipPanel
          :segments="segments"
          :clips="clips"
          :selected-index="selectedSegment"
          :play-seg-index="playSegIndex"
          :playhead-us="playheadUs"
          :panel-tab="panelTab"
          :play-source-index="playSourceIndex"
          :selected-speed="selectedSpeed"
          :speed-options="speedOptions"
          @update:panel-tab="panelTab = $event"
          @select="onPanelSelect"
          @jump-source="jumpToSource"
          @reorder="moveSegment"
          @speed="onSpeedSelect"
          @remove="removeSelectedSegment"
        />
      </div>

      <!-- 时间轴（成片虚拟时间线：段块 + 标尺 + 打点 + 播放头） -->
      <section class="px-3 pb-3 shrink-0">
        <div class="p-3 soft-card h-[120px] overflow-hidden">
          <canvas
            ref="timelineRef"
            class="h-full w-full block cursor-pointer"
            @pointerdown="onTimelinePointerDown"
            @pointermove="onTimelineHover"
            @pointerleave="onTimelineLeave"
          />
        </div>
      </section>

      <!-- 状态栏：左侧状态（去停顿审阅 / 导出进度 / 导出结果 / 常态提示）+ 右缘导出入口 -->
      <footer
        class="text-xs text-muted px-3 border-t border-divider flex shrink-0 gap-3 h-10 items-center"
      >
        <template v-if="pendingCuts.length">
          <i class="i-ri-pulse-line text-warning shrink-0" />
          <span class="text-warning">{{ silenceSummary }}</span>
          <span class="shrink-0">{{ t('video.clip.silenceApply') }}</span>
        </template>
        <template v-else-if="exporting">
          <span shrink="0" class="text-secondary">{{ t('video.clip.exportStage') }}</span>
          <BaseProgressGroup
            :value="exportPercent"
            :percent="exportPercent"
            text-class="text-secondary"
          />
          <span truncate>{{ exportStage }}</span>
        </template>
        <template v-else-if="exportResult">
          <i class="i-ri-checkbox-circle-line text-success shrink-0" />
          <span class="text-success shrink-0">{{ t('video.clip.exported') }}</span>
          <span truncate class="text-secondary">{{ exportResultName }}</span>
          <BaseButton size="inline" @click="revealResult">{{ t('video.clip.reveal') }}</BaseButton>
        </template>
        <template v-else>
          <!-- 常态只留快捷键提示：时间码/入出点已在传输条呈现，底栏不重复 -->
          <span truncate>{{ t('video.clip.hintKeys') }}</span>
        </template>
        <!-- 导出入口（原顶栏迁入）：进行中变取消 -->
        <div class="ml-auto pl-3 flex shrink-0 gap-2 items-center">
          <BaseButton v-if="exporting" size="inline" @click="cancelExport">{{
            t('video.cancel')
          }}</BaseButton>
          <BaseButton
            v-else
            icon="i-ri-export-line"
            :disabled="exportDisabled"
            :title="t('video.clip.export')"
            @click="onExport"
          >
            {{ t('video.clip.export') }}
          </BaseButton>
        </div>
      </footer>
    </template>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { convertFileSrc, invoke } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseEmptyState from '@/components/ui/BaseEmptyState.vue'
import BaseProgressGroup from '@/components/ui/BaseProgressGroup.vue'
import { CMD } from '@/commands'
import { showToast } from '@/composables/useToast'
import { t } from '@/runtime/i18n'
import {
  SPEED_PRESETS,
  clampUs,
  deleteVirtualRange,
  displaySeekUs,
  formatTimecode,
  frameDurationUs,
  frameToUs,
  locateVirtual,
  newSegmentId,
  prerollParkUs,
  segStartUs,
  splitAtVirtual,
  timelineTotalUs,
  usToFrame,
  virtualOffsetToSourceUs,
  type FrameRate,
  type TimelineSegment,
} from './clip/clip-logic'
import { formatSpeed, sourceNameOf } from './clip/clip-display'
import type { ClipMeta, ClipTimeline, LoadedClip, MediaOpen } from './clip/clip-types'
import {
  drawTimeline,
  nearestBoundary,
  resizeCanvas,
  segLayouts,
  segmentAtX,
  TRACK_TOP,
} from './clip/timeline-draw'
import { useClipExport } from './clip/useClipExport'
import { useClipSilence } from './clip/useClipSilence'
import ClipPanel from './clip/ClipPanel.vue'

const THUMB_COUNT = 40
const THUMB_WIDTH = 160

const phase = ref<'probing' | 'timeline' | 'ready' | 'error'>('probing')
const statusText = ref(t('video.clip.probing'))
const clips = ref<LoadedClip[]>([])
/** 时间线段列表 = 成片真相源（顺序即播放序）。 */
const segments = ref<TimelineSegment[]>([])
/** 播放头（虚拟时间线微秒）。 */
const playheadUs = ref(0)
/** 打点（虚拟时间线微秒，删除区间 [I, O)）。 */
const inMarkUs = ref<number | null>(null)
const outMarkUs = ref<number | null>(null)
/** 当前装载进 live 槽的段序号（-1 = 未装载）。 */
const loadedSegIndex = ref(-1)
const isPlaying = ref(false)
/** 双解码槽：live 承载当前段（可见、驱动播放头），stage 预滚下一段；A/B 轮换。 */
const videoARef = ref<HTMLVideoElement | null>(null)
const videoBRef = ref<HTMLVideoElement | null>(null)
const liveIsA = ref(true)
const liveVideoEl = (): HTMLVideoElement | null =>
  liveIsA.value ? videoARef.value : videoBRef.value
const stageVideoEl = (): HTMLVideoElement | null =>
  liveIsA.value ? videoBRef.value : videoARef.value
const timelineRef = ref<HTMLCanvasElement | null>(null)
const videoLoadError = ref(false)

// ---------------------------------------------------------------------------
// 派生状态
// ---------------------------------------------------------------------------

const totalUs = computed(() => timelineTotalUs(segments.value))
const playLoc = computed(() => locateVirtual(segments.value, playheadUs.value))
const playSegIndex = computed(() => playLoc.value?.index ?? loadedSegIndex.value)
/** 选中段 = 播放头所在段（纯派生态：指针在哪哪段选中，无独立选中状态——定位/拖拽/
 * Tab 全部经 seek 驱动，删除/倍速/排序消费此值）。 */
const selectedSegment = computed(() => playSegIndex.value)
const playSeg = computed(() => segments.value[playSegIndex.value] ?? null)
const playFps = computed<FrameRate>(() => playSeg.value?.fps ?? { num: 30, den: 1 })
const playSource = computed<LoadedClip | null>(() => {
  const seg = playSeg.value
  if (!seg) return clips.value[0] ?? null
  return clips.value[seg.sourceIndex] ?? null
})
const previewError = computed(() => {
  if (phase.value !== 'ready') return ''
  if (videoLoadError.value) return t('video.clip.previewFailed')
  const meta = playSource.value?.meta
  if (!meta) return ''
  return meta.previewable
    ? ''
    : t('video.clip.notPreviewable', { codec: meta.codecTag || meta.videoCodec })
})

const playSourceName = computed(() => {
  const index = playSeg.value?.sourceIndex ?? 0
  return sourceNameOf(clips.value, index) || t('video.clip.title')
})
const exportDisabled = computed(() => phase.value !== 'ready' || segments.value.length === 0)
/** 加载态副标题：多素材显示计数（单文件名在多文件下误导），单素材显示文件名。 */
const inputCount = ref(0)
const loadingDescription = computed(() =>
  inputCount.value > 1
    ? t('video.clip.sourcesCount', { n: inputCount.value })
    : playSourceName.value,
)

/** 倍速下拉选项（BaseSelect 图标模式消费，作用于选中段）。 */
const speedOptions = SPEED_PRESETS.map((preset) => ({ label: formatSpeed(preset), value: preset }))

const selectedSpeed = computed(() => segments.value[selectedSegment.value]?.speed ?? 1)

function onSpeedSelect(value: string | number) {
  const index = selectedSegment.value
  if (index >= 0) setSpeed(index, Number(value))
}

/** 源在其首个段实例中的索引（全部段被删则 -1，素材页签该项置灰）。 */
function firstSegIndexOf(sourceIndex: number): number {
  return segments.value.findIndex((seg) => seg.sourceIndex === sourceIndex)
}

/** 素材页签：跳到该源首个段实例并选中（不切页签——监视器即时响应，段卡联动在回片段页时呈现）。 */
function jumpToSource(sourceIndex: number) {
  const index = firstSegIndexOf(sourceIndex)
  if (index < 0) return
  seekVirtual(segStartUs(segments.value, index))
}

// ---------------------------------------------------------------------------
// 面板页签 / 派生辅助
// ---------------------------------------------------------------------------

/** 面板双页签：片段 / 素材。 */
const panelTab = ref<'segments' | 'sources'>('segments')
/** 当前播放段所属源索引（素材页签 is-playing 高亮）。 */
const playSourceIndex = computed(() => playSeg.value?.sourceIndex ?? -1)

// ---------------------------------------------------------------------------
// 加载
// ---------------------------------------------------------------------------

function fail(message: string) {
  phase.value = 'error'
  statusText.value = message
}

function countInputs(paths: string[]): string[] {
  return paths.filter((p) => p.trim().length > 0)
}

/** bootstrap 单调序号：挂载 take 与 clip-inputs-changed 事件交叠时丢弃过期会话。 */
let bootstrapSeq = 0

async function bootstrap(paths: string[]) {
  const seq = ++bootstrapSeq
  const inputs = countInputs(paths)
  inputCount.value = inputs.length
  if (!inputs.length) {
    fail(t('video.clip.openFailed'))
    return
  }
  // 新一批输入 = 新会话：全部状态重置（窗口复用或页面重载时不得残留上一次的状态）
  playheadUs.value = 0
  inMarkUs.value = null
  outMarkUs.value = null
  exportResult.value = null
  pendingCuts.value = []
  panelTab.value = 'segments'
  videoLoadError.value = false
  phase.value = 'probing'
  statusText.value = t('video.clip.probing')
  try {
    const metas = await invoke<ClipMeta[]>(CMD.videoClipProbe, { paths: inputs })
    if (seq !== bootstrapSeq) return
    const media = await invoke<MediaOpen>(CMD.videoMediaOpen, { paths: inputs })
    if (seq !== bootstrapSeq) return
    const urlByPath = new Map(media.items.map((item) => [item.path, item.url]))
    clips.value = metas.map((meta) => ({
      meta,
      url: urlByPath.get(meta.path) ?? '',
      sprite: null,
      timeline: null,
    }))
    // 素材自动按顺序上轨：每源一段 [0, 全长]，倍速 1
    segments.value = metas.map((meta, sourceIndex) => {
      const fps: FrameRate = { num: meta.fpsNum, den: meta.fpsDen }
      return {
        id: newSegmentId(),
        sourceIndex,
        inFrame: 0,
        outFrame: usToFrame(meta.durationUs, fps),
        fps,
        speed: 1,
      }
    })
    phase.value = 'timeline'
    statusText.value = t('video.clip.timeline')
    await Promise.all(metas.map((_, index) => loadTimelineFor(index)))
    if (seq !== bootstrapSeq) return
    phase.value = 'ready'
    await nextTick()
    bindVideo()
    if (timelineRef.value) resizeCanvas(timelineRef.value)
    seekVirtual(0)
    // app 是 Accessory（无 Dock 图标），窗口从后台打开后需显式把 WKWebView 设为
    // first responder；WKWebView 首次合成前 setFocus 可能无效，多拍重试（幂等）。
    requestClipFocus()
  } catch (err) {
    if (seq === bootstrapSeq) fail(String(err))
  }
}

async function loadTimelineFor(index: number) {
  const clip = clips.value[index]
  if (!clip || clip.timeline) return
  const meta = clip.meta
  const frameWidth = THUMB_WIDTH
  const aspect = meta.displayWidth > 0 ? meta.displayHeight / meta.displayWidth : 9 / 16
  const frameHeight = Math.max(16, Math.round((frameWidth * aspect) / 2) * 2)
  try {
    const timeline = await invoke<ClipTimeline>(CMD.videoClipTimeline, {
      path: meta.path,
      durationUs: meta.durationUs,
      count: THUMB_COUNT,
      frameWidth,
      frameHeight,
    })
    const image = new Image()
    image.src = convertFileSrc(timeline.spritePath)
    try {
      // decode 在资源被拦/加载挂起时可能永不 settle，加超时兜底：无缩略图也要可用
      await Promise.race([
        image.decode(),
        new Promise((_, reject) => setTimeout(() => reject(new Error('sprite timeout')), 4000)),
      ])
      clip.sprite = image
    } catch (err) {
      console.error('sprite load failed', timeline.spritePath, err)
    }
    clip.timeline = timeline
    scheduleDraw()
  } catch (err) {
    console.error('timeline failed', err)
  }
}

// ---------------------------------------------------------------------------
// 播放引擎：双解码槽轮换（live / stage）
//
// 虚拟时间线（段序拼接 + 段倍速）由两个 <video> 解码槽承载：live 可见、驱动播放
// 头；stage 隐藏（opacity，不用 display——保留解码优先级）、预滚下一段（seek 到
// 入点后 2ms 停驻，首帧已解码在层上）。到刀口时预滚就位 → 同任务换层续播（零
// seek 等待、零定格）；未就位 → 退回「先停表再冷切」保底（时钟停在末帧，出点后
// 的帧物理上无法上屏，代价是一刀口时长的定格）。
// ---------------------------------------------------------------------------

function bindVideo() {
  for (const el of [videoARef.value, videoBRef.value]) if (el) el.muted = false
}

/** live 冷切中的待定 seek（源侧微秒，跨源 loadedmetadata 后落位）。 */
let pendingSeekUs: number | null = null
/** live 槽 seek 结算中（冷切/播放态跳转，已停表，落位后续播）：tick 让位。 */
let liveSeeking = false
/** live 槽当前对应的源位置（µs）：seekVirtual 判「位置未变」免停表重落位。 */
let liveSourceUs = 0
/** live 槽已装载段的 id（编辑后索引会漂移，id 才是稳定身份）。 */
let liveSegId: string | null = null

/** 把段装载进 live 槽（调用方保证已按需停表）。seek 目标恒在目标帧呈现窗口内部
 * （displaySeekUs）——非整微秒帧网格（30000/1001、30/24fps）的帧点经双精度秒换算
 * 会落在真实 PTS 之下 ε，呈现的是前一帧（逐帧步进「不走/跳两帧」与刀口呈现已删
 * 帧的共同根因）。 */
function ensureLoaded(segIndex: number, sourceUs: number) {
  const video = liveVideoEl()
  const seg = segments.value[segIndex]
  if (!video || !seg) return
  liveSourceUs = sourceUs
  liveSegId = seg.id
  const url = clips.value[seg.sourceIndex]?.url ?? ''
  if (url !== '' && video.src.startsWith(url)) {
    // 同源段（含切分产物）：无需重载 src。引擎未就绪时该赋值按「默认起始位置」
    // 延迟生效，任何残留的跨源待定 seek 都已过期
    if (loadedSegIndex.value !== segIndex) {
      loadedSegIndex.value = segIndex
      videoLoadError.value = false
    }
    pendingSeekUs = null
    video.currentTime = displaySeekUs(seg, sourceUs) / 1_000_000
    return
  }
  loadedSegIndex.value = segIndex
  videoLoadError.value = false
  pendingSeekUs = displaySeekUs(seg, sourceUs)
  invalidateFrameGuard() // load() 会静默弃置在飞 rVFC 回调：作废防旧位置误触
  video.src = url
  video.load()
}

/** 结构性编辑后的统一收口：钳制播放头并按新时间线重新装载/续播。 */
function syncAfterEdit(atUs: number) {
  if (!segments.value.length) {
    isPlaying.value = false
    playheadUs.value = 0
    loadedSegIndex.value = -1
    liveSegId = null
    stageSegIndex = -1
    stageReady = false
    stageBusy = false
    for (const el of [videoARef.value, videoBRef.value]) {
      if (!el) continue
      el.pause()
      el.removeAttribute('src')
      el.load()
    }
    invalidateFrameGuard()
    scheduleDraw()
    return
  }
  seekVirtual(atUs, isPlaying.value)
}

let rafId = 0

// ---------------------------------------------------------------------------
// 帧级段边界守卫（requestVideoFrameCallback）：末帧「呈现时」切下一段，比删除帧
// （PTS = 出点）的呈现早整整一个帧槽。rAF 轮询（~16ms 粒度）追不上帧边界——删除
// 帧先呈现、下个 tick 才被切走，就是播放到刀口「闪一下已删画面」的根因。仅播放中
// 生效；每次 tick 幂等续挂，暂停/切源自终止。
// ---------------------------------------------------------------------------

let frameGuardArmed = false
let frameGuardToken = 0

/** 作废在飞 rVFC 回调（load() 静默弃置回调、段切换后旧位置回调不得再触新段）。 */
function invalidateFrameGuard() {
  frameGuardToken += 1
  frameGuardArmed = false
}

function armFrameGuard(video: HTMLVideoElement) {
  if (frameGuardArmed || !('requestVideoFrameCallback' in video)) return
  frameGuardArmed = true
  const token = frameGuardToken
  video.requestVideoFrameCallback((_now, meta) => {
    if (token !== frameGuardToken) return
    frameGuardArmed = false
    if (!isPlaying.value || video.paused || video.ended) return
    const seg = segments.value[loadedSegIndex.value]
    if (!seg) return
    const lastFrameUs = frameToUs(seg.outFrame, seg.fps) - frameDurationUs(seg.fps)
    if (meta.mediaTime * 1_000_000 >= lastFrameUs - 200) {
      crossBoundary() // 末帧已上屏：删除帧的槽位留给下一段
      return
    }
    armFrameGuard(video)
  })
}

function tick() {
  rafId = requestAnimationFrame(tick)
  const video = liveVideoEl()
  if (!video || !isPlaying.value || video.paused || video.ended) return
  if (pendingSeekUs != null || liveSeeking) return // 冷切中，等 seek 落位
  const seg = segments.value[loadedSegIndex.value]
  if (!seg) return
  armFrameGuard(video)
  const cur = video.currentTime * 1_000_000
  const segIn = frameToUs(seg.inFrame, seg.fps)
  const segOut = frameToUs(seg.outFrame, seg.fps)
  if (cur >= segOut - frameDurationUs(seg.fps) / 2) {
    // rVFC 缺席时的兜底：末帧窗口过半即切——宁提前半帧，不放删除帧出来
    crossBoundary()
    return
  }
  const offset = Math.max(0, (cur - segIn) / seg.speed)
  playheadUs.value = Math.min(
    totalUs.value,
    segStartUs(segments.value, loadedSegIndex.value) + offset,
  )
}

// ---------------------------------------------------------------------------
// stage 预滚：下一段提前「seek 到入点停驻、首帧已解码」，刀口换层零等待。
// 预滚失败的后果只是回退冷切（慢而正确），不构成正确性依赖。
// ---------------------------------------------------------------------------

let stageSegIndex = -1
let stageParkUs = 0
/** 预滚就位：seeked 落位且目标未失效（刀口换层的资格凭证）。 */
let stageReady = false
/** 预滚进行中（跨源等 metadata 或 seek 未落位）：防同目标重复装载。 */
let stageBusy = false
/** 跨源预滚的待定 seek（源侧微秒，loadedmetadata 后落位）。 */
let stagePendingUs: number | null = null
let prerollTimer = 0

/** 调度预滚；immediate 用于换层/落位/起播后（越早预滚，下个刀口越可能无缝）。 */
function schedulePreroll(immediate = false) {
  window.clearTimeout(prerollTimer)
  if (immediate) {
    prerollStage()
    return
  }
  // 防抖：擦洗/步进连续触发时只在停顿 150ms 后装载一次，避免 seek 抖动
  prerollTimer = window.setTimeout(prerollStage, 150)
}

function prerollStage() {
  const video = stageVideoEl()
  const next = loadedSegIndex.value + 1
  const seg = segments.value[next]
  const url = seg ? (clips.value[seg.sourceIndex]?.url ?? '') : ''
  if (!video || !seg || !url) {
    stageSegIndex = -1
    stageReady = false
    stageBusy = false
    stagePendingUs = null
    return
  }
  const parkUs = prerollParkUs(seg)
  if (
    stageSegIndex === next &&
    stageParkUs === parkUs &&
    video.src.startsWith(url) &&
    (stageReady || stageBusy)
  ) {
    return // 目标未变（倍速在换层时落位，不构成预滚失效）
  }
  stageSegIndex = next
  stageParkUs = parkUs
  stageReady = false
  stageBusy = true
  if (video.src.startsWith(url)) {
    stagePendingUs = null
    video.currentTime = parkUs / 1_000_000
    return
  }
  stagePendingUs = parkUs
  video.src = url
  video.load()
}

// ---------------------------------------------------------------------------
// 刀口三路径：终点停住 / 预滚换层（无缝）/ 停表冷切（保底）
// ---------------------------------------------------------------------------

/**
 * 到达刀口。两条切换路径都不依赖「播放中 seek 即时生效」——引擎（AVPlayer）异步
 * 接住 seek 之前媒体时钟仍在走，会越过出点把已删帧送上屏，播放中的前跳甚至按就近
 * 关键帧落位（关键点常在被删区间内）。末段则停在成片终点。
 */
function crossBoundary() {
  invalidateFrameGuard() // 丢弃旧位置在飞回调（rAF 兜底与 rVFC 双路径不双触发）
  const next = loadedSegIndex.value + 1
  if (next >= segments.value.length) {
    isPlaying.value = false
    liveVideoEl()?.pause()
    playheadUs.value = totalUs.value
    scheduleDraw()
    return
  }
  if (stageReady && stageSegIndex === next) {
    swapLive(next)
    return
  }
  advanceCold(next)
}

/** 无缝换层：预滚槽同任务接管为 live（换可见性 + 原速率续播），原 live 退役。 */
function swapLive(next: number) {
  const seg = segments.value[next]
  const incoming = stageVideoEl()
  const outgoing = liveVideoEl()
  if (!seg || !incoming || !outgoing) return
  outgoing.pause() // 时钟停在末帧；换层在同一任务内完成，无空窗无越点
  liveIsA.value = !liveIsA.value
  loadedSegIndex.value = next
  liveSourceUs = frameToUs(seg.inFrame, seg.fps)
  liveSegId = seg.id
  // 退役槽成为新 stage：预滚状态整体失效，待 schedulePreroll 重定位
  stageSegIndex = -1
  stageReady = false
  stageBusy = false
  stagePendingUs = null
  videoLoadError.value = false
  playheadUs.value = segStartUs(segments.value, next)
  incoming.playbackRate = seg.speed
  if (isPlaying.value) void incoming.play().catch(() => {})
  schedulePreroll(true)
  scheduleDraw()
}

/** 冷切保底：先停表（时钟即刻停在末帧，出点后的帧物理上无法再上屏），seek 落位
 * （同源 seeked / 跨源 loadedmetadata→seeked）后续播，代价是一刀口时长的定格。 */
function advanceCold(next: number) {
  const seg = segments.value[next]
  const video = liveVideoEl()
  if (!seg || !video) return
  video.pause()
  liveSeeking = true
  ensureLoaded(next, frameToUs(seg.inFrame, seg.fps))
}

// ---------------------------------------------------------------------------
// 槽位事件（角色随换层翻转，按事件时的实时角色分派）
// ---------------------------------------------------------------------------

function onSlotMeta(event: Event) {
  const el = event.target as HTMLVideoElement
  if (el === liveVideoEl()) {
    onLiveMeta(el)
    return
  }
  if (stagePendingUs != null) {
    el.currentTime = stagePendingUs / 1_000_000
    stagePendingUs = null
  }
}

function onSlotSeeked(event: Event) {
  const el = event.target as HTMLVideoElement
  if (el !== liveVideoEl()) {
    // stage 落位即预滚就位；stale seeked（load 弃置的旧 seek）不消费
    if (stagePendingUs == null) {
      stageBusy = false
      stageReady = true
    }
    return
  }
  onLiveSeeked()
}

function onSlotError(event: Event) {
  const el = event.target as HTMLVideoElement
  if (el === liveVideoEl()) {
    if (el.src) videoLoadError.value = true
    return
  }
  // stage 预滚失败只回退冷切，不打扰监看
  stageReady = false
  stageBusy = false
  stagePendingUs = null
}

function onLiveMeta(video: HTMLVideoElement) {
  const seg = segments.value[loadedSegIndex.value]
  if (!seg) return
  video.playbackRate = seg.speed
  if (pendingSeekUs != null) {
    video.currentTime = pendingSeekUs / 1_000_000
    pendingSeekUs = null
    // 不在此直接续播：seek 未落位就 play 会从错误位置出帧，等 seeked 收尾
    return
  }
  if (liveSeeking) finishLiveSeek()
}

/** live 槽 seek 结算：按需续播（擦洗会话中除外，抬手统一续），并尽快预滚下一段。 */
function finishLiveSeek() {
  if (!liveSeeking) return
  liveSeeking = false
  const video = liveVideoEl()
  const seg = segments.value[loadedSegIndex.value]
  if (!video || !seg) return
  video.playbackRate = seg.speed
  if (isPlaying.value && !scrubbing) void video.play().catch(() => {})
  schedulePreroll(!scrubbing)
}

function onLiveSeeked() {
  if (pendingSeekUs != null) return // 跨源 load 尚未就绪（stale seeked 不消费）
  if (liveSeeking) {
    finishLiveSeek()
    return
  }
  // 播放态普通 seek（步进/跳转）的续播点；擦洗进行中不续，抬手统一续
  const video = liveVideoEl()
  if (isPlaying.value && !scrubbing && video && video.paused) void video.play().catch(() => {})
}

function togglePlay() {
  const video = liveVideoEl()
  if (!video || !segments.value.length) return
  if (!playSource.value?.meta.previewable) return
  if (isPlaying.value) {
    isPlaying.value = false
    video.pause()
  } else {
    // 播放到末尾后再按播放：从头开始
    if (playheadUs.value >= totalUs.value - 1) seekVirtual(0)
    isPlaying.value = true
    if (liveSeeking) return // 冷切中：seeked 落位时统一续播
    const seg = segments.value[loadedSegIndex.value]
    video.playbackRate = seg?.speed ?? 1
    void video.play().catch(() => {})
    schedulePreroll(true)
  }
}

/** seek 到虚拟时间线位置（跨段自动换源；keepPlaying 落位后续播）。 */
function seekVirtual(us: number, keepPlaying = false) {
  if (!segments.value.length) {
    playheadUs.value = 0
    return
  }
  const target = clampUs(us, totalUs.value)
  const loc = locateVirtual(segments.value, target)
  if (!loc) return
  const seg = segments.value[loc.index]
  const sourceUs = virtualOffsetToSourceUs(seg, loc.offsetUs)
  playheadUs.value = target
  const wasPlaying = isPlaying.value || keepPlaying
  if (keepPlaying) isPlaying.value = true
  const video = liveVideoEl()
  // 装载内容未变（同段 id + 同源位置，如倍速调整/远处编辑后的收口；编辑会让索引
  // 漂移，id 才是稳定身份）：live 槽本就在正确内容上，无需停表重落位——同值
  // currentTime 赋值依赖引擎必发 seeked，一旦短路即停播
  if (segments.value[loc.index]?.id === liveSegId && Math.abs(sourceUs - liveSourceUs) < 1) {
    schedulePreroll()
    scheduleDraw()
    return
  }
  // 播放中的 seek 先停时钟再落位（与刀口同一纪律）：引擎异步接住 seek 之前时钟
  // 仍在走，会越过刀口把已删帧送上屏；落位后由 onLiveSeeked 续播
  if (video && wasPlaying && !video.paused) video.pause()
  if (wasPlaying) liveSeeking = true
  ensureLoaded(loc.index, sourceUs)
  if (video && pendingSeekUs == null) video.playbackRate = seg.speed
  schedulePreroll() // 防抖：擦洗/步进停顿后预滚新位置的下一段
  scheduleDraw()
}

/** 逐帧步进按当前段换算：虚拟步长 = 源单帧 × 段倍速。 */
function stepFrames(delta: number) {
  const seg = playSeg.value
  if (!seg) return
  const stepUs = frameDurationUs(seg.fps) * seg.speed
  seekVirtual(playheadUs.value + delta * stepUs, isPlaying.value)
}

// ---------------------------------------------------------------------------
// 时间轴指针交互：纵向分区——标尺带（含播放头手柄）擦洗；轨道区点击即定位 /
// 播放头线附近拖动指针线，其余按住拖拽排序（选中派生于播放头，无独立选中状态）
// ---------------------------------------------------------------------------

/** 点选与拖拽的位移判定阈值（px）。 */
const DRAG_THRESHOLD_PX = 4
/** 播放头手柄命中宽度（px）：指针落在播放头线两侧该范围内 = 抓指针线而非片段。 */
const PLAYHEAD_GRAB_PX = 8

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

function ratioToVirtual(canvas: HTMLCanvasElement, clientX: number): number {
  const rect = canvas.getBoundingClientRect()
  const ratio = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width))
  return ratio * totalUs.value
}

function onTimelinePointerDown(event: PointerEvent) {
  const canvas = timelineRef.value
  if (!canvas || !segments.value.length) return
  event.preventDefault() // 拦截拖拽手势的默认选择行为（同段卡把手）
  if (event.clientY - canvas.getBoundingClientRect().top <= TRACK_TOP) {
    startTimelineScrub(canvas, event)
    return
  }
  startSegmentGrab(canvas, event)
}

/** 标尺带擦洗（原全幅行为）：按下即 seek，抬手统一续播 + 重定位预滚。气泡跟随
 * 指针（拖动擦洗也要看得见时间码与段信息）。 */
function startTimelineScrub(canvas: HTMLCanvasElement, event: PointerEvent) {
  scrubbing = true
  updateScrubHover(canvas, event)
  seekVirtual(ratioToVirtual(canvas, event.clientX), isPlaying.value)
  const onMove = (move: PointerEvent) => {
    updateScrubHover(canvas, move)
    seekVirtual(ratioToVirtual(canvas, move.clientX), isPlaying.value)
  }
  const onUp = () => {
    scrubbing = false
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    // 擦洗期间 seeked 不续播（见 onLiveSeeked）：抬手统一续播 + 重定位预滚
    const video = liveVideoEl()
    if (video && isPlaying.value && video.paused) void video.play().catch(() => {})
    schedulePreroll(true)
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
}

/** 擦洗期间同步悬停指示：气泡随指针移动，轨道区内仍附段信息行。 */
function updateScrubHover(canvas: HTMLCanvasElement, event: PointerEvent) {
  hoverUs.value = ratioToVirtual(canvas, event.clientX)
  hoverOnTrack.value = event.clientY - canvas.getBoundingClientRect().top > TRACK_TOP
  scheduleDraw()
}

/** 轨道区按下：指针落在播放头线 ±PLAYHEAD_GRAB_PX 内 = 抓指针线擦洗；其余位置
 * 点击（未越阈值）= 移动播放指针（选中随播放头派生），拖过阈值 = 拖拽排序（插入线
 * 随最近段边界，drop 复用 moveSegment 纯列表变换，涟漪由列表语义承载；拖动全程
 * 播放头不动）。窄块命中由 segmentAtX 容差保障。 */
function startSegmentGrab(canvas: HTMLCanvasElement, event: PointerEvent) {
  const rect = canvas.getBoundingClientRect()
  const headX = totalUs.value > 0 ? (playheadUs.value / totalUs.value) * canvas.clientWidth : 0
  if (Math.abs(event.clientX - rect.left - headX) <= PLAYHEAD_GRAB_PX) {
    startTimelineScrub(canvas, event) // 抓播放头手柄：拖指针线，不碰片段
    return
  }
  const index = segmentAtX(
    event.clientX - rect.left,
    segLayouts(totalUs.value, segments.value, canvas.clientWidth),
  )
  if (index < 0) {
    startTimelineScrub(canvas, event) // 防御：无段可拖时退化为擦洗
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
      dragPointerX.value = move.clientX - canvas.getBoundingClientRect().left
    }
    const k = nearestBoundary(
      move.clientX - canvas.getBoundingClientRect().left,
      segLayouts(totalUs.value, segments.value, canvas.clientWidth),
      canvas.clientWidth,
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
      seekVirtual(ratioToVirtual(canvas, startX), isPlaying.value)
    }
    scheduleDraw()
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
}

function onTimelineHover(event: PointerEvent) {
  const canvas = timelineRef.value
  if (!canvas || scrubbing || draggingSeg || !segments.value.length) return
  hoverUs.value = ratioToVirtual(canvas, event.clientX)
  hoverOnTrack.value = event.clientY - canvas.getBoundingClientRect().top > TRACK_TOP
  scheduleDraw()
}

function onTimelineLeave() {
  if (hoverUs.value == null) return
  hoverUs.value = null
  hoverOnTrack.value = false
  scheduleDraw()
}

// ---------------------------------------------------------------------------
// 时间轴绘制（颜色全部取自主题 token，浅/深色自动适配）
// ---------------------------------------------------------------------------

let drawQueued = false
function scheduleDraw() {
  if (drawQueued) return
  drawQueued = true
  requestAnimationFrame(() => {
    drawQueued = false
    const canvas = timelineRef.value
    if (!canvas) return
    drawTimeline(canvas, {
      totalUs: totalUs.value,
      segments: segments.value,
      clips: clips.value,
      selectedSegment: selectedSegment.value,
      playheadUs: playheadUs.value,
      inMarkUs: inMarkUs.value,
      outMarkUs: outMarkUs.value,
      hoverUs: hoverUs.value,
      hoverOnTrack: hoverOnTrack.value,
      dragSegIndex: dragSegIndex.value,
      dragPointerX: dragPointerX.value,
      dropBoundary: dropBoundary.value,
      pendingRanges: pendingVirtualRanges(),
      playFps: playFps.value,
      scrubbing,
    })
  })
}

// ---------------------------------------------------------------------------
// 打点 / 删除 / 切分 / 排序（三大核心操作）；选中 = 播放头段（派生）
// ---------------------------------------------------------------------------

function setIn() {
  inMarkUs.value = playheadUs.value
  if (outMarkUs.value != null && outMarkUs.value <= inMarkUs.value) outMarkUs.value = null
  scheduleDraw()
}

function setOut() {
  outMarkUs.value = playheadUs.value
  if (inMarkUs.value != null && outMarkUs.value <= inMarkUs.value) inMarkUs.value = null
  scheduleDraw()
}

function clearMarks() {
  inMarkUs.value = null
  outMarkUs.value = null
  scheduleDraw()
}

function markText(us: number | null): string {
  return us == null ? t('video.clip.noOut') : formatTimecode(us, playFps.value)
}

/** 删除打点区间（可跨段/切半段，余下涟漪前移），播放头停在删除起点（⌫ 统一删除入口）。 */
function deleteMarkedRange() {
  const start = inMarkUs.value
  const end = outMarkUs.value
  if (start == null || end == null || end <= start) {
    showToast(t('video.clip.needRange'), { kind: 'error' })
    return
  }
  segments.value = deleteVirtualRange(segments.value, start, end)
  inMarkUs.value = null
  outMarkUs.value = null
  syncAfterEdit(start)
}

function removeSegmentAt(index: number) {
  if (index < 0 || index >= segments.value.length) return
  const at = segStartUs(segments.value, index)
  segments.value.splice(index, 1)
  syncAfterEdit(at)
}

function removeSelectedSegment() {
  if (selectedSegment.value < 0) return
  removeSegmentAt(selectedSegment.value)
}

/** S：在播放头处切一刀（所在段一分为二）。 */
function splitAtPlayhead() {
  const before = segments.value.length
  segments.value = splitAtVirtual(segments.value, playheadUs.value)
  if (segments.value.length === before) return
  syncAfterEdit(playheadUs.value)
}

/** 移动段到新位置（涟漪：列表重排天然承载）。 */
function moveSegment(from: number, to: number) {
  if (from === to || from < 0 || to < 0 || from >= segments.value.length) return
  const next = [...segments.value]
  const [item] = next.splice(from, 1)
  next.splice(to, 0, item)
  segments.value = next
  syncAfterEdit(playheadUs.value)
}

/** 面板点选段：跳段首（选中随播放头派生）。 */
function onPanelSelect(index: number) {
  seekVirtual(segStartUs(segments.value, index))
}

function setSpeed(segIndex: number, speed: number) {
  const seg = segments.value[segIndex]
  if (!seg) return
  segments.value = segments.value.map((s, i) => (i === segIndex ? { ...s, speed } : s))
  // 总长变化：钳制播放头并同步已装载段的播放速率
  syncAfterEdit(playheadUs.value)
  const video = liveVideoEl()
  if (video && pendingSeekUs == null && loadedSegIndex.value === segIndex) {
    video.playbackRate = speed
  }
}

/** `-`/`=`：选中段（无选中则播放头段）在倍速预设档间循环。 */
function cycleSpeed(direction: 1 | -1) {
  const index = selectedSegment.value >= 0 ? selectedSegment.value : playSegIndex.value
  const seg = segments.value[index]
  if (!seg) return
  const current = SPEED_PRESETS.indexOf(seg.speed as (typeof SPEED_PRESETS)[number])
  const next = Math.min(
    SPEED_PRESETS.length - 1,
    Math.max(0, (current === -1 ? SPEED_PRESETS.indexOf(1) : current) + direction),
  )
  setSpeed(index, SPEED_PRESETS[next])
}

// ---------------------------------------------------------------------------
// 一键去停顿（分析 / 审阅 / 应用，状态机见 clip/useClipSilence.ts）
// ---------------------------------------------------------------------------

const {
  analyzing,
  pendingCuts,
  silenceSummary,
  pendingVirtualRanges,
  analyzeSilence,
  applySilence,
  cancelSilence,
} = useClipSilence({
  segments,
  playSource,
  playSeg,
  playheadUs,
  scheduleDraw,
  syncAfterEdit,
})

// ---------------------------------------------------------------------------
// 导出
// ---------------------------------------------------------------------------

const {
  exporting,
  exportPercent,
  exportStage,
  exportResult,
  exportResultName,
  onExport,
  cancelExport,
  revealResult,
  cancelOnUnmount,
} = useClipExport(segments, clips)

// ---------------------------------------------------------------------------
// 窗口 / 键盘
// ---------------------------------------------------------------------------

/** 头部空白区：按下后位移越阈值 = 拖动窗口（overlay 无原生标题栏）。拖动必须延迟到
 *  位移越阈值才 startDragging——首次按下即拖动会让系统拖拽会话吞掉后续鼠标事件。
 *  双击用 mousedown 手动计时判定（WKWebView 的 mousedown event.detail 恒为 1、
 *  dblclick 合成不可靠，均不能用作判定；延迟拖动后第二次 mousedown 必达页面，
 *  计时可靠）；缩放底层走 AppKit 原生 zoom（tao 对可缩放窗口直调 NSWindow.zoom）。 */
let lastHeaderDownMs = 0

function onHeaderDrag(event: MouseEvent) {
  if (event.button !== 0) return
  if ((event.target as HTMLElement).closest('button')) return
  event.preventDefault() // 拦截拖拽手势的默认选择行为
  const now = performance.now()
  if (now - lastHeaderDownMs < 400) {
    lastHeaderDownMs = 0
    onHeaderZoom()
    return // 双击不进拖动
  }
  lastHeaderDownMs = now
  const startX = event.clientX
  const startY = event.clientY
  let dragging = false
  const onMove = (move: PointerEvent) => {
    if (!dragging) {
      if (Math.hypot(move.clientX - startX, move.clientY - startY) < DRAG_THRESHOLD_PX) return
      dragging = true
      cleanup()
      void getCurrentWindow()
        .startDragging()
        .catch(() => {})
    }
  }
  const cleanup = () => {
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', cleanup)
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', cleanup)
}

function onHeaderZoom() {
  void invoke(CMD.videoClipZoom).catch(() => {})
}

function closeWindow() {
  // 关闭走 Rust 命令：销毁前清理媒体服务/临时素材（窗口 Destroyed 钩子）。
  void invoke(CMD.videoClipClose).catch(() => {})
}

function onKeyDown(event: KeyboardEvent) {
  if ((event.metaKey || event.ctrlKey) && event.key === 'w') {
    event.preventDefault()
    closeWindow()
    return
  }
  if ((event.metaKey || event.ctrlKey) && event.key === 'Enter') {
    event.preventDefault()
    void onExport()
    return
  }
  // 去停顿审阅态：Enter 应用 / Esc 取消（优先于常规键位）
  if (pendingCuts.value.length) {
    if (event.key === 'Enter') {
      event.preventDefault()
      applySilence()
      return
    }
    if (event.key === 'Escape') {
      event.preventDefault()
      cancelSilence()
      return
    }
  }
  if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'd') {
    event.preventDefault()
    void analyzeSilence()
    return
  }
  // ⌘↑/⌘↓：移动选中段（与拖拽同效）
  if ((event.metaKey || event.ctrlKey) && (event.key === 'ArrowUp' || event.key === 'ArrowDown')) {
    event.preventDefault()
    if (selectedSegment.value >= 0) {
      const delta = event.key === 'ArrowUp' ? -1 : 1
      moveSegment(selectedSegment.value, selectedSegment.value + delta)
    }
    return
  }
  switch (event.key) {
    case ' ':
      event.preventDefault()
      togglePlay()
      break
    case 'l':
    case 'L':
      togglePlay()
      break
    case 'k':
    case 'K':
      isPlaying.value = false
      liveVideoEl()?.pause()
      break
    case 'j':
    case 'J':
      liveVideoEl()?.pause()
      isPlaying.value = false
      seekVirtual(playheadUs.value - 500_000)
      break
    case 'i':
    case 'I':
      setIn()
      break
    case 'o':
    case 'O':
      setOut()
      break
    case 'x':
    case 'X':
      clearMarks()
      break
    case 's':
    case 'S':
      splitAtPlayhead()
      break
    case '=':
    case '+':
      event.preventDefault()
      cycleSpeed(1)
      break
    case '-':
    case '_':
      event.preventDefault()
      cycleSpeed(-1)
      break
    case 'Backspace':
    case 'Delete':
      event.preventDefault()
      // 删除键统一删：优先打点区间（I/O 已设），否则选中段（= 播放头段）
      if (inMarkUs.value != null && outMarkUs.value != null) deleteMarkedRange()
      else removeSelectedSegment()
      break
    case 'ArrowLeft':
      event.preventDefault()
      if (event.shiftKey) seekVirtual(playheadUs.value - 1_000_000, isPlaying.value)
      else if (event.metaKey) seekVirtual(playheadUs.value - 5_000_000, isPlaying.value)
      else stepFrames(-1)
      break
    case 'ArrowRight':
      event.preventDefault()
      if (event.shiftKey) seekVirtual(playheadUs.value + 1_000_000, isPlaying.value)
      else if (event.metaKey) seekVirtual(playheadUs.value + 5_000_000, isPlaying.value)
      else stepFrames(1)
      break
    case 'Tab':
      event.preventDefault()
      // Tab 段间跳转（Shift 反向）：播放头移到段首，选中随播放头派生（倍速/删除/排序的锚）
      {
        const n = segments.value.length
        if (n) {
          const cur = selectedSegment.value
          const next = event.shiftKey ? (cur - 1 + n) % n : (cur + 1) % n
          seekVirtual(segStartUs(segments.value, next))
        }
      }
      break
    default:
      break
  }
}

// ---------------------------------------------------------------------------
// 生命周期
// ---------------------------------------------------------------------------

let unlistenInputs: (() => void) | null = null

function requestClipFocus(attempt = 0) {
  void getCurrentWebview()
    .setFocus()
    .catch(() => {})
    .then(() => {
      if (attempt < 3) {
        setTimeout(() => requestClipFocus(attempt + 1), 150 * (attempt + 1))
      }
    })
}

onMounted(async () => {
  requestAnimationFrame(tick)
  // 先注册输入事件再 take/bootstrap：挂载 bootstrap 期间用户再次投喂素材时事件不丢
  //（take 只在挂载时消费一次，事件是复用窗口唯一的后续输入通道）
  unlistenInputs = await listen<string[]>('clip-inputs-changed', (event) => {
    void bootstrap(event.payload)
  }).catch(() => null)
  const paths = await invoke<string[]>(CMD.videoClipTakeInputs).catch(() => [] as string[])
  await bootstrap(paths)
  window.addEventListener('keydown', onKeyDown)
  window.addEventListener('resize', scheduleDraw)
})

onBeforeUnmount(() => {
  cancelAnimationFrame(rafId)
  window.clearTimeout(prerollTimer)
  cancelOnUnmount()
  for (const el of [videoARef.value, videoBRef.value]) el?.pause()
  window.removeEventListener('keydown', onKeyDown)
  window.removeEventListener('resize', scheduleDraw)
  unlistenInputs?.()
  void invoke(CMD.videoMediaClose).catch(() => {})
})

watch(playheadUs, scheduleDraw)
watch([inMarkUs, outMarkUs, selectedSegment], scheduleDraw)
// 检查器滚动跟随：选中 = 播放头段（派生），列表随播放/定位/Tab 跳段滚动跟随
// （block:nearest 只在出视野时滚动，窄块兜底）
watch(selectedSegment, async (index) => {
  if (index < 0) return
  await nextTick()
  document.querySelector(`[data-seg-index="${index}"]`)?.scrollIntoView({ block: 'nearest' })
})
</script>

<style scoped>
/* 剪辑工作台仅保留应用规范之外的工作台特有件：媒体井 / 打点 chip。
   颜色/材质/圆角/阴影/动效全部走主题 token（theme.css / uno shortcuts），
   浅色与深色由 data-theme 自动切换；段卡/面板样式见 clip/ClipPanel.vue。 */
.clip-media {
  /* 媒体井近黑底：视频监视器的行业惯例内容画布，主题无关（内容底材例外，同 mask-smoke） */
  background: #0b0c0e;
}

/* 双解码槽叠层：stage 用 opacity 隐藏（不用 display:none——保留解码优先级，
   预滚帧必须真实解码在层上，刀口换层才零等待） */
.clip-layer {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
  opacity: 0;
}

.clip-layer.is-live {
  opacity: 1;
}

.mark-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 24px;
  padding: 0 8px;
  border-radius: var(--radius-ctrl);
  background: var(--color-fill-4);
  color: var(--color-text-muted);
  font-family: var(--font-mono);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out);
}

.mark-chip .mark-key {
  font-weight: 600;
}

.mark-chip.mark-set {
  background: var(--color-warning-soft);
  color: var(--color-warning);
}
</style>
