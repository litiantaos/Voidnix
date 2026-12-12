<template>
  <BaseSetupState
    v-if="!isConfigured"
    :title="t('translate.notConfigured')"
    @configure="appStore.openSubview('config')"
  />

  <div v-else flex="~ col">
    <!-- 顶距交给 scrollContainer CHROME_HEIGHT（已含栏底 gap），勿再 p-t 叠双层 -->
    <div p="x-3 b-3">
      <BaseTextarea
        ref="textareaRef"
        v-model="inputText"
        rounded="panel"
        :placeholder="t('translate.inputPlaceholder')"
        :rows="1"
        :max-height="0"
        @submit="handleSubmit"
      />
    </div>

    <div v-if="translateResults.length > 0">
      <BaseList
        :items="translateResults"
        v-model:selected-index="selectedIndex"
        navigate-on-input
        :keyboard-active="!open"
        :action-hint="hasResultActions"
        @execute="onExecuteResult"
        @contextmenu="toggleOpen"
      >
        <template #item="{ item, index }">
          <BaseListItem>
            <template #title>
              <div
                v-if="item.loading && !item.translation"
                class="i-ri-loader-4-line animate-spin"
                text="base muted"
              />
              <!-- pre-wrap 保留译文内换行（HTML 默认折叠 \n 为空格） -->
              <span v-else leading="relaxed" font="normal" whitespace="pre-wrap" wrap="break-word">
                {{ item.translation }}
              </span>
            </template>
            <template #subtitle>
              <!-- 喇叭：纯 <i> 图标作 meta 行末段值（BaseMeta 契约：图标包一层值元素
                   承载分隔点），引擎标签 · 图标与 AI 引擎标签（joinMeta「提供商 · 模型」）
                   同一分隔语言，不用 margin 拼间距。悬停 primary 色、朗读态 fill +
                   accent；不用手型指针（全库箭头语义，悬停变色即为可点击示意）。
                   包装层必须是 flex 容器：UnoCSS 图标规则不声明 display（只有 1em 尺寸
                   + mask），裸 <i> 在块流父级里计算为 inline、零尺寸不可见——须作 flex
                   子项被块化才有盒子（剪贴板收藏星同范式；勿改成 flex-none / block） -->
              <BaseMeta>
                <span class="truncate">{{ item.engine }}</span>
                <span v-if="!item.loading && item.translation" flex items="center">
                  <i
                    class="transition-colors"
                    :class="
                      speakingIndex === index
                        ? 'i-ri-volume-up-fill text-accent'
                        : 'i-ri-volume-up-line hover:text-primary'
                    "
                    :title="
                      speakingIndex === index ? t('translate.stopSpeak') : t('translate.speak')
                    "
                    role="button"
                    :aria-label="
                      speakingIndex === index ? t('translate.stopSpeak') : t('translate.speak')
                    "
                    @click.stop="toggleSpeak(item, index)"
                  />
                </span>
              </BaseMeta>
            </template>
          </BaseListItem>
        </template>
      </BaseList>
    </div>
  </div>

  <!-- Cmd+回车 / 右键动作菜单（界面右下角，键盘可达）：启停朗读 / 复制译文 -->
  <Teleport to="body">
    <Transition name="ui-popup" appear>
      <div
        v-if="open"
        ref="panelRef"
        tabindex="-1"
        class="dropdown-panel outline-none bottom-3 right-3 fixed z-50"
        role="menu"
      >
        <BaseDropdownItems
          :items="actionMenuItems"
          :active-index="menuIndex"
          @select="onMenuClick"
          @hover="(i: number) => (menuIndex = i)"
        />
      </div>
    </Transition>
  </Teleport>
</template>

<script setup lang="ts">
import {
  ref,
  computed,
  watch,
  nextTick,
  onMounted,
  onUnmounted,
  onActivated,
  onDeactivated,
} from 'vue'
import { invoke } from '@tauri-apps/api/core'

import { translateResults, isTranslating, translateText, pendingText, inputText } from './index'
import { config as translateConfig, resolveAiTargets } from './config'
import { copyAndHide, useAppStore } from '@/stores/app'
import { useScreenSummary } from '@/composables/useScreenSummary'
import { t } from '@/runtime/i18n'
import { CMD } from '@/commands'
import { detectSpeechLang } from './logic'
import { useActionPanel } from '@/composables/useActionPanel'
import BaseSetupState from '@/components/ui/BaseSetupState.vue'
import BaseTextarea from '@/components/ui/BaseTextarea.vue'
import BaseList from '@/components/ui/BaseList.vue'
import BaseListItem from '@/components/ui/BaseListItem.vue'
import BaseMeta from '@/components/ui/BaseMeta.vue'
import BaseDropdownItems, { type PanelItem } from '@/components/ui/BaseDropdownItems.vue'
import type { TranslateResult } from './index'

const appStore = useAppStore()

/// 最近使用行副标题：源文本首个非空行。
const summaryProvider = () => {
  const line = inputText.value
    .split('\n')
    .map((l) => l.trim())
    .find(Boolean)
  return line ?? ''
}
useScreenSummary(summaryProvider)

const textareaRef = ref<InstanceType<typeof BaseTextarea>>()
const selectedIndex = ref(0)
/** 正在朗读的结果下标（null = 无）。自然结束 / 被取代 / 停止时复位。 */
const speakingIndex = ref<number | null>(null)

const isConfigured = computed(() => {
  return translateConfig.configs.some(
    (c) =>
      (c.type === 'youdao' && c.appKey && c.appSecret) ||
      (c.type === 'ai' && resolveAiTargets(c).length > 0),
  )
})

watch(
  pendingText,
  (text) => {
    if (text) {
      inputText.value = text
      pendingText.value = ''
      translateText(text)
      // 选词翻译进入：翻译启动即让出输入框焦点，确保结果出来后回车直接复制（而非触发提交）
      textareaRef.value?.blur()
    }
  },
  { immediate: true },
)

watch(
  () => inputText.value === '',
  (empty) => {
    if (empty) {
      translateResults.value = []
      isTranslating.value = false
    }
  },
)

watch(translateResults, () => {
  selectedIndex.value = 0
  // 旧结果作废：关闭残留动作面板（不走 close()，避免抢回选词翻译刚让出的焦点）
  if (open.value) open.value = false
  // 旧结果作废：仅在有朗读时停止（避免翻译流式 / splice 触发的空 invoke）
  if (speakingIndex.value !== null) {
    void invoke(CMD.stopSpeech)
    speakingIndex.value = null
  }
})

function handleSubmit() {
  const text = inputText.value.trim()
  if (!text) return
  translateText(text)
  ;(document.activeElement as HTMLElement)?.blur()
}

async function onExecuteResult(result: TranslateResult) {
  if (!result.translation || result.loading) return
  try {
    await copyAndHide(result.translation)
  } catch (e) {
    console.error('Failed to copy:', e)
  }
}

// 朗读：点正在朗读的本项 → 停；点其它项 → 朗读（取代旧朗读）
async function toggleSpeak(item: TranslateResult, index: number) {
  if (!item.translation) return
  if (speakingIndex.value === index) {
    // 先复位再 fire-and-forget 停止：消除 IPC 往返窗口内点新项被覆盖的竞态
    // （speak_text 内部本就会 cancel_current，stop 的 invoke 慢到也无妨）
    speakingIndex.value = null
    void invoke(CMD.stopSpeech)
    return
  }
  speakingIndex.value = index
  try {
    await invoke(CMD.speakText, {
      text: item.translation,
      lang: detectSpeechLang(item.translation),
    })
  } catch (e) {
    console.error('Failed to speak:', e)
    appStore.showStatus(t('translate.speakFailed'), { kind: 'error' })
  } finally {
    // 自然结束 / 被新朗读取代 → 复位（被取代时 index 已被新值覆盖，不误清）
    if (speakingIndex.value === index) speakingIndex.value = null
  }
}

// ── 动作菜单（Cmd+回车 / 右键，界面右下角，键盘可达）──
// 键盘导航 / 外点关闭 / Cmd+Enter 拦截由 useActionPanel 统一承载；关闭回焦翻译
// 输入框（refocus）——disableSearchInput 扩展主搜索框 readonly 仍可聚焦，默认
// 回焦会从 textarea 抢焦、打字落空
const panelRef = ref<HTMLElement>()
const menuTarget = ref<TranslateResult | null>(null)
const menuTargetIndex = ref(-1)

const actionMenuItems = computed<PanelItem[]>(() => {
  const item = menuTarget.value
  if (!item) return []
  const speaking = speakingIndex.value === menuTargetIndex.value
  return [
    {
      type: 'item',
      key: 'speak',
      label: speaking ? t('translate.stopSpeak') : t('translate.speakTranslation'),
      icon: speaking ? 'i-ri-volume-up-fill' : 'i-ri-volume-up-line',
    },
    {
      type: 'item',
      key: 'copy',
      label: t('translate.copyTranslation'),
      icon: 'i-ri-file-copy-line',
    },
  ]
})

const { open, menuIndex, close, toggleOpen, onMenuClick } = useActionPanel({
  panelRef,
  getItems: () => actionMenuItems.value,
  onSelect: runMenuAction,
  canOpen: prepareMenu,
  refocus: () => textareaRef.value,
})

/// 行内 Cmd+Enter 徽标谓词：已出译文的行才有动作
function hasResultActions(item: TranslateResult): boolean {
  return !item.loading && !!item.translation
}

/// 目标准备（Cmd+Enter 与右键共用）：选中项已出译文才可开
function prepareMenu(): boolean {
  if (appStore.activeExtId !== 'translate' || appStore.activeSubview || appStore.fullscreenView)
    return false
  const item = translateResults.value[selectedIndex.value]
  if (!item || item.loading || !item.translation) return false
  menuTarget.value = item
  menuTargetIndex.value = selectedIndex.value
  return true
}

function runMenuAction(key: string | number) {
  const item = menuTarget.value
  const index = menuTargetIndex.value
  if (!item || index < 0) return
  close()
  if (key === 'speak') {
    // 朗读 / 停止同一通道：toggleSpeak 按目标行朗读态自决（面板标签已区分展示）
    void toggleSpeak(item, index)
  } else if (key === 'copy') {
    invoke(CMD.pasteboardWriteText, { text: item.translation })
      .then(() => appStore.showStatus(t('common.copied')))
      .catch((e: unknown) => {
        console.error('Failed to copy translation:', e)
        appStore.showStatus(t('translate.copyFailed'), { kind: 'error' })
      })
  }
}

// 正在翻译中（流式未完成）重新激活时不抢焦点；其余情况聚焦输入框。
// 注：选词翻译的焦点让出由 pendingText watch 的 blur 兜底（pendingText 由快捷键
// 异步取词后设置，远晚于 onActivated，无法在激活时判定）
function maybeFocusInput() {
  if (isTranslating.value) return
  // 窗口隐藏（未 key）时跳过聚焦：未激活应用内聚焦可编辑元素会触发 WebKit
  // activateIgnoringOtherApps 抢走前台，干扰 frontmost 捕获时序；由 onWinFocused 补聚焦
  if (!document.hasFocus()) return
  nextTick(() => textareaRef.value?.focus())
}
onMounted(maybeFocusInput)
onActivated(maybeFocusInput)
// 窗口获焦（Focused(true)）后聚焦输入框：覆盖「隐藏时 mount/activate 跳过聚焦」的路径。
// 不经 maybeFocusInput 的 hasFocus 守卫——window-focused 事件先于 WebKit 页面焦点状态
// 翻转到达（实测 show 后数十 ms 内 hasFocus 仍为 false），守卫会使快捷键唤起路径永久
// 错过聚焦（输入框无焦，回车落到 body 被结果列表执行误触关窗）；事件语义即窗口已 key
// 聚焦，聚焦可编辑元素无激活风险（agent/notes 同范式）
function onWinFocused() {
  if (appStore.activeExtId !== 'translate' || appStore.activeSubview || appStore.isDialogOpen)
    return
  if (isTranslating.value) return
  textareaRef.value?.focus()
}
onMounted(() => window.addEventListener('window-focused', onWinFocused))
onUnmounted(() => window.removeEventListener('window-focused', onWinFocused))
// 切走扩展：停止朗读（KeepAlive 下视图未卸载，仅 deactivate）
onDeactivated(() => {
  if (speakingIndex.value !== null) {
    void invoke(CMD.stopSpeech)
    speakingIndex.value = null
  }
})
</script>
