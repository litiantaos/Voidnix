<template>
  <!-- 无根级 pb：以 BaseList（自带 pb-3）收尾，根级再叠 pb 会双倍底部留白（24px） -->
  <div class="archive-view flex flex-col">
    <!-- 已选清单面板（选文件后出现在列表上方；容器同 video / proxy 实时流量面板）：
         空闲 = 已选文件 + 数量 + 清单 + 清空 / 添加（解压单包时为「选择文件」替换）；处理中 = 任务名，进度归文件行尾 -->
    <section v-if="inputs.length > 0" m="x-3" mb="3" p="3" class="soft-card">
      <!-- min-h-7：处理中「清空 / 添加」隐藏后头部保持按钮行高，不塌 12px（28px 按钮 → 16px 文本行） -->
      <div flex items="center" justify="between" gap="3" min-h="7">
        <div flex items="center" gap="2" min-w="0">
          <span text="xs secondary" font="medium" shrink="0">{{ panelTitle }}</span>
          <span v-if="!job.busy && !jobDone" text="xs muted" shrink="0">{{
            t('archive.fileCount', { n: inputs.length })
          }}</span>
        </div>
        <div v-if="!job.busy && !jobDone" flex gap="2">
          <BaseButton @click.stop="clearSelection">{{ t('common.clear') }}</BaseButton>
          <BaseButton
            :icon="mode === 'compress' ? 'i-ri-add-line' : undefined"
            @click.stop="pickSource"
            >{{ mode === 'extract' ? t('common.selectFile') : t('common.add') }}</BaseButton
          >
        </div>
      </div>
      <!-- 行区限高：超过 5 项时只滚清单，头部固定，面板不把表单顶出首屏 -->
      <div ref="fileListRef" mt="2" class="hide-scrollbar max-h-48 overflow-y-auto">
        <div
          v-for="(path, i) in inputs"
          :key="path"
          flex
          items="center"
          gap="2"
          class="py-1"
          :class="{ 'border-t border-divider': i > 0 }"
        >
          <span class="flex-1 min-w-0 truncate" text="sm primary" font="medium" :title="path">{{
            baseName(path)
          }}</span>
          <!-- 解压包元信息（格式 / 条目 / 大小）：压缩源不探测，清单只列名 -->
          <span
            v-if="mode === 'extract' && inputMeta"
            text="xs muted"
            shrink="0"
            whitespace="nowrap"
            >{{ inputMeta }}</span
          >
          <BaseButton
            v-if="!job.busy"
            icon="i-ri-close-line"
            :title="t('archive.removeFile')"
            @click.stop="removeInput(i)"
          />
          <!-- 处理中隐藏移除入口，但保留同宽高占位，清单列与行高不因此跳动 -->
          <div v-else class="h-7 w-7" shrink="0" aria-hidden="true" />
        </div>
      </div>
    </section>

    <BaseSettingsList v-model:selected-index="selectedIndex" :items="items" @execute="onExecute">
      <!-- 文件行（标题 = 当前模式）：解压 = 选择单个压缩包；压缩 = 多选文件 / 文件夹；
           行尾承载主操作与进度 -->
      <template #trailing-source>
        <div v-if="job.busy || jobDone" flex items="center" gap="3">
          <!-- 进度组：条 + 固定百分比槽位（百分比出现/位数变化不推挤进度条）；与取消留宽一档 -->
          <BaseProgressGroup :value="taskProgress" :percent="taskPercent" />
          <BaseButton v-if="job.busy && !jobDone" @click.stop="cancelJob">{{
            t('archive.cancel')
          }}</BaseButton>
        </div>
        <div v-else flex gap="2">
          <BaseButton v-if="inputs.length === 0" @click.stop="pickSource">{{
            t('common.selectFile')
          }}</BaseButton>
          <BaseButton v-else variant="primary" :disabled="!canRun" @click.stop="startJob">{{
            t('common.start')
          }}</BaseButton>
        </div>
      </template>
      <!-- 输出目录行尾：同目录重置 + 另选（解压 / 压缩共用同一槽位，表现与 video / image 一致） -->
      <template #trailing-destDir>
        <div flex gap="2">
          <BaseButton v-if="activeDestDir" :disabled="job.busy" @click.stop="clearDestDir">{{
            t('common.sameFolder')
          }}</BaseButton>
          <BaseButton :disabled="job.busy" @click.stop="chooseDestDir">{{
            t('common.select')
          }}</BaseButton>
        </div>
      </template>
      <template #trailing-name>
        <BaseInput
          v-model="outputName"
          class="w-full"
          :disabled="job.busy"
          @keydown.enter.stop.prevent="startJob"
        />
      </template>
      <template #trailing-password>
        <BaseButton :disabled="job.busy" @click.stop="openPwdDialog">{{
          password ? t('archive.passwordSet') : t('archive.passwordUnset')
        }}</BaseButton>
      </template>
    </BaseSettingsList>

    <!-- 压缩密码弹窗：输入两次确认（均留空 = 清除密码不加密） -->
    <BaseDialog
      v-if="pwdDialog"
      :title="t('archive.password')"
      variant="form"
      size="sm"
      show-footer
      :close-on-confirm="false"
      :ok-label="t('common.confirm')"
      @confirm="confirmPwd"
      @cancel="pwdDialog = false"
    >
      <div flex="~ col" gap="3">
        <div class="form-field">
          <span class="form-label">{{ t('archive.password') }}</span>
          <BaseInput v-model="pwdDraft" type="password" />
        </div>
        <div class="form-field">
          <span class="form-label">{{ t('archive.passwordConfirm') }}</span>
          <BaseInput v-model="pwdDraft2" type="password" @keydown.enter.stop.prevent="confirmPwd" />
        </div>
        <div v-if="pwdError" class="text-xs text-danger">{{ pwdError }}</div>
        <div class="text-xs text-muted">{{ t('archive.passwordDialogHint') }}</div>
      </div>
    </BaseDialog>

    <!-- 解压密码弹窗：点击解压时加密包弹此输入（确定即直接解压；密码不落盘仅会话内复用） -->
    <BaseDialog
      v-if="extractPwdDialog"
      :title="t('archive.password')"
      variant="form"
      size="sm"
      show-footer
      :ok-label="t('common.confirm')"
      @confirm="confirmExtractPwd"
      @cancel="extractPwdDialog = false"
    >
      <div class="form-field">
        <span class="form-label">{{ t('archive.password') }}</span>
        <BaseInput
          v-model="extractPwdDraft"
          type="password"
          @keydown.enter.stop.prevent="confirmExtractPwd"
        />
      </div>
    </BaseDialog>
  </div>
</template>

<script setup lang="ts">
import { computed, nextTick, onActivated, ref, watch } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { useAppStore, withSuppressBlur } from '@/stores/app'
import { useScreenSummary } from '@/composables/useScreenSummary'
import { hideWindow } from '@/utils/tauri'
import { formatDisplayPath, joinMeta } from '@/utils/format'
import { t } from '@/runtime/i18n'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseDialog from '@/components/ui/BaseDialog.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import BaseSettingsList from '@/components/ui/BaseSettingsList.vue'
import BaseProgressGroup from '@/components/ui/BaseProgressGroup.vue'
import { config } from './config'
import { archiveInfo, archivePassword, pendingInputPaths } from './index'
import {
  ARCHIVE_EXTENSIONS,
  baseName,
  defaultArchiveName,
  dirOf,
  formatBytes,
  isArchivePath,
  LEVEL_PRESETS,
  normalizeOutputName,
  FORMAT_LABELS,
  type ArchiveEvent,
  type ArchiveInfo,
  type CompressFormat,
  type CompressResult,
  type ExtractResult,
} from './logic'

const appStore = useAppStore()

type Mode = 'extract' | 'compress'
/** 当前模式：空态即「模式行 + 文件行」的入口选择，选完文件在同一表单就地展开参数（同 video / image） */
const mode = ref<Mode>('extract')
/** 已选输入：解压恒为单个压缩包；压缩为任意文件 / 文件夹（顺序即入包顺序） */
const inputs = ref<string[]>([])
/** 当前压缩包信息（与 entries 二级界面共享）：解压参数行、面板元信息、查看压缩包入口依赖它 */
const info = archiveInfo
/** 列表选中索引：空态首行（模式）；选完文件后落在文件行（回车即主操作，对齐 video 源行语义） */
const selectedIndex = ref(0)

/// 最近使用行副标题：压缩显示源文件（批处理折叠 +N），解压显示包名 + 条目数。
const summaryProvider = () => {
  if (!inputs.value.length) return ''
  if (mode.value === 'compress') {
    const names = inputs.value.map(baseName)
    return names.slice(0, 2).join(' / ') + (names.length > 2 ? ` +${names.length - 2}` : '')
  }
  const i = info.value
  return i
    ? joinMeta([baseName(i.path), `${i.entries.length} ${t('archive.entries')}`])
    : baseName(inputs.value[0])
}
useScreenSummary(summaryProvider)

/** 面板清单滚动容器：追加选择后滚到新增行，替换选择后回顶 */
const fileListRef = ref<HTMLElement | null>(null)

/** 面板行元信息（仅解压：单包 = 格式 / 条目 / 大小 / 截断提示；压缩源不探测，清单只列名） */
const inputMeta = computed(() => {
  const i = info.value
  if (mode.value !== 'extract' || !i) return ''
  return joinMeta([
    FORMAT_LABELS[i.format],
    `${i.entries.length} ${t('archive.entries')}`,
    i.totalSize ? formatBytes(i.totalSize) : '',
    i.truncated ? t('archive.truncatedShort') : '',
  ])
})

// ── 参数（会话级：格式与过滤开关每次新输入重置默认；目录不落盘可重置） ──

/** 解压输出目录：null = 压缩包同目录（默认） */
const destDir = ref<string | null>(null)
/** 压缩输出目录：null = 源文件同目录（默认） */
const compressDestDir = ref<string | null>(null)
/** 当前模式生效的输出目录（行尾重置按钮共用） */
const activeDestDir = computed(() =>
  mode.value === 'compress' ? compressDestDir.value : destDir.value,
)

const format = ref<CompressFormat>('zip')
/** 压缩级别（config 记忆；切成「最快/标准/最小」三档语义） */
const preset = ref(config.level <= 3 ? 1 : config.level >= 8 ? 9 : 6)
const junkFilter = ref(true)
const hiddenFilter = ref(false)
const outputName = ref('')
/** 最近一次自动生成的输出名：仍等于它 = 未被用户改写，来源 / 格式变化时跟随更新 */
let autoName = ''
const password = ref('')

const formatOptions = [
  { label: 'ZIP', value: 'zip' },
  { label: '7Z', value: 'sevenZ' },
]

// ── 任务态（任务名归面板标题，进度归「文件」行尾，同 video / image） ──

/** 任务状态（busy 保持到完成闪现收尾：满进度 + 完成文案 600ms → 揭晓 → 关窗） */
const job = ref({ busy: false })
/** 任务进度百分比（null = 引擎不产出分母——bsdtar / 7z / rar 无进度事件） */
const jobPercent = ref<number | null>(null)
/** 完成闪现标志（面板标题「压缩/解压完成」+ 行尾满进度 600ms） */
const jobDone = ref(false)
/** 任务代次：新输入 / 复位时递增，旧任务的迟到 Channel 事件按代次丢弃 */
let jobSeq = 0
/** 最近一次失败 toast：Channel error 与 invoke reject 双通道同报同一错误，按消息去重 */
let lastErrorToast: { msg: string; at: number } | null = null

/** 面板标题：处理中 = 任务名；完成闪现 = 完成文案；空闲 = 已选文件 */
const panelTitle = computed(() => {
  if (jobDone.value)
    return mode.value === 'compress'
      ? t('archive.compressDoneLabel')
      : t('archive.extractDoneLabel')
  if (job.value.busy)
    return mode.value === 'compress' ? t('archive.compressing') : t('archive.extracting')
  return t('archive.selectedFiles')
})

/** 0 视作尚未产出分母：按不定进度呈现（不假装 0% ） */
const taskProgress = computed<number | null | undefined>(() => {
  if (jobDone.value) return 100
  if (!job.value.busy) return undefined
  return jobPercent.value != null && jobPercent.value > 0 ? jobPercent.value : null
})

/** 行尾百分比：完成闪现 100%；未产出分母不显示数字（进度条走不定进度） */
const taskPercent = computed<number | null>(() => {
  if (jobDone.value) return 100
  if (!job.value.busy || jobPercent.value == null || jobPercent.value <= 0) return null
  return Math.round(jobPercent.value)
})

/** 主操作就绪：压缩需来源 + 名称；解压需包信息就绪（inspect 完成且对应当前输入） */
const canRun = computed(() => {
  if (job.value.busy || jobDone.value) return false
  if (mode.value === 'compress')
    return inputs.value.length > 0 && outputName.value.trim().length > 0
  return !!info.value && inputs.value.length === 1 && info.value.path === inputs.value[0]
})

// ── 表单 ──

type SettingItemT = import('@/types/settings').SettingItem

/** 输出目录行：解压 / 压缩共用同一表现（标题 / 副标题 / 重置 + 选择），避免两处文案漂移。 */
function outputDirItem(): SettingItemT {
  return {
    id: 'destDir',
    title: t('common.outputDir'),
    subtitle: activeDestDir.value
      ? formatDisplayPath(activeDestDir.value)
      : t('common.sameAsSource'),
    icon: 'i-ri-folder-line',
    type: 'custom',
    group: t('archive.group.output'),
  }
}

const items = computed<SettingItemT[]>(() => {
  const list: SettingItemT[] = [
    {
      id: 'mode',
      title: t('archive.mode'),
      // 图标随操作方式跟随（解包 / 打包语义）
      icon: mode.value === 'extract' ? 'i-ri-inbox-unarchive-line' : 'i-ri-inbox-archive-line',
      type: 'select',
      value: mode.value,
      options: [
        { label: t('archive.extract'), value: 'extract' },
        { label: t('archive.compress'), value: 'compress' },
      ],
      update: onModeChange,
      group: t('archive.group.common'),
    },
    {
      id: 'source',
      // 文件行标题 = 当前模式（解压 / 压缩），无副标题
      title: mode.value === 'extract' ? t('archive.extract') : t('archive.compress'),
      icon: mode.value === 'extract' ? 'i-ri-folder-zip-line' : 'i-ri-archive-line',
      type: 'custom',
      group: t('archive.group.common'),
    },
  ]

  // 解压：包信息就绪后展开输出目录与二级界面入口（高级组 = 流水线之外的跳转）
  if (mode.value === 'extract') {
    if (!info.value) return list
    list.push(outputDirItem())
    list.push({
      id: 'browse',
      title: t('archive.browseFiles'),
      icon: 'i-ri-folder-open-line',
      type: 'action',
      // 完成闪现期不再进二级界面：收尾起点已收束子视图，重开会在清空后留下陈旧屏
      action: () => {
        if (!jobDone.value) appStore.openSubview('entries')
      },
      group: t('archive.group.advanced'),
    })
    return list
  }

  // 压缩：选完来源后展开参数 / 输出 / 过滤（空态只留通用入口行）
  if (!inputs.value.length) return list
  list.push(
    {
      id: 'format',
      title: t('archive.format'),
      icon: 'i-ri-file-zip-line',
      type: 'select',
      value: format.value,
      options: formatOptions,
      update: (v) => setFormat(v as CompressFormat),
      group: t('archive.group.params'),
    },
    {
      id: 'level',
      title: t('archive.level'),
      icon: 'i-ri-dashboard-3-line',
      type: 'select',
      value: preset.value,
      options: LEVEL_PRESETS.map((p) => ({ label: t(p.key), value: p.value })),
      update: (v) => {
        preset.value = Number(v)
        config.level = preset.value
      },
      group: t('archive.group.params'),
    },
    {
      id: 'password',
      title: t('archive.password'),
      subtitle: t('archive.passwordHint'),
      icon: 'i-ri-lock-line',
      type: 'custom',
      group: t('archive.group.params'),
    },
    outputDirItem(),
    {
      id: 'name',
      title: t('archive.outputName'),
      icon: 'i-ri-price-tag-3-line',
      type: 'custom',
      group: t('archive.group.output'),
      // 可编辑名称占满行尾可用宽度（长归档名可直接看全）
      trailingGrow: true,
    },
    {
      id: 'junkFilter',
      title: t('archive.junkFilter'),
      subtitle: t('archive.junkFilterHint'),
      icon: 'i-ri-delete-bin-line',
      type: 'toggle',
      value: junkFilter.value,
      update: (v) => {
        junkFilter.value = Boolean(v)
      },
      group: t('archive.group.filter'),
    },
    {
      id: 'hiddenFilter',
      title: t('archive.hiddenFilter'),
      subtitle: t('archive.hiddenFilterHint'),
      icon: 'i-ri-eye-off-line',
      type: 'toggle',
      value: hiddenFilter.value,
      update: (v) => {
        hiddenFilter.value = Boolean(v)
      },
      group: t('archive.group.filter'),
    },
  )
  return list
})

/** 切格式同步输出名（内容格式由请求体决定，扩展名必须跟随，否则 7z 内容会叫 .zip）。 */
function setFormat(v: CompressFormat) {
  if (v === format.value) return
  format.value = v
  if (outputName.value && outputName.value === autoName) applyAutoName(true)
  else if (outputName.value) outputName.value = normalizeOutputName(outputName.value, v)
}

/** 自动输出名：未被用户改写（仍等于上次自动值）时跟随来源 / 格式更新 */
function applyAutoName(force = false) {
  if (!inputs.value.length) return
  const next = defaultArchiveName(inputs.value, format.value)
  if (!force && outputName.value !== autoName) return
  outputName.value = next
  autoName = next
}

// ── 选择 / 移除 ──

/** 文件行「选择文件」：解压 = 单包选择（替换）；压缩 = 选文件 / 文件夹（空则建立清单，已有则追加） */
async function pickSource() {
  if (job.value.busy) return
  if (mode.value === 'extract') await pickArchive()
  else await pickCompressSources()
}

async function pickArchive() {
  await withSuppressBlur(async () => {
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: false,
      canChooseDirectories: false,
      allowedExtensions: [...ARCHIVE_EXTENSIONS],
    })
    if (paths[0]) void loadArchive(paths[0])
    blurActive()
  })
}

async function pickCompressSources() {
  if (job.value.busy) return
  await withSuppressBlur(async () => {
    // allowedExtensions 必传（Rust 侧 Vec 参数无默认值，漏传即参数校验失败）
    const paths = await invoke<string[]>(CMD.pickFiles, {
      allowsMultiple: true,
      canChooseDirectories: true,
      allowedExtensions: [],
    })
    if (paths.length) addSources(paths)
    blurActive()
  })
}

/** 焦点还给列表：下一次回车走行级主操作，不再落到仍聚焦的「选择 / 添加」按钮上重开面板 */
function blurActive() {
  if (document.activeElement instanceof HTMLElement) document.activeElement.blur()
}

/** 替换选择 = 新清单，面板回顶（追加才滚到新增行，对齐 video / image）。 */
function scrollPanelTop() {
  void nextTick(() => {
    if (fileListRef.value) fileListRef.value.scrollTop = 0
  })
}

/** 追加压缩来源（行尾「选择文件」/ 面板「添加」）：去重；首次建立清单时重置参数 */
function addSources(paths: string[]) {
  const known = new Set(inputs.value)
  const added = paths.filter((p, i) => p && !known.has(p) && paths.indexOf(p) === i)
  if (!added.length) return
  const wasEmpty = inputs.value.length === 0
  if (wasEmpty) resetParams()
  inputs.value = [...inputs.value, ...added]
  selectedIndex.value = 1
  applyAutoName(wasEmpty)
  // 限高后新行可能在滚动区外：追加滚到底，首次选择回顶（清单顺序即入包顺序，不重排）
  void nextTick(() => {
    const el = fileListRef.value
    if (el) el.scrollTop = wasEmpty ? 0 : el.scrollHeight
  })
}

/** 解压输入（选包 / 访达投递）：单包 + inspect；失败 toast 并回到空态 */
async function loadArchive(path: string) {
  resetParams()
  mode.value = 'extract'
  const seq = ++inspectSeq
  inputs.value = [path]
  selectedIndex.value = 1
  info.value = null
  scrollPanelTop()
  archivePassword.value = ''
  try {
    const data = await invoke<ArchiveInfo>(CMD.archiveInspect, { path })
    if (seq !== inspectSeq || inputs.value[0] !== path) return
    info.value = data
  } catch (e) {
    if (seq !== inspectSeq || inputs.value[0] !== path) return
    appStore.showStatus(String(e), { kind: 'error' })
    clearSelection()
  }
}

/** 面板逐项移除；清空后回空态（压缩已选清单是入包顺序 / 解压恒为单包） */
function removeInput(index: number) {
  if (job.value.busy) return
  inputs.value = inputs.value.filter((_, i) => i !== index)
  if (!inputs.value.length) {
    clearSelection()
    return
  }
  applyAutoName()
}

// ── 跨扩展投递 / 新会话 ──

/** 跨扩展投递（访达入口）：全归档 → 解压（取首包），其余 → 压缩源；替换当前选择 */
function acceptPaths(paths: string[]) {
  if (!paths.length || job.value.busy) return
  if (paths.every(isArchivePath)) {
    void loadArchive(paths[0])
    return
  }
  resetParams()
  mode.value = 'compress'
  inputs.value = paths
  selectedIndex.value = 1
  info.value = null
  applyAutoName(true)
  scrollPanelTop()
}

/** 模式切换：解压只接受单个压缩包（否则拒绝并留在压缩）；已选清单随模式复用。 */
async function onModeChange(v: string | number) {
  if (job.value.busy) return
  const next = v as Mode
  if (next === mode.value) return
  if (next === 'compress') {
    mode.value = 'compress'
    applyAutoName()
    return
  }
  if (!inputs.value.length) {
    mode.value = 'extract'
    return
  }
  if (inputs.value.length !== 1 || !isArchivePath(inputs.value[0])) {
    appStore.showStatus(t('archive.extractNeedsSingle'), { kind: 'error', duration: 3000 })
    return
  }
  const path = inputs.value[0]
  mode.value = 'extract'
  archivePassword.value = ''
  const seq = ++inspectSeq
  info.value = null
  try {
    const data = await invoke<ArchiveInfo>(CMD.archiveInspect, { path })
    if (seq !== inspectSeq || mode.value !== 'extract') return
    info.value = data
  } catch (e) {
    if (seq !== inspectSeq || mode.value !== 'extract') return
    // 切归失败：退回压缩语义，保留已选来源
    mode.value = 'compress'
    applyAutoName()
    appStore.showStatus(String(e), { kind: 'error' })
  }
}

// ── 输出目录 ──

async function chooseDestDir() {
  if (job.value.busy) return
  await withSuppressBlur(async () => {
    const selected = await invoke<string>(CMD.pickDirectory)
    if (!selected) return
    if (mode.value === 'compress') compressDestDir.value = selected
    else destDir.value = selected
  })
}

/** 恢复为默认目录（解压 = 压缩包同目录 / 压缩 = 源文件同目录） */
function clearDestDir() {
  if (job.value.busy) return
  if (mode.value === 'compress') compressDestDir.value = null
  else destDir.value = null
}

// ── 密码弹窗 ──

const pwdDialog = ref(false)
const pwdDraft = ref('')
const pwdDraft2 = ref('')
const pwdError = ref('')

function openPwdDialog() {
  if (job.value.busy) return
  pwdDraft.value = ''
  pwdDraft2.value = ''
  pwdError.value = ''
  pwdDialog.value = true
}

function confirmPwd() {
  const a = pwdDraft.value
  const b = pwdDraft2.value
  if (!a && !b) {
    // 清除密码（不加密）
    password.value = ''
    pwdDialog.value = false
    return
  }
  if (a !== b) {
    pwdError.value = t('archive.passwordMismatch')
    return
  }
  password.value = a
  pwdDialog.value = false
}

// 解压密码弹窗（加密包点击解压时弹此输入；确定即直接解压）
const extractPwdDialog = ref(false)
const extractPwdDraft = ref('')

function confirmExtractPwd() {
  if (!extractPwdDraft.value) return
  archivePassword.value = extractPwdDraft.value
  extractPwdDialog.value = false
  void runExtract()
}

// ── 执行 ──

/** 文件行回车 = 行尾主操作（同按钮守卫）：处理中 → 取消；完成闪现 / 未就绪不响应；未选 → 选择 */
function onSourceAction() {
  if (jobDone.value) return
  if (job.value.busy) {
    void cancelJob()
    return
  }
  if (!inputs.value.length) {
    void pickSource()
    return
  }
  if (canRun.value) startJob()
}

function startJob() {
  if (!canRun.value) return
  if (mode.value === 'compress') void runCompress()
  else void runExtract()
}

function onExecute(item: SettingItemT) {
  if (jobDone.value) return
  if (item.id === 'source') {
    onSourceAction()
    return
  }
  // 输出目录行回车 = 另选目录（与行尾按钮同动作）
  if (item.id === 'destDir') {
    if (!job.value.busy) void chooseDestDir()
    return
  }
  // 密码行回车 = 打开密码弹窗（与行尾按钮同动作）
  if (item.id === 'password') openPwdDialog()
}

function beginJob() {
  job.value = { busy: true }
  jobPercent.value = null
  jobDone.value = false
  lastErrorToast = null
}

function onEvent(ev: ArchiveEvent, seq: number) {
  if (seq !== jobSeq) return
  // done 不在此处理：busy 保持到完成闪现收尾（满进度 + 完成文案 → 揭晓 → 关窗）结束
  if (ev.type === 'progress') {
    // 完成收尾期间（满进度 + 完成文案）迟到的 progress 不再回退进度
    if (!jobDone.value) jobPercent.value = ev.percent
  } else if (ev.type === 'error') {
    job.value = { busy: false }
    jobPercent.value = null
    jobDone.value = false
    // 密码类失败清空会话密码：下次解压重新弹窗输入
    if (ev.message.includes('密码')) archivePassword.value = ''
    if (ev.message === '已取消') appStore.showStatus(t('archive.cancelled'))
    else toastFailure(ev.message)
  }
}

/** 失败 toast 去重：同一任务里 Channel error 先到、invoke reject 后到（或反之）只报一次 */
function toastFailure(msg: string) {
  const now = performance.now()
  if (lastErrorToast?.msg === msg && now - lastErrorToast.at < 1000) return
  lastErrorToast = { msg, at: now }
  appStore.showStatus(msg, { duration: 5000, kind: 'error' })
}

/** 失败兜底上报：invoke reject 与 Channel error 双通道同报同一错误（按消息去重） */
function reportFailure(e: unknown, seq: number) {
  if (seq !== jobSeq) return
  const msg = String(e)
  if (msg === '已取消') return
  if (msg.includes('密码')) archivePassword.value = ''
  toastFailure(msg)
}

/** 完成收尾：满进度 + 完成文案停留 600ms（统一处理态）→ 揭晓输出并关窗 → 清空选择回空态 */
async function finishJob(target: string, seq: number) {
  jobDone.value = true
  jobPercent.value = 100
  // 完成即收束子视图：entries 屏数据随后被清空，否则陈旧屏（空条目树）会经最近使用恢复出来。
  // 仅窗口可见时收起——关闭子视图会回焦搜索框，隐藏窗口上聚焦可能触发应用自我激活
  //（后台完成时保留子视图现场，由下次唤起的主快捷键 resetHome 收口）。
  if (document.hasFocus() && appStore.activeSubview === 'entries') appStore.closeSubview()
  await sleep(600)
  if (seq !== jobSeq) return
  await invoke(CMD.revealInFinder, { path: target }).catch(() => {})
  hideWindow()
  // 窗口已隐藏，静默复位状态供下次进入
  job.value = { busy: false }
  jobPercent.value = null
  jobDone.value = false
  clearSelection()
}

function sleep(ms: number) {
  return new Promise((r) => setTimeout(r, ms))
}

async function runCompress() {
  if (!canRun.value || !inputs.value.length) return
  // 默认源文件同目录；compressDestDir 为用户显式另选（可重置回同目录），不再弹目录选择面板
  const dir = compressDestDir.value ?? dirOf(inputs.value[0])
  const name = normalizeOutputName(outputName.value.trim(), format.value)
  outputName.value = name
  beginJob()
  const seq = ++jobSeq
  const channel = new Channel<ArchiveEvent>()
  channel.onmessage = (ev) => onEvent(ev, seq)
  try {
    const result = await invoke<CompressResult>(CMD.archiveCompress, {
      request: {
        inputPaths: inputs.value,
        outputPath: `${dir}/${name}`,
        format: format.value,
        level: preset.value,
        junkFilter: junkFilter.value,
        hiddenFilter: hiddenFilter.value,
        password: password.value || null,
      },
      onEvent: channel,
    })
    if (seq !== jobSeq) return
    appStore.showStatus(
      joinMeta([
        t('archive.compressDone', {
          n: result.fileCount,
          size: formatBytes(result.sizeBytes),
        }),
        result.skippedJunk ? t('archive.junkSkipped', { n: result.skippedJunk }) : '',
      ]),
    )
    await finishJob(result.outputPath, seq)
  } catch (e) {
    if (seq !== jobSeq) return
    job.value = { busy: false }
    jobPercent.value = null
    reportFailure(e, seq)
  }
}

async function runExtract() {
  if (!canRun.value || !info.value) return
  // 加密包且未输过密码：弹窗输入，确定后经 confirmExtractPwd 续跑本函数直接解压
  if (info.value.encrypted && !archivePassword.value) {
    extractPwdDraft.value = ''
    extractPwdDialog.value = true
    return
  }
  const path = info.value.path
  const dest = destDir.value ?? dirOf(path)
  beginJob()
  const seq = ++jobSeq
  const channel = new Channel<ArchiveEvent>()
  channel.onmessage = (ev) => onEvent(ev, seq)
  try {
    const result = await invoke<ExtractResult>(CMD.archiveExtract, {
      request: {
        archivePath: path,
        destDir: dest,
        selected: null,
        password: info.value.encrypted && archivePassword.value ? archivePassword.value : null,
      },
      onEvent: channel,
    })
    if (seq !== jobSeq) return
    appStore.showStatus(
      joinMeta([
        t('archive.extractDone', { n: result.fileCount }),
        result.skippedUnsafe ? t('archive.skippedUnsafe', { n: result.skippedUnsafe }) : '',
      ]),
    )
    await finishJob(result.outputDir, seq)
  } catch (e) {
    if (seq !== jobSeq) return
    job.value = { busy: false }
    jobPercent.value = null
    reportFailure(e, seq)
  }
}

async function cancelJob() {
  await invoke(CMD.archiveCancel)
}

// ── 复位 ──

/** 清空选择（完成收尾 / 移除最后一项）：连同包信息、自动名与会话密码 */
function clearSelection() {
  inspectSeq++
  inputs.value = []
  selectedIndex.value = 0
  info.value = null
  archivePassword.value = ''
  outputName.value = ''
  autoName = ''
}

/** 参数复位（新输入 / 新会话）：格式与过滤开关不落盘，输出目录会话级可重置 */
function resetParams() {
  format.value = 'zip'
  junkFilter.value = true
  hiddenFilter.value = false
  password.value = ''
  destDir.value = null
  compressDestDir.value = null
  outputName.value = ''
  autoName = ''
  pwdDialog.value = false
  extractPwdDialog.value = false
}

/** 新会话复位（模式保留，同 video / image） */
function reset() {
  jobSeq++
  job.value = { busy: false }
  jobPercent.value = null
  jobDone.value = false
  lastErrorToast = null
  clearSelection()
  resetParams()
}

/** inspect 代次：换包 / 清空后旧请求不回灌（模式切换与选包共用） */
let inspectSeq = 0

// ── 跨扩展投递 / 新会话（置于末尾：immediate watch 在 setup 内同步消费投递，全部状态须已就绪） ──

// 投递与 setActiveExtension 同步发生：view 活跃时 watch 同帧消费，LRU 驱逐重挂载经 immediate 补齐。
// holdSelection：本次激活是投递，不算新会话（onActivated 的 fresh 重置放行一次）。
let holdSelection = false
watch(
  pendingInputPaths,
  (paths) => {
    if (!paths.length) return
    pendingInputPaths.value = []
    holdSelection = true
    // 投递未触发激活（本视图已激活）时本帧内即清零，避免残留标记吞掉下一次 fresh 重置
    void nextTick(() => {
      holdSelection = false
    })
    acceptPaths(paths)
  },
  { immediate: true },
)

// 新会话（搜索 / 工具列表进入）清空现场；最近使用恢复 / 子视图往返保留（同 video / image 语义）。
// 处理中一律保留进度上下文。
onActivated(() => {
  if (job.value.busy) return
  if (appStore.entryIntent !== 'fresh') return
  if (holdSelection) {
    holdSelection = false
    return
  }
  reset()
})
</script>
