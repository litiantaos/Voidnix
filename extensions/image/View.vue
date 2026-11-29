<template>
  <div class="flex-col-view">
    <!-- ── 移除背景：当前张预览（棋盘格直观展示透明区域；结果优先，切换交叉淡入不闪空）── -->
    <div v-if="tool === 'removeBg' && currentPath" p="x-3 b-3" shrink="0">
      <div
        class="checkerboard border border-divider radius-panel border-solid"
        relative
        shrink="0"
        overflow="hidden"
        :style="previewStyle"
      >
        <Transition name="preview-fade">
          <img
            v-if="displaySrc"
            :key="displaySrc"
            :src="displaySrc"
            class="preview-layer"
            :alt="currentResult ? t('image.result') : t('image.original')"
          />
        </Transition>
        <div v-if="!displaySrc" class="flex-center inset-0 absolute">
          <span v-if="previewFailed" text="xs muted">{{ t('image.previewFailed') }}</span>
          <i v-else class="i-ri-loader-4-line text-sm text-muted animate-spin"></i>
        </div>
      </div>
    </div>

    <!-- ── 拼接：实时预览 = 列表合二为一（媒体画布只读；排序 / 移除入口归已选面板）── -->
    <div v-if="tool === 'stitch' && images.length" p="x-3 b-3" shrink="0">
      <div
        class="hide-scrollbar border border-divider radius-panel border-solid fill-ctrl relative z-0"
        shrink="0"
        :style="[previewStyle, overflowStyle]"
      >
        <div
          class="h-full"
          :class="stitchDirection === 'vertical' ? 'flex flex-col' : 'flex flex-row items-center'"
        >
          <div
            v-for="(file, i) in images"
            :key="file"
            shrink="0"
            class="cursor-pointer relative"
            :class="[
              stitchDirection === 'vertical' ? 'w-1/2 self-center' : 'h-full',
              file === currentPath ? 'stitch-selected' : '',
            ]"
            :style="itemStyle(i)"
            @click="setCurrent(file)"
          >
            <img
              v-if="thumbCache.get(file)"
              :src="thumbCache.get(file)"
              class="block"
              :class="stitchDirection === 'vertical' ? 'w-full h-auto' : 'h-full w-auto max-w-none'"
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
    </div>

    <!-- 已选图片面板（清单为主信息；主操作与进度归文件行尾）：
         空闲 = 标题 + 数量 + 行清单 + 清空 / 添加；处理中 = 任务名 + 批量计数 / 阶段后缀，行操作锁定 -->
    <section v-if="images.length > 0" m="x-3" mb="3" p="3" class="soft-card">
      <!-- min-h-7：处理中「清空 / 添加」隐藏后头部保持按钮行高，不塌 12px -->
      <div flex items="center" justify="between" gap="3" min-h="7">
        <div flex items="center" gap="2" min-w="0">
          <span text="xs secondary" font="medium" shrink="0">{{ headerTitle }}</span>
          <span v-if="processing && taskSuffix" text="xs muted" truncate>{{ taskSuffix }}</span>
          <span v-else-if="!processing && !doneFlash" text="xs muted" shrink="0">{{
            t('image.fileCount', { n: images.length })
          }}</span>
        </div>
        <div v-if="!listLocked" flex gap="2">
          <BaseButton @click.stop="reset">{{ t('common.clear') }}</BaseButton>
          <BaseButton icon="i-ri-add-line" @click.stop="pickInput">{{
            t('common.add')
          }}</BaseButton>
        </div>
      </div>
      <!-- 行区限高：超过 5 张时只滚清单，头部固定，面板不把表单顶出首屏 -->
      <div ref="fileListRef" mt="2" class="hide-scrollbar max-h-48 overflow-y-auto">
        <div
          v-for="(path, i) in images"
          :key="path"
          flex
          items="center"
          gap="2"
          class="py-1"
          :class="[{ 'border-t border-divider': i > 0 }, processing ? '' : 'cursor-pointer']"
          :title="processing ? undefined : t('image.setCurrent')"
          @click="setCurrent(path)"
        >
          <!-- 当前张：标题 accent 着色（同 proxy 节点选中语义） -->
          <span
            class="flex-1 min-w-0 truncate"
            text="sm"
            font="medium"
            :class="path === currentPath ? 'text-accent' : 'text-primary'"
            >{{ fileNameFromPath(path) }}</span
          >
          <!-- 三个固定宽列：尺寸 / 大小 / 格式，统一左对齐（列起点跨行对齐） -->
          <div class="file-meta tabular-nums" shrink="0">
            <span v-for="key in META_COLUMNS" :key="key" text="xs muted">{{
              metaColumns(path)[key]
            }}</span>
          </div>
          <!-- 移除背景结果状态：批量处理时逐行点亮；未处理留空占位，列宽不跳 -->
          <div v-if="tool === 'removeBg'" class="flex-center w-4" shrink="0">
            <i
              v-if="bgResults.has(path)"
              class="i-ri-check-line text-sm text-success"
              :title="t('image.processed')"
            ></i>
          </div>
          <template v-if="!listLocked">
            <template v-if="tool === 'stitch'">
              <BaseButton
                icon="i-ri-arrow-up-line"
                :disabled="i === 0"
                :title="t('image.moveUp')"
                @click.stop="moveUp(i)"
              />
              <BaseButton
                icon="i-ri-arrow-down-line"
                :disabled="i === images.length - 1"
                :title="t('image.moveDown')"
                @click.stop="moveDown(i)"
              />
            </template>
            <BaseButton
              icon="i-ri-close-line"
              :title="t('image.removeImage')"
              @click.stop="removeAt(i)"
            />
          </template>
          <!-- 锁定期间隐藏行操作，但保留同宽占位，清单列与行高不因此跳动 -->
          <div v-else flex gap="2" shrink="0">
            <div v-if="tool === 'stitch'" class="h-7 w-7" aria-hidden="true" />
            <div v-if="tool === 'stitch'" class="h-7 w-7" aria-hidden="true" />
            <div class="h-7 w-7" aria-hidden="true" />
          </div>
        </div>
      </div>
    </section>

    <BaseSettingsList v-model:selected-index="selectedIndex" :items="items" @execute="onExecute">
      <!-- 图片文件行（标题 = 当前模式）：副标题 = 移除背景引擎 / 拼接不足两张提示；
           行尾未选 = 「选择文件」，移除背景已选 = 开始 / 复制 + 保存，拼接凑够两张 = 复制 + 保存
           （不足两张不渲染操作，追加归面板「添加」），处理中 = 不定进度 -->
      <template #trailing-source>
        <div v-if="processing || doneFlash" class="w-40" shrink="0">
          <BaseProgress :value="taskProgress" />
        </div>
        <div v-else flex gap="2">
          <BaseButton v-if="images.length === 0" @click.stop="pickInput">{{
            t('common.selectFile')
          }}</BaseButton>
          <template v-else-if="tool === 'removeBg'">
            <BaseButton v-if="pendingCount > 0" variant="primary" @click.stop="removeBg">{{
              t('common.start')
            }}</BaseButton>
            <template v-if="hasBgResults">
              <BaseButton :disabled="!currentResult" @click.stop="copyToClipboard">{{
                t('image.copy')
              }}</BaseButton>
              <!-- 全部处理完 = 主操作（保存全部）；仍有待处理时降为默认色，避免双主钮 -->
              <BaseButton
                :variant="pendingCount > 0 ? 'default' : 'primary'"
                :disabled="exporting"
                @click.stop="saveToFile"
                >{{ t('image.save') }}</BaseButton
              >
            </template>
          </template>
          <template v-else-if="canStitch">
            <BaseButton @click.stop="copyToClipboard">{{ t('image.copy') }}</BaseButton>
            <BaseButton variant="primary" :disabled="exporting" @click.stop="saveToFile">{{
              t('image.save')
            }}</BaseButton>
          </template>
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
          <BaseButton v-if="config.outputDir" :disabled="listLocked" @click.stop="resetOutputDir">{{
            t('common.sameFolder')
          }}</BaseButton>
          <BaseButton :disabled="listLocked" @click.stop="pickOutputDir">{{
            t('common.select')
          }}</BaseButton>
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
import { formatDisplayPath, joinMeta } from '@/utils/format'
import BaseSettingsList from '@/components/ui/BaseSettingsList.vue'
import BaseProgress from '@/components/ui/BaseProgress.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import { t } from '@/runtime/i18n'
import type { SettingItem } from '@/types/settings'
import { config } from './config'
import { pendingInputPaths } from './index'
import {
  IMAGE_EXTENSIONS,
  RESIZE_PRESETS,
  buildOutputPath,
  fileNameFromPath,
  formatMetaColumns,
  type ImageMeta,
  type ImageResult,
  type MetaColumns,
  type Resize,
  type StitchDirection,
  type Tool,
} from './logic'

const appStore = useAppStore()

// ── 工具与共享输入集合 ──
// 两工具单一图片源（images，顺序即拼接序）：移除背景消费全列表（批量队列），拼接消费全列表。
const tool = ref<Tool>(config.defaultTool)
const images = ref<string[]>([])
/** 列表选中索引：模式（0）→ 文件行（1）；投递 / 选图后落到文件行（回车即主操作） */
const selectedIndex = ref(0)
/** 已选清单的探测结果（路径 → 元数据；未探测成功不在 Map 中，行内显示 —） */
const metas = ref<Map<string, ImageMeta>>(new Map())
/** 当前张：预览对象（面板行点选切换，accent 着色） */
const currentPath = ref('')

/// 最近使用行副标题：当前工作区的输入文件（去背景当前张 / 拼接多图折叠 +N）。
const summaryProvider = () => {
  if (tool.value === 'removeBg') {
    return currentPath.value ? fileNameFromPath(currentPath.value) : ''
  }
  const names = images.value.map(fileNameFromPath)
  if (!names.length) return ''
  return names.slice(0, 2).join(' / ') + (names.length > 2 ? ` +${names.length - 2}` : '')
}
useScreenSummary(summaryProvider)

// ── 处理态（任务名 / 批量计数 / 阶段归面板标题，进度归文件行尾）──
// 图片两个工具都没有原生分母（Vision 同步推理 / 拼接 CoreGraphics / Bria 三段阶段），
// 一律不定进度条 + 阶段文案——不伪造百分比。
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

/** 移除背景批量队列（逐张串行复用 image_remove_bg；Rust BUSY 单任务） */
const batchTotal = ref(0)
const batchIndex = ref(0)
const batchDone = ref(0)
const batchFailed = ref(0)

/** 完成态闪现：面板标题「处理完成」+ 满进度停留 600ms，再换结果操作按钮（统一处理态收尾） */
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

const runningTitle = computed(() =>
  task.value === 'stitch' ? t('image.taskStitch') : t('image.taskRemoveBg'),
)

/** 面板标题：处理中 = 任务名；完成闪现 = 处理完成；空闲 = 已选图片 */
const headerTitle = computed(() => {
  if (doneFlash.value) return t('image.taskDone')
  return processing.value ? runningTitle.value : t('image.selectedImages')
})

/** 云端移除背景阶段（本地 Vision 无阶段，沿用「正在抠图…」）。 */
type BgStage = 'preparing' | 'uploading' | 'downloading'
const BG_STAGE_KEYS: Record<BgStage, string> = {
  preparing: 'image.preparing',
  uploading: 'image.uploading',
  downloading: 'image.downloading',
}
const bgStage = ref<BgStage | null>(null)

/** muted 后缀：移除背景 = 批量 `i/n` + 当前阶段；拼接 = 拼接中 */
const taskSuffix = computed(() => {
  if (!processing.value) return ''
  if (task.value === 'stitch') return t('image.stitching')
  const parts: string[] = []
  if (batchTotal.value > 1) {
    parts.push(t('image.taskCounter', { i: batchIndex.value + 1, n: batchTotal.value }))
  }
  parts.push(bgStage.value ? t(BG_STAGE_KEYS[bgStage.value]) : t('image.segmentingForeground'))
  return joinMeta(parts)
})

/** 0 = 尚未收到首个进度事件：按不定进度呈现，不假装 0% */
const taskProgress = computed<number | null | undefined>(() => {
  if (doneFlash.value) return 100
  if (!task.value) return undefined
  return null
})

// ── 结果 ──
/** 移除背景结果（路径 → 结果）：批量逐张写入，后端临时文件即结果载体 */
const bgResults = ref<Map<string, ImageResult>>(new Map())
/** 拼接结果（惰性生成，指纹未变时复用） */
const stitchResult = ref<ImageResult | null>(null)
let lastStitchFingerprint = ''

const currentResult = computed(() => bgResults.value.get(currentPath.value))
const hasBgResults = computed(() => bgResults.value.size > 0)
/** 尚未出结果的图数（决定「开始」是否出现：批量只处理缺失项，失败项可重试） */
const pendingCount = computed(() => images.value.filter((p) => !bgResults.value.has(p)).length)
/** 拼接可复制/保存：凑够两张（点击时惰性生成） */
const canStitch = computed(() => images.value.length >= 2)
/** 导出中（批量保存逐张写盘）：防重复点击叠跑 */
const exporting = ref(false)
/** 清单锁定：处理中 / 完成闪现 / 保存导出期间（增删 / 排序 / 面板操作锁定；切换当前张不受影响） */
const listLocked = computed(() => processing.value || doneFlash.value || exporting.value)

/** 引擎参数快照键：批次发起时的引擎 + 云端最长边（处理期间改设置不影响本轮，结束后整批作废）。 */
function engineKey(): string {
  return `${config.removeBgEngine}\0${config.briaMaxEdge}`
}

// ── 移除背景：当前张预览 ──
// 画面 = 结果优先、否则原图；切换经 <Transition> 交叉淡入——旧画面保留到新画面就绪，
// 画布随 currentPath 常驻（加载间隙不卸载），全程零布局跳变。
const displaySrc = ref('')
/** 预览读取失败（结果临时文件缺失 / 图片损坏）：画布占位文案，不残留上一张画面 */
const previewFailed = ref(false)
let displaySeq = 0
/// 当前张原图缓存（只缓存一张：原图 data URL 可达数 MB，不随列表累积）
let originalUrl = ''
let originalFor = ''

async function loadOriginal(path: string): Promise<string> {
  if (originalFor === path && originalUrl) return originalUrl
  try {
    const url = await invoke<string>(CMD.imageReadPreview, { inputPath: path })
    originalFor = path
    originalUrl = url
    return url
  } catch {
    return ''
  }
}

/** 刷新当前张画面：结果优先（读临时文件），否则读原图；读取期间换图直接作废。
 *  读取失败保留旧画面，不闪空。 */
async function refreshDisplay() {
  const path = currentPath.value
  const seq = ++displaySeq
  previewFailed.value = false
  if (!path) {
    displaySrc.value = ''
    originalFor = ''
    originalUrl = ''
    return
  }
  const result = bgResults.value.get(path)
  let src = ''
  try {
    // 有结果只读结果：回退原图会把「未处理的画面 + 已处理勾」错配给用户
    src = result
      ? await invoke<string>(CMD.imageReadPreview, { inputPath: result.tempPath })
      : await loadOriginal(path)
  } catch {
    /* ignore */
  }
  if (seq !== displaySeq || currentPath.value !== path) return
  if (!src) {
    // 读取失败：清掉旧画面（不把上一张误当本张），画布留占位文案
    displaySrc.value = ''
    previewFailed.value = true
    return
  }
  displaySrc.value = src
}

// ── 拼接缩略图（媒体画布用；元数据独立走 image_probe，不依赖缩略图）──
/// 缩略图 LRU 缓存：base64 data URL 单张可达数十 KB，无上限时拼接大量图片致内存膨胀
const THUMB_CACHE_MAX = 20
const thumbCache = ref<Map<string, string>>(new Map())

async function loadThumbs() {
  // 缩略图只服务拼接画布；移除背景只看当前张，不为全列表读图（省内存）
  if (tool.value !== 'stitch') return
  for (const file of images.value) {
    if (thumbCache.value.has(file)) continue
    try {
      const url = await invoke<string>(CMD.imageReadPreview, { inputPath: file })
      if (thumbCache.value.size >= THUMB_CACHE_MAX) {
        const first = thumbCache.value.keys().next().value
        if (first) thumbCache.value.delete(first)
      }
      thumbCache.value.set(file, url)
    } catch {
      /* ignore */
    }
  }
}

// 清单或工具变化都重算：排序 / 追加 / 移除后补齐缺失缩略图，切到拼接即加载
watch(
  () => `${tool.value}\0${images.value.join('\0')}`,
  () => {
    void loadThumbs()
  },
  { immediate: true },
)

// ── 拼接参数 ──
const stitchDirection = ref<StitchDirection>('vertical')
const stitchGap = ref(0)
const stitchResize = ref<number>(RESIZE_PRESETS[0])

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

// ── 面板清单 ──

/** 面板清单滚动容器：追加选择后滚到新增行，替换选择后回顶 */
const fileListRef = ref<HTMLElement | null>(null)

/** 元数据三列（固定顺序 + 固定列宽，跨行纵向对齐）；未探测 / 缺失显示 —。 */
const EMPTY_META: MetaColumns = { size: '—', bytes: '—', format: '—' }
const META_COLUMNS: (keyof MetaColumns)[] = ['size', 'bytes', 'format']

function metaColumns(path: string): MetaColumns {
  const meta = metas.value.get(path)
  return meta ? formatMetaColumns(meta) : EMPTY_META
}

/** 逐个探测元数据并写回路径槽位（中途移除 / 替换时按路径自愈）。 */
async function probeInputs(paths: string[]) {
  for (const path of paths) {
    if (metas.value.has(path)) continue
    try {
      const meta = await invoke<ImageMeta>(CMD.imageProbe, { inputPath: path })
      metas.value.set(path, meta)
    } catch (e) {
      console.error(`[image] probe 失败: ${path}`, e)
      if (images.value.length === 1 && images.value[0] === path) {
        appStore.showStatus(`${t('image.cannotReadImage')}：${e ?? t('common.unknownError')}`, {
          duration: 4000,
          kind: 'error',
        })
      }
    }
  }
}

/** 追加选择（行内「选择文件」/ 面板「添加」）：去重后只探测新增文件，保留已有元数据与结果。 */
function addInputs(paths: string[]) {
  const known = new Set(images.value)
  const added = paths.filter((p, i) => p && !known.has(p) && paths.indexOf(p) === i)
  if (!added.length) return
  const wasEmpty = images.value.length === 0
  images.value = [...images.value, ...added]
  // 文件行承载主操作：追加 / 投递后焦点落到文件行（回车不再落到模式行开下拉）
  selectedIndex.value = 1
  void probeInputs(added)
  // 限高后新行可能在滚动区外：追加滚到底，首次选择回顶（清单顺序即拼接顺序，不重排）
  void nextTick(() => {
    const el = fileListRef.value
    if (el) el.scrollTop = wasEmpty ? 0 : el.scrollHeight
  })
}

/** 替换选择（跨扩展多张投递）：整体替换并回顶，旧结果一并作废。 */
function setInputs(paths: string[]) {
  const unique = paths.filter((p, i) => p && paths.indexOf(p) === i)
  if (!unique.length) return
  bgResults.value.clear()
  stitchResult.value = null
  lastStitchFingerprint = ''
  images.value = unique
  selectedIndex.value = 1
  metas.value.clear()
  thumbCache.value.clear()
  currentPath.value = ''
  displaySeq++
  displaySrc.value = ''
  originalFor = ''
  originalUrl = ''
  void probeInputs(unique)
  const first = unique[0] ?? ''
  setCurrent(first)
  void nextTick(() => {
    if (fileListRef.value) fileListRef.value.scrollTop = 0
  })
}

/** 切换当前张（面板行 / 拼接画布点选 / 投递）：切换预览画面（交叉淡入），不改动已有结果。 */
function setCurrent(path: string) {
  if (processing.value) return
  if (!path || path === currentPath.value) return
  currentPath.value = path
  if (tool.value === 'removeBg') void refreshDisplay()
}

/** 面板逐项移除；处理中清单是任务输入基准，禁止变动。 */
function removeAt(index: number) {
  if (listLocked.value) return
  const removed = images.value[index]
  if (!removed) return
  images.value.splice(index, 1)
  metas.value.delete(removed)
  thumbCache.value.delete(removed)
  bgResults.value.delete(removed)
  if (removed !== currentPath.value) return
  currentPath.value = images.value[index] ?? images.value[index - 1] ?? ''
  if (tool.value === 'removeBg') void refreshDisplay()
}

function moveUp(index: number) {
  if (listLocked.value || index <= 0) return
  const list = images.value
  ;[list[index - 1], list[index]] = [list[index], list[index - 1]]
}

function moveDown(index: number) {
  if (listLocked.value) return
  const list = images.value
  if (index >= list.length - 1) return
  ;[list[index + 1], list[index]] = [list[index], list[index + 1]]
}

// ── 拼接预览 ──
/**
 * 每张图的间距/重叠样式 + z-index。
 * gap > 0：正值 margin（间距）；gap < 0：负值 margin（重叠）。
 * 重叠模式（如电影台词拼接）：序号小的在上层，首张图完整显示，
 * 后续图上半部分被前一张覆盖，仅露出底部台词。Rust 端逆序绘制对齐。
 */
function itemStyle(index: number): Record<string, string> {
  const g = stitchGap.value
  const isVertical = stitchDirection.value === 'vertical'
  const last = index === images.value.length - 1
  const style: Record<string, string> = {
    zIndex: String(images.value.length - index),
  }
  if (g === 0 || last) return style
  const key = isVertical ? 'marginBottom' : 'marginRight'
  style[key] = `${g}px`
  return style
}

// ── 重置 ──

function reset() {
  taskSeq++
  clearDoneFlash()
  task.value = null
  bgStage.value = null
  batchTotal.value = 0
  batchIndex.value = 0
  batchDone.value = 0
  batchFailed.value = 0
  bgResults.value.clear()
  stitchResult.value = null
  lastStitchFingerprint = ''
  displaySeq++
  displaySrc.value = ''
  previewFailed.value = false
  originalFor = ''
  originalUrl = ''
  currentPath.value = ''
  images.value = []
  selectedIndex.value = 0
  metas.value.clear()
  thumbCache.value.clear()
}

// 工具切换：保留已有结果（按路径缓存，与工具无冲突），仅刷新预览画面
watch(tool, () => {
  clearDoneFlash()
  if (!images.value.includes(currentPath.value)) currentPath.value = images.value[0] ?? ''
  if (tool.value === 'removeBg' && currentPath.value) void refreshDisplay()
})

// 引擎 / 云端最长边变更 → 已有结果失效（避免用旧引擎结果复制 / 保存）。
// 移除背景批次进行中不清理：本轮沿用发起时的参数快照，结束时由 removeBg 统一比对作废整批。
watch(engineKey, () => {
  if (task.value === 'removeBg') return
  if (!bgResults.value.size) return
  bgResults.value.clear()
  if (tool.value === 'removeBg') void refreshDisplay()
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
  // 处理中 / 保存导出中保留现场（同 video / archive 的处理上下文语义）；完成闪现期照常重置
  if (processing.value || exporting.value) return
  reset()
})
onMounted(() => window.addEventListener('window-focused', refreshScreenHeightIfActive))
onUnmounted(() => {
  // 卸载（LRU 驱逐 / 重载）：作废在飞任务，队列只跑完当前这一张——
  // 组件现场已销毁，继续处理只会白跑（结果与列表都不再可见）
  taskSeq++
  clearDoneFlash()
  window.removeEventListener('window-focused', refreshScreenHeightIfActive)
})

// ── 设置列表 ──

const resizeTitle = computed(() =>
  stitchDirection.value === 'vertical' ? t('image.width') : t('image.height'),
)

const resizeOptions = computed(() => RESIZE_PRESETS.map((v) => ({ label: String(v), value: v })))

/** 图片文件行副标题：移除背景 = 引擎状态（Bria 未配 Token 时提示前置依赖）；
 *  拼接 = 不足两张时的前置条件提示（凑够两张后行退化为单行）。 */
const sourceSubtitle = computed(() => {
  if (tool.value === 'stitch') {
    return images.value.length < 2 ? t('image.stitchNeedsTwo') : undefined
  }
  if (config.removeBgEngine === 'bria' && !config.briaToken.trim()) {
    return t('image.briaTokenMissing')
  }
  const engine =
    config.removeBgEngine === 'bria' ? t('image.engine.bria') : t('image.engine.vision')
  return t('image.engineStatus', { engine })
})

const sourceTitle = computed(() =>
  tool.value === 'removeBg' ? t('image.removeBg') : t('image.stitch'),
)

const items = computed<SettingItem[]>(() => {
  const list: SettingItem[] = []

  // 「通用」组两项：模式 → 图片文件（模式决定行标题与参数组；文件行承载选择 / 开始 / 进度，
  // 已选清单在列表面板）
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

  list.push({
    id: 'source',
    title: sourceTitle.value,
    subtitle: sourceSubtitle.value,
    type: 'custom',
    group: t('image.group.common'),
  })

  // ── 按模式参数 ──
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
    title: t('common.outputDir'),
    subtitle: config.outputDir ? formatDisplayPath(config.outputDir) : t('common.sameAsSource'),
    type: 'custom',
    group: t('image.group.output'),
  })

  return list
})

function onExecute(item: SettingItem) {
  if (item.id === 'source') {
    // 行回车 = 行尾主操作（同按钮守卫）：无图 → 选择文件；有待处理图 → 开始；全部有结果 → 保存
    if (processing.value || doneFlash.value) return
    if (!images.value.length) {
      void pickInput()
      return
    }
    if (tool.value === 'removeBg') {
      if (pendingCount.value > 0) void removeBg()
      else if (hasBgResults.value) void saveToFile()
      return
    }
    if (canStitch.value) void saveToFile()
    return
  }
  if (item.id === 'outputDir') {
    void pickOutputDir()
    return
  }
}

function onGapInput(val: string) {
  const n = parseInt(val, 10)
  stitchGap.value = Number.isFinite(n) ? n : 0
}

// ── 选择 / 投递 ──

/** 首次选择按文件名升序（拼接顺序的确定性默认；后续添加按选择顺序追加）。 */
function sortByFileName(files: string[]): string[] {
  return [...files].sort((a, b) => fileNameFromPath(a).localeCompare(fileNameFromPath(b)))
}

/** 选择图片 = 追加（去重）；已选清单是拼接顺序 / 当前张的唯一入口。 */
async function pickInput() {
  if (listLocked.value) return
  await withSuppressBlur(async () => {
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: true,
      canChooseDirectories: false,
      allowedExtensions: [...IMAGE_EXTENSIONS],
    })
    if (!paths.length) return
    const batch = images.value.length === 0 ? sortByFileName(paths) : paths
    addInputs(batch)
    // 移除背景：本次选择的首张成为当前张（列表有它即直达；重复路径也允许改选）
    if (tool.value === 'removeBg') setCurrent(batch[0])
    // 焦点还给列表：下一次回车走行级主操作，不再落到仍聚焦的「选择 / 添加」按钮上重开面板
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
  })
}

// 跨扩展进入：finder-ext 等经同页 CustomEvent 投递的待处理图片路径。
// 投递与 setActiveExtension 同步发生：缓存态（KeepAlive 存活）watch 在同一 flush 内先于渲染执行；
// LRU 驱逐重挂载场景经 immediate 在 mount 时消费（watch 注册晚于投递写入，immediate 补齐）。
// 单张 = 移除背景意图（只改本地不落盘默认：追加并设为当前张）；多张 = 拼接意图，
// 自动切拼接，选区序即拼接序，投递集合整体替换共享集合。
// 设 busy 守卫：处理中清单是任务输入基准，不接受替换（面板互斥，防御）。
// 位置约束：immediate 回调在注册点同步执行，须置于全部 let 依赖（displaySeq 等）声明之后。
watch(
  pendingInputPaths,
  (paths) => {
    if (!paths.length) return
    pendingInputPaths.value = []
    // 处理中 / 保存导出中不接受替换（清单是任务输入基准；导出侧已锁定面板操作）
    if (processing.value || exporting.value) return
    holdInput = true
    // 投递未触发激活（本视图已激活）时本帧内即清零，避免残留标记吞掉下一次 fresh 重置
    void nextTick(() => {
      holdInput = false
    })
    if (paths.length === 1) {
      tool.value = 'removeBg'
      addInputs(paths)
      setCurrent(paths[0])
      return
    }
    tool.value = 'stitch'
    setInputs(paths)
  },
  { immediate: true },
)

// ── 移除背景（批量）──

/** 批量移除背景：逐张串行（Rust BUSY 单任务），只处理尚无结果的图（失败项重试、追加项补齐）。
 *  队列顺序 = 清单顺序；进度归行尾不定进度 + 面板后缀 `i/n`。 */
async function removeBg() {
  if (processing.value) return
  const pending = images.value.filter((p) => !bgResults.value.has(p))
  if (!pending.length) return
  const engine = config.removeBgEngine
  const maxEdge = config.briaMaxEdge
  const token = config.briaToken.trim()
  if (engine === 'bria' && !token) {
    appStore.showStatus(t('image.briaTokenRequired'), { duration: 4000, kind: 'error' })
    appStore.openSubview('config')
    return
  }
  const keyAtStart = engineKey()
  const taskId = beginTask('removeBg')
  batchTotal.value = pending.length
  batchIndex.value = 0
  batchDone.value = 0
  batchFailed.value = 0
  bgStage.value = null
  let lastError = ''
  for (let i = 0; i < pending.length; i++) {
    // reset（退出扩展重进新会话）作废整批：不再写状态、不再弹 toast
    if (taskSeq !== taskId) return
    const path = pending[i]
    batchIndex.value = i
    bgStage.value = null
    const progress = new Channel<string>()
    progress.onmessage = (stage) => {
      if (taskSeq !== taskId) return
      if (stage === 'preparing' || stage === 'uploading' || stage === 'downloading') {
        bgStage.value = stage
      }
    }
    try {
      const r = await invoke<ImageResult>(CMD.imageRemoveBg, {
        inputPath: path,
        engine,
        token: engine === 'bria' ? token : '',
        maxEdge,
        onProgress: progress,
      })
      if (taskSeq !== taskId) return
      bgResults.value.set(path, r)
      batchDone.value++
      // 当前张已出结果：交叉淡入结果画面；非当前张不改预览（避免批量时画面乱跳）
      if (currentPath.value === path && tool.value === 'removeBg') void refreshDisplay()
    } catch (e) {
      if (taskSeq !== taskId) return
      batchFailed.value++
      lastError = String(e)
      console.error(`[image] 移除背景失败：${path}`, e)
    }
  }
  bgStage.value = null
  // 处理期间改了引擎 / 云端最长边：本轮结果与当前设置不一致（混源），整批作废
  if (keyAtStart !== engineKey()) {
    bgResults.value.clear()
    if (tool.value === 'removeBg') void refreshDisplay()
    endTask(taskId)
    appStore.showStatus(t('image.engineChanged'), { duration: 4000 })
    return
  }
  // 只有整批全部成功才闪「处理完成」；有失败由 toast 说明，面板直接复位空闲态
  if (batchDone.value > 0 && batchFailed.value === 0) flashDone()
  endTask(taskId)
  reportBatch(lastError)
}

/** 批量收尾 toast：单张失败原文案；多张成功 / 部分失败汇总（全成功不打断单张）。 */
function reportBatch(lastError: string) {
  const total = batchTotal.value
  const done = batchDone.value
  const failed = batchFailed.value
  if (failed === 0) {
    if (total > 1) appStore.showStatus(t('image.batchDone', { n: done }))
    return
  }
  if (total === 1) {
    appStore.showStatus(`${t('image.processFailed')}：${lastError || t('common.unknownError')}`, {
      duration: 5000,
      kind: 'error',
    })
    return
  }
  appStore.showStatus(t('image.batchDonePartial', { done, n: total, failed }), {
    duration: 5000,
    kind: 'error',
  })
}

// ── 拼接 ──

/** 生成拼接结果（复制/保存时惰性调用，文件或参数变更后自动重新生成）。 */
async function ensureStitched(): Promise<ImageResult | null> {
  // processing 守卫：回车路径可绕过按钮 disabled，重复触发会打到 Rust BUSY 锁
  if (processing.value) return null
  if (images.value.length < 2) return null
  // 已有结果且指纹未变：复用
  const fp = stitchFingerprint()
  if (stitchResult.value && lastStitchFingerprint === fp) return stitchResult.value
  const taskId = beginTask('stitch')
  try {
    const resize: Resize =
      stitchDirection.value === 'vertical'
        ? { mode: 'width', value: stitchResize.value }
        : { mode: 'height', value: stitchResize.value }
    const r = await invoke<ImageResult>(CMD.imageStitch, {
      inputPaths: images.value,
      direction: stitchDirection.value,
      gap: stitchGap.value,
      resize,
    })
    stitchResult.value = r
    lastStitchFingerprint = fp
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
  return [images.value.join('\0'), stitchDirection.value, stitchGap.value, stitchResize.value].join(
    '|',
  )
}

// ── 输出目录 ──

async function pickOutputDir() {
  if (listLocked.value) return
  const selected = await withSuppressBlur(() => invoke<string>(CMD.pickDirectory))
  if (selected) config.outputDir = selected
}

function resetOutputDir() {
  if (listLocked.value) return
  config.outputDir = ''
}

// ── 结果操作 ──

/** 复制当前张结果（移除背景）/ 拼接结果到剪贴板。 */
async function copyToClipboard() {
  let tempPath = ''
  if (tool.value === 'removeBg') {
    const r = currentResult.value
    if (!r) return
    tempPath = r.tempPath
  } else {
    const r = await ensureStitched()
    if (!r) return
    tempPath = r.tempPath
  }
  try {
    await invoke(CMD.imageCopyToClipboard, { tempPath })
    appStore.showStatus(t('image.copiedToClipboard'))
  } catch (e) {
    appStore.showStatus(`${t('image.copyFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
  }
}

/** 保存：移除背景 = 保存全部已出结果（一次操作导出整批）；拼接 = 保存拼接结果。 */
async function saveToFile() {
  if (exporting.value) return
  if (tool.value === 'removeBg') {
    await saveAllResults()
    return
  }
  exporting.value = true
  try {
    const r = await ensureStitched()
    if (!r) return
    const sourcePath = images.value[0]
    if (!sourcePath) return
    await invoke(CMD.imageSaveResult, {
      tempPath: r.tempPath,
      outputPath: buildOutputPath(sourcePath, config.outputDir || undefined, 'stitch'),
    })
    appStore.showStatus(t('image.saved'))
  } catch (e) {
    appStore.showStatus(`${t('image.saveFailed')}：${e ?? t('common.unknownError')}`, {
      duration: 4000,
      kind: 'error',
    })
  } finally {
    exporting.value = false
  }
}

/** 保存全部移除背景结果（逐项复用临时文件；单项失败跳过，结束汇总）。 */
async function saveAllResults() {
  const entries = images.value.filter((p) => bgResults.value.has(p))
  if (!entries.length || exporting.value) return
  exporting.value = true
  let saved = 0
  let lastError = ''
  try {
    for (const path of entries) {
      const r = bgResults.value.get(path)
      if (!r) continue
      try {
        await invoke(CMD.imageSaveResult, {
          tempPath: r.tempPath,
          outputPath: buildOutputPath(path, config.outputDir || undefined, 'nobg'),
        })
        saved++
      } catch (e) {
        lastError = String(e)
        console.error(`[image] 保存失败：${path}`, e)
      }
    }
  } finally {
    exporting.value = false
  }
  const failed = entries.length - saved
  if (failed === 0) {
    appStore.showStatus(entries.length === 1 ? t('image.saved') : t('image.savedAll', { n: saved }))
  } else if (entries.length === 1) {
    appStore.showStatus(`${t('image.saveFailed')}：${lastError || t('common.unknownError')}`, {
      duration: 5000,
      kind: 'error',
    })
  } else {
    appStore.showStatus(t('image.savedPartial', { saved, failed }), {
      duration: 5000,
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

/* 当前张（拼接画布）：outline 不占布局空间，不被图片遮挡 */
.stitch-selected {
  outline: 2px solid var(--color-accent);
  outline-offset: -2px;
}

/* 已选清单元数据列：三列固定宽 + 统一左对齐，跨行纵向对齐；列宽贴合内容上限 */
.file-meta {
  display: grid;
  grid-template-columns: 5rem 4rem 3rem;
  gap: 1rem;
  flex: none;
}

.file-meta > span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* 移除背景预览层：两张图叠放，切换时旧画面淡出、新画面淡入（同时进行 = 交叉淡入）；
 * 元素绝对定位脱流，高度由画布固定的屏高比例承载，切换全程零布局跳变。 */
.preview-layer {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: contain;
}
.preview-fade-enter-active,
.preview-fade-leave-active {
  transition: opacity 600ms ease-in-out;
}
.preview-fade-enter-from,
.preview-fade-leave-to {
  opacity: 0;
}
</style>
