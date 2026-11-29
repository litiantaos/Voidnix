<template>
  <!-- 片段 / 素材双页签面板：纯展示 + 拖拽排序，状态全部由窗口持有（props in / emit out） -->
  <aside class="soft-card flex shrink-0 flex-col w-72 overflow-hidden">
    <div class="px-3 border-b border-divider flex shrink-0 gap-1.5 h-10 items-center">
      <BaseButton
        :class="{ '!text-accent': panelTab === 'segments' }"
        @click="emit('update:panelTab', 'segments')"
      >
        {{ t('video.clip.segments') }}
        <span class="tab-count tabular-nums">{{ segments.length }}</span>
      </BaseButton>
      <BaseButton
        :class="{ '!text-accent': panelTab === 'sources' }"
        @click="emit('update:panelTab', 'sources')"
      >
        {{ t('video.clip.sources') }}
        <span class="tab-count tabular-nums">{{ clips.length }}</span>
      </BaseButton>
    </div>

    <!-- 片段页：段列表即成片（顺序 = 播放序），拖拽排序；播放到段内时卡底显示进度 -->
    <template v-if="panelTab === 'segments'">
      <div v-if="!segments.length" class="flex flex-1 min-h-0 items-center justify-center">
        <BaseEmptyState icon="i-ri-scissors-cut-line" />
      </div>

      <div v-else class="clip-scroll px-3 py-3 flex flex-1 flex-col gap-2 min-h-0 overflow-y-auto">
        <div
          v-for="(seg, index) in segments"
          :key="seg.id"
          class="seg-card"
          :class="{
            'is-selected': index === selectedIndex,
            'is-dragging': index === panelDragIndex,
          }"
          :data-seg-index="index"
          @click="onSegmentClick(index)"
        >
          <span class="seg-progress" :style="{ width: `${segPlayProgress(index) * 100}%` }" />
          <div class="seg-body">
            <!-- 序号即拖拽把手（合二为一）：按下拖动排序，点击行为留给卡身 -->
            <span
              class="seg-index seg-handle"
              :title="t('video.clip.dragSort')"
              @pointerdown="onCardPointerDown($event, index)"
            >
              <span class="seg-handle-num tabular-nums">{{ index + 1 }}</span>
              <!-- 容器与图标分离：图标类自带 display:inline-block，若同一元素
                   兼任绝对定位容器会与其 flex 居中打架（类优先级随注入顺序漂移） -->
              <span class="seg-handle-grip">
                <i class="i-ri-draggable text-[10px]" />
              </span>
            </span>
            <div class="seg-main">
              <div class="seg-line">
                <span class="seg-range tabular-nums">{{ segmentRangeText(seg) }}</span>
                <span class="seg-dur tabular-nums">{{ formatDuration(segVirtualUs(seg)) }}</span>
              </div>
              <div class="seg-line">
                <span class="seg-src">{{ sourceNameOf(clips, seg.sourceIndex) }}</span>
                <span v-if="seg.speed !== 1" class="seg-speed-tag tabular-nums">{{
                  formatSpeed(seg.speed)
                }}</span>
              </div>
            </div>
          </div>
        </div>
      </div>
    </template>

    <!-- 素材页：源视频列表（点击跳到该源首个段实例；段已剪空的源置灰不可跳） -->
    <div v-else class="clip-scroll px-3 py-3 flex flex-1 flex-col gap-2 min-h-0 overflow-y-auto">
      <button
        v-for="(clip, i) in clips"
        :key="clip.meta.path"
        class="seg-card source-row"
        :class="{ 'is-playing': i === playSourceIndex }"
        :disabled="firstSegIndexOf(i) < 0"
        @click="emit('jump-source', i)"
      >
        <div class="seg-main">
          <div class="seg-line">
            <span class="seg-name">{{ sourceNameOf(clips, i) }}</span>
            <span class="seg-dur tabular-nums">{{ formatDuration(clip.meta.durationUs) }}</span>
          </div>
          <div class="seg-line">
            <span class="seg-src font-mono truncate tabular-nums">{{ sourceMetaText(clip) }}</span>
            <span class="text-[10px] text-muted shrink-0">{{
              firstSegIndexOf(i) >= 0
                ? t('video.clip.sourceSegs', { n: segCountOf(i) })
                : t('video.clip.notOnTimeline')
            }}</span>
          </div>
        </div>
      </button>
    </div>

    <!-- 底部常驻操作栏（纯图标控件，作用于选中段 = 播放头段）：倍速 = BaseSelect
         触发器插槽（键盘/浮层/外点全复用通用 combobox）；删除 = BaseButton 图标钮 -->
    <div
      class="panel-actions px-3 border-t border-divider flex shrink-0 gap-1.5 h-10 items-center justify-end"
    >
      <BaseSelect
        class="flex-center !px-0 !w-7"
        :model-value="selectedSpeed"
        :options="speedOptions"
        :disabled="selectedIndex < 0"
        :title="t('video.clip.speed')"
        @update:model-value="emit('speed', $event)"
      >
        <!-- 触发器插槽：纯图标触发；!w-7 !px-0 flex-center 与相邻 BaseButton
             图标钮同盒型（方形），soft-chip 边框示意控件身份、无需箭头 -->
        <template #trigger>
          <i class="i-ri-speed-line text-sm flex-none" />
        </template>
      </BaseSelect>
      <BaseButton
        icon="i-ri-delete-bin-line"
        :disabled="selectedIndex < 0"
        :title="t('video.clip.deleteSegment')"
        @click="emit('remove')"
      />
    </div>
  </aside>

  <!-- 面板拖拽幽灵卡：跟随指针（原卡原地半透明，指示线标落点） -->
  <Teleport to="body">
    <div
      v-if="panelDragPos && segments[panelDragIndex]"
      class="drag-ghost soft-card"
      :style="{ left: `${panelDragPos.x + 14}px`, top: `${panelDragPos.y + 10}px` }"
    >
      <span class="seg-index tabular-nums">{{ panelDragIndex + 1 }}</span>
      <span class="text-[11px] text-secondary font-mono truncate tabular-nums">{{
        segmentRangeText(segments[panelDragIndex])
      }}</span>
      <span class="text-[11px] text-secondary shrink-0 tabular-nums">{{
        formatDuration(segVirtualUs(segments[panelDragIndex]))
      }}</span>
    </div>
    <!-- 插入线：两项之间（accent 满列表宽；末尾追加位在最后一张卡之后） -->
    <div
      v-if="dropLinePos"
      class="drop-line"
      :style="{
        left: `${dropLinePos.x}px`,
        top: `${dropLinePos.y}px`,
        width: `${dropLinePos.w}px`,
      }"
    />
  </Teleport>
</template>

<script setup lang="ts">
import { ref } from 'vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseSelect from '@/components/ui/BaseSelect.vue'
import BaseEmptyState from '@/components/ui/BaseEmptyState.vue'
import { formatDuration, segStartUs, segVirtualUs, type TimelineSegment } from './clip-logic'
import type { LoadedClip } from './clip-types'
import { formatSpeed, segmentRangeText, sourceMetaText, sourceNameOf } from './clip-display'
import { t } from '@/runtime/i18n'

const props = defineProps<{
  segments: TimelineSegment[]
  clips: LoadedClip[]
  /** 选中段 = 播放头所在段（窗口派生后传入）。 */
  selectedIndex: number
  playSegIndex: number
  playheadUs: number
  panelTab: 'segments' | 'sources'
  playSourceIndex: number
  selectedSpeed: number
  speedOptions: Array<{ label: string; value: number }>
}>()

const emit = defineEmits<{
  (e: 'update:panelTab', value: 'segments' | 'sources'): void
  (e: 'select', index: number): void
  (e: 'jump-source', index: number): void
  (e: 'reorder', from: number, to: number): void
  (e: 'speed', value: string | number): void
  (e: 'remove'): void
}>()

/** 点选与拖拽的位移判定阈值（px）。 */
const DRAG_THRESHOLD_PX = 4

/** 源在其首个段实例中的索引（全部段被删则 -1，素材页签该项置灰）。 */
function firstSegIndexOf(sourceIndex: number): number {
  return props.segments.findIndex((seg) => seg.sourceIndex === sourceIndex)
}

/** 源在时间线上的段实例数（素材页签行尾）。 */
function segCountOf(sourceIndex: number): number {
  return props.segments.filter((seg) => seg.sourceIndex === sourceIndex).length
}

/** 段内播放进度（0-1，仅播放头所在段；段卡背景进度条的宽度源）。 */
function segPlayProgress(index: number): number {
  if (index !== props.playSegIndex) return 0
  const seg = props.segments[index]
  if (!seg) return 0
  const start = segStartUs(props.segments, index)
  return Math.min(1, Math.max(0, (props.playheadUs - start) / segVirtualUs(seg)))
}

// ---------------------------------------------------------------------------
// 拖拽排序（段卡）：仅经序号把手（pointerdown）触发；选中派生于播放头，无独立状态
// ---------------------------------------------------------------------------

/** 面板拖拽插入边界（0..n，-1 = 无 / 原位）与指示线位置（viewport 坐标）。 */
const panelDropBoundary = ref(-1)
const dropLinePos = ref<{ x: number; y: number; w: number } | null>(null)
/** 面板拖拽幽灵跟随点（viewport 坐标；null = 无拖拽）。 */
const panelDragPos = ref<{ x: number; y: number } | null>(null)
/** 面板拖拽中的段卡。 */
const panelDragIndex = ref(-1)
/** 拖拽刚结束的一次 click 抑制（pointerup 在原卡上仍派发 click，会把播放头拽到段首）。 */
let suppressCardClick = false

function onSegmentClick(index: number) {
  if (suppressCardClick) return // 拖拽收尾的那次 click，不是跳转意图
  emit('select', index)
}

/** 由指针 Y 求插入边界：首个中点在指针下方的卡 = 该卡之前（0..n，n = 末尾追加位），
 * 覆盖卡间 8px 间隙与列表上下沿；并定位两项之间的指示线。原位边界（自身 / 紧邻下
 * 一位）不画线，与时间轴同纪律。 */
function updatePanelDropLine(clientY: number, from: number) {
  const cards = Array.from(document.querySelectorAll<HTMLElement>('[data-seg-index]'))
  const list = document.querySelector<HTMLElement>('.clip-scroll')
  if (!cards.length || !list) {
    panelDropBoundary.value = -1
    dropLinePos.value = null
    return
  }
  let k = cards.length
  for (const el of cards) {
    const r = el.getBoundingClientRect()
    if (clientY < r.top + r.height / 2) {
      k = Number(el.dataset.segIndex)
      break
    }
  }
  if (k === from || k === from + 1) {
    panelDropBoundary.value = -1
    dropLinePos.value = null
    return
  }
  const anchor = k < cards.length ? cards[k]! : cards[cards.length - 1]!
  const ar = anchor.getBoundingClientRect()
  const lr = list.getBoundingClientRect()
  panelDropBoundary.value = k
  dropLinePos.value = {
    x: lr.left,
    w: lr.width,
    y: k < cards.length ? ar.top - 5 : ar.bottom + 3, // 居中于卡间 8px 间隙
  }
}

function onCardPointerDown(event: PointerEvent, index: number) {
  if (event.button !== 0) return // 仅挂在序号把手上（卡身留给点击跳转）
  // preventDefault 掐掉选择机制起点：user-select:none 之外，WebKit 拖拽手势仍可能
  // 拉出选区（拖动中跨元素选择），pointerdown 默认行为拦截是最彻底的防线
  event.preventDefault()
  const startY = event.clientY
  let dragging = false
  const onMove = (move: PointerEvent) => {
    if (!dragging) {
      if (Math.abs(move.clientY - startY) < DRAG_THRESHOLD_PX) return
      dragging = true
      panelDragIndex.value = index
    }
    // 幽灵卡跟随指针（原卡原地半透明）；插入线随边界（两项之间 / 末尾追加位）
    panelDragPos.value = { x: move.clientX, y: move.clientY }
    updatePanelDropLine(move.clientY, index)
  }
  const onUp = () => {
    window.removeEventListener('pointermove', onMove)
    window.removeEventListener('pointerup', onUp)
    panelDragIndex.value = -1
    panelDragPos.value = null
    dropLinePos.value = null
    const boundary = panelDropBoundary.value
    panelDropBoundary.value = -1
    if (!dragging) return // 未越阈值 = 纯点击，交给 @click
    suppressCardClick = true
    window.setTimeout(() => (suppressCardClick = false), 0)
    if (boundary >= 0) {
      // 边界 k = 插到原列表第 k 位之前（与时间轴插入线同语义）；下向拖拽移除后前移一位
      emit('reorder', index, index < boundary ? boundary - 1 : boundary)
    }
  }
  window.addEventListener('pointermove', onMove)
  window.addEventListener('pointerup', onUp)
}
</script>

<style scoped>
/* 面板特有件：段卡 / 素材行 / 页签计数 / 拖拽指示。颜色/圆角/动效走主题 token。 */
.seg-card {
  position: relative; /* 进度底 / 把手图标的定位锚 */
  overflow: hidden; /* 浮层随卡圆角裁剪 */
  width: 100%;
  padding: 8px; /* 横纵一致：卡内边距 = 卡间隙 = 元素间距 8 */
  border: 1px solid var(--color-divider);
  border-radius: var(--radius-ctrl);
  text-align: left;
  transition: background-color var(--duration-fast) var(--ease-out);
  cursor: pointer; /* 卡身可点击（跳段/跳源）；拖拽光标只属于序号把手（.seg-handle） */
  user-select: none; /* 防误选文本 */
}

.seg-body {
  position: relative;
  display: flex;
  align-items: center;
  gap: 8px;
}

.seg-main {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.seg-line {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.seg-name {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 11px;
  color: var(--color-text-secondary);
}

.seg-range {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--color-text-secondary);
}

.seg-dur {
  flex-shrink: 0;
  margin-left: auto;
  font-family: var(--font-mono);
  font-size: 11px;
  color: var(--color-text-secondary);
}

.seg-src {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-size: 10px;
  color: var(--color-text-muted);
}

.seg-speed-tag {
  flex-shrink: 0;
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--color-accent);
}

.drop-line {
  position: fixed;
  z-index: 50;
  height: 2px;
  border-radius: 1px;
  background: var(--color-accent);
  pointer-events: none;
}

.drag-ghost {
  position: fixed;
  z-index: 50;
  display: flex;
  align-items: center;
  gap: 8px;
  width: 232px;
  padding: 6px 10px;
  border: 1px solid var(--color-accent);
  border-radius: var(--radius-ctrl);
  opacity: 0.9;
  pointer-events: none;
}

.seg-progress {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
  background: var(--accent-line-soft);
  pointer-events: none;
}

.tab-count {
  color: var(--color-text-muted);
  font-family: var(--font-mono);
  font-size: 10px;
}

.seg-card:hover:not(:disabled) {
  background: var(--color-fill-5);
}

.seg-card.is-selected {
  border-color: var(--color-accent);
}

/* 素材行：不可拖拽（指针可点跳转）；播放源指示 = accent 边框（段卡选中同款观感，
 * 段卡的播放指示仅由进度底承载，与选中态解耦） */
.source-row.is-playing {
  border-color: var(--color-accent);
}

.seg-card.is-dragging {
  opacity: 0.55;
}

/* 素材行：该源段已全删 → 原生 disabled；整行降透明 + 默认光标，
 * 与 BaseButton 禁用态同语义（hover 反馈由上方 :not(:disabled) 抑制）。 */
.source-row:disabled {
  opacity: 0.5;
  cursor: default;
}

.seg-index {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 18px; /* 长数字自适应：min-width + 横向 padding 撑开，不定宽不截断 */
  height: 16px;
  padding: 0 4px;
  border-radius: 4px;
  background: var(--color-fill-4);
  color: var(--color-text-muted);
  font-family: var(--font-mono);
  font-size: 9px;
  transition:
    background-color var(--duration-fast) var(--ease-out),
    color var(--duration-fast) var(--ease-out);
}

/* 序号即拖拽把手：卡身 hover 时序号淡出、拖拽把手浮现（可拖暗示）；
 * 按下抓取。两态绝对叠放交叉淡入，盒型恒定不跳动 */
.seg-handle {
  position: relative;
  align-self: center;
  cursor: grab;
}

.seg-handle-grip {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  opacity: 0;
  transition: opacity var(--duration-fast) var(--ease-out);
}

.seg-handle-num {
  transition: opacity var(--duration-fast) var(--ease-out);
}

.seg-card:hover .seg-handle-num,
.seg-card.is-dragging .seg-handle-num {
  opacity: 0;
}

.seg-card:hover .seg-handle-grip,
.seg-card.is-dragging .seg-handle-grip {
  opacity: 1;
}

.seg-handle:active {
  cursor: grabbing;
}

.clip-scroll::-webkit-scrollbar {
  width: 8px;
}
.clip-scroll::-webkit-scrollbar-track {
  background: transparent;
}
.clip-scroll::-webkit-scrollbar-thumb {
  background: var(--color-fill-8);
  border-radius: 4px;
  border: 2px solid transparent;
  background-clip: content-box;
}
</style>
