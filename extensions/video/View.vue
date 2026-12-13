<template>
  <div class="flex-col-view">
    <!-- 已选视频面板（选文件后出现在列表上方；容器同 proxy 流量面板 / AI 网关拓扑图）：
         空闲 = 标题 + 数量 + 清单 + 清空 / 添加；处理中 = 任务名 + 批量后缀；完成闪「处理完成」
         （进度条归文件行尾） -->
    <section v-if="st.paths.length > 0" m="x-3" mb="3" p="3" class="soft-card">
      <!-- min-h-7：处理中「清空 / 添加」隐藏后头部保持按钮行高，不塌 12px（28px 按钮 → 16px 文本行） -->
      <div flex items="center" justify="between" gap="3" min-h="7">
        <div flex items="center" gap="2" min-w="0">
          <span text="xs secondary" font="medium" shrink="0">{{ panelTitle }}</span>
          <span v-if="st.busy && taskSuffix" text="xs muted" truncate>{{ taskSuffix }}</span>
          <span v-else-if="!st.busy && !st.doneFlash" text="xs muted" shrink="0">{{
            t('video.fileCount', { n: st.paths.length })
          }}</span>
        </div>
        <div v-if="!st.busy && !st.doneFlash" flex gap="2">
          <BaseButton @click.stop="resetSelection">{{ t('common.clear') }}</BaseButton>
          <BaseButton
            icon="i-ri-add-line"
            :disabled="!statusLoaded || isDownloading || !core.available"
            @click.stop="pickInput"
            >{{ t('common.add') }}</BaseButton
          >
        </div>
      </div>
      <!-- 行区限高：超过 5 个文件时只滚清单，头部固定，面板不把表单顶出首屏 -->
      <div ref="fileListRef" mt="2" class="hide-scrollbar max-h-48 overflow-y-auto">
        <div
          v-for="(path, i) in st.paths"
          :key="path"
          flex
          items="center"
          gap="2"
          class="py-1"
          :class="{ 'border-t border-divider': i > 0 }"
        >
          <span class="flex-1 min-w-0 truncate" text="sm primary" font="medium" :title="path">{{
            fileNameFromPath(path)
          }}</span>
          <!-- 四个固定宽列：分辨率 / 时长 / 编码 / 大小，统一左对齐（列起点跨行对齐） -->
          <div class="file-meta tabular-nums" shrink="0">
            <span v-for="key in META_COLUMNS" :key="key" text="xs muted">{{
              metaRows[i]?.[key]
            }}</span>
          </div>
          <BaseButton
            v-if="!st.busy && !st.doneFlash"
            icon="i-ri-close-line"
            :title="t('video.removeFile')"
            @click.stop="removeInput(i)"
          />
          <!-- 处理中 / 完成闪现隐藏删除入口，但保留同宽高占位，清单列与行高不因此跳动 -->
          <div v-else class="h-7 w-7" shrink="0" aria-hidden="true" />
        </div>
      </div>
    </section>

    <BaseSettingsList
      v-model:selected-index="selectedIndex"
      :items="items"
      @execute="onSettingsExecute"
    >
      <!-- 视频文件行（标题 = 当前模式）：副标题 = 核心版本（显示/刷新逻辑同 proxy「开启代理」行）；
           行尾未选 = 「选择文件」，已选 = 「开始」（追加归面板「添加」），处理中 = 紧凑进度组 + 取消 -->
      <template #trailing-source>
        <template v-if="!statusLoaded"></template>
        <div v-else-if="st.busy || st.doneFlash" flex items="center" gap="3">
          <!-- 进度组：条 + 固定百分比槽位（百分比出现/位数变化不推挤进度条）；与取消留宽一档 -->
          <BaseProgressGroup :value="taskProgress" :percent="taskPercent" />
          <BaseButton v-if="st.busy && !st.doneFlash" @click.stop="cancelJob">{{
            t('video.cancel')
          }}</BaseButton>
        </div>
        <div v-else-if="isDownloading" flex gap="2">
          <BaseButton class="min-w-12 tabular-nums" disabled>{{ downloadText }}</BaseButton>
          <BaseButton
            icon="i-ri-close-line"
            :title="t('common.cancel')"
            @click.stop="cancelCoreDownload"
          />
        </div>
        <BaseButton v-else-if="!core.available" variant="primary" @click.stop="ensureCore">{{
          t('video.downloadFFmpeg')
        }}</BaseButton>
        <div v-else flex gap="2">
          <BaseButton v-if="st.paths.length === 0" @click.stop="pickInput">{{
            t('common.selectFile')
          }}</BaseButton>
          <BaseButton v-else variant="primary" :disabled="!canRun" @click.stop="startJob">{{
            t('common.start')
          }}</BaseButton>
        </div>
      </template>
      <!-- 「剪辑」入口行：独立剪辑窗口（选文件后直接进入） -->
      <template #trailing-clip>
        <BaseButton @click.stop="openClipEditor">{{ t('video.clip.open') }}</BaseButton>
      </template>
      <template #trailing-outputDir>
        <div flex gap="2">
          <BaseButton
            v-if="outputDir"
            :disabled="st.busy || st.doneFlash"
            @click.stop="resetOutputDir"
            >{{ t('common.sameFolder') }}</BaseButton
          >
          <BaseButton :disabled="st.busy || st.doneFlash" @click.stop="pickOutputDir">{{
            t('common.select')
          }}</BaseButton>
        </div>
      </template>
    </BaseSettingsList>
  </div>
</template>

<script lang="ts">
import { reactive } from 'vue'

/** 批量状态跨组件实例存活：KeepAlive LRU 驱逐卸载后队列继续跑，重开面板时
 *  index/total/done/failed 与 busy/percent 不丢（组件 ref 会随卸载与队列断链）。
 *  类型 import 统一在下方 setup 块（SFC 双 script 共享模块作用域，重复 import 报重复标识符）。 */
const st = reactive({
  /** 已选输入（单元素即单文件语义，批处理统一走队列） */
  paths: [] as string[],
  /** 与 paths 平行的探测结果；null = 未探测 / 探测失败（startJob 时 Rust 端自 probe 兜底） */
  metas: [] as (VideoMeta | null)[],
  busy: false,
  percent: 0,
  /** 完成态闪现：面板标题「处理完成」+ 行尾满进度停留 600ms，再清空选择（统一处理态收尾） */
  doneFlash: false,
  /** 队列存活：终态推进以本面板 Channel 事件为准，全局 video-job-event 让路（双投递去重） */
  queueActive: false,
  /** 用户请求取消整批 */
  cancelled: false,
  total: 0,
  index: 0,
  done: 0,
  failed: 0,
  /** 任务发起时的模式快照：中途改模式不影响进行中任务标题 */
  taskMode: 'compress' as VideoMode,
})

/** 队列发起时的参数快照（批量中途改 UI 参数不影响后续文件；startJob 时整体覆写） */
const batchSnapshot: {
  outputDir: string | null
  params: {
    mode: VideoMode
    format: OutputFormat
    quality: Quality
    scale: Scale
    preferHardware: boolean
  }
} = {
  outputDir: null,
  params: {
    mode: 'compress',
    format: 'mp4',
    quality: 'balanced',
    scale: 'original',
    preferHardware: true,
  },
}

/** 最近一次失败详情（单文件批次失败 toast） */
let lastErrorMessage = ''

/** 完成闪现计时器（与 st 同寿命：组件卸载后仍能收尾，新实例可取消） */
let doneTimer: ReturnType<typeof setTimeout> | undefined
</script>

<script setup lang="ts">
import { computed, nextTick, onActivated, onMounted, onUnmounted, ref, watch } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { CMD } from '@/commands'
import { useAppStore, withSuppressBlur } from '@/stores/app'
import { useScreenSummary } from '@/composables/useScreenSummary'
import BaseSettingsList from '@/components/ui/BaseSettingsList.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseProgressGroup from '@/components/ui/BaseProgressGroup.vue'
import { t } from '@/runtime/i18n'
import { formatBytes, formatDisplayPath, joinMeta } from '@/utils/format'
import { hideWindowAsync } from '@/utils/tauri'
import type { SettingItem } from '@/types/settings'
import { config } from './config'
import { pendingInputPaths } from './index'
import {
  fileNameFromPath,
  formatMetaColumns,
  FORMAT_BY_MODE,
  type OutputFormat,
  type Quality,
  type Scale,
  type VideoMode,
  type CoreStatus,
  type VideoMeta,
  type MetaColumns,
  type JobSnapshot,
  type VideoEvent,
  VIDEO_EXTENSIONS,
} from './logic'

const appStore = useAppStore()

/// 最近使用行副标题：当前选择的输入文件（批处理折叠 +N）。
const summaryProvider = () => {
  const names = st.paths.map(fileNameFromPath)
  if (!names.length) return ''
  return names.slice(0, 2).join(' / ') + (names.length > 2 ? ` +${names.length - 2}` : '')
}
useScreenSummary(summaryProvider)

/** 核心状态未拉取完成前不渲染副标题/按钮，避免「下载 → 已就绪」错误态闪烁（同 proxy） */
const statusLoaded = ref(false)
const core = ref<CoreStatus>({
  available: false,
  source: 'none',
  version: '',
  downloading: false,
})
const isDownloading = computed(() => core.value.downloading)
/** 下载进度（binary_fetch 的 FetchProgress 累计：ffmpeg + ffprobe 两段） */
const downloadProgress = ref<{ received: number; total: number | null }>({
  received: 0,
  total: null,
})
/** 首个进度事件是否到达：未收到事件时显示「下载中」，收到后显示百分比/已收字节 */
const progressStarted = ref(false)

const mode = ref<VideoMode>(config.defaultMode)
/** 列表选中索引：模式（0）→ 文件行（1）；投递 / 选文件后落到文件行（回车即主操作） */
const selectedIndex = ref(0)
const quality = ref<Quality>(config.defaultQuality)
const format = ref<OutputFormat>(config.defaultFormat)
const scale = ref<Scale>(config.defaultScale)
const outputDir = ref(config.outputDir)

/** 面板清单滚动容器：追加选择后滚到新增行，替换选择后回顶 */
const fileListRef = ref<HTMLElement | null>(null)

let unlistenProgress: (() => void) | undefined
let unlistenReady: (() => void) | undefined
let unlistenJob: (() => void) | undefined

/** 下载按钮文本（与 proxy 同口径）：百分比 → 收齐后「解压中」；chunked 回退已收大小（formatBytes）。 */
const downloadText = computed(() => {
  const { received, total } = downloadProgress.value
  if (total != null && total > 0) {
    if (received >= total) return t('video.extracting')
    return `${Math.floor((received * 100) / total)}%`
  }
  if (progressStarted.value) return formatBytes(received)
  return t('video.downloading')
})

const formatsForMode = computed(() => FORMAT_BY_MODE[mode.value])

const canRun = computed(
  () =>
    statusLoaded.value &&
    core.value.available &&
    st.paths.length > 0 &&
    !st.busy &&
    !st.doneFlash &&
    !isDownloading.value,
)

/** 面板处理态标题：动作进行时（模式取任务发起时快照，中途改模式不跳变） */
const TASK_TITLE_KEYS: Record<VideoMode, string> = {
  compress: 'video.taskCompress',
  convert: 'video.taskConvert',
  'extract-audio': 'video.taskExtractAudio',
}

const runningTitle = computed(() => (st.busy ? t(TASK_TITLE_KEYS[st.taskMode]) : ''))

/** 面板标题：完成闪现 = 处理完成；处理中 = 任务名；空闲 = 已选视频 */
const panelTitle = computed(() => {
  if (st.doneFlash) return t('video.taskDone')
  return st.busy ? runningTitle.value : t('video.selectedFiles')
})

/** muted 后缀：批量计数 + 首个 progress 事件前的准备态（百分比归行尾，不塞标题） */
const taskSuffix = computed(() => {
  if (!st.busy) return ''
  const parts: string[] = []
  if (st.total > 1) parts.push(t('video.taskCounter', { i: st.index + 1, n: st.total }))
  if (st.percent <= 0) parts.push(t('video.taskPreparing'))
  return joinMeta(parts)
})

/** 0 = 尚未收到首个进度事件（ffmpeg 启动/探测期）：按不定进度呈现，不假装 0% */
const taskProgress = computed<number | null | undefined>(() => {
  if (st.doneFlash) return 100
  if (!st.busy) return undefined
  return st.percent > 0 ? st.percent : null
})

/** 行尾百分比：未起步/无分母不显示数字（进度条走不定进度） */
const taskPercent = computed<number | null>(() => {
  if (st.doneFlash) return 100
  if (!st.busy || st.percent <= 0) return null
  return Math.round(st.percent)
})

/** 视频文件行副标题：始终承载核心状态（已选文件的信息归上方面板，不再挤占副标题）。 */
const sourceSubtitle = computed(() => {
  if (!statusLoaded.value) return ''
  if (isDownloading.value) return t('video.downloadingCore')
  if (!core.value.available) return t('video.dependencyHint')
  return t('video.coreVersion', { version: core.value.version || '—' })
})

/** 面板元数据四列（固定顺序 + 固定列宽，跨行纵向对齐）；未探测/缺失显示 —。 */
const EMPTY_META: MetaColumns = { resolution: '—', duration: '—', codec: '—', size: '—' }
const META_COLUMNS: (keyof MetaColumns)[] = ['resolution', 'duration', 'codec', 'size']
const metaRows = computed(() =>
  st.metas.map((meta) => (meta ? formatMetaColumns(meta) : EMPTY_META)),
)

function ensureFormatForMode(next: VideoMode) {
  const allowed = FORMAT_BY_MODE[next]
  if (!allowed.includes(format.value)) {
    format.value = allowed[0]
    config.defaultFormat = format.value
  }
}

/** 视频文件行标题 = 当前模式（模式决定行标题与参数组）。 */
const MODE_TITLE_KEYS: Record<VideoMode, string> = {
  compress: 'video.mode.compress',
  convert: 'video.mode.convert',
  'extract-audio': 'video.mode.extractAudio',
}

const sourceTitle = computed(() => t(MODE_TITLE_KEYS[mode.value]))

const items = computed<SettingItem[]>(() => {
  const list: SettingItem[] = []

  // 「通用」组两项：模式 → 视频文件（模式决定行标题与参数组；视频文件行承载核心状态 +
  // 选择/开始/进度，行尾槽见 trailing-source，已选清单在列表面板）。
  list.push({
    id: 'mode',
    title: t('video.mode'),
    type: 'select',
    value: mode.value,
    options: [
      { label: t('video.mode.compress'), value: 'compress' },
      { label: t('video.mode.convert'), value: 'convert' },
      { label: t('video.mode.extractAudio'), value: 'extract-audio' },
    ],
    update: (v) => {
      mode.value = v as VideoMode
      config.defaultMode = mode.value
      ensureFormatForMode(mode.value)
    },
    group: t('video.group.common'),
  })

  list.push({
    id: 'source',
    title: sourceTitle.value,
    subtitle: sourceSubtitle.value,
    type: 'custom',
    group: t('video.group.common'),
  })

  // ── 按模式参数 ──
  if (mode.value === 'compress') {
    // 压缩：质量 + 分辨率 + 容器（容器次要）
    list.push(
      {
        id: 'quality',
        title: t('video.quality'),
        type: 'select',
        value: quality.value,
        options: [
          { label: t('video.quality.high'), value: 'high' },
          { label: t('video.quality.balanced'), value: 'balanced' },
          { label: t('video.quality.small'), value: 'small' },
        ],
        update: (v) => {
          quality.value = v as Quality
          config.defaultQuality = quality.value
        },
        group: t('video.group.params'),
      },
      {
        id: 'scale',
        title: t('video.resolution'),
        type: 'select',
        value: scale.value,
        options: [
          { label: t('video.resolution.original'), value: 'original' },
          { label: '1080p', value: '1080' },
          { label: '720p', value: '720' },
          { label: '480p', value: '480' },
        ],
        update: (v) => {
          scale.value = v as Scale
          config.defaultScale = scale.value
        },
        group: t('video.group.params'),
      },
      {
        id: 'format',
        title: t('video.format'),
        type: 'select',
        value: format.value,
        options: formatsForMode.value.map((f) => ({ label: f.toUpperCase(), value: f })),
        update: (v) => {
          format.value = v as OutputFormat
          config.defaultFormat = format.value
        },
        group: t('video.group.params'),
      },
    )
  } else if (mode.value === 'convert') {
    // 转换：格式优先 + 质量 + 分辨率
    list.push(
      {
        id: 'format',
        title: t('video.format'),
        type: 'select',
        value: format.value,
        options: formatsForMode.value.map((f) => ({ label: f.toUpperCase(), value: f })),
        update: (v) => {
          format.value = v as OutputFormat
          config.defaultFormat = format.value
        },
        group: t('video.group.params'),
      },
      {
        id: 'quality',
        title: format.value === 'gif' ? t('video.frameRateTier') : t('video.quality'),
        type: 'select',
        value: quality.value,
        options: [
          { label: t('video.quality.high'), value: 'high' },
          { label: t('video.quality.balanced'), value: 'balanced' },
          { label: t('video.quality.small'), value: 'small' },
        ],
        update: (v) => {
          quality.value = v as Quality
          config.defaultQuality = quality.value
        },
        group: t('video.group.params'),
      },
      {
        id: 'scale',
        title: t('video.resolution'),
        type: 'select',
        value: scale.value,
        options: [
          { label: t('video.resolution.original'), value: 'original' },
          { label: '1080p', value: '1080' },
          { label: '720p', value: '720' },
          { label: '480p', value: '480' },
        ],
        update: (v) => {
          scale.value = v as Scale
          config.defaultScale = scale.value
        },
        group: t('video.group.params'),
      },
    )
  } else {
    // 提取音频：格式 + 质量（无分辨率）
    list.push(
      {
        id: 'format',
        title: t('video.format'),
        type: 'select',
        value: format.value,
        options: formatsForMode.value.map((f) => ({ label: f.toUpperCase(), value: f })),
        update: (v) => {
          format.value = v as OutputFormat
          config.defaultFormat = format.value
        },
        group: t('video.group.params'),
      },
      {
        id: 'quality',
        title: t('video.quality'),
        type: 'select',
        value: quality.value,
        options: [
          { label: t('video.audioQuality.high'), value: 'high' },
          { label: t('video.audioQuality.balanced'), value: 'balanced' },
          { label: t('video.audioQuality.small'), value: 'small' },
        ],
        update: (v) => {
          quality.value = v as Quality
          config.defaultQuality = quality.value
        },
        group: t('video.group.params'),
      },
    )
  }

  list.push({
    id: 'outputDir',
    title: t('common.outputDir'),
    subtitle: outputDir.value ? formatDisplayPath(outputDir.value) : t('common.sameAsSource'),
    type: 'custom',
    group: t('video.group.output'),
  })

  // 剪辑入口：独立剪辑窗口（裁剪 / 拼接 / 一键去停顿）。已选视频直接带入，否则先选文件。
  // 「高级」组收在列表末尾——剪辑是另一个工作台的入口，不是流水线的设置项/模式，组边界
  // 声明类别差异；末尾位稳定（不随视频文件行的选择状态跳动），也不打断表单阅读流
  // （模式 → 视频文件 → 参数 → 输出）。
  list.push({
    id: 'clip',
    title: t('video.clip.entry'),
    type: 'custom',
    group: t('video.group.advanced'),
  })

  return list
})

async function refreshCore() {
  try {
    core.value = await invoke<CoreStatus>(CMD.videoCoreStatus)
  } catch (e) {
    console.error(e)
  } finally {
    statusLoaded.value = true
  }
}

let downloadCancelled = false

async function ensureCore() {
  if (isDownloading.value) return // 防重入（双击 / 回车）
  downloadCancelled = false
  // 乐观标记 + reset 进度：Rust DOWNLOADING 置位有往返延迟（同 proxy）
  core.value = { ...core.value, downloading: true }
  downloadProgress.value = { received: 0, total: null }
  progressStarted.value = false
  try {
    core.value = await invoke<CoreStatus>(CMD.videoEnsureCore)
    appStore.showStatus(t('video.coreReady'))
  } catch (e) {
    if (!downloadCancelled) {
      appStore.showStatus(`${t('video.downloadFailed')}：${e ?? t('common.unknownError')}`, {
        duration: 4000,
        kind: 'error',
      })
    }
  } finally {
    await refreshCore()
  }
}

async function cancelCoreDownload() {
  if (!isDownloading.value) return
  downloadCancelled = true
  try {
    await invoke(CMD.videoCancelCoreDownload)
  } catch {
    // 忽略（下载可能刚好已结束）
  }
}

/** 选择文件 = 追加（去重）；处理中 / 完成闪现不重开面板，避免队列索引错位或清掉完成态。 */
async function pickInput() {
  if (st.busy || st.doneFlash || isDownloading.value) return
  await withSuppressBlur(async () => {
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: true,
      canChooseDirectories: false,
      allowedExtensions: [...VIDEO_EXTENSIONS],
    })
    if (paths.length > 0) {
      addInputs(paths)
      // 焦点还给列表：下一次回车走行级「开始」，不再落到仍聚焦的「选择 / 添加」按钮上重开面板
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
    }
  })
}

/** 打开独立剪辑窗口：已选视频直接带入，否则先选文件；成功后隐藏主窗（剪辑是独立工作台）。 */
async function openClipEditor() {
  if (!statusLoaded.value) return
  if (!core.value.available) {
    void ensureCore()
    return
  }
  let paths = st.paths
  if (!paths.length) {
    const picked = await withSuppressBlur(() =>
      invoke<string[]>(CMD.pickFiles, {
        allowsMultiple: true,
        canChooseDirectories: false,
        allowedExtensions: [...VIDEO_EXTENSIONS],
      }),
    )
    if (!picked.length) return
    paths = picked
  }
  // 顺序：先隐藏主窗（焦点还给原 app），再创建剪辑窗口接管键盘——
  // 反过来会在剪辑窗口拿到 key 后被主窗 hide 的 restore_captured 抢走焦点。
  try {
    await hideWindowAsync()
    await invoke(CMD.videoClipOpen, { paths })
  } catch (e) {
    appStore.showStatus(String(e), { kind: 'error', duration: 4000 })
  }
}

function clearDoneFlash() {
  if (doneTimer) {
    clearTimeout(doneTimer)
    doneTimer = undefined
  }
  st.doneFlash = false
}

/** 清空选择（面板「清空」/ 完成收尾 / 新会话）：探测中的回写按路径存在性自愈，无需代次作废。 */
function resetSelection() {
  clearDoneFlash()
  st.paths = []
  st.metas = []
  st.percent = 0
  selectedIndex.value = 0
}

/** 替换选择（跨扩展投递 / 新会话）：去重后重置列表并逐个探测。 */
function setInputs(paths: string[]) {
  const unique = paths.filter((p, i) => p && paths.indexOf(p) === i)
  if (!unique.length) return
  st.percent = 0
  st.paths = unique
  st.metas = unique.map(() => null)
  // 文件行承载主操作：投递 / 选文件后焦点落到文件行（回车不再落到模式行开下拉）
  selectedIndex.value = 1
  // 替换语义 = 新清单，回顶（追加才滚到新增行）
  void nextTick(() => {
    if (fileListRef.value) fileListRef.value.scrollTop = 0
  })
  void probeInputs(unique)
}

/** 追加选择（行内「选择文件」/ 面板「添加」）：去重后只探测新增文件，保留已有元数据。 */
function addInputs(paths: string[]) {
  const known = new Set(st.paths)
  const added = paths.filter((p, i) => p && !known.has(p) && paths.indexOf(p) === i)
  if (!added.length) return
  const wasEmpty = st.paths.length === 0
  st.paths = [...st.paths, ...added]
  st.metas = [...st.metas, ...added.map(() => null)]
  selectedIndex.value = 1
  // 限高后新行可能在滚动区外：追加滚到底，首次选择回顶（清单顺序即队列顺序，不重排）
  void nextTick(() => {
    const el = fileListRef.value
    if (el) el.scrollTop = wasEmpty ? 0 : el.scrollHeight
  })
  void probeInputs(added)
}

/** 逐个探测元数据并写回当前列表中的同路径槽位（中途移除/替换时 indexOf 自愈）。
 *  单文件失败 toast；多文件静默跳过（面板汇总缺省、startJob 时 Rust 自 probe 兜底）。 */
async function probeInputs(paths: string[]) {
  for (const path of paths) {
    try {
      const probed = await invoke<VideoMeta>(CMD.videoProbe, { path })
      const index = st.paths.indexOf(path)
      if (index >= 0) st.metas[index] = probed
    } catch (e) {
      console.error(`[video] probe 失败: ${path}`, e)
      if (st.paths.length === 1 && st.paths[0] === path) {
        appStore.showStatus(`${t('video.cannotReadVideo')}：${e ?? t('common.unknownError')}`, {
          duration: 4000,
          kind: 'error',
        })
      }
    }
  }
}

/** 面板逐项移除；处理中 / 完成闪现清单是队列索引基准，禁止变动。 */
function removeInput(index: number) {
  if (st.busy || st.doneFlash) return
  st.paths.splice(index, 1)
  st.metas.splice(index, 1)
}

async function pickOutputDir() {
  if (st.busy || st.doneFlash) return
  const selected = await withSuppressBlur(() => invoke<string>(CMD.pickDirectory))
  if (selected) {
    outputDir.value = selected
    config.outputDir = selected
  }
}

/** 恢复为与源文件同目录（清空 config.outputDir） */
function resetOutputDir() {
  if (st.busy || st.doneFlash) return
  outputDir.value = ''
  config.outputDir = ''
}

function onSettingsExecute(item: SettingItem) {
  if (item.id === 'outputDir') {
    void pickOutputDir()
    return
  }
  if (item.id === 'clip') {
    void openClipEditor()
    return
  }
  // 「视频文件」行回车 = 行尾主操作（同按钮守卫）：
  // 处理中 → 取消；未就绪 → 下载；已选文件未处理 → 开始；空闲 → 选择文件。
  if (item.id === 'source') {
    if (!statusLoaded.value || st.doneFlash) return
    if (st.busy) {
      void cancelJob()
      return
    }
    if (isDownloading.value) return
    if (!core.value.available) {
      void ensureCore()
      return
    }
    if (st.paths.length > 0) startJob()
    else void pickInput()
  }
}

// ─── 批量队列：逐文件复用单任务 video_run，终态经 Channel 事件推进 ───
// Rust 端保持单任务模型（BUSY 互斥）；队列在前端串行发起，失败跳过继续下一个。

function startJob() {
  if (!canRun.value) return
  // 提取音频时分辨率无意义，固定 original；Rust 端仍接收
  const runScale: Scale = mode.value === 'extract-audio' ? 'original' : scale.value
  batchSnapshot.outputDir = outputDir.value || null
  batchSnapshot.params = {
    mode: mode.value,
    format: format.value,
    quality: quality.value,
    scale: runScale,
    preferHardware: config.preferHardware,
  }
  st.taskMode = mode.value
  st.total = st.paths.length
  st.index = 0
  st.done = 0
  st.failed = 0
  st.cancelled = false
  st.queueActive = true
  st.busy = true
  runFile(0)
}

/** 发起第 i 个文件。invoke resolve 不区分成败（错误也走 Ok 返回），终态只认 Channel 事件。 */
function runFile(i: number) {
  st.index = i
  st.percent = 0
  const channel = new Channel<VideoEvent>()
  channel.onmessage = (ev) => onRunEvent(ev, true)
  invoke(CMD.videoRun, {
    request: {
      inputPath: st.paths[i],
      outputDir: batchSnapshot.outputDir,
      durationSecs: st.metas[i]?.durationSecs ?? 0,
      params: batchSnapshot.params,
    },
    onEvent: channel,
  }).catch((e) => {
    // 启动即失败（ensure_bins 等 invoke reject）：按该文件失败收尾
    lastErrorMessage = String(e)
    onFileFailed()
  })
}

/** Channel（队列驱动）与全局 video-job-event（孤儿观察）共用事件处理。 */
function onRunEvent(ev: VideoEvent, fromQueue: boolean) {
  // 同一终态 Channel + 全局双投递去重，全局事件仅服务孤儿观察（队列随页面重载丢失，
  // 重开面板经 restoreJobStatus 置起 busy 后由全局事件驱动）：
  // - 队列存活（queueActive）让路，Channel 驱动队列
  // - 队列收束后让路——Channel 终态先到已消费（finishBatch 同步清 queueActive/busy），
  //   迟到的全局终态不得再走孤儿分支重复弹 toast；孤儿态 busy 恒为 true，
  //   busy=false 的全局事件必是已消费的重复投递
  if (!fromQueue && (st.queueActive || !st.busy)) return
  switch (ev.type) {
    case 'started':
      st.busy = true
      break
    case 'progress':
      st.busy = true
      st.percent = ev.percent
      break
    case 'done':
      if (fromQueue) {
        st.done++
        advanceQueue()
      } else {
        st.busy = false
        appStore.showStatus(t('video.processComplete'))
      }
      break
    case 'error':
      if (fromQueue) {
        if (ev.message === '已取消' || st.cancelled) finishBatch(true)
        else {
          lastErrorMessage = ev.message
          onFileFailed()
        }
      } else {
        st.busy = false
        if (ev.message !== '已取消') {
          appStore.showStatus(`${t('video.failed')}：${ev.message}`, {
            duration: 5000,
            kind: 'error',
          })
        } else {
          appStore.showStatus(t('video.canceled'))
        }
      }
      break
  }
}

function onFileFailed() {
  st.failed++
  console.error(
    `[video] 批量第 ${st.index + 1}/${st.total} 个失败：${st.paths[st.index]}`,
    lastErrorMessage,
  )
  advanceQueue()
}

function advanceQueue() {
  if (st.cancelled) {
    finishBatch(true)
    return
  }
  if (st.index + 1 < st.total) runFile(st.index + 1)
  else finishBatch(false)
}

/** 完成收尾：满进度 + 完成文案停留 600ms（统一处理态）→ 清空选择回到初始态。 */
function flashDone() {
  clearDoneFlash()
  st.doneFlash = true
  st.percent = 100
  doneTimer = setTimeout(() => {
    doneTimer = undefined
    st.doneFlash = false
    st.percent = 0
    resetSelection()
  }, 600)
}

/** 收束整批：单文件保持原文案，多文件汇总（取消不区分）。
 *  全部成功 → toast + 完成闪现 600ms 后清空选择；失败/取消保留列表便于重试。 */
function finishBatch(cancelled: boolean) {
  st.queueActive = false
  st.busy = false
  if (cancelled) {
    st.percent = 0
    appStore.showStatus(t('video.canceled'))
    return
  }
  if (st.total === 1) {
    if (st.failed === 0) {
      appStore.showStatus(t('video.processComplete'))
      flashDone()
    } else {
      st.percent = 0
      appStore.showStatus(`${t('video.failed')}：${lastErrorMessage || t('common.unknownError')}`, {
        duration: 5000,
        kind: 'error',
      })
    }
    return
  }
  if (st.failed === 0) {
    appStore.showStatus(t('video.batchDone', { n: st.done }))
    flashDone()
  } else {
    st.percent = 0
    appStore.showStatus(
      t('video.batchDonePartial', { done: st.done, n: st.total, failed: st.failed }),
      {
        duration: 5000,
        kind: 'error',
      },
    )
  }
}

async function cancelJob() {
  if (st.queueActive) st.cancelled = true
  try {
    await invoke(CMD.videoCancel)
  } catch (e) {
    console.error(e)
  }
}

async function restoreJobStatus() {
  try {
    const snap = await invoke<JobSnapshot>(CMD.videoJobStatus)
    // 队列存活时本模块状态即权威（Channel 持续推送）；仅孤儿任务（队列随页面重载丢失）对齐快照
    if (!st.queueActive) {
      st.busy = snap.busy
      st.percent = snap.lastPercent
    }
  } catch {
    /* ignore */
  }
}

// 跨扩展进入：finder-ext 等经同页 CustomEvent 投递的待处理路径，写入即替换选择。
// 投递与 setActiveExtension 同步发生：watch（immediate 覆盖 LRU 驱逐重挂载时注册晚
// 于写入的场景）先于本视图 activated 执行，setInputs 置位后由 holdSelection 让
// onActivated 的新会话清空放行本次投递。
let holdSelection = false
watch(
  pendingInputPaths,
  (paths) => {
    if (!paths.length) return
    pendingInputPaths.value = []
    // 队列进行中不接受新投递（paths 是队列索引基准，中途替换会错位；实际不可达——面板互斥，防御）
    if (st.busy) return
    // 完成闪现期间到达的新选择取代完成态（否则 600ms 后会把新列表清掉）
    if (st.doneFlash) clearDoneFlash()
    holdSelection = true
    setInputs(paths)
  },
  { immediate: true },
)

// 新会话（搜索 / 工具列表 / 访达跳转进入）才清空未处理的选择；最近使用恢复
// （resume）与内部视图切换保留现场。队列运行中（busy）一律保留进度上下文。
// 同页投递（同步早于 activated）置位 holdSelection：跳转进入不是新会话，放行投递。
// 每次激活刷新核心状态（系统后续装/删 ffmpeg 等外部变化），对齐 proxy onActivated。
onActivated(() => {
  void refreshCore()
  if (st.busy) return
  // 仅 fresh（搜索 / 工具列表 / 访达跳转进入）清空未处理的选择；最近使用恢复 /
  // 内部返回 / 重载首挂载（entryIntent 非 fresh）保留现场。
  if (appStore.entryIntent !== 'fresh') return
  if (holdSelection) {
    holdSelection = false
    return
  }
  resetSelection()
})

onMounted(async () => {
  // 先对齐模式合法格式（config 可能跨模式残留）
  ensureFormatForMode(mode.value)
  // 先挂核心监听再查状态：查询/注册之间若下载恰好完成，ready 事件不会被漏掉导致卡在下载中
  unlistenProgress = await listen<{ received: number; total: number | null }>(
    'video-core-progress',
    (e) => {
      downloadProgress.value = e.payload
      progressStarted.value = true
    },
  )
  unlistenReady = await listen('video-core-ready', () => {
    void refreshCore()
  })
  await refreshCore()
  await restoreJobStatus()
  unlistenJob = await listen<VideoEvent>('video-job-event', (e) => {
    onRunEvent(e.payload, false)
  })
})

onUnmounted(() => {
  unlistenProgress?.()
  unlistenReady?.()
  unlistenJob?.()
})
</script>

<style scoped>
/* 已选清单元数据列：四列固定宽 + 统一左对齐，跨行纵向对齐；列宽贴合内容上限 */
.file-meta {
  display: grid;
  grid-template-columns: 5rem 3.5rem 3rem 4.5rem;
  gap: 1rem;
  flex: none;
}

.file-meta > span {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
