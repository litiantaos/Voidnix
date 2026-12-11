<template>
  <div flex="~ col">
    <BaseEmptyState v-if="error" icon="i-ri-error-warning-line" tone="danger" :title="error" />
    <BaseEmptyState v-else-if="loading && !info" :loading="true" />

    <BaseList
      v-else-if="filteredItems.length > 0"
      :items="filteredItems"
      v-model:selected-index="selectedIndex"
      :group-field="(item: InfoItem) => item.section"
      :group-title="groupTitle"
      @execute="onExecute"
    >
      <template #item="{ item }">
        <BaseListItem :title="item.title" :icon="item.icon">
          <template v-if="item.subtitle || item.subDesc" #subtitle>
            <BaseMeta class="flex-1 min-w-0">
              <span v-if="item.subtitle" text="xs muted" font="mono" shrink="0">{{
                item.subtitle
              }}</span>
              <span v-if="item.subDesc" text="xs muted" class="flex-1 min-w-0 truncate">{{
                item.subDesc
              }}</span>
            </BaseMeta>
          </template>
          <template v-if="item.id === 'self'" #trailing>
            <BaseButton
              variant="danger"
              icon="i-ri-uninstall-line"
              :disabled="running"
              @click.stop="confirmUninstall"
            >
              {{ t('homebrew.uninstall') }}
            </BaseButton>
          </template>
        </BaseListItem>
      </template>
    </BaseList>

    <BaseEmptyState v-else icon="i-ri-search-eye-line" :title="t('homebrew.noMatchDetail')" />
  </div>
</template>

<script setup lang="ts">
import { ref, computed, watch, onActivated, onDeactivated } from 'vue'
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

interface PackageSummary {
  name: string
  version: string
  desc: string
}

interface BrewInfo {
  desc: string
  deps: PackageSummary[]
  uses: PackageSummary[]
}

interface DetailTarget {
  name: string
  kind: string
  version: string
  desc: string
}

interface BrewEvent {
  kind: string
  text: string
  /** kind=progress 的结构化载荷（卸载/服务操作无下载，仅类型对齐主视图） */
  progress?: unknown
}

interface BrewRunState {
  operation: string
  step: string
}

interface InfoItem {
  id: string
  section: string
  title: string
  subtitle?: string
  subDesc?: string
  icon?: string
  /** 回车时打开详情的包名（依赖/被依赖项可递归进入） */
  navigateTo?: string
}

const appStore = useAppStore()
// 初值 true：首帧即 loading 态（onActivated 的 IPC 往返前不落「无匹配」空态闪帧）
const loading = ref(true)
const error = ref('')
const info = ref<BrewInfo | null>(null)
const target = ref<DetailTarget | null>(null)
const selectedIndex = ref(0)
const running = ref(false)

const HEADER_SENTINEL = '__header__'

const allItems = computed<InfoItem[]>(() => {
  if (!info.value || !target.value) return []
  const result: InfoItem[] = []

  // 第一项：与外面列表项一致（无分组标题），右侧卸载按钮
  result.push({
    id: 'self',
    section: HEADER_SENTINEL,
    title: target.value.name,
    icon: 'i-ri-box-3-line',
    subtitle: target.value.version,
    subDesc: target.value.desc || info.value.desc,
  })

  // 依赖
  for (const dep of info.value.deps) {
    result.push({
      id: `dep:${dep.name}`,
      section: t('homebrew.dependencies'),
      title: dep.name,
      subtitle: dep.version,
      subDesc: dep.desc,
      navigateTo: dep.name,
    })
  }

  // 被依赖
  for (const use of info.value.uses) {
    result.push({
      id: `use:${use.name}`,
      section: t('homebrew.dependents'),
      title: use.name,
      subtitle: use.version,
      subDesc: use.desc,
      navigateTo: use.name,
    })
  }

  return result
})

function groupTitle(g: string): string {
  if (g === HEADER_SENTINEL) return ''
  return g
}

const filteredItems = computed<InfoItem[]>(() => {
  const q = appStore.searchQuery.trim().toLowerCase()
  if (!q) return allItems.value
  return allItems.value.filter(
    (item) =>
      item.title.toLowerCase().includes(q) ||
      item.section.toLowerCase().includes(q) ||
      (item.subDesc ?? '').toLowerCase().includes(q),
  )
})

watch(filteredItems, (list) => {
  if (selectedIndex.value >= list.length) selectedIndex.value = 0
})

async function fetchInfo() {
  if (!isTauri) {
    loading.value = false
    return
  }
  const raw = sessionStorage.getItem('homebrew:detail')
  if (!raw) {
    error.value = t('homebrew.missingPackageInfo')
    return
  }
  const next = JSON.parse(raw) as DetailTarget
  // 目标变化（递归进入依赖）：旧 info 属于上一个包，立即弃用防「新标题旧列表」错位
  if (target.value?.name !== next.name) info.value = null
  target.value = next

  loading.value = true
  error.value = ''
  selectedIndex.value = 0
  appStore.setSearchQuery('')
  try {
    info.value = await invoke<BrewInfo>(CMD.brewInfo, { name: target.value.name })
  } catch (e) {
    error.value = String(e ?? t('common.unknownError'))
  } finally {
    loading.value = false
  }
}

function onExecute(item: InfoItem) {
  // 首项回车 = 卸载
  if (item.id === 'self') {
    confirmUninstall()
    return
  }
  if (item.navigateTo) {
    sessionStorage.setItem(
      'homebrew:detail',
      JSON.stringify({
        name: item.navigateTo,
        kind: '',
        version: item.subtitle ?? '',
        desc: item.subDesc ?? '',
      }),
    )
    fetchInfo()
  }
}

async function confirmUninstall() {
  if (!target.value || running.value) return
  const name = target.value.name
  const uses = info.value?.uses ?? []
  const deps = info.value?.deps ?? []

  const parts: string[] = []
  if (uses.length > 0) {
    parts.push(
      t('homebrew.uninstallDepMsg', {
        count: uses.length,
        names: uses.map((u) => u.name).join('、'),
      }),
    )
  }
  if (deps.length > 0) {
    parts.push(t('homebrew.uninstallOrphanMsg'))
  }
  parts.push(t('homebrew.uninstallConfirm'))
  const message = parts.join('，')

  const ok = await appStore.showConfirm({
    title: t('homebrew.uninstallTitle', { name }),
    message,
    okLabel: t('common.confirm'),
    cancelLabel: t('common.cancel'),
  })
  if (!ok) return

  running.value = true
  const channel = new Channel<BrewEvent>()
  channel.onmessage = () => {}
  try {
    await invoke(CMD.brewRun, { operation: 'uninstall', target: name, onEvent: channel })
    appStore.showStatus(t('homebrew.uninstalled', { name }))
    appStore.closeSubview()
  } catch (e) {
    appStore.showStatus(String(e ?? t('common.unknownError')), { kind: 'error' })
  } finally {
    running.value = false
  }
}

let unlistenDone: (() => void) | null = null

onActivated(async () => {
  if (!isTauri) return fetchInfo()

  // 先注册监听再查状态，消除 TOCTOU 竞态（操作恰好在查询与注册之间结束 → 事件丢失）
  let done = false
  const unlisten = await listen<BrewRunState | null>('brew-run-done', async (event) => {
    done = true
    unlisten()
    unlistenDone = null
    running.value = false
    loading.value = false
    if (event.payload?.operation === 'uninstall') {
      appStore.closeSubview()
    } else {
      await fetchInfo()
    }
  })
  // 查状态：null = 操作已结束，Some = 仍在运行
  const state = await invoke<BrewRunState | null>(CMD.brewRunState)
  if (!state || done) {
    unlisten()
    return fetchInfo()
  }

  // 操作进行中：读取目标包信息用于标题显示，不调 brew info（锁冲突会挂起）
  const raw = sessionStorage.getItem('homebrew:detail')
  if (raw) {
    const next = JSON.parse(raw) as DetailTarget
    if (target.value?.name !== next.name) info.value = null
    target.value = next
    appStore.setSearchQuery('')
  }
  running.value = true
  loading.value = true
  error.value = ''
  unlistenDone = unlisten
})

onDeactivated(() => {
  unlistenDone?.()
  unlistenDone = null
})
</script>
