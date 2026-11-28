<template>
  <div class="flex-col-view">
    <!-- ── 移除背景：预览区（高度屏高比例，直接渲染无布局动画）── -->
    <div v-if="tool === 'removeBg' && previewUrl" p="x-3 b-3" shrink="0">
      <div
        class="checkerboard border border-divider radius-panel border-solid"
        relative
        shrink="0"
        overflow="hidden"
        :style="previewStyle"
      >
        <img
          v-if="originalPreview"
          :src="originalPreview"
          class="img-fade h-full w-full inset-0 absolute object-contain"
          :class="[{ 'img-loaded': imgLoaded }, { 'img-fade-out': result }]"
          :alt="t('image.original')"
          @load="imgLoaded = true"
        />
        <Transition name="result-fade">
          <img
            v-if="result"
            :src="result.previewDataUrl"
            class="h-full w-full inset-0 absolute object-contain"
            :alt="t('image.result')"
          />
        </Transition>
      </div>
    </div>

    <!-- ── 拼接：实时预览 = 列表合二为一（高度屏高比例，直接渲染）── -->
    <div v-if="tool === 'stitch' && imageFiles.length" p="x-3 b-3" shrink="0">
      <div relative shrink="0">
        <!-- z-0 收纳缩略图内联 z-index（首张 = 图片总数）：防拼接 11 张以上首张盖过悬浮操作条 z-10 -->
        <div
          class="hide-scrollbar border border-divider radius-panel border-solid fill-ctrl relative z-0"
          shrink="0"
          :style="[previewStyle, overflowStyle]"
          @click="selectedFile = -1"
        >
          <div
            class="h-full"
            :class="stitchDirection === 'vertical' ? 'flex flex-col' : 'flex flex-row items-center'"
          >
            <div
              v-for="(file, i) in imageFiles"
              :key="file"
              shrink="0"
              class="cursor-pointer relative"
              :class="[
                stitchDirection === 'vertical' ? 'w-1/2 self-center' : 'h-full',
                selectedFile === i ? 'stitch-selected' : '',
              ]"
              :style="itemStyle(i)"
              @click.stop="selectedFile = selectedFile === i ? -1 : i"
            >
              <img
                v-if="thumbCache.get(file)"
                :src="thumbCache.get(file)"
                class="block"
                :class="
                  stitchDirection === 'vertical' ? 'w-full h-auto' : 'h-full w-auto max-w-none'
                "
                draggable="false"
                alt=""
              />
              <div v-else class="flex-center h-12 w-full">
                <i class="i-ri-loader-4-line text-sm text-muted animate-spin"></i>
              </div>
              <span class="text-xs text-white px-0.5 bg-black/40 bottom-0 right-0 absolute z-1">{{
                i + 1
              }}</span>
            </div>
          </div>
        </div>
        <!-- 选中图悬浮操作条：预览区底部中心（挂 wrapper 不随内容滚动；ui-popup 浮层过渡非布局动画） -->
        <Transition name="ui-popup">
          <div
            v-if="selectedFile >= 0"
            class="p-1 acrylic-bar radius-panel flex gap-1 bottom-2 left-1/2 absolute z-10 -translate-x-1/2"
            @click.stop
          >
            <BaseButton
              :icon="stitchDirection === 'vertical' ? 'i-ri-arrow-up-line' : 'i-ri-arrow-left-line'"
              :title="stitchDirection === 'vertical' ? t('image.moveUp') : t('image.moveLeft')"
              @click.stop="moveUp"
            />
            <BaseButton
              :icon="
                stitchDirection === 'vertical' ? 'i-ri-arrow-down-line' : 'i-ri-arrow-right-line'
              "
              :title="stitchDirection === 'vertical' ? t('image.moveDown') : t('image.moveRight')"
              @click.stop="moveDown"
            />
            <BaseButton
              icon="i-ri-close-line"
              :title="t('image.remove')"
              @click.stop="removeSelected"
            />
          </div>
        </Transition>
      </div>
    </div>

    <BaseSettingsList :items="items" @execute="onExecute">
      <!-- 任务行 = 处理态任务行（「任务」分组，常驻表单第一组）：左侧与选项行同构（无图标，
           标题对齐），右侧不定进度条（图片链路无分母）；空闲标题 = 任务名，未就绪时主按钮禁用；
           完成闪 600ms 后换结果操作按钮（复制 / 保存） -->
      <template #title-operations>
        <BaseMeta>
          <span shrink="0">{{ taskTitle }}</span>
          <span v-if="taskSuffix" text="muted" truncate>{{ taskSuffix }}</span>
        </BaseMeta>
      </template>
      <template #trailing-operations>
        <div v-if="processing || doneFlash" class="w-40" shrink="0">
          <BaseProgress :value="taskProgress" />
        </div>
        <div v-else flex gap="2">
          <BaseButton
            v-if="tool === 'removeBg' && !result"
            variant="primary"
            :disabled="!hasImage"
            @click.stop="removeBg"
            >{{ t('common.start') }}</BaseButton
          >
          <template v-else>
            <BaseButton :disabled="!canCopySave" @click.stop="copyToClipboard">{{
              t('image.copy')
            }}</BaseButton>
            <BaseButton variant="primary" :disabled="!canCopySave" @click.stop="saveToFile">{{
              t('image.save')
            }}</BaseButton>
          </template>
        </div>
      </template>

      <!-- 移除背景：source 行 -->
      <template v-if="tool === 'removeBg'" #trailing-source>
        <BaseButton :disabled="processing" @click.stop="pickInput">{{
          t('image.select')
        }}</BaseButton>
      </template>

      <!-- 拼接：source 行 -->
      <template v-else #trailing-source>
        <div flex gap="2">
          <BaseButton :disabled="processing" @click.stop="pickStitchFiles">{{
            t('image.add')
          }}</BaseButton>
        </div>
      </template>

      <!-- 间距：数字输入 -->
      <template v-if="tool === 'stitch'" #trailing-gap>
        <BaseInput
          :model-value="String(stitchGap)"
          type="number"
          class="bare-number-input w-16"
          @update:model-value="onGapInput"
        />
      </template>

      <template #trailing-outputDir>
        <div flex gap="2">
          <BaseButton v-if="config.outputDir" @click.stop="resetOutputDir">{{
            t('image.sameDir')
          }}</BaseButton>
          <BaseButton @click.stop="pickOutputDir">{{ t('image.select') }}</BaseButton>
        </div>
      </template>
    </BaseSettingsList>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, onActivated, onMounted, onUnmounted, ref, watch } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import { currentMonitor } from '@tauri-apps/api/window'
import { CMD } from '@/commands'
import { useAppStore, withSuppressBlur } from '@/stores/app'
import { useScreenSummary } from '@/composables/useScreenSummary'
import { isTauri } from '@/utils/tauri'
import { joinMeta } from '@/utils/format'
import BaseSettingsList from '@/components/ui/BaseSettingsList.vue'
import BaseProgress from '@/components/ui/BaseProgress.vue'
import BaseMeta from '@/components/ui/BaseMeta.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import { t } from '@/runtime/i18n'
import type { SettingItem } from '@/types/settings'
import { config } from './config'
import { pendingInputPaths } from './index'
import {
  IMAGE_EXTENSIONS,
  RESIZE_PRESETS,
  bytesFromDataUrl,
  displayPath,
  fileNameFromPath,
  formatBytes,
  imageSizeOf,
  buildOutputPath,
  type ImageResult,
  type Resize,
  type StitchDirection,
  type Tool,
} from './logic'

const appStore = useAppStore()

/** 处理任务（单一在飞）：任务行标题/进度随它切换；null = 空闲 */
type TaskKind = 'removeBg' | 'stitch'
const task = ref<TaskKind | null>(null)
const processing = computed(() => task.value !== null)
/// 任务代次：reset（退出扩展）作废在飞任务——旧请求收尾不得清掉新任务的任务态
let taskSeq = 0

function beginTask(kind: TaskKind): number {
  const id = ++taskSeq
  task.value = kind
  return id
}

/** 仅本代次任务可归还任务态（作废代次 / 新任务接管时静默） */
function endTask(id: number) {
  if (id === taskSeq) task.value = null
}

/** 完成态闪现：任务行满进度 + 完成文案停留 600ms 再换结果操作按钮（统一处理态收尾） */
const doneFlash = ref(false)
let doneTimer: ReturnType<typeof setTimeout> | undefined

function clearDoneFlash() {
  if (doneTimer) {
    clearTimeout(doneTimer)
    doneTimer = undefined
  }
  doneFlash.value = false
}

function flashDone() {
  clearDoneFlash()
  doneFlash.value = true
  doneTimer = setTimeout(() => {
    doneTimer = undefined
    doneFlash.value = false
  }, 600)
}

const result = ref<ImageResult | null>(null)

/** 云端移除背景阶段（本地 Vision 无阶段，沿用「正在抠图…」）。 */
type BgStage = 'preparing' | 'uploading' | 'downloading'
const BG_STAGE_KEYS: Record<BgStage, string> = {
  preparing: 'image.preparing',
  uploading: 'image.uploading',
  downloading: 'image.downloading',
}
const bgStage = ref<BgStage | null>(null)
/** 请求令牌：换图 / 退出扩展 / 移除当前张后，旧请求结果不回灌。 */
let removeBgToken = 0

/** 当前工具：初始读持久化默认，用户主动切换时写回 config（投递直达只改本地不落盘）。 */
const tool = ref<Tool>(config.defaultTool)

// ── 处理态任务行（docs/design.md「处理态」）──
// 图片两个工具都没有原生分母（Vision 同步推理 / 拼接 CoreGraphics / Bria 三段阶段），
// 一律不定进度条 + 阶段文案——不伪造百分比。
const taskTitle = computed(() => {
  if (doneFlash.value) return t('image.taskDone')
  if (task.value === 'stitch') return t('image.taskStitch')
  if (task.value === 'removeBg') return t('image.taskRemoveBg')
  if (result.value) return t('image.taskResult')
  return tool.value === 'stitch' ? t('image.taskStitchIdle') : t('image.taskRemoveBgIdle')
})

const taskProgress = computed<number | null | undefined>(() => {
  if (doneFlash.value) return 100
  if (!task.value) return undefined
  return null
})

/** muted 后缀：处理阶段（Bria 三段 / 本地抠图 / 拼接）——进度条本身无分母 */
const taskSuffix = computed(() => {
  if (doneFlash.value || !task.value) return ''
  if (task.value === 'stitch') return t('image.stitching')
  return bgStage.value ? t(BG_STAGE_KEYS[bgStage.value]) : t('image.segmentingForeground')
})

// ── 移除背景 ──
const inputPath = ref('')

const originalPreview = ref('')

// ── 拼接 ──
/** 共享图片集合：两工具单一输入源——removeBg 处理其中「当前张」，拼接消费全列表。 */
const imageFiles = ref<string[]>([])

/// 最近使用行副标题：当前工作区的输入文件（去背景单图 / 拼接多图）。
const summaryProvider = () => {
  if (tool.value === 'removeBg') {
    return inputPath.value ? fileNameFromPath(inputPath.value) : ''
  }
  const names = imageFiles.value.map(fileNameFromPath)
  if (!names.length) return ''
  return names.slice(0, 2).join(' / ') + (names.length > 2 ? ` +${names.length - 2}` : '')
}
useScreenSummary(summaryProvider)
/** 当前工具可操作输入：removeBg 需当前张；拼接需两张起 */
const hasImage = computed(() =>
  tool.value === 'removeBg' ? !!inputPath.value : imageFiles.value.length >= 2,
)
/** 复制/保存可用：已有结果，或拼接已凑够两张（点击时惰性生成） */
const canCopySave = computed(() => !!result.value || hasImage.value)
const stitchDirection = ref<StitchDirection>('vertical')
const stitchGap = ref(0)
const stitchResize = ref<number>(RESIZE_PRESETS[0])
const selectedFile = ref(-1)
/// 拼接缩略图 LRU 缓存：base64 data URL 单张可达数十 KB，无上限时拼接大量图片致内存膨胀
const THUMB_CACHE_MAX = 20
const thumbCache = ref<Map<string, string>>(new Map())
/// 各图字节数（从缩略图 data URL 推算）：数字 Map 不随 LRU 驱逐，总大小汇总不因缓存上限失真
const stitchSizes = ref<Map<string, number>>(new Map())

// ── 屏幕高度：预览区按屏高比例（统一 30%）──
// 进入扩展（onActivated）+ 窗口获焦时刷新：窗口每次 show 定位光标屏，
// 扩展保持激活下跨屏唤起不触发 deactivate/activate 周期，须靠获焦事件换新屏基数
const screenHeight = ref(800)

async function refreshScreenHeight() {
  if (!isTauri) return
  try {
    const m = await currentMonitor()
    if (m) screenHeight.value = m.size.height / m.scaleFactor
  } catch {
    /* ignore */
  }
}

// 获焦回调仅在本扩展激活时刷新（KeepAlive deactivated 期间监听器常驻，跳过无关唤起）
function refreshScreenHeightIfActive() {
  if (appStore.activeExtId === 'image') void refreshScreenHeight()
}

// 预览高度统一单一比例：模式/方向切换预览区零高度跳变（布局动画已移除，等高是防跳手段）
const previewStyle = computed(() => ({ height: `${Math.round(screenHeight.value * 0.3)}px` }))

// 横向仅横向滚动，纵向仅纵向滚动
const overflowStyle = computed(() =>
  stitchDirection.value === 'vertical'
    ? ({ overflowX: 'hidden', overflowY: 'auto' } as const)
    : ({ overflowX: 'auto', overflowY: 'hidden' } as const),
)

const previewUrl = computed(() => (originalPreview.value || result.value?.previewDataUrl) ?? '')

/** 原图就绪淡入：src 变化重置、@load（解码完成）置位——预览框先出后图片平滑淡入，
 * 消除「框突现、图后跳」两步感（元素插入即带终态 class 不会触发 transition，须经状态翻转驱动）。 */
const imgLoaded = ref(false)
watch(originalPreview, () => {
  imgLoaded.value = false
})

/**
 * 每张图的间距/重叠样式 + z-index。
 * gap > 0：正值 margin（间距）；gap < 0：负值 margin（重叠）。
 * 重叠模式（如电影台词拼接）：序号小的在上层，首张图完整显示，
 * 后续图上半部分被前一张覆盖，仅露出底部台词。Rust 端逆序绘制对齐。
 */
function itemStyle(index: number): Record<string, string> {
  const g = stitchGap.value
  const isVertical = stitchDirection.value === 'vertical'
  const last = index === imageFiles.value.length - 1
  const style: Record<string, string> = {
    zIndex: String(imageFiles.value.length - index),
  }
  if (g === 0 || last) return style
  const key = isVertical ? 'marginBottom' : 'marginRight'
  style[key] = `${g}px`
  return style
}

// ── 重置 ──

function reset() {
  removeBgToken++
  taskSeq++
  clearDoneFlash()
  task.value = null
  bgStage.value = null
  result.value = null
  originalPreview.value = ''
  inputPath.value = ''
  inputMeta.value = ''
  selectedFile.value = -1
  imageFiles.value = []
  thumbCache.value.clear()
  stitchSizes.value.clear()
}

// 工具切换：清操作结果（结果属于特定工具），共享集合与 removeBg 当前张保留
watch(tool, () => {
  removeBgToken++
  clearDoneFlash()
  bgStage.value = null
  result.value = null
  if (tool.value === 'removeBg') {
    // 当前张解析：仍在集合则保持；否则取拼接选中项、首张兜底（selectedFile 清除前取值）
    const files = imageFiles.value
    const target =
      inputPath.value && files.includes(inputPath.value)
        ? inputPath.value
        : files[selectedFile.value >= 0 ? selectedFile.value : 0]
    selectedFile.value = -1
    if (target && target !== inputPath.value) {
      void setInput(target)
    } else if (!target) {
      inputPath.value = ''
      originalPreview.value = ''
      inputMeta.value = ''
    }
  }
})

// 新会话（搜索 / 工具列表进入）清空现场（工具选择保留，同 video 模式语义）；
// 最近使用恢复 / 子视图往返保留现场（entryIntent 只在进入渲染周期内有效）。
// 跨扩展投递（pendingInputPaths）同步置位 holdInput：本次激活是投递，不自动清空。
let holdInput = false
onActivated(() => {
  refreshScreenHeight()
  // 仅 fresh（搜索 / 工具列表进入）清空现场；最近使用恢复 / 子视图往返 / 重载首挂载
  // （entryIntent 非 fresh）一律保留（重挂载时本就没有组件现场，reset 等价于空操作）。
  if (appStore.entryIntent !== 'fresh') return
  if (holdInput) {
    holdInput = false
    return
  }
  reset()
})
onMounted(() => window.addEventListener('window-focused', refreshScreenHeightIfActive))
onUnmounted(() => {
  clearDoneFlash()
  window.removeEventListener('window-focused', refreshScreenHeightIfActive)
})

// 跨扩展进入的投递消费见下方 setInput 之后的 watch（依赖 inputMeta / previewToken 等声明，
// immediate 回调会在注册点同步执行，须置于全部依赖声明之后）。

// ── 缩略图加载 ──

watch(
  imageFiles,
  async (files) => {
    for (const file of files) {
      if (thumbCache.value.has(file)) continue
      try {
        const url = await invoke<string>(CMD.imageReadPreview, { inputPath: file })
        if (thumbCache.value.size >= THUMB_CACHE_MAX) {
          const first = thumbCache.value.keys().next().value
          if (first) thumbCache.value.delete(first)
        }
        thumbCache.value.set(file, url)
        const bytes = bytesFromDataUrl(url)
        if (bytes !== null) stitchSizes.value.set(file, bytes)
      } catch {
        /* ignore */
      }
    }
  },
  { immediate: true, deep: true },
)

// ── 设置列表 ──

const resizeTitle = computed(() =>
  stitchDirection.value === 'vertical' ? t('image.width') : t('image.height'),
)

const resizeOptions = computed(() => RESIZE_PRESETS.map((v) => ({ label: String(v), value: v })))

const removeBgSourceSubtitle = computed(() => {
  if (!inputPath.value) return t('image.formatsHint')
  if (result.value) {
    return joinMeta([
      `${result.value.width}×${result.value.height}`,
      formatBytes(result.value.sizeBytes),
      'PNG',
    ])
  }
  return inputMeta.value || displayPath(inputPath.value)
})

/** 拼接总大小副标题：按当前列表已推算项累计（随缩略图加载渐进），全未推算返回 undefined。 */
const stitchTotalSubtitle = computed(() => {
  let total = 0
  let known = false
  for (const file of imageFiles.value) {
    const bytes = stitchSizes.value.get(file)
    if (bytes === undefined) continue
    total += bytes
    known = true
  }
  return known ? t('image.totalSize', { size: formatBytes(total) }) : undefined
})

const items = computed<SettingItem[]>(() => {
  const list: SettingItem[] = []

  // 任务行常驻表单第一组：主操作始终首项，未就绪时按钮禁用（无图 / 拼接不足两张）
  list.push({
    id: 'operations',
    title: taskTitle.value,
    type: 'custom',
    group: t('common.group.task'),
  })

  // 模式选择：任务行之后（通用组——两工具共享的全局设置，区别于模式特有参数）
  list.push({
    id: 'tool',
    title: t('image.mode'),
    type: 'select',
    value: tool.value,
    options: [
      { label: t('image.removeBg'), value: 'removeBg' },
      { label: t('image.stitch'), value: 'stitch' },
    ],
    update: (v) => {
      tool.value = v as Tool
      config.defaultTool = v as Tool
    },
    group: t('image.group.common'),
  })

  if (tool.value === 'removeBg') {
    list.push({
      id: 'source',
      title: inputPath.value ? fileNameFromPath(inputPath.value) : t('image.inputImage'),
      subtitle: removeBgSourceSubtitle.value,
      type: 'custom',
      group: t('image.group.file'),
    })
  } else {
    list.push({
      id: 'source',
      title:
        imageFiles.value.length === 0
          ? t('image.inputImage')
          : imageFiles.value.length === 1
            ? fileNameFromPath(imageFiles.value[0])
            : t('image.imageCount', { count: imageFiles.value.length }),
      subtitle:
        imageFiles.value.length === 0 ? t('image.formatsHintMulti') : stitchTotalSubtitle.value,
      type: 'custom',
      group: t('image.group.file'),
    })
  }

  if (tool.value === 'stitch') {
    list.push(
      {
        id: 'direction',
        title: t('image.direction'),
        type: 'select',
        value: stitchDirection.value,
        options: [
          { label: t('image.direction.vertical'), value: 'vertical' },
          { label: t('image.direction.horizontal'), value: 'horizontal' },
        ],
        update: (v) => {
          stitchDirection.value = v as StitchDirection
        },
        group: t('image.group.params'),
      },
      {
        id: 'resize',
        title: resizeTitle.value,
        type: 'select',
        value: stitchResize.value,
        options: resizeOptions.value,
        update: (v) => {
          stitchResize.value = v as number
        },
        group: t('image.group.params'),
      },
      {
        id: 'gap',
        title: t('image.gap'),
        type: 'custom',
        group: t('image.group.params'),
      },
    )
  }

  list.push({
    id: 'outputDir',
    title: t('image.outputDir'),
    subtitle: config.outputDir ? displayPath(config.outputDir) : t('image.sameAsSource'),
    type: 'custom',
    group: t('image.group.output'),
  })

  return list
})

function onExecute(item: SettingItem) {
  if (item.id === 'operations') {
    // 回车 = 主按钮动作：处理中/完成闪现期不响应；未就绪（无图/不足两张）不响应
    if (processing.value || doneFlash.value) return
    if (tool.value === 'removeBg' && !result.value) {
      if (hasImage.value) void removeBg()
      return
    }
    if (canCopySave.value) void saveToFile()
    return
  }
  if (item.id === 'outputDir') {
    void pickOutputDir()
    return
  }
  if (item.id === 'source') {
    if (processing.value) return
    if (tool.value === 'removeBg') void pickInput()
    else void pickStitchFiles()
  }
}

function onGapInput(val: string) {
  const n = parseInt(val, 10)
  stitchGap.value = Number.isFinite(n) ? n : 0
}

// ── 文件排序 ──

function sortByFileName(files: string[]): string[] {
  return [...files].sort((a, b) => fileNameFromPath(a).localeCompare(fileNameFromPath(b)))
}

// ── 移除背景 ──

/** 输入图元数据（`宽×高 · 大小`）：从预览 data URL 前端推算，零 probe 命令。 */
const inputMeta = ref('')

/// 预览请求令牌：快速换图时旧请求后到（大图解码慢）直接丢弃，防旧图元数据错配覆盖到新文件
let previewToken = 0

async function loadPreview(path: string) {
  inputMeta.value = ''
  const token = ++previewToken
  try {
    const url = await invoke<string>(CMD.imageReadPreview, { inputPath: path })
    if (token !== previewToken) return
    originalPreview.value = url
    const bytes = bytesFromDataUrl(url)
    const dim = await imageSizeOf(url)
    if (token !== previewToken) return
    inputMeta.value = joinMeta([dim, bytes !== null ? formatBytes(bytes) : ''])
  } catch {
    if (token !== previewToken) return
    originalPreview.value = ''
    inputMeta.value = ''
  }
}

async function pickInput() {
  await withSuppressBlur(async () => {
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: false,
      allowedExtensions: [...IMAGE_EXTENSIONS],
    })
    if (paths[0]) {
      addImage(paths[0])
      await setInput(paths[0])
    }
  })
}

/** 图片进共享集合（去重，追加末尾）：removeBg 单选 / 跨扩展投递与拼接添加同源。 */
function addImage(path: string) {
  if (!imageFiles.value.includes(path)) imageFiles.value.push(path)
}

async function setInput(path: string) {
  removeBgToken++
  bgStage.value = null
  inputPath.value = path
  result.value = null
  await loadPreview(path)
}

// 跨扩展进入：finder-ext 等经同页 CustomEvent 投递的待处理图片路径，写入即加载。
// 投递与 setActiveExtension 同步发生：缓存态（KeepAlive 存活）watch 在同一 flush 内
// 先于渲染执行、inputPath 同步置位——跳转首帧 source 即带图（任务行常驻第一组，形状不随投递变）；
// LRU 驱逐重挂载场景经 immediate 在 mount 时消费（watch 注册晚于投递写入，immediate 补齐）。
// 单张投递按抠图意图直达 removeBg（只改本地不落盘默认）；多张 = 拼接意图，自动切拼接，
// 选区序即拼接序（预览区序号可调），投递集合整体替换共享集合（不依赖「投递时本视图必已
// deactivate 清空」的隐含前提）。不设 video 同款 busy 守卫：拼接无队列索引基准，处理中
// 投递的真正风险是旧 result 无令牌回灌（removeBg 既有竞态，与投递无关），守卫只会静默
// 丢弃用户显式动作。
// 位置约束：immediate 回调在注册点同步执行，须置于全部依赖（inputMeta / previewToken /
// addImage / setInput）声明之后。
watch(
  pendingInputPaths,
  (paths) => {
    if (!paths.length) return
    pendingInputPaths.value = []
    holdInput = true
    // 投递未触发激活（本视图已激活）时本帧内即清零，避免残留标记吞掉下一次 fresh 重置
    void nextTick(() => {
      holdInput = false
    })
    if (paths.length === 1) {
      tool.value = 'removeBg'
      addImage(paths[0])
      void setInput(paths[0])
      return
    }
    tool.value = 'stitch'
    result.value = null
    imageFiles.value = []
    selectedFile.value = -1
    for (const p of paths) addImage(p)
  },
  { immediate: true },
)

async function removeBg() {
  if (!inputPath.value || processing.value) return
  const engine = config.removeBgEngine
  const token = config.briaToken.trim()
  if (engine === 'bria' && !token) {
    appStore.showStatus(t('image.briaTokenRequired'), { duration: 4000, kind: 'error' })
    appStore.openSubview('config')
    return
  }
  const req = ++removeBgToken
  const progress = new Channel<string>()
  progress.onmessage = (stage) => {
    if (req !== removeBgToken) return
    if (stage === 'preparing' || stage === 'uploading' || stage === 'downloading') {
      bgStage.value = stage
    }
  }
  const taskId = beginTask('removeBg')
  bgStage.value = null
  result.value = null
  try {
    const r = await invoke<ImageResult>(CMD.imageRemoveBg, {
      inputPath: inputPath.value,
      engine,
      token: engine === 'bria' ? token : '',
      maxEdge: config.briaMaxEdge,
      onProgress: progress,
    })
    // 请求期间换图 / 退出扩展 / 移除当前张：旧结果不回灌
    if (req !== removeBgToken) return
    result.value = r
    flashDone()
  } catch (e) {
    if (req !== removeBgToken) return
    appStore.showStatus(`${t('image.processFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
  } finally {
    endTask(taskId)
    bgStage.value = null
  }
}

// ── 拼接 ──

async function pickStitchFiles() {
  await withSuppressBlur(async () => {
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: true,
      allowedExtensions: [...IMAGE_EXTENSIONS],
    })
    if (paths.length) {
      result.value = null
      const seen = new Set(imageFiles.value)
      const fresh = paths.filter((p) => !seen.has(p))
      if (imageFiles.value.length === 0) {
        // 首次添加：按文件名升序
        imageFiles.value = sortByFileName(fresh)
      } else {
        // 后续添加：追加到末尾
        imageFiles.value = [...imageFiles.value, ...fresh]
      }
    }
  })
}

function moveUp() {
  const i = selectedFile.value
  if (i <= 0) return
  const list = imageFiles.value
  ;[list[i - 1], list[i]] = [list[i], list[i - 1]]
  selectedFile.value = i - 1
}

function moveDown() {
  const i = selectedFile.value
  const list = imageFiles.value
  if (i >= list.length - 1) return
  ;[list[i + 1], list[i]] = [list[i], list[i + 1]]
  selectedFile.value = i + 1
}

function removeSelected() {
  const i = selectedFile.value
  if (i < 0) return
  const removed = imageFiles.value[i]
  imageFiles.value.splice(i, 1)
  selectedFile.value = -1
  if (removed === inputPath.value) {
    // removeBg 当前张被移除：清其侧状态（切回时经 watch(tool) 兜底取集合剩余首张）
    removeBgToken++
    bgStage.value = null
    inputPath.value = ''
    originalPreview.value = ''
    inputMeta.value = ''
    result.value = null
  }
}

/** 生成拼接结果（复制/保存时惰性调用，文件或参数变更后自动重新生成）。 */
async function ensureStitched(): Promise<ImageResult | null> {
  // processing 守卫：回车路径可绕过按钮 disabled，重复触发会打到 Rust BUSY 锁
  if (processing.value) return null
  if (imageFiles.value.length < 2) return null
  // 已有结果且指纹未变：复用
  const fp = stitchFingerprint()
  if (result.value && resultFingerprint === fp) return result.value
  const taskId = beginTask('stitch')
  try {
    const resize: Resize =
      stitchDirection.value === 'vertical'
        ? { mode: 'width', value: stitchResize.value }
        : { mode: 'height', value: stitchResize.value }
    const r = await invoke<ImageResult>(CMD.imageStitch, {
      inputPaths: imageFiles.value,
      direction: stitchDirection.value,
      gap: stitchGap.value,
      resize,
    })
    result.value = r
    resultFingerprint = fp
    flashDone()
    return r
  } catch (e) {
    appStore.showStatus(`${t('image.stitchFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
    return null
  } finally {
    endTask(taskId)
  }
}

/** 拼接参数指纹（变更时触发重新生成）。 */
function stitchFingerprint(): string {
  return [
    imageFiles.value.join('\0'),
    stitchDirection.value,
    stitchGap.value,
    stitchResize.value,
  ].join('|')
}

let resultFingerprint = ''

// ── 输出目录 ──

async function pickOutputDir() {
  const selected = await withSuppressBlur(() => invoke<string>(CMD.pickDirectory))
  if (selected) config.outputDir = selected
}

function resetOutputDir() {
  config.outputDir = ''
}

// ── 结果操作 ──

async function copyToClipboard() {
  const r = tool.value === 'stitch' ? await ensureStitched() : result.value
  if (!r) return
  try {
    await invoke(CMD.imageCopyToClipboard, { tempPath: r.tempPath })
    appStore.showStatus(t('image.copiedToClipboard'))
  } catch (e) {
    appStore.showStatus(`${t('image.copyFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
  }
}

async function saveToFile() {
  const r = tool.value === 'stitch' ? await ensureStitched() : result.value
  if (!r) return
  const sourcePath = tool.value === 'removeBg' ? inputPath.value : imageFiles.value[0]
  if (!sourcePath) return
  const suffix = tool.value === 'removeBg' ? 'nobg' : 'stitch'
  const outputPath = buildOutputPath(sourcePath, config.outputDir || undefined, suffix)
  try {
    await invoke(CMD.imageSaveResult, { tempPath: r.tempPath, outputPath })
    appStore.showStatus(t('image.saved'))
  } catch (e) {
    appStore.showStatus(`${t('image.saveFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
  }
}
</script>

<style scoped>
/* 棋盘格背景：仅移除背景预览，直观展示透明区域 */
.checkerboard {
  background-image:
    linear-gradient(45deg, var(--color-fill-4) 25%, transparent 25%),
    linear-gradient(-45deg, var(--color-fill-4) 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, var(--color-fill-4) 75%),
    linear-gradient(-45deg, transparent 75%, var(--color-fill-4) 75%);
  background-size: 16px 16px;
  background-position:
    0 0,
    0 8px,
    8px -8px,
    -8px 0;
}

/* 选中态：outline 不占布局空间，不被图片遮挡 */
.stitch-selected {
  outline: 2px solid var(--color-accent);
  outline-offset: -2px;
}

/* 原图/结果图交叉淡入：两侧必须同值成对（600ms 为定制交叉时长，无基元档）。
 * 原图起步 opacity 0，@load 解码完成经 img-loaded 翻转淡入（首次/换图不突现）；
 * img-fade-out 为结果淡出语义，须胜过 img-loaded（!important）。 */
.result-fade-enter-active,
.img-fade {
  transition: opacity 600ms ease-in-out;
}
.result-fade-enter-from {
  opacity: 0;
}
.img-fade {
  opacity: 0;
}
.img-loaded {
  opacity: 1;
}
.img-fade-out {
  opacity: 0 !important;
}
</style>
