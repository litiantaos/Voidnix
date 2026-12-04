<template>
  <div
    flex="~ col"
    h="screen"
    w="screen"
    relative
    class="mica-shell"
    :class="{ 'mica-fog-run': fogRun }"
  >
    <div
      v-if="isDev"
      bg="accent"
      h="1"
      w="8"
      left="1/2"
      top="1"
      absolute
      class="z-20 -translate-x-1/2"
    />
    <!-- 正常层：搜索栏 chrome + 内容区。整窗视图（fullscreenView）激活时整体让位——
         v-show 保留 DOM 状态（扩展 KeepAlive 缓存 / results；滚动位走 scrollKey watch
         既有语义：主界面路径不变即保留，扩展往返按其规则归顶），absolute inset-0
         复刻 mica-shell 布局（搜索栏 absolute 定位 + ContentView flex-1），不扰动 flex 流 -->
    <div v-show="!fullscreenActive" class="flex flex-col inset-0 absolute">
      <!-- chrome 渐隐：浅蓝 canvas，栏中线以上不透明（theme.css .chrome-fade） -->
      <div class="chrome-fade" :style="chromeFadeStyle" aria-hidden="true" />
      <!-- 拖动手柄：覆盖 chrome 带的空白间隙（窗口左/右/上方边距）。
           z-5 在 scrollContainer 之上、搜索栏（z-10）之下：搜索栏盖住自身区域，
           空出的间隙即拖动区。手动 startDragging 替代 data-tauri-drag-region——
           后者在 macOS 双击触发 internal_toggle_maximize，对 resizable:false 无标题栏
           窗口会直接 setFrame 填满全屏（tao 无 Resizable+Titled styleMask 走 else 分支），
           启动器不该最大化 -->
      <div
        inset-x-0
        top-0
        absolute
        class="z-5"
        :style="{ height: WINDOW.CHROME_HEIGHT + 'px' }"
        @mousedown="onDragHandleMouseDown"
      />
      <!--
        搜索栏拆层：毛玻璃底（backdrop-filter）与内容分离，
        避免 WKWebView 裁剪栏内按钮 box-shadow
      -->
      <div ref="searchBarRef" class="search-bar h-13 inset-x-3 top-3 absolute z-10">
        <div class="search-bar-surface acrylic-bar" aria-hidden="true" />
        <div class="search-bar-content px-3 flex gap-3 h-full min-w-0 items-center relative z-1">
          <!-- 扩展标签：点击主体回该扩展一级界面（子视图内）；悬停 × 关闭扩展（stop 防透传）。
               mousedown.prevent：搜索栏 chrome 点击不夺搜索框焦点，回一级后的回焦由 activeSubview watch 统一承担 -->
          <div
            v-if="activeExtension"
            text="xs secondary"
            p="x-3"
            flex="~ none"
            gap="1.5"
            h="7"
            items="center"
            class="ext-tag radius-ctrl"
            :class="{ 'is-hovered': isTagHovered }"
            :title="appStore.activeSubview ? t('search.backToExtensionRoot') : undefined"
            @mouseenter="isTagHovered = true"
            @mouseleave="isTagHovered = false"
            @mousedown.prevent
            @click="handleTagBack"
          >
            <span shrink="0" h="4" w="4" relative>
              <!-- 缩放交叉全在 theme.css（.ext-tag.is-hovered），避免 ui-ctrl/Uno 抢 transition -->
              <span
                text="xs muted"
                h="3.5"
                w="3.5"
                inset="0"
                m="auto"
                absolute
                class="ext-tag-icon flex-center"
                :class="activeExtension.meta.icon"
                aria-hidden="true"
              />
              <!-- 图标尺寸逃逸口：!text-xs 生成 !important 确定覆盖 BaseButton 默认 text-sm
                   （裸 text-xs 与组件类同 specificity，胜负取决于 UnoCSS 生成顺序，勿用） -->
              <BaseButton
                class="ext-tag-close flex-center inset-0 absolute !p-0 !rounded-full !h-4 !w-4"
                :tabindex="isTagHovered ? undefined : -1"
                icon="i-ri-close-line !text-xs text-secondary"
                :title="t('common.close')"
                @click.stop="onTagClose"
              />
            </span>
            <span>{{ resolveLocalized(activeExtension.meta.name) }}</span>
          </div>

          <!-- disableSearchInput 扩展 readonly（始终可聚焦）而非 disabled；子视图放开
               输入（subviews[id].title 即「搜索 X」placeholder，finder-ext openWith 同范式） -->
          <input
            ref="searchInput"
            id="main-search-input"
            data-list-execute
            spellcheck="false"
            autocomplete="off"
            autocapitalize="off"
            autocorrect="off"
            :value="appStore.searchQuery"
            :readonly="activeExtension?.disableSearchInput && !appStore.activeSubview"
            text="base primary"
            outline="none"
            bg="transparent"
            flex="1"
            min-w="0"
            :class="'placeholder:text-muted'"
            :placeholder="placeholderText"
            @input="onInput"
            @compositionstart="appStore.setComposing(true)"
            @compositionend="appStore.setComposing(false)"
          />

          <!-- 扩展附加区：勿 overflow-hidden，否则裁按钮阴影；data 供 Tab 圈定右侧控件 -->
          <div
            v-if="activeExtension?.searchBarAccessory"
            ref="accessoryRef"
            data-search-bar-accessory
            flex
            gap="2"
            min-w="0"
            items="center"
            shrink="0"
          >
            <component :is="activeExtension.searchBarAccessory" />
          </div>

          <BaseButton
            v-if="updateStore.info"
            icon="i-ri-arrow-up-circle-line text-accent"
            :title="t('search.newVersionHint')"
            @click="updateStore.startCheck()"
          />
        </div>
      </div>

      <!-- 内容区 -->
      <ContentView
        ref="contentViewRef"
        :extension="activeExtension"
        :results="results"
        :loading="isLoading"
        :selected-index="selectedIndex"
        :on-execute="activeExtension ? undefined : handleExecute"
        :group-field="getGroupKey"
        :group-title="groupTitle"
        @update:selected-index="(i: number) => (selectedIndex = i)"
        @contextmenu="() => actionPanelRef?.toggleOpen()"
      />
    </div>

    <!-- 整窗视图层（框架级）：fullscreenView 激活时接管整个窗口。
         框架统一提供顶部拖动带（视图自身无需处理窗口拖动）；
         视图以 done 事件请求完结，激活/退出由供给方策略驱动（首启引导见 setup） -->
    <div v-if="fullscreenActive" class="flex flex-col inset-0 absolute z-20">
      <div
        inset-x-0
        top-0
        absolute
        class="z-5"
        :style="{ height: WINDOW.CHROME_HEIGHT + 'px' }"
        @mousedown="onDragHandleMouseDown"
      />
      <component :is="appStore.fullscreenView" @done="onFullscreenDone" />
    </div>
  </div>

  <UpdateDialog v-if="updateStore.dialogVisible" @close="updateStore.closeDialog()" />

  <ResultActionPanel ref="actionPanelRef" :results="results" :selected-index="selectedIndex" />
</template>

<script setup lang="ts">
import { ref, computed, watch, nextTick, onMounted, onUnmounted } from 'vue'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { useScroll } from '@/composables/events'
import { getExtension } from '@/runtime/extension-registry'
import { WINDOW } from '@/runtime/constants'
import { whenConfigReady } from '@/runtime/storage'
import { getGroupKey } from '@/runtime/search-engine'
import { t, resolveLocalized } from '@/runtime/i18n'
import { useAppStore } from '@/stores/app'
import { useUpdateStore } from '@/stores/update'
import { isTauri } from '@/utils/tauri'
import type { SearchResult } from '@/runtime/types'
import ContentView from '@/components/layout/ContentView.vue'
import ResultActionPanel from '@/components/layout/ResultActionPanel.vue'
import WelcomeView from '@/components/layout/WelcomeView.vue'
import BaseButton from '@/components/ui/BaseButton.vue'
import UpdateDialog from '@/components/ui/UpdateDialog.vue'

import { useScrollPosition } from '@/composables/useScrollPosition'
import { useSearchInput } from '@/composables/useSearchInput'
import { useResultNavigation } from '@/composables/useResultNavigation'
import { useExtensionHeight } from '@/composables/useExtensionHeight'
import { getFocusableElements, cycleFocus, isFormControl, isModalDialogOpen } from '@/utils/dom'
import { useSettingsStore } from '@/stores/settings'

const isDev = import.meta.env.DEV
const appStore = useAppStore()
const settings = useSettingsStore()
const updateStore = useUpdateStore()

/** 窗壳雾：仅显示时播一轮，避免 blur 常驻动画占 GPU */
const fogRun = ref(false)
let fogClearTimer: ReturnType<typeof setTimeout> | null = null

function playFogOnce() {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
  fogRun.value = false
  nextTick(() => {
    fogRun.value = true
    if (fogClearTimer) clearTimeout(fogClearTimer)
    // 略长于最长动画 9.5s，卸 class 便于下次 show 重触发
    fogClearTimer = setTimeout(() => {
      fogRun.value = false
      fogClearTimer = null
    }, 10000)
  })
}

// chrome-fade 高度覆盖（配方在 theme.css .chrome-fade）
const chromeFadeStyle = {
  '--chrome-fade-height': `${WINDOW.CHROME_FADE_HEIGHT}px`,
} as Record<string, string>

const searchBarRef = ref<HTMLDivElement>()
const accessoryRef = ref<HTMLDivElement>()
const searchInput = ref<HTMLInputElement>()
const contentViewRef = ref<InstanceType<typeof ContentView>>()
const actionPanelRef = ref<InstanceType<typeof ResultActionPanel>>()
const results = ref<SearchResult[]>([])
const selectedIndex = ref(0)
const isTagHovered = ref(false)

// chrome 带空白区拖动：仅左键单击（detail===1）触发系统拖动，双击不最大化
function onDragHandleMouseDown(e: MouseEvent) {
  if (!isTauri || e.button !== 0 || e.detail !== 1) return
  e.preventDefault()
  getCurrentWindow().startDragging()
}

const scrollContainer = computed(() => contentViewRef.value?.scrollContainer)
const { y: scrollTop } = useScroll(scrollContainer)
const { save, restore, reset, clear } = useScrollPosition(scrollTop)

const activeExtension = computed(() => {
  const id = appStore.activeExtId
  return (id ? getExtension(id) : null) ?? null
})

/// 整窗视图（框架级 fullscreen 槽）是否接管中
const fullscreenActive = computed(() => appStore.fullscreenView !== null)

/// 配置回填就绪标志：backfill 落定前 onboarded 仍是默认 false，策略据此静默
///（防老用户每次启动瞬时挂载引导再撤除）；selfTestMode 时序细节见 AGENTS.md
const settingsReady = ref(false)
void whenConfigReady('config/settings').then(() => {
  settingsReady.value = true
})

/// 首启引导策略：fullscreen 槽的供给方——未完结 onboarding 且处于主界面时激活 WelcomeView
/// （纯浏览器预览不展示）；扩展激活时自动让位，退出回主界面再现。
/// 自测模式跳过：整窗接管会藏起搜索输入，CGEvent 打字进不去（窗口由测试脚本驱动）。
/// 机制（渲染层 / 键盘让位 / 拖动带）归框架，激活条件归策略，此 watch 是两者唯一粘合点。
watch(
  [
    settingsReady,
    () => settings.onboarded,
    () => appStore.activeExtId,
    () => appStore.selfTestMode,
  ],
  () => {
    const show =
      settingsReady.value &&
      isTauri &&
      !appStore.selfTestMode &&
      !settings.onboarded &&
      !appStore.activeExtId
    appStore.setFullscreenView(show ? WelcomeView : null)
    // 槽被让位等路径清空时，完结恢复目标一并失效（done 路径已先消费，此处幂等）
    if (!show) appStore.fullscreenReturnExtId = null
  },
  { immediate: true },
)

// placeholder：搜索说明
// disableSearchInput 扩展仅当显式声明 placeholder 才显示（如 uuid），否则空
// 子视图激活时：用「搜索{子视图显示名}」（扩展 subviews[id].title）
const placeholderText = computed(() => {
  const ext = activeExtension.value
  if (!ext) {
    return t('search.placeholder')
  }
  const subview = appStore.activeSubview
  const def = subview ? ext.subviews?.[subview] : undefined
  const subName = def ? resolveLocalized(def.title) : ''
  if (subName) {
    return t('search.searchIn', { name: subName })
  }
  const ph = ext.placeholder
  if (ph) return resolveLocalized(ph)
  return ext.disableSearchInput
    ? ''
    : t('search.inExtension', { name: resolveLocalized(ext.meta.name) })
})

// 分组逻辑：getGroupKey 单一源（search-engine）；标题读 i18n（t 函数响应式）
const groupTitle = (group: string) => t(`group.${group}`)

const {
  onInput,
  handleTagClose,
  handleTagBack,
  isLoading,
  clearSearch,
  loadDefaultResults,
  activateExtension,
  goHome,
  exitExtension,
  openToolList,
  resumeScreen,
} = useSearchInput({
  searchInput,
  results,
  selectedIndex,
  activeExtension,
  reset,
})
const { handleExecute } = useResultNavigation({
  results,
  selectedIndex,
  activeExtension,
  clearSearch,
  loadDefaultResults,
  activateExtension,
  goHome,
  exitExtension,
  openToolList,
  resumeScreen,
})

/// 整窗视图完结（视图 emit done）：恢复目标（fullscreenReturnExtId，如设置页重看引导）
/// 存在则回该扩展，否则回主界面——重载默认列表（覆盖「程序化退出设置扩展后 results
/// 残留设置项」场景）+ 搜索栏重现回焦输入框。完结落盘（如 onboarded）归供给方自持，
/// 槽清空由其策略 watch 驱动（状态单向流动）。
function onFullscreenDone() {
  // 槽被扩展让位后的离场淡出窗内残留按键触发的 done 已过期：回主界面收尾会覆盖
  // results 并抢走扩展输入焦点，忽略
  if (appStore.activeExtId) return
  const returnExtId = appStore.fullscreenReturnExtId
  appStore.fullscreenReturnExtId = null
  if (returnExtId) {
    appStore.setActiveExtension(returnExtId)
    return
  }
  loadDefaultResults(true)
  nextTick(() => searchInput.value?.focus())
}

useExtensionHeight({
  activeExtension,
  activeSubview: computed(() => appStore.activeSubview),
  contentRef: computed(() => contentViewRef.value?.contentRef),
})

// 滚动位置：屏幕的滚动位属于该屏现场，随最近使用一起恢复。
// - 离开扩展一律 save（ext→home / ext→ext / ext→tools）
// - 进入扩展：fresh（搜索 / 工具列表 / 快捷键 / 跨扩展进入）归顶，与 BaseList 的 fresh
//   归首项一致；resume 与内部子视图往返恢复该屏离开时的滚动位
// - tools → ext：save(tools)，退出扩展回工具列表时恢复原位
// - 回 home：恢复离开前位置（最近使用行平铺在默认列表内，随列表一起渲染）
// 关窗走 alpha=0 不改 store，scrollKey 不变、不触发 watch → 记录与滚动位续读。
// save 读 watch oldKey（切换前稳定值），clearSearch 改变 searchQuery 不影响判断。
const scrollKey = computed(() => {
  const ext = activeExtension.value
  if (!ext) {
    const q = appStore.searchQuery
    return q.startsWith('/') && !q.startsWith('//') ? 'tools' : 'home'
  }
  const sub = appStore.activeSubview
  return sub ? `ext:${ext.meta.id}:${sub}` : `ext:${ext.meta.id}`
})

watch(scrollKey, (newKey, oldKey) => {
  const newIsExt = newKey.startsWith('ext:')
  const oldIsExt = oldKey.startsWith('ext:')
  // 离开一屏先保存它的滚动位
  if (oldIsExt) {
    save(oldKey)
  } else if (oldKey === 'tools' && newIsExt) {
    save(oldKey)
  } else if (newKey === 'tools' && !oldIsExt) {
    clear(newKey)
  }

  if (newIsExt && appStore.entryIntent === 'fresh') {
    // 新会话进入一屏（无论来自主界面 / 工具列表 / 另一扩展）：归顶
    reset()
  } else {
    // resume / 内部子视图往返：恢复现场（无记录则归顶）
    restore(newKey)
  }
})

// 焦点管理：进入 subview 聚焦滚动容器（防失焦藏窗），离开回搜索框
watch(
  () => appStore.activeSubview,
  (val) => {
    if (val) {
      contentViewRef.value?.scrollContainer?.focus()
    } else {
      nextTick(() => searchInput.value?.focus())
    }
  },
)

// 焦点管理：进入 disableSearchInput 扩展 blur 残留光标，离开扩展回搜索框
watch(
  () => activeExtension.value?.meta.id,
  (newId, oldId) => {
    if (newId && newId !== oldId) {
      // disableSearchInput 扩展用 readonly（始终可聚焦）而非 disabled，
      // 离开时 focus 不受 disabled→enabled 同帧缓存影响；
      // 进入时主动 blur 避免残留光标（与原 disabled 行为一致）
      if (getExtension(newId)?.disableSearchInput) searchInput.value?.blur()
    } else if (!newId && oldId) {
      nextTick(() => searchInput.value?.focus())
    }
  },
)

// Tab 环：搜索框 + 右侧附加控件（顺序循环，不含 ext-tag 关闭）。
//
// 主界面：始终锁在环内——内容区 BaseTextarea 等 tabindex=0 不得抢 Tab。
// 子视图：进入时 watch 会把焦点落到 scrollContainer（防失焦藏窗）；此时仍锁环，
//   避免「一切设置就 Tab 进内容区」。仅当用户已 Enter/点进设置控件
//   （data-settings-control 等）时放行，让表单内 Tab 自管。
// 对话框：完全自管。
function onTabKeydown(e: KeyboardEvent) {
  if (e.key !== 'Tab') return
  // 整窗视图接管：正常层 Tab 环让位
  if (appStore.fullscreenView) return
  const ext = activeExtension.value
  if (!ext?.searchBarAccessory) return
  // 模态弹窗打开（全局 confirm / UpdateDialog / 扩展 BaseDialog）：Tab 由弹窗焦点陷阱自管
  if (isModalDialogOpen()) return

  const active = document.activeElement as HTMLElement | null
  const inBar = !!searchBarRef.value?.contains(active)

  if (appStore.activeSubview) {
    // 焦点已在设置表单控件 → 放行；在栏内 / scroll 容器 / body → 继续锁环
    const inSettingsControl =
      !!active &&
      !inBar &&
      active !== document.body &&
      isFormControl(active, { settingsControl: true })
    if (inSettingsControl) return
  }

  const search = searchInput.value
  const right = accessoryRef.value ? getFocusableElements(accessoryRef.value) : []
  const ring = ext.disableSearchInput || !search ? right : [search, ...right]
  if (ring.length === 0) return
  e.preventDefault()
  e.stopPropagation()
  cycleFocus(ring, e)
}

onMounted(() => {
  // capture：先于内容区控件默认 Tab 行为
  document.addEventListener('keydown', onTabKeydown, true)
  // 启动时若窗已可见，动一轮；之后每次获焦再动
  playFogOnce()
  window.addEventListener('window-focused', playFogOnce)
})
onUnmounted(() => {
  document.removeEventListener('keydown', onTabKeydown, true)
  window.removeEventListener('window-focused', playFogOnce)
  if (fogClearTimer) {
    clearTimeout(fogClearTimer)
    fogClearTimer = null
  }
})

function onTagClose() {
  isTagHovered.value = false
  handleTagClose()
}
</script>
