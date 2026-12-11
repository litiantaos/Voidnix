<template>
  <div flex="~ col">
    <BaseEmptyState v-if="error" icon="i-ri-error-warning-line" tone="danger" :title="error" />

    <!-- 加载态仅在无数据时接管：重激活重拉期间保留 KeepAlive 缓存列表，防闪 spinner -->
    <BaseEmptyState v-else-if="loading && !status" :loading="true" />

    <template v-else-if="status">
      <BaseList
        :items="listItems"
        v-model:selected-index="selectedIndex"
        :group-field="packageGroup"
        :group-title="groupTitle"
        @execute="onExecute"
      >
        <template #item="{ item }">
          <!-- Homebrew 状态行 -->
          <BaseListItem
            v-if="item.type === 'status'"
            icon="i-ri-cup-fill"
            icon-wrapper-class="fill-mist"
            title="Homebrew"
          >
            <template #subtitle>
              <BaseMeta>
                <span v-if="status.version" text="muted" font="mono" shrink="0"
                  >v{{ status.version }}</span
                >
                <span text="secondary" shrink="0">{{ formulaCount }} formula</span>
                <span text="secondary" shrink="0">{{ caskCount }} cask</span>
                <span v-if="pendingOutdatedCount > 0" text="warning" font="medium" shrink="0">{{
                  t('homebrew.updates', { count: pendingOutdatedCount })
                }}</span>
              </BaseMeta>
            </template>
            <!-- 运行中：按钮只报总数进度——升级步骤显示「完成数/总数」计数（包名不滚动进按钮，
                 逐包进度归包行行尾条），其余步骤显示步骤名（后台元数据刷新同位「刷新列表」） -->
            <template v-if="status.has_update || refreshing" #trailing>
              <BaseButton
                icon="i-ri-arrow-up-circle-line"
                :loading="running"
                @click.stop="run('update_upgrade')"
              >
                {{ updateButtonLabel }}
              </BaseButton>
            </template>
          </BaseListItem>

          <!-- 服务行 -->
          <BaseListItem
            v-else-if="item.type === 'service'"
            :title="item.name"
            :tone="item.status === 'started' ? 'accent' : undefined"
          >
            <template #subtitle>
              <span
                text="xs"
                shrink="0"
                :class="item.status === 'started' ? 'text-success' : 'text-muted'"
              >
                {{ serviceStatusText(item.status) }}
              </span>
            </template>
            <template #trailing>
              <div flex gap="1">
                <BaseButton
                  v-if="item.status !== 'started'"
                  icon="i-ri-play-circle-line"
                  :disabled="running"
                  :title="t('homebrew.start')"
                  @click.stop="runService('services_start', item.name)"
                />
                <BaseButton
                  v-if="item.status === 'started'"
                  icon="i-ri-stop-circle-line"
                  :disabled="running"
                  :title="t('homebrew.stop')"
                  @click.stop="runService('services_stop', item.name)"
                />
                <BaseButton
                  icon="i-ri-restart-line"
                  :disabled="running"
                  :title="t('homebrew.restart')"
                  @click.stop="runService('services_restart', item.name)"
                />
              </div>
            </template>
          </BaseListItem>

          <!-- 包行 -->
          <BaseListItem v-else :title="item.name">
            <template #subtitle>
              <BaseMeta class="flex-1 min-w-0">
                <span
                  text="xs"
                  font="mono"
                  shrink="0"
                  :class="item.outdated ? 'text-warning' : 'text-muted'"
                >
                  {{ item.version }}<span v-if="item.outdated"> -> {{ item.new_version }}</span>
                </span>
                <span v-if="item.desc" text="xs muted" class="flex-1 min-w-0 truncate">{{
                  item.desc
                }}</span>
              </BaseMeta>
            </template>
            <!-- 逐包进度（并行下载下多行可同时在途）：在途项行尾进度条——percent 已知时
                 确定进度 + 百分比数字，未知（未报总量/校验中）跑马；🍺 完成即撤条并
                 脱离置顶组回正常位（见 packageItem）；行尾槽不改行高，进度出现不推挤列表 -->
            <template v-if="item.upgradeState" #trailing>
              <div class="flex shrink-0 gap-1.5 w-20 items-center">
                <span
                  v-if="item.progress?.percent != null"
                  text="xs muted"
                  font="mono"
                  class="text-right shrink-0 w-8"
                  >{{ Math.round(item.progress.percent) }}%</span
                >
                <div flex="1" min-w="0">
                  <BaseProgress :value="item.progress?.percent ?? null" />
                </div>
              </div>
            </template>
          </BaseListItem>
        </template>
      </BaseList>

      <BaseEmptyState
        v-if="listItems.length === 0"
        :icon="hasQuery ? 'i-ri-search-eye-line' : 'i-ri-inbox-line'"
        :title="hasQuery ? t('homebrew.noMatch') : t('homebrew.noInstalled')"
      />
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onActivated, onUnmounted } from 'vue'
import { invoke, Channel } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { CMD } from '@/commands'
import { isTauri } from '@/utils/tauri'
import { useAppStore } from '@/stores/app'
import { t } from '@/runtime/i18n'
import BaseList from '@/components/ui/BaseList.vue'
import BaseListItem from '@/components/ui/BaseListItem.vue'
import BaseMeta from '@/components/ui/BaseMeta.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseEmptyState from '@/components/ui/BaseEmptyState.vue'
import BaseProgress from '@/components/ui/BaseProgress.vue'

interface InstalledPackage {
  name: string
  kind: string
  desc: string
  version: string
  new_version: string
}
interface BrewStatus {
  version: string
  packages: InstalledPackage[]
  has_update: boolean
  /** 元数据陈旧，后台 brew update 进行中（完成经 brew-run-done 驱动重拉） */
  refreshing: boolean
}
interface DownloadProgress {
  name: string
  /** 0-100；null = 未知总量（在途未报尺寸 / Verifying）→ 不定进度 */
  percent: number | null
  fetched: number | null
  total: number | null
  phase: string
}
interface BrewEvent {
  kind: string
  text: string
  /** kind=progress 的结构化载荷（brew TTY 下载行解析），其余 kind 无 */
  progress?: DownloadProgress
}
interface BrewService {
  name: string
  status: string
}
interface BrewRunState {
  operation: string
  step: string
}
type ListItem =
  | { type: 'status'; id: '__status__'; kind: '__status__' }
  | { type: 'service'; id: string; kind: '__service__'; name: string; status: string }
  | {
      type: 'package'
      id: string
      kind: string
      name: string
      desc: string
      version: string
      new_version: string
      outdated: boolean
      /** 升级逐包进度：仅在途（已启动未完成）有值，行尾条；完成项撤条回正常位，不再有状态 */
      upgradeState?: 'active'
      /** 在途下载进度（percent null = 不定进度跑马）；无条目时 undefined 同 null */
      progress?: DownloadProgress | null
    }

const appStore = useAppStore()
const status = ref<BrewStatus | null>(null)
const services = ref<BrewService[]>([])
// 初值 true：首帧即 loading 态（onActivated 的 IPC 往返前不闪空白帧）
const loading = ref(true)
const error = ref('')
const running = ref(false)
const runningStep = ref('')
const runningOperation = ref('')
/** 升级步骤的逐包进度集（brew 下载可并行，多包可同时在途，禁止单值「当前包」模型）：
 *  upgrading = 已见启动行未见 🍺，upgraded = 已见 🍺 完成行（均存归一化短名，与列表行匹配） */
const upgradingPackages = ref<Set<string>>(new Set())
const upgradedPackages = ref<Set<string>>(new Set())
/** 升级/更新步骤的逐对象下载进度（PTY 路径 progress 事件）：归一化短名 → 载荷。
 *  percent null = 不定进度；✔︎ 下载完成行撤条目（pour 阶段回跑马，字节并入
 *  `completedBytes` 保聚合单调）；run 结束整体清零 */
const packageProgress = ref<Map<string, DownloadProgress>>(new Map())
/** 本步骤内已完成下载的累计字节（聚合单调性，见 `downloadPercent`） */
const completedBytes = ref({ fetched: 0, total: 0 })
const refreshing = ref(false)
const selectedIndex = ref(0)

const stepLabels = computed<Record<string, string>>(() => ({
  update: t('homebrew.step.update'),
  upgrade: t('homebrew.step.upgrade'),
  cleanup: t('homebrew.step.cleanup'),
  autoremove: t('homebrew.step.autoremove'),
  uninstall: t('homebrew.step.uninstall'),
  'services start': t('homebrew.step.servicesStart'),
  'services stop': t('homebrew.step.servicesStop'),
  'services restart': t('homebrew.step.servicesRestart'),
}))

/** 更新按钮文案：空闲「更新」；运行中优先报下载字节聚合百分比（update 拉元数据 /
 *  upgrade 拉瓶，已知总量的在途条目聚合）；无下载在途时升级步骤报「完成数/总数」计数
 *  （逐包进度归行尾条，按钮不滚动包名；计数未知——重挂载恢复态无逐包集——回落步骤名），
 *  其余步骤与服务操作显示步骤名 / 处理中（后台元数据刷新经 step=update 同样落「刷新列表」） */
const updateButtonLabel = computed(() => {
  if (!running.value) return t('homebrew.update')
  const pct = downloadPercent.value
  if (pct != null) return `${pct}%`
  if (
    runningOperation.value === 'update_upgrade' &&
    runningStep.value === 'upgrade' &&
    outdatedCount.value > 0 &&
    (upgradingPackages.value.size > 0 || upgradedPackages.value.size > 0)
  ) {
    return `${upgradeDone.value}/${outdatedCount.value}`
  }
  return stepLabels.value[runningStep.value] || t('homebrew.processing')
})

/** 下载字节聚合：已完成条目的累计字节 + 已知总量的在途条目之和。**单调不回跳**
 *  （大包 ✔︎ 完成撤条目后其字节并入累计，聚合不从 90% 跳回 50%）；无可量化在途条目
 *  （映射空或全部未知总量）时为 null → 回落完成计数 / 步骤名 */
const downloadPercent = computed(() => {
  if (packageProgress.value.size === 0) return null
  let fetched = completedBytes.value.fetched
  let total = completedBytes.value.total
  for (const p of packageProgress.value.values()) {
    if (p.fetched != null && p.total != null && p.total > 0) {
      fetched += p.fetched
      total += p.total
    }
  }
  return total > 0 ? Math.floor((fetched / total) * 100) : null
})

const hasQuery = computed(() => appStore.searchQuery.trim().length > 0)

const formulaCount = computed(
  () => status.value?.packages.filter((p) => p.kind === 'formula').length ?? 0,
)
const caskCount = computed(
  () => status.value?.packages.filter((p) => p.kind === 'cask').length ?? 0,
)
const outdatedCount = computed(
  () => (status.value?.packages ?? []).filter((p) => p.new_version).length,
)

/** 状态行「N 项可更新」口径：已升级完成的包即时退出待更新计数（未更新时与总数一致） */
const pendingOutdatedCount = computed(
  () =>
    (status.value?.packages ?? []).filter(
      (p) => p.new_version && !upgradedPackages.value.has(p.name),
    ).length,
)

/** 完成计数：仅计列表内过期包名（依赖重装等列表外 🍺 不入总数比，上限为总数） */
const upgradeDone = computed(() => {
  const outdated = (status.value?.packages ?? []).filter((p) => p.new_version)
  if (outdated.length === 0) return 0
  return outdated.filter((p) => upgradedPackages.value.has(p.name)).length
})

function resetUpgradeProgress() {
  upgradingPackages.value = new Set()
  upgradedPackages.value = new Set()
  packageProgress.value = new Map()
  completedBytes.value = { fetched: 0, total: 0 }
}

/** progress 事件落库（Rust 侧已按整数百分比/阶段变化节流，此处直接应用） */
function applyProgress(p?: DownloadProgress) {
  if (!p) return
  const name = shortPackageName(p.name)
  const next = new Map(packageProgress.value)
  next.set(name, p)
  packageProgress.value = next
}

/** 撤条目：✔︎ 下载完成行后进入 pour 阶段，该包回不定进度跑马；已知总量的字节
 *  并入累计（downloadPercent 聚合不随撤条目回跳） */
function clearPackageProgress(name: string) {
  const entry = packageProgress.value.get(name)
  if (!entry) return
  const next = new Map(packageProgress.value)
  next.delete(name)
  packageProgress.value = next
  if (entry.fetched != null && entry.total != null && entry.total > 0) {
    completedBytes.value = {
      fetched: completedBytes.value.fetched + entry.fetched,
      total: completedBytes.value.total + entry.total,
    }
  }
}

function markUpgrading(name: string) {
  if (upgradedPackages.value.has(name) || upgradingPackages.value.has(name)) return
  upgradingPackages.value = new Set(upgradingPackages.value).add(name)
}

function markUpgraded(name: string) {
  if (upgradedPackages.value.has(name)) return
  upgradedPackages.value = new Set(upgradedPackages.value).add(name)
  if (upgradingPackages.value.has(name)) {
    const next = new Set(upgradingPackages.value)
    next.delete(name)
    upgradingPackages.value = next
  }
}

const filteredPackages = computed(() => {
  const pkgs = status.value?.packages ?? []
  const q = appStore.searchQuery.trim().toLowerCase()
  if (!q) return pkgs
  return pkgs.filter((p) => p.name.toLowerCase().includes(q))
})

// 有更新的包置顶成组（紧跟状态行，与「N 更新」摘要呼应），不重复留在 formula/cask 组；
// 已升级完成的包脱离置顶组、回当前组正常位（见 packageItem 的完成态口径）
const outdatedItems = computed<ListItem[]>(() =>
  filteredPackages.value
    .filter((p) => p.new_version && !upgradedPackages.value.has(p.name))
    .map((p) => packageItem(p)),
)
const currentItems = computed<ListItem[]>(() =>
  filteredPackages.value
    .filter((p) => !p.new_version || upgradedPackages.value.has(p.name))
    .map((p) => packageItem(p)),
)

function packageItem(p: InstalledPackage): ListItem {
  // 🍺 已完成：以目标版本即时回正常项（版本号转 muted、撤行尾条）；在途：保留橙色
  // 版本与置顶位，行尾进度条（下载 percent 已知时确定进度 + 百分比数字，未知跑马）；
  // 未启动与未更新包不带任何升级状态
  const done = upgradedPackages.value.has(p.name)
  const active = !done && upgradingPackages.value.has(p.name)
  return {
    type: 'package',
    id: `${p.kind}:${p.name}`,
    kind: p.kind,
    name: p.name,
    desc: p.desc,
    version: done && p.new_version ? p.new_version : p.version,
    new_version: done ? '' : p.new_version,
    outdated: !!p.new_version && !done,
    upgradeState: active ? 'active' : undefined,
    progress: active ? (packageProgress.value.get(p.name) ?? null) : undefined,
  }
}

const listItems = computed<ListItem[]>(() => {
  // 查询模式：仅过滤后的包（可更新组仍置顶）
  if (hasQuery.value) return [...outdatedItems.value, ...currentItems.value]
  const serviceItems: ListItem[] = services.value.map((s) => ({
    type: 'service',
    id: `svc:${s.name}`,
    kind: '__service__',
    name: s.name,
    status: s.status,
  }))
  return [
    { type: 'status', id: '__status__', kind: '__status__' },
    ...outdatedItems.value,
    ...serviceItems,
    ...currentItems.value,
  ]
})

/// 分组键：有更新的包归「可更新」组置顶；kind 字段保留真实值（formula/cask）供详情使用
function packageGroup(item: ListItem): string {
  return item.type === 'package' && item.outdated ? '__outdated__' : item.kind
}

function groupTitle(g: string): string {
  if (g === '__status__') return ''
  if (g === '__outdated__') return t('homebrew.outdatedGroup')
  if (g === '__service__') return t('homebrew.services')
  return g === 'cask' ? 'Casks' : 'Formulae'
}

function serviceStatusText(status: string): string {
  if (status === 'started') return t('homebrew.running')
  if (status === 'stopped') return t('homebrew.stopped')
  if (status === 'error') return t('homebrew.error')
  return status
}

watch(listItems, (list) => {
  if (selectedIndex.value >= list.length) selectedIndex.value = 0
})

// 拉取竞态守卫：重挂载恢复态的拉取与 brew-run-done 重拉可能并发，仅最新一轮可落盘
let fetchSeq = 0

async function fetchStatus() {
  if (!isTauri) return
  const seq = ++fetchSeq
  loading.value = true
  error.value = ''
  try {
    const [s, svc] = await Promise.all([
      invoke<BrewStatus>(CMD.brewStatus),
      invoke<BrewService[]>(CMD.brewServices).catch(() => [] as BrewService[]),
    ])
    if (seq !== fetchSeq) return
    status.value = s
    services.value = svc
    refreshing.value = s.refreshing
    if (s.refreshing && !running.value) {
      // 后台 brew update 在途（本次拉取刚发起）：进入运行态（按钮旋转禁用），完成事件统一重拉；
      // 已在运行态（重挂载恢复）则不覆盖现有 step
      running.value = true
      runningStep.value = 'update'
    }
  } catch (e) {
    if (seq === fetchSeq) error.value = String(e ?? t('common.unknownError'))
  } finally {
    if (seq === fetchSeq) loading.value = false
  }
}

/** tap 全限定名归一化为短名，与列表（parse_outdated 同口径）一致 */
function shortPackageName(name: string): string {
  return name.split('/').pop() ?? name
}

/** 在途行 → 包名集（可多包：并行下载队列表头一次列全）：
 *  - `==> Fetching downloads for: a, b and c`（新版下载队列汇总表头，全量在途）
 *  - `✔︎ Bottle|Cask|Formula <name> (<ver>)`（下载队列单包下载完成行，非 tty 管道下落盘；
 *    Bottle Manifest 同形，name 段直接取包名——其余 Resource/Patch 名非包名不取）
 *  - `==> Pouring name--ver`（旧式 formula 解包行）
 *  - `==> Downloading .../<name>/blobs/...`（旧式 ghcr 下载行，下载先于 Pouring）
 *  - `==> Upgrading [Cask] name`（滤掉「N outdated packages:」表头的数字首 token）
 *  - `==> Installing Cask name`（旧式 cask 安装行） */
function upgradingPackagesFrom(line: string): string[] {
  let m = /^==> Fetching downloads for: (.+)$/.exec(line)
  if (m) {
    return m[1]!
      .split(/,\s*|\s+and\s+/)
      .map((n) => shortPackageName(n.trim()))
      .filter(Boolean)
  }
  m = /^\u2714\uFE0E?\s+(?:Bottle(?: Manifest)?|Cask|Formula)\s+(\S+)\s+\(/.exec(line)
  if (m) return [shortPackageName(m[1]!)]
  m = /^==> Pouring (.+?)--/.exec(line)
  if (m) return [shortPackageName(m[1]!)]
  m = /^==> Downloading \S*\/([^/\s]+)\/blobs\//.exec(line)
  if (m) return [shortPackageName(m[1]!)]
  m = /^==> Upgrading(?: Cask)? (\S+)/.exec(line)
  if (m && !/^\d/.test(m[1]!)) return [shortPackageName(m[1]!)]
  m = /^==> Installing Cask (\S+)/.exec(line)
  if (m) return [shortPackageName(m[1]!)]
  return []
}

/** 🍺 完成行 → 包名：新式 formula 为 `🍺  /opt/homebrew/Cellar/<name>/<ver>: ...`（路径段取名），
 *  旧式 formula `🍺  <name> <old> -> <new> ...` 与 cask `🍺  <name> was successfully upgraded!`
 *  首 token 即包名（tap 全限定名归一化短名） */
function upgradedPackageFrom(line: string): string | null {
  if (!line.startsWith('🍺')) return null
  const cellar = /\/Cellar\/([^/\s]+)\//.exec(line)
  if (cellar) return cellar[1]!
  const token = line.slice('🍺'.length).trimStart().split(/\s+/, 1)[0]
  return token ? shortPackageName(token) : null
}

async function run(operation: string) {
  if (!isTauri || running.value) return
  running.value = true
  runningStep.value = ''
  runningOperation.value = operation
  resetUpgradeProgress()
  const channel = new Channel<BrewEvent>()
  channel.onmessage = (e: BrewEvent) => {
    if (e.kind === 'step') {
      runningStep.value = e.text
      // 步骤切换：清上一步下载残留（如 update 步的 JSON API 元数据条目——其名不匹配
      // ✔︎ 行解析、不会被逐个撤除）与累计字节，聚合语义归属当前步骤
      packageProgress.value = new Map()
      completedBytes.value = { fetched: 0, total: 0 }
    } else if (e.kind === 'progress') {
      // 下载进度（update 拉元数据 / upgrade 拉瓶，对象名非包者只汇入按钮聚合）
      applyProgress(e.progress)
    } else if (e.kind === 'line' && runningStep.value === 'upgrade') {
      // 🍺 行 = 该包升级完成（撤条脱离置顶组回正常位）；其余启动行入在途集
      // （并行下载下可多包同时在途，各归各行行尾条，互不覆盖）；✔︎ 下载完成行
      // 同时撤该包百分比条目（下载环节结束，pour 阶段回跑马）
      const doneName = upgradedPackageFrom(e.text)
      if (doneName) {
        markUpgraded(doneName)
      } else {
        for (const name of upgradingPackagesFrom(e.text)) {
          markUpgrading(name)
          clearPackageProgress(name)
        }
      }
    }
  }

  try {
    await invoke(CMD.brewRun, { operation, onEvent: channel })
    // 先等重拉落盘再由 finally 清运行态：期间保持旋转与旧步骤文案防按钮闪「更新」再消失
    // （旧状态 has_update 仍为真、按钮可见时 running=false 会立刻翻「更新」可点）
    await fetchStatus()
    appStore.showStatus(t('homebrew.updateDone'))
  } catch (e) {
    appStore.showStatus(String(e ?? t('common.unknownError')), { kind: 'error' })
  } finally {
    running.value = false
    runningStep.value = ''
    runningOperation.value = ''
    resetUpgradeProgress()
  }
}

async function runService(operation: string, name: string) {
  if (!isTauri || running.value) return
  running.value = true
  runningStep.value = ''
  const channel = new Channel<BrewEvent>()
  channel.onmessage = (e: BrewEvent) => {
    if (e.kind === 'step') runningStep.value = e.text
  }

  try {
    await invoke(CMD.brewRun, { operation, target: name, onEvent: channel })
    services.value = await invoke<BrewService[]>(CMD.brewServices).catch(() => [] as BrewService[])
    const actionMap: Record<string, string> = {
      start: t('homebrew.start'),
      stop: t('homebrew.stop'),
      restart: t('homebrew.restart'),
    }
    const action = operation.replace('services_', '')
    appStore.showStatus(`${actionMap[action] ?? action} ${name}`)
  } catch (e) {
    appStore.showStatus(String(e ?? t('common.unknownError')), { kind: 'error' })
  } finally {
    running.value = false
    runningStep.value = ''
  }
}

function openDetail(target: { name: string; kind: string; version: string; desc: string }) {
  sessionStorage.setItem('homebrew:detail', JSON.stringify(target))
  appStore.openSubview('detail', false)
}

function onExecute(item: ListItem) {
  if (item.type === 'status') {
    if (status.value?.has_update && !running.value) run('update_upgrade')
    return
  }
  if (item.type === 'service') {
    // 服务行也是包：回车/双击进入包详情（与包行一致），启停/重启走行内按钮
    const pkg = status.value?.packages.find((p) => p.name === item.name)
    openDetail({
      name: item.name,
      kind: pkg?.kind ?? 'formula',
      version: pkg?.version ?? '',
      desc: pkg?.desc ?? '',
    })
    return
  }
  openDetail({ name: item.name, kind: item.kind, version: item.version, desc: item.desc })
}

// KeepAlive 缓存下重进走 onActivated 而非 onMounted，数据拉取统一收口于此（缓存容量见 LIMITS.maxCachedViews）
let unlistenDone: (() => void) | null = null
// brew-run-done 已触发标记：事件与 invoke 响应投递通道不同、无顺序保证，查询返回过期
// Some（操作在 Rust 侧读取后结束、done 先于响应到达）时丢弃恢复，防运行态卡死
let doneSeen = false

async function ensureDoneListener() {
  if (unlistenDone) return
  // 常驻到组件卸载：先注册监听再查状态，消除「查询返回 Some → 操作恰在此间隙结束 → 事件无人接收」的 TOCTOU 竞态
  unlistenDone = await listen<BrewRunState | null>('brew-run-done', async () => {
    doneSeen = true
    // 先重拉落盘再清运行态（同 run() 收尾口径）：fetch 在途期间按钮保持旋转态，
    // 不闪「更新」/不消失；loading 由 fetchStatus 自身收尾
    try {
      await fetchStatus()
    } finally {
      running.value = false
      runningStep.value = ''
      runningOperation.value = ''
      resetUpgradeProgress()
      refreshing.value = false
      loading.value = false
    }
  })
}

onActivated(async () => {
  if (!isTauri) {
    loading.value = false
    return
  }
  if (running.value) return
  await ensureDoneListener()
  doneSeen = false
  // 查状态：null = 无操作（含后台元数据刷新）进行中；Some = 仍在运行（LRU 驱逐/窗口隐藏后重挂载恢复进度）
  const state = await invoke<BrewRunState | null>(CMD.brewRunState)
  if (state && !doneSeen) {
    // 仍在运行：恢复运行态并照常拉数据（brew_status 只读命令，与运行中操作并发安全），
    // 完成事件统一重拉——不阻断为加载态等后台操作结束
    running.value = true
    runningStep.value = state.step
    if (state.operation === 'update_upgrade') {
      // 更新进行中：恢复运行态与当前步骤（逐包进度集无跨实例数据源，行尾条、
      // 按钮计数待后续行事件重新积累，此间按钮回落步骤名不伪造计数）
      runningOperation.value = 'update_upgrade'
    }
  }
  await fetchStatus()
})

onUnmounted(() => {
  unlistenDone?.()
  unlistenDone = null
})
</script>
