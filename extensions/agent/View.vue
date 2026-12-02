<template>
  <BaseSetupState
    v-if="!isConfigured"
    class="agent-setup"
    :title="t('agent.setupTitle')"
    @configure="appStore.setActiveExtension('ai-providers', 'agent')"
  />

  <div
    v-else
    class="agent-layout"
    :style="{ '--agent-footer-reserve': footerReserve + 'px' }"
    @click="onContentClick"
  >
    <!-- 空态：居中（顶部留白补偿搜索栏）-->
    <div v-if="displayMessages.length === 0" class="agent-empty">
      <h1 text="xl primary" font="bold">{{ t('agent.emptyTitle') }}</h1>
      <p text="xs muted">{{ t('agent.emptyHint') }}</p>
    </div>

    <!-- 消息滚动区：KeepAlive 激活时渲染 DOM，deactivate 时卸载释放 WebKit 内存。
         数据常驻 messages 单例，重新进入时从数据重建。 -->
    <div
      v-else-if="shouldRenderMessages"
      ref="scrollRef"
      class="agent-scroll hide-scrollbar"
      @scroll.passive="onScroll"
    >
      <template v-for="msg in displayMessages" :key="msg.id">
        <!-- 用户消息：右对齐 bubble -->
        <div v-if="msg.role === 'user'" class="agent-row agent-row--user" :data-msg-id="msg.id">
          <div class="agent-bubble agent-bubble--user">
            {{ getMessageText(msg) }}
          </div>
        </div>

        <!-- assistant：左对齐软白卡（soft-surface 与选中/搜索栏同质） -->
        <div v-else class="agent-row agent-row--assistant">
          <div class="agent-card soft-card">
            <!-- streaming 占位 -->
            <div
              v-if="msg.streaming && msg.parts.length === 0"
              class="agent-step agent-step--active"
              text="xs"
              flex
              items="center"
              gap="1.5"
              min-w="0"
            >
              <span shrink="0" class="agent-step-icon i-ri-sparkling-2-line" text="accent" />
              <span class="agent-step-label" shrink="0" font="medium">{{
                t('agent.thinking')
              }}</span>
              <span class="agent-step-dots" aria-hidden="true"> <i /><i /><i /> </span>
            </div>

            <template v-for="(part, i) in msg.parts" :key="partKey(part, i)">
              <AgentReasoningPart
                v-if="part.type === 'reasoning'"
                :text="part.text"
                :streaming="!!msg.streaming && i === msg.parts.length - 1"
              />
              <AgentTextPart
                v-else-if="part.type === 'text'"
                :text="part.text"
                :streaming="isStreamingText(msg, i)"
              />
              <AgentToolStep v-else-if="part.type === 'toolCall'" :part="part" :index="i" />
              <div
                v-else-if="part.type === 'notice'"
                class="agent-notice"
                :class="{
                  'agent-notice--error': part.kind === 'error',
                  'agent-notice--aborted': part.kind === 'aborted',
                  'agent-notice--limit': part.kind === 'limit',
                }"
                text="xs"
              >
                <i
                  shrink="0"
                  :class="{
                    'i-ri-error-warning-line': part.kind === 'error',
                    'i-ri-stop-circle-line': part.kind === 'aborted',
                    'i-ri-information-line': part.kind === 'limit',
                  }"
                />
                <span>{{ part.text }}</span>
              </div>
            </template>
          </div>
        </div>
      </template>

      <!-- 底部 footer 预留：必须是真实元素——WebKit 滚轮路由只认内容溢出，
           容器 end-padding 产生的 scrollHeight 超出在内容未超 padding box 时滚轮不生效（程序化滚动却可滚）。
           gap 提供末条距输入岛的 --space 间距，spacer 补 footer 高度预留 -->
      <div class="agent-footer-spacer" aria-hidden="true" />
    </div>

    <!-- 底栏渐隐：内容滚入输入岛下方时自下而上软透 -->
    <div class="chrome-fade-bottom" aria-hidden="true" />

    <div class="agent-footer" ref="footerRef" @paste="onPaste">
      <!-- 滚底：非贴底即显；中止：仅输出中。
           零宽中心锚点；两钮 absolute + translate 定位（solo 居中 / pair 分居中线两侧） -->
      <Transition
        enter-active-class="agent-float-group-enter-active"
        leave-active-class="agent-float-group-leave-active"
        enter-from-class="agent-float-group-enter-from"
        leave-to-class="agent-float-group-leave-to"
      >
        <div v-if="showFloatActions" class="agent-float-actions">
          <Transition
            enter-active-class="agent-float-btn-enter-active"
            leave-active-class="agent-float-btn-leave-active"
            enter-from-class="agent-float-btn-enter-from"
            leave-to-class="agent-float-btn-leave-to"
          >
            <BaseButton
              v-if="showScrollBtn"
              key="scroll"
              class="agent-float-scroll"
              :class="isFloatPair ? 'is-pair-side' : 'is-solo'"
              icon="i-ri-arrow-down-s-line"
              :title="t('agent.scrollBottom')"
              :aria-label="t('agent.scrollBottom')"
              @click="scrollToBottom"
            />
          </Transition>
          <Transition
            enter-active-class="agent-float-btn-enter-active"
            leave-active-class="agent-float-btn-leave-active"
            enter-from-class="agent-float-btn-enter-from"
            leave-to-class="agent-float-btn-leave-to"
          >
            <BaseButton
              v-if="showStopBtn"
              key="stop"
              class="agent-float-stop"
              :class="isFloatPair ? 'is-pair-side' : 'is-solo'"
              icon="i-ri-stop-mini-fill"
              :title="t('agent.stopShortcut')"
              :aria-label="t('agent.stop')"
              @click="agent.abort()"
            />
          </Transition>
        </div>
      </Transition>

      <!-- 斜杠命令菜单：输入 `/` 前缀时浮在输入岛上方；行高对齐顶栏操作 -->
      <Transition name="ui-popup">
        <AgentSlashMenu
          v-if="slashOpen"
          class="agent-slash-panel"
          :class="{ 'is-lifted': showFloatActions }"
          :commands="slashCommands"
          :active-index="slashIndex"
          @select="executeSlash"
          @hover="setSlashIndex"
        />
      </Transition>

      <BaseTextarea
        ref="textareaRef"
        v-model="inputText"
        rounded="panel"
        :placeholder="t('agent.placeholder')"
        :rows="1"
        :max-height="120"
        @submit="handleSubmit"
        @keydown="onInputKeydown"
        @click="onInputClick"
        @focus="revealSlash"
        @blur="dismissSlash"
      />
    </div>
  </div>
</template>

<script setup lang="ts">
import {
  computed,
  ref,
  nextTick,
  onMounted,
  onUnmounted,
  onActivated,
  onDeactivated,
  watch,
} from 'vue'
import { open } from '@tauri-apps/plugin-shell'
import { invoke } from '@tauri-apps/api/core'
import { isAgentProviderReady } from './config'
import { CMD } from '@/commands'
import { isTauri } from '@/utils/tauri'
import { wrapIndex } from '@/utils/dom'
import { showToast } from '@/composables/useToast'
import { useAppStore } from '@/stores/app'
import { useScreenSummary } from '@/composables/useScreenSummary'
import { t } from '@/runtime/i18n'
import BaseButton from '@/components/ui/BaseButton.vue'
import BaseSetupState from '@/components/ui/BaseSetupState.vue'
import BaseTextarea from '@/components/ui/BaseTextarea.vue'
import AgentTextPart from './AgentTextPart.vue'
import AgentToolStep from './AgentToolStep.vue'
import AgentReasoningPart from './AgentReasoningPart.vue'
import AgentSlashMenu from './AgentSlashMenu.vue'
import { useAgentChat, focusInputTick, modelMenuTick, historyMenuTick } from './agent'
import { formatFilePaths, isFileClipboard, matchSlashCommands, parseSlashInput } from './composer'
import {
  buildHistoryLabel,
  getMessageText,
  isStreamingText,
  streamLayoutKey,
  partKey,
} from './view-logic'
import './agent-step.css'

/** 距底部多少 px 内视为贴底（自动滚底生效） */
const NEAR_BOTTOM_PX = 24

const agent = useAgentChat()
const textareaRef = ref<InstanceType<typeof BaseTextarea>>()
const scrollRef = ref<HTMLElement>()
const footerRef = ref<HTMLElement>()
const inputText = ref('')
/** 用户是否贴底：仅贴底时 streaming 增量才自动滚底，上翻阅读时不打断 */
const stickToBottom = ref(true)

/**
 * 斜杠命令菜单：输入末尾出现 `/` token（位于输入开头或空白之后）时，
 * 在输入岛上方浮出命令列表。命令执行复用搜索栏顶栏的同一份动作
 * （新会话 / 模型下拉 / 历史浮层），输入区不另造语义；
 * Esc 只收起菜单（保留文本），继续输入会重新打开。
 */
const slashDismissed = ref(false)
const slashIndex = ref(0)
const slashInput = computed(() => parseSlashInput(inputText.value))
const slashQuery = computed(() => slashInput.value?.query ?? null)
const slashCommands = computed(() =>
  slashInput.value ? matchSlashCommands(slashInput.value.query) : [],
)
const slashOpen = computed(() => !slashDismissed.value && slashCommands.value.length > 0)
const userMessages = computed(() => agent.messages.value.filter((m) => m.role === 'user'))

/** 查询变化：选中项归首项并解除 Esc 关闭 */
watch(slashQuery, () => {
  slashIndex.value = 0
  slashDismissed.value = false
})

/**
 * 底部输入岛预留高度 = footer 实际高 + 底边距(--space)。
 * ResizeObserver 跟踪 textarea 自动撑高，使滚动区底 padding 与渐隐高度始终对齐 footer。
 */
const footerReserve = ref(60)

watch(footerRef, (el, _old, onCleanup) => {
  if (!el) return
  const measure = () => {
    footerReserve.value = el.offsetHeight + 12 // + --space 底边距
  }
  measure()
  const ro = new ResizeObserver(measure)
  ro.observe(el)
  onCleanup(() => ro.disconnect())
})

const displayMessages = computed(() => agent.messages.value)

/// KeepAlive deactivate（切到别的扩展）时不渲染消息 DOM，释放 WebKit 内存。
/// 数据常驻 messages 单例。
const isViewActive = ref(true)
const shouldRenderMessages = computed(() => displayMessages.value.length > 0 && isViewActive.value)

/** 有效选用可解析（含无显式选用时默认首个可用提供商）即可对话 */
const isConfigured = computed(() => isAgentProviderReady.value)

/** 滚底钮：有消息且非贴底；中止钮：仅输出中 */
const showScrollBtn = computed(() => displayMessages.value.length > 0 && !stickToBottom.value)
const showStopBtn = computed(() => agent.isGenerating.value)
const showFloatActions = computed(() => showScrollBtn.value || showStopBtn.value)
const isFloatPair = computed(() => showScrollBtn.value && showStopBtn.value)

/** 新会话清空后强制贴底 + 聚焦输入框 */
watch(
  () => displayMessages.value.length,
  (n) => {
    if (n === 0) {
      stickToBottom.value = true
      nextTick(() => textareaRef.value?.focus())
    }
  },
)

const appStore = useAppStore()

/**
 * 操作 accessory 后回归输入框（agent 主交互目标）：
 * - 选模型：Actions 监听 BaseSelect 的 focusout，relatedTarget 为空（Esc/选中/外点/toggle-off，
 *   含选原值）时自增 focusInputTick；Tab 切换 relatedTarget 非空不触发，保留主窗 Tab 环
 * - 从设置子视图返回（config → null；KeepAlive deactivate 下 watch 仍触发，nextTick 等 DOM 重插后 focus）
 */
watch(focusInputTick, () => nextTick(() => textareaRef.value?.focus()))
// 窗口获焦（Focused(true)）后聚焦输入框：mount 时窗口尚隐藏则跳过聚焦——
// 未激活应用内聚焦可编辑元素会触发 WebKit activateIgnoringOtherApps 抢走前台，
// 与「show 不抢 active」的设计相悖且干扰 frontmost 捕获时序
function onWinFocused() {
  if (appStore.activeExtId !== 'agent' || appStore.activeSubview || appStore.isDialogOpen) return
  textareaRef.value?.focus()
}
onMounted(() => window.addEventListener('window-focused', onWinFocused))
onUnmounted(() => window.removeEventListener('window-focused', onWinFocused))
watch(
  () => appStore.activeSubview,
  (sub, prev) => {
    if (prev === 'config' && !sub) nextTick(() => textareaRef.value?.focus())
  },
)

function isNearBottom(el: HTMLElement): boolean {
  return el.scrollHeight - el.scrollTop - el.clientHeight < NEAR_BOTTOM_PX
}

function onScroll() {
  const el = scrollRef.value
  if (!el) return
  stickToBottom.value = isNearBottom(el)
}

/** 用户点滚底：平滑滚动，贴底后由 onScroll 收 stickToBottom（按钮 leave 过渡） */
function scrollToBottom() {
  const el = scrollRef.value
  if (!el) return
  el.scrollTo({ top: el.scrollHeight, behavior: 'smooth' })
}

/** streaming 贴底：瞬时到位，避免 smooth 拖尾 */
function scrollToBottomInstant() {
  const el = scrollRef.value
  if (!el) return
  el.scrollTop = el.scrollHeight
  stickToBottom.value = true
}

let scrollRaf = 0
function scheduleScrollToBottom() {
  if (scrollRaf) return
  scrollRaf = requestAnimationFrame(() => {
    scrollRaf = 0
    if (stickToBottom.value) scrollToBottomInstant()
  })
}

/// 新消息 / streaming 增量：rAF 合并贴底滚底（流式阶段 height:auto，无逐帧高度插值）
watch(
  () => streamLayoutKey(agent.messages.value, agent.isGenerating.value),
  async () => {
    await nextTick()
    scheduleScrollToBottom()
  },
)

async function handleSubmit() {
  const text = inputText.value.trim()
  if (!text || agent.isGenerating.value) return
  inputText.value = ''
  // 发送后跟读最新输出
  stickToBottom.value = true
  await agent.sendMessage(text)
  await nextTick()
  scrollToBottomInstant()
  nextTick(() => textareaRef.value?.focus())
}

/** 菜单打开时按这些键先收起菜单：光标移走后命令 token 不再是输入末尾 */
const SLASH_CARET_KEYS = new Set(['ArrowLeft', 'ArrowRight', 'Home', 'End', 'PageUp', 'PageDown'])

/**
 * 输入区键盘接管（斜杠菜单打开时）：↑↓ 移动候选、Enter 执行、Esc 收起；
 * ←→ / Home / End 先收起菜单，把光标移动让回原生行为。
 * 被接住的键一律 preventDefault：BaseTextarea 见 defaultPrevented 即让位（不发 submit），
 * 因此命令可出现在已输入草稿之后而不误发送草稿。
 * Escape 必须 stopPropagation：否则冒泡到 useResultNavigation 会退出整个扩展。
 */
function onInputKeydown(e: KeyboardEvent) {
  if (!slashOpen.value || e.isComposing || e.keyCode === 229) return
  // 光标移走（左/右/Home/End）：命令 token 已不是正在输入的末尾，收起菜单让位给光标移动
  if (SLASH_CARET_KEYS.has(e.key)) {
    dismissSlash()
    return
  }
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    e.stopPropagation()
    slashIndex.value = wrapIndex(
      slashIndex.value,
      slashCommands.value.length,
      e.key === 'ArrowDown' ? 'down' : 'up',
    )
    return
  }
  // Shift+Enter 是输入换行（BaseTextarea 的提交同样排除 shift）：不消费，让换行插入并自然关闭菜单
  if (e.key === 'Enter' && !e.shiftKey) {
    e.preventDefault()
    e.stopPropagation()
    executeSlash(slashIndex.value)
    return
  }
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    dismissSlash()
  }
}

/** Esc / 失焦：收起菜单（文本保留，继续输入重新打开） */
function dismissSlash() {
  slashDismissed.value = true
}

/** 重新聚焦输入框：末尾仍是 `/` token 时恢复菜单（点击别处收起后回来不必再敲键） */
function revealSlash() {
  slashDismissed.value = false
}

/** 鼠标点击输入框：光标落在文本末尾才保留菜单，点在中间编辑时收起 */
function onInputClick() {
  if (!slashOpen.value) return
  const el = textareaRef.value?.textareaRef
  if (!el) return
  if (el.selectionStart !== el.value.length || el.selectionEnd !== el.value.length) {
    dismissSlash()
  }
}

function setSlashIndex(i: number) {
  slashIndex.value = i
}

/** 执行斜杠命令：只消费命令 token（前面的草稿保留），动作交给顶栏 Actions 执行 */
function executeSlash(index: number) {
  const parsed = slashInput.value
  const cmd = slashCommands.value[index]
  if (!parsed || !cmd) return
  inputText.value = inputText.value.slice(0, parsed.start).replace(/\s+$/, '')
  switch (cmd.id) {
    case 'new':
      void agent.newConversation()
      nextTick(() => textareaRef.value?.focus())
      break
    case 'model':
      modelMenuTick.value++
      break
    case 'history':
      if (userMessages.value.length === 0) {
        showToast(t('agent.slash.noHistory'))
        nextTick(() => textareaRef.value?.focus())
        return
      }
      historyMenuTick.value++
      break
  }
}

/**
 * 粘贴文件 → 引用文件路径。
 *
 * WebKit 对 Finder 复制的文件只在 paste 事件里给 File 对象（不给真实路径），
 * 文件粘进 textarea 会被直接丢弃。此处拦截文件粘贴，经 Rust 读 NSPasteboard
 * 的 file URL 转绝对路径插入光标处；路径读取失败回退事件里的纯文本。
 * 纯文本粘贴不拦截，保留原生行为（含富文本到纯文本的默认转换）。
 */
function onPaste(e: ClipboardEvent) {
  const dt = e.clipboardData
  if (!dt || !isFileClipboard(dt.types, dt.files.length)) return
  e.preventDefault()
  // clipboardData 只在事件分发期间可读：异步取路径前先同步取出文本兜底
  const fallback = dt.getData('text/plain')
  void insertPastedPaths(fallback)
}

async function insertPastedPaths(fallback: string) {
  let paths: string[] = []
  if (isTauri) {
    try {
      paths = await invoke<string[]>(CMD.agentClipboardFilePaths)
    } catch {
      paths = []
    }
  }
  const refs = formatFilePaths(paths)
  // 文件引用与插入点前的内容之间保证一个空格（前面已有空白则不重复、输入框开头不加）；
  // 纯文本回退按原生粘贴语义原样插入，不加空格。
  if (refs) await insertAtCursor(refs, { leadingSpace: true })
  else await insertAtCursor(fallback)
}

/** 在光标处插入文本（替换选中区），v-model 同步后把光标落到插入内容末尾 */
async function insertAtCursor(text: string, opts: { leadingSpace?: boolean } = {}) {
  if (!text) return
  const el = textareaRef.value?.textareaRef
  if (!el) return
  const value = el.value
  const start = el.selectionStart ?? value.length
  const end = el.selectionEnd ?? start
  // 初始位置（start=0）不加前导空格；前一个字符已是空白也不加
  const prefix = opts.leadingSpace && start > 0 && !/\s/.test(value[start - 1] ?? '') ? ' ' : ''
  inputText.value = value.slice(0, start) + prefix + text + value.slice(end)
  await nextTick()
  const caret = start + prefix.length + text.length
  // 异步取路径期间用户可能点了别处/切走应用：仅当输入框仍是焦点且应用仍持焦时回焦，
  // 避免把焦点从用户刚点的位置抢回（WebKit 聚焦可激活应用）
  if (document.activeElement === el && document.hasFocus()) el.focus()
  el.setSelectionRange(caret, caret)
}

/// 拦截 markdown-body 内的链接点击：用系统浏览器打开（不在 webview 内导航）
async function onContentClick(e: MouseEvent) {
  const target = e.target as HTMLElement | null
  const anchor = target?.closest?.('a') as HTMLAnchorElement | null
  if (!anchor) return
  const href = anchor.getAttribute('href') || ''
  // 仅拦截 http/https（mailto/tel 等让浏览器默认处理）
  if (!/^https?:\/\//i.test(href)) return
  e.preventDefault()
  e.stopPropagation()
  try {
    await open(href)
  } catch (err) {
    console.warn('Failed to open URL:', err)
  }
}

/// 聚焦输入框。窗口隐藏（未 key）时跳过（见 onWinFocused 注释），由窗口获焦事件补聚焦。
function maybeFocusInput() {
  if (appStore.activeSubview || appStore.isDialogOpen) return
  if (!document.hasFocus()) return
  nextTick(() => textareaRef.value?.focus())
}
onMounted(maybeFocusInput)
/// 窗口内再进入（最近使用 / 工具列表 / 扩展切换）：窗口已 key 不会有 window-focused，
/// KeepAlive 命中缓存也不再 mount——onActivated 是唯一补齐点（notes / translate 同范式）。
onActivated(maybeFocusInput)

/// Ctrl+C 中止当前 agent run（macOS 复制是 Cmd+C，Ctrl+C 不冲突）
/// 审批快捷键（Enter 放行 / Esc 拒绝）由全局 showConfirm 弹窗的 BaseDialog confirm
/// 模式自带（agent.ts watch pendingApproval 弹窗），此处不再拦截。
function onKeydown(e: KeyboardEvent) {
  if (e.ctrlKey && (e.key === 'c' || e.key === 'C')) {
    if (agent.isGenerating.value) {
      e.preventDefault()
      agent.abort()
    }
  }
}

/// 最近使用行副标题：最近一条用户消息（对话的当前任务），单行截断。
const summaryProvider = () => {
  const list = agent.messages.value
  for (let i = list.length - 1; i >= 0; i--) {
    const msg = list[i]
    if (!msg || msg.role !== 'user') continue
    const text = getMessageText(msg)
    if (text.trim()) return buildHistoryLabel(text, 1)
  }
  return ''
}
useScreenSummary(summaryProvider)
onMounted(() => {
  window.addEventListener('keydown', onKeydown)
})

/// 消息 DOM 在 deactivate 时卸载（释放 WebKit 内存），滚动位置随之丢失；按
/// 「贴底 / 阅读中」记下现场，激活重挂载后恢复：贴底仍贴底（含隐藏期间新增消息），
/// 阅读中回到原偏移。会话内容常驻 messages 单例，不因卸载丢失。
let savedScrollTop: number | null = null
let savedAtBottom = true

onActivated(() => {
  isViewActive.value = true
  const restoreAtBottom = savedAtBottom && stickToBottom.value
  nextTick(() => {
    const el = scrollRef.value
    if (!el) return
    if (restoreAtBottom) {
      scrollToBottomInstant()
      return
    }
    if (savedScrollTop != null) {
      el.scrollTop = savedScrollTop
      stickToBottom.value = isNearBottom(el)
    }
  })
})
onDeactivated(() => {
  const el = scrollRef.value
  if (el) {
    savedScrollTop = el.scrollTop
    savedAtBottom = isNearBottom(el)
  }
  isViewActive.value = false
})
onUnmounted(() => {
  window.removeEventListener('keydown', onKeydown)
  if (scrollRaf) cancelAnimationFrame(scrollRaf)
})
</script>

<style scoped>
/* 绝对定位填充 scrollContainer（突破 paddingTop），
   让消息滚至搜索栏和输入框下层 */
.agent-layout {
  position: absolute;
  inset: 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

/* 未配置空态：视觉归 BaseSetupState，此处仅补偿搜索栏留白 */
.agent-setup {
  min-height: 0;
  padding: var(--chrome-fade-height) var(--space) var(--space);
}

/* 空态：在搜索栏和悬浮输入之间居中；底预留输入岛避免重叠 */
.agent-empty {
  flex: 1 1 0%;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  text-align: center;
  padding: var(--chrome-fade-height) var(--space) var(--agent-footer-reserve);
}

/*
 * 消息滚动区：铺满 layout，底被悬浮输入盖住
 * - 顶 padding = chrome-fade，消息可滚入搜索栏下层
 * - 底预留 = 末尾 spacer 元素（见模板注释），不用 padding-bottom
 */
.agent-scroll {
  flex: 1 1 0%;
  display: flex;
  flex-direction: column;
  gap: var(--space);
  min-height: 0;
  overflow-y: auto;
  padding: var(--chrome-fade-height) var(--space) 0;
  /* scrollIntoView（block:start）对齐到 padding-top 内侧，避免消息被搜索栏 chrome-fade 遮挡 */
  scroll-padding-top: var(--chrome-fade-height);
}

/* 底部预留高度 = footer 实际高 + 底边距(--space)，与 chrome-fade-bottom 对齐 */
.agent-footer-spacer {
  flex: none;
  height: var(--agent-footer-reserve);
}

/* 消息行：用户右 / 助手左 */
.agent-row {
  display: flex;
  width: 100%;
  min-width: 0;
}

.agent-row--user {
  justify-content: flex-end;
}

.agent-row--assistant {
  justify-content: flex-start;
}

/* 用户气泡：accent 浅染实底（--color-bubble）；描边同系 accent-line-soft */
.agent-bubble--user {
  max-width: 85%;
  padding: 10px var(--space);
  border: 1px solid var(--accent-line-soft);
  border-radius: var(--radius-panel);
  background: var(--color-bubble);
  color: var(--color-text-primary);
  font-size: 14px;
  line-height: 1.65;
  white-space: pre-wrap;
  word-break: break-word;
}

/* 助手卡：布局；面/抬升 = soft-card（与 system-status 等同） */
.agent-card {
  max-width: 100%;
  width: 100%;
  display: flex;
  flex-direction: column;
  gap: var(--space);
  min-width: 0;
  padding: var(--space);
}

/* 错误 / 中止 notice（不进 LLM）；内垫与 step 同 --space-soft */
.agent-notice {
  display: flex;
  align-items: flex-start;
  gap: 6px;
  padding: var(--space-soft);
  border-radius: var(--radius-ctrl);
  line-height: 1.5;
  word-break: break-word;
}

.agent-notice i {
  margin-top: 1px;
  font-size: 14px;
}

.agent-notice--error {
  color: var(--color-danger);
  background: var(--color-danger-soft);
}

.agent-notice--aborted {
  color: var(--color-text-muted);
  background: var(--color-mist);
}

/* 轮次预算耗尽状态行（正常收尾，非错误） */
.agent-notice--limit {
  color: var(--color-text-muted);
  background: var(--color-mist);
}

/* 底部渐隐：高度跟随输入岛（覆盖全局 --chrome-fade-bottom-height），渐隐精确贴合 footer 区域 */
.chrome-fade-bottom {
  height: var(--agent-footer-reserve);
}

/* 底部输入岛：absolute；边距 --space；抬升 --shadow-bar */
.agent-footer {
  position: absolute;
  inset-inline: var(--space);
  bottom: var(--space);
  z-index: 10;
  flex: none;
}
.agent-footer :deep(.ui-field) {
  box-shadow: var(--shadow-bar);
}
.agent-footer :deep(.ui-field:focus-within) {
  box-shadow: var(--shadow-bar) !important;
}

/*
 * 斜杠命令菜单：贴输入岛上沿，宽度与输入岛一致。
 * 悬浮动作（滚底/中止）出现时整体上移一个按钮高，两浮层不叠。
 */
.agent-slash-panel {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 100%;
  z-index: 11;
  max-height: 240px;
  margin-bottom: var(--space);
  overflow-y: auto;
}

.agent-slash-panel.is-lifted {
  margin-bottom: calc(var(--space) + 38px);
}

/*
 * 输入框上方：零宽锚点钉在水平中线（left:50%, width:0）
 * 两钮均 absolute，只改 translate → solo/pair 切换可插值，中止消失后滚底能滑回正中
 */
.agent-float-actions {
  position: absolute;
  bottom: 100%;
  left: 50%;
  width: 0;
  height: 30px;
  /* 与消息区距输入岛的恒定间距一致（--space，gap 提供） */
  margin-bottom: var(--space);
  z-index: 10;
}

.agent-float-group-enter-active,
.agent-float-group-leave-active {
  transition: opacity var(--duration-normal) var(--ease-out);
}
.agent-float-group-leave-active {
  transition: opacity var(--duration-fast) var(--ease-in);
}
.agent-float-group-enter-from,
.agent-float-group-leave-to {
  opacity: 0;
}
.agent-float-btn-enter-active,
.agent-float-btn-leave-active {
  transition:
    opacity var(--duration-normal) var(--ease-out),
    scale var(--duration-normal) var(--ease-out),
    translate var(--duration-normal) var(--ease-out);
}
.agent-float-btn-leave-active {
  transition:
    opacity var(--duration-fast) var(--ease-in),
    scale var(--duration-fast) var(--ease-in),
    translate var(--duration-fast) var(--ease-in);
}
.agent-float-btn-enter-from,
.agent-float-btn-leave-to {
  opacity: 0;
  scale: 0.9;
}

/*
 * 中止按钮 aurora 依赖 @property 插值自定义属性。
 * 现代 WKWebView（较新 macOS）可用；不支持时退化为静态多层 background，功能不受影响。
 */
@property --agent-ai-angle {
  syntax: '<angle>';
  initial-value: 0deg;
  inherits: false;
}
@property --ax {
  syntax: '<percentage>';
  initial-value: 28%;
  inherits: false;
}
@property --ay {
  syntax: '<percentage>';
  initial-value: 36%;
  inherits: false;
}
@property --bx {
  syntax: '<percentage>';
  initial-value: 74%;
  inherits: false;
}
@property --by {
  syntax: '<percentage>';
  initial-value: 64%;
  inherits: false;
}
@property --cx {
  syntax: '<percentage>';
  initial-value: 50%;
  inherits: false;
}
@property --cy {
  syntax: '<percentage>';
  initial-value: 70%;
  inherits: false;
}

/*
 * 浮钮：soft-surface 面 + --shadow-float*；!important 压 soft-chip。
 * 中止 aurora 用多层 background（WK 裁 ::before 失败）。
 */
.agent-float-actions :deep(.agent-float-scroll),
.agent-float-actions :deep(.agent-float-stop) {
  position: absolute;
  top: 0;
  left: 0;
  box-sizing: border-box;
  height: 30px;
  border: 1px solid var(--soft-surface-border);
  border-radius: 9999px;
  background: var(--soft-surface-fill);
  backdrop-filter: blur(var(--soft-surface-blur)) saturate(var(--soft-surface-saturate));
  -webkit-backdrop-filter: blur(var(--soft-surface-blur)) saturate(var(--soft-surface-saturate));
  box-shadow: var(--shadow-float) !important;
  transition:
    translate var(--duration-normal) var(--ease-out),
    box-shadow 220ms var(--ease-out),
    border-color 220ms var(--ease-out),
    background-color 220ms var(--ease-out) !important;
}
.agent-float-actions :deep(.agent-float-scroll:hover:not(:disabled)),
.agent-float-actions :deep(.agent-float-stop:hover:not(:disabled)) {
  border-color: var(--soft-surface-border) !important;
  box-shadow: var(--shadow-float-hover) !important;
}
.agent-float-actions :deep(.agent-float-scroll:hover:not(:disabled)),
.agent-float-actions :deep(.agent-float-scroll:active:not(:disabled)) {
  background: var(--soft-surface-fill) !important;
}
.agent-float-actions :deep(.agent-float-scroll:active:not(:disabled)),
.agent-float-actions :deep(.agent-float-stop:active:not(:disabled)) {
  border-color: var(--soft-surface-border) !important;
  box-shadow: var(--shadow-float-active) !important;
}

/* 滚底：圆。solo 居中；pair 整颗在中线左侧（右缘 = 中线 - 4px 半槽） */
.agent-float-actions :deep(.agent-float-scroll) {
  width: 30px;
  min-width: 30px;
  padding: 0;
}
.agent-float-actions :deep(.agent-float-scroll.is-solo) {
  translate: -50% 0;
}
.agent-float-actions :deep(.agent-float-scroll.is-pair-side) {
  translate: calc(-100% - 4px) 0;
}

/* 中止：solo 居中；pair 左缘 = 中线 + 4px 半槽 */
.agent-float-actions :deep(.agent-float-stop.is-solo) {
  translate: -50% 0;
}
.agent-float-actions :deep(.agent-float-stop.is-pair-side) {
  translate: 4px 0;
}

/* 中止：胶囊 + aurora（--agent-aurora-*）；锁边/底压 soft-chip */
.agent-float-actions :deep(.agent-float-stop),
.agent-float-actions :deep(.agent-float-stop:hover:not(:disabled)),
.agent-float-actions :deep(.agent-float-stop:active:not(:disabled)) {
  --agent-aurora-base: color-mix(in srgb, var(--color-card-solid) 96%, transparent);
  width: auto;
  min-width: 48px;
  padding: 0 14px;
  border-color: var(--soft-surface-border) !important;
  background:
    radial-gradient(
      circle at var(--ax) var(--ay),
      color-mix(in srgb, var(--color-accent) 28%, transparent) 0%,
      transparent 55%
    ),
    radial-gradient(
      circle at var(--bx) var(--by),
      color-mix(in srgb, var(--color-accent) 16%, var(--color-card-solid)) 0%,
      transparent 50%
    ),
    radial-gradient(
      circle at var(--cx) var(--cy),
      color-mix(in srgb, var(--agent-aurora-warm) 32%, transparent) 0%,
      transparent 52%
    ),
    conic-gradient(
      from var(--agent-ai-angle),
      transparent 0deg 170deg,
      color-mix(in srgb, var(--color-accent) 22%, var(--color-card-solid)) 210deg,
      color-mix(in srgb, var(--agent-aurora-warm-hi) 26%, var(--color-card-solid)) 255deg,
      color-mix(in srgb, var(--color-accent) 14%, transparent) 300deg,
      transparent 340deg 360deg
    ),
    var(--agent-aurora-base) !important;
  background-origin: padding-box;
  background-clip: padding-box;
  animation:
    agent-ai-rotate 5.5s linear infinite,
    agent-ai-aurora 3.8s ease-in-out infinite;
}

/* hover：仅压暗底，光层复用 */
.agent-float-actions :deep(.agent-float-stop:hover) {
  --agent-aurora-base: color-mix(in srgb, var(--color-card-solid) 92%, transparent);
}

.agent-float-actions :deep(.agent-float-scroll i),
.agent-float-actions :deep(.agent-float-stop i) {
  position: relative;
  font-size: 14px;
}

/* 中止图标：实心主色字（非 danger 红） */
.agent-float-actions :deep(.agent-float-stop i) {
  color: var(--color-text-primary);
}

@keyframes agent-ai-rotate {
  to {
    --agent-ai-angle: 360deg;
  }
}

@keyframes agent-ai-aurora {
  0%,
  100% {
    --ax: 28%;
    --ay: 36%;
    --bx: 74%;
    --by: 64%;
    --cx: 48%;
    --cy: 72%;
  }
  33% {
    --ax: 52%;
    --ay: 58%;
    --bx: 42%;
    --by: 32%;
    --cx: 68%;
    --cy: 42%;
  }
  66% {
    --ax: 68%;
    --ay: 28%;
    --bx: 30%;
    --by: 72%;
    --cx: 32%;
    --cy: 55%;
  }
}
</style>
