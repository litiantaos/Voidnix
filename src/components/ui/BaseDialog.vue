<template>
  <Teleport to="body">
    <div flex items="center" inset="0" justify="center" fixed z="100">
      <Transition
        appear
        enter-from-class="backdrop-from"
        enter-active-class="backdrop-active"
        leave-active-class="backdrop-active"
        leave-to-class="backdrop-from"
      >
        <div v-if="visible" class="backdrop-to" inset="0" absolute @click="onOverlayClick" />
      </Transition>
      <Transition appear enter-from-class="dialog-from" leave-to-class="dialog-from">
        <div
          v-if="visible"
          ref="dialogRef"
          class="dialog-to radius-panel"
          :class="[sizeClass, { 'has-footer': resolvedShowFooter }]"
          outline="none"
          flex="~ col"
          relative
          z="10"
          role="dialog"
          aria-modal="true"
          :aria-labelledby="titleId"
          :aria-describedby="message ? descId : undefined"
          tabindex="-1"
        >
          <!-- 内容区通铺；顶/底 chrome 浮层盖住，滚动时形成延伸感 -->
          <div class="dialog-body hide-scrollbar" overflow="auto" flex="1" min-h="0">
            <slot>
              <!-- markdown 模式：与 agent / ai-providers 的 .markdown-body 同范式 -->
              <div
                v-if="message && markdown"
                :id="descId"
                class="markdown-body"
                text="sm primary"
                leading="relaxed"
              >
                <div class="md-full" v-html="renderedMarkdown" />
              </div>
              <p
                v-else-if="message"
                :id="descId"
                text="xs secondary"
                leading="relaxed"
                whitespace="pre-wrap"
                break="all"
              >
                {{ message }}
              </p>
            </slot>
          </div>

          <div
            class="dialog-chrome dialog-chrome-header"
            text="sm primary"
            font="bold"
            select="none"
          >
            <slot name="header">
              <h3 :id="titleId">
                {{ title }}
              </h3>
            </slot>
          </div>

          <div v-if="resolvedShowFooter" class="dialog-chrome dialog-chrome-footer">
            <slot name="footer">
              <div flex gap="2" justify="between" items="center">
                <div>
                  <slot name="footer-start" />
                </div>
                <div flex gap="2">
                  <BaseButton v-if="showCancel" :active="focusIndex === 0" @click="close('cancel')">
                    {{ cancelLabel || t('common.cancel') }}
                  </BaseButton>
                  <BaseButton
                    variant="primary"
                    :active="focusIndex === 1"
                    :disabled="confirmDisabled"
                    :loading="confirmLoading"
                    @click="requestConfirm"
                  >
                    {{ okLabel || t('common.confirm') }}
                  </BaseButton>
                </div>
              </div>
            </slot>
          </div>
        </div>
      </Transition>
    </div>
  </Teleport>
</template>

<script setup lang="ts">
import { ref, computed, onMounted, onUnmounted, onDeactivated, nextTick, useId } from 'vue'
import BaseButton from './BaseButton.vue'
import { renderMarkdown } from '@/utils/markdown'
import { t } from '@/runtime/i18n'
import { getFocusableElements, isComposing, trapFocus } from '@/utils/dom'

/** 弹窗关闭来源 */
export type CloseReason = 'cancel' | 'escape' | 'overlay' | 'dismiss'

/**
 * variant 驱动弹窗行为模式：
 * - confirm：确认对话框。默认显示 footer，支持方向键/回车导航，焦点聚焦确认按钮
 * - form：表单面板。默认隐藏 footer。有 footer 时回车提交：
 *   单行 INPUT（方便「改完直接回车创建」）；BaseSelect 自管 Enter（关=开/开=选），不参与提交。
 *   多行 textarea 不提交。焦点聚焦首个输入，遮罩始终可关闭
 *
 * closeOnConfirm：false 时确定/回车只 emit confirm、不关窗，由父级在异步结果后决定卸载
 * （如新建文件：失败 toast 时弹窗保持，避免先关再开）。
 *
 * KeepAlive 切走 / 扩展切换：onDeactivated 以 dismiss 关窗（Teleport 挂 body，不关会残留）。
 */
interface Props {
  title: string
  message?: string
  /** message 以 markdown 渲染（列表/加粗/行内代码，sanitize 走 renderMarkdown） */
  markdown?: boolean
  variant?: 'confirm' | 'form'
  size?: 'sm' | 'md' | 'lg'
  okLabel?: string
  cancelLabel?: string
  showCancel?: boolean
  showFooter?: boolean | null
  /** 确定时是否先关窗再 emit confirm（默认 true） */
  closeOnConfirm?: boolean
  /** 确认按钮禁用（键盘 Enter / 按钮点击共用同一守卫，不只是视觉） */
  confirmDisabled?: boolean
  /** 确认按钮加载态：禁用 + spinner，供异步提交期防重入 */
  confirmLoading?: boolean
}

const props = withDefaults(defineProps<Props>(), {
  variant: 'confirm',
  size: 'sm',
  showCancel: true,
  showFooter: null,
  closeOnConfirm: true,
  confirmDisabled: false,
  confirmLoading: false,
})

const renderedMarkdown = computed(() => (props.markdown ? renderMarkdown(props.message) : ''))

const emit = defineEmits<{
  confirm: []
  cancel: [reason: CloseReason]
}>()

const resolvedShowFooter = computed(() => {
  if (props.showFooter !== null) return props.showFooter
  return props.variant === 'confirm'
})

const dialogRef = ref<HTMLElement>()
const titleId = useId()
const descId = useId()
let previousFocusEl: HTMLElement | null = null

const focusIndex = ref(1)

const visible = ref(true)
let closing = false
let closeTimer: ReturnType<typeof setTimeout> | null = null

/** 确定：默认关窗后 emit；closeOnConfirm=false 时仅 emit，父级自行卸窗 */
function requestConfirm() {
  // 键盘 Enter 直接走这里，不经过按钮原生 disabled；禁用/加载态须在同一入口收口
  if (props.confirmDisabled || props.confirmLoading) return
  if (props.closeOnConfirm === false) {
    if (closing) return
    emit('confirm')
    return
  }
  close()
}

function close(reason?: CloseReason) {
  if (closing) return
  closing = true
  visible.value = false
  // M-fe2：保存 timer handle，onUnmounted 清理避免组件在过渡期内被父级 v-if 干掉后仍 emit
  closeTimer = setTimeout(() => {
    closeTimer = null
    if (reason === undefined) emit('confirm')
    else emit('cancel', reason)
  }, 200)
}

// ── 内容驱动高度动画（FLIP）──
// CSS transition 感知不到 auto 高度的内容变化（height 声明恒 auto、computed 值不变，
// interpolate-size 也只解决显式声明切换的插值），必须 JS 测量：RO 侦测自然高度变化
// → 锁旧显示高（px）→ reflow 提交起点 → 写新自然高（px）由 transition 插值 →
// 结束清回 auto。RO 回调在布局后、绘制前，锁回旧高同帧生效不闪帧；
// 动画期间 unobserve 防自触发（设 height 本身会再派发 RO）。
const HEIGHT_ANIM_MS = 230 // = transition --duration-normal 200ms + 余量
const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches
let heightObserver: ResizeObserver | null = null
let heightSettleTimer: ReturnType<typeof setTimeout> | null = null
let lastNaturalHeight = 0

function onDialogResize() {
  const el = dialogRef.value
  if (!el || closing || !visible.value) return
  const target = el.getBoundingClientRect().height
  if (target === lastNaturalHeight) return
  if (reducedMotion) {
    lastNaturalHeight = target
    return
  }
  heightObserver!.unobserve(el)
  el.style.height = `${lastNaturalHeight}px`
  void el.offsetHeight
  el.style.height = `${target}px`
  scheduleHeightSettle(el, target)
}

/** 过渡结束后清回 auto；窗口期内内容再变则以过渡终点为起点续动画（不闪帧）。 */
function scheduleHeightSettle(el: HTMLElement, from: number) {
  if (heightSettleTimer) clearTimeout(heightSettleTimer)
  heightSettleTimer = setTimeout(() => {
    heightSettleTimer = null
    // 关窗淡出中不再续动画/重挂观察（组件即将卸载，onUnmounted 会 disconnect）
    if (closing) return
    el.style.height = ''
    const natural = el.getBoundingClientRect().height
    if (natural !== from) {
      heightObserver!.unobserve(el)
      el.style.height = `${from}px`
      void el.offsetHeight
      el.style.height = `${natural}px`
      scheduleHeightSettle(el, natural)
      return
    }
    lastNaturalHeight = natural
    heightObserver!.observe(el)
  }, HEIGHT_ANIM_MS)
}

const sizeClass = computed(() => {
  const sizeMap: Record<string, string> = {
    sm: 'w-40% max-h-80vh',
    md: 'w-60% max-h-80vh',
    lg: 'w-90% max-h-90vh',
  }
  return sizeMap[props.size]
})

/// 是否当前最晚挂载的模态弹窗：多个 BaseDialog 叠加（如扩展弹窗上弹检查更新）时
/// 仅顶层消费键盘——document 级监听间 stopPropagation 无法互相阻断（同节点上的
/// 监听均会收到），靠 DOM 序判定归属（Teleport 容器依次 append body，树序即挂载序；
/// 判据与 isModalDialogOpen 同为 DOM 探测，零新增状态）。
function isTopmostDialog(): boolean {
  const dialogs = document.querySelectorAll('[role="dialog"][aria-modal="true"]')
  return dialogs.length === 0 || dialogs[dialogs.length - 1] === dialogRef.value
}

function onKeyDown(e: KeyboardEvent) {
  // 关闭中 / 已关（含 KeepAlive dismiss 后监听随组件保活）：不再消费键盘
  if (closing || !visible.value) return
  // 叠加弹窗让位：仅顶层消费，防底层表单在检查更新弹窗下被同一 Enter 意外提交
  if (!isTopmostDialog()) return

  // Escape：始终关闭弹窗
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    close('escape')
    return
  }

  // Tab：焦点陷阱循环（两种模式通用）
  if (e.key === 'Tab') {
    trapFocus(getFocusableElements(dialogRef.value!), e)
    return
  }

  const target = e.target as HTMLElement
  const isTextarea = target.tagName === 'TEXTAREA' || target.isContentEditable
  const isField =
    target.tagName === 'INPUT' ||
    target.tagName === 'TEXTAREA' ||
    target.tagName === 'SELECT' ||
    target.isContentEditable

  // form：方向键留给弹窗内容（多选列表等）；外层列表按 isModalDialogOpen 让位
  if (
    props.variant === 'form' &&
    (e.key === 'ArrowDown' ||
      e.key === 'ArrowUp' ||
      e.key === 'Home' ||
      e.key === 'End' ||
      e.key === 'PageDown' ||
      e.key === 'PageUp')
  ) {
    e.stopPropagation()
    // 不 preventDefault：内容区 listbox 仍可自行处理
    return
  }

  // form + footer 回车提交：单行 INPUT（BaseSelect 自管 Enter，不冒泡到此）；
  // 焦点已脱出弹窗子树（WKWebView 自我激活的激活事务重评估偶发夺走焦点，
  // input 失焦到 body）时同样提交——弹窗是模态键盘唯一消费者，回车意图即确认
  const focusInDialog = !!dialogRef.value?.contains(e.target as Node)
  if (
    props.variant === 'form' &&
    resolvedShowFooter.value &&
    e.key === 'Enter' &&
    !isComposing(e) &&
    !isTextarea &&
    (target.tagName === 'INPUT' || !focusInDialog)
  ) {
    e.preventDefault()
    e.stopPropagation()
    requestConfirm()
    return
  }

  // 以下按键仅 confirm 模式有效
  if (props.variant !== 'confirm') return

  // 输入框内不拦截方向键和回车
  if (isField) return

  if (e.key === 'ArrowRight') {
    e.preventDefault()
    if (props.showCancel) focusIndex.value = 1
    return
  }

  if (e.key === 'ArrowLeft') {
    e.preventDefault()
    if (props.showCancel) focusIndex.value = 0
    return
  }

  if (e.key === 'Enter') {
    e.preventDefault()
    e.stopPropagation()
    if (focusIndex.value === 1) {
      requestConfirm()
    } else {
      close('cancel')
    }
  }
}

function onOverlayClick() {
  close('overlay')
}

onMounted(() => {
  // 键盘监听挂 document 级（与 onKeyStroke 同层）：弹窗聚焦输入框触发 WKWebView
  // 自我激活后，激活事务的 key 重评估偶发把焦点脱出弹窗子树（input 失焦到 body），
  // 事件不再冒泡经过弹窗容器，容器级 @keydown 会让 Enter/Esc 永久失灵。模态弹窗
  // 打开期间其余全局监听均按 isModalDialogOpen 让位，document 级是正确层级
  document.addEventListener('keydown', onKeyDown)
  previousFocusEl = document.activeElement as HTMLElement
  // 高度动画基线：挂载时记录自然高（appear 过渡只动 opacity/transform，高度即终值）
  if (dialogRef.value) {
    lastNaturalHeight = dialogRef.value.getBoundingClientRect().height
    if (!reducedMotion && typeof ResizeObserver !== 'undefined') {
      heightObserver = new ResizeObserver(onDialogResize)
      heightObserver.observe(dialogRef.value)
    }
  }
  nextTick(() => {
    const el = dialogRef.value
    if (!el) return
    const focusable = getFocusableElements(el)
    if (focusable.length > 0) {
      if (props.variant === 'confirm') {
        // 确认型：聚焦确认按钮（最后一个可聚焦元素）
        focusable[focusable.length - 1]?.focus()
      } else {
        // 表单型：聚焦第一个输入
        focusable[0].focus()
      }
    } else if (dialogRef.value) {
      dialogRef.value.focus()
    }
  })
})

// KeepAlive 切走（快捷键换扩展等）：Teleport 已挂 body，必须卸窗，否则残留遮罩
onDeactivated(() => {
  if (closing || !visible.value) return
  close('dismiss')
})

onUnmounted(() => {
  document.removeEventListener('keydown', onKeyDown)
  // M-fe2：组件提前销毁时清 timer，避免已卸载组件继续 emit
  if (closeTimer) {
    clearTimeout(closeTimer)
    closeTimer = null
  }
  if (heightSettleTimer) {
    clearTimeout(heightSettleTimer)
    heightSettleTimer = null
  }
  heightObserver?.disconnect()
  if (previousFocusEl && typeof previousFocusEl.focus === 'function') {
    previousFocusEl.focus()
  }
})
</script>

<style scoped>
.backdrop-active {
  /* 仅 opacity（GPU 合成）；遮罩色常驻，靠透明度淡入 */
  transition: opacity var(--duration-normal) var(--ease-out);
}
.backdrop-to {
  background-color: var(--color-dialog-overlay);
}
.backdrop-from {
  opacity: 0;
}

.dialog-to {
  opacity: 1;
  transform: scale(1);
  /* 进出场（opacity/transform，GPU 合成；box-shadow 带 32px 大模糊不过渡——每帧光栅化致顿
     且跨引擎插值不一致，阴影始终在场靠整体 opacity 淡入）+ 内容形态切换时高度平滑重排
     （起点/终点由 JS 显式写入 px，见 script 高度动画；auto 高度的内容变化 CSS 感知不到）。
     transition 常驻：进出场 from/to 类只供起止值，无需 active 类 */
  transition:
    opacity var(--duration-normal) var(--ease-out),
    transform var(--duration-normal) var(--ease-out),
    height var(--duration-normal) var(--ease-out);
  /* 独立 dialog 面（非 soft-surface）：近实白 + 中性描边 + elevation；内容通铺，chrome 浮层渐隐 */
  overflow: hidden;
  background: var(--dialog-fill);
  border: 1px solid var(--dialog-border);
  backdrop-filter: none;
  -webkit-backdrop-filter: none;
  box-shadow: var(--shadow-dialog);
  /* 高度动画写入显式 height：border-box 使其与 getBoundingClientRect（含边框）同一量纲，
     锁高/写目标不产生边框厚度偏移；max-h 亦按同框约束 */
  box-sizing: border-box;
  /* 标题 / 底栏浮层预留（与 .dialog-chrome 高度对齐） */
  --dialog-chrome-top: 52px;
  --dialog-chrome-bottom: 16px;
}
.dialog-to.has-footer {
  --dialog-chrome-bottom: 64px;
}
.dialog-from {
  opacity: 0;
  transform: scale(0.96);
}

.dialog-body {
  padding: var(--dialog-chrome-top) 16px var(--dialog-chrome-bottom);
}

/*
 * 顶/底 chrome 浮层：实色→透明渐变，内容滚入时有延伸感。
 * header 只展示文案，不吃点击；footer 内控件恢复 pointer-events。
 */
.dialog-chrome {
  position: absolute;
  inset-inline: 0;
  z-index: 2;
  pointer-events: none;
}
.dialog-chrome-header {
  top: 0;
  padding: 16px 16px 20px;
  background: linear-gradient(
    to bottom,
    var(--dialog-fill) 0%,
    var(--dialog-fill) 52%,
    transparent 100%
  );
}
.dialog-chrome-footer {
  bottom: 0;
  padding: 20px 16px 16px;
  background: linear-gradient(
    to top,
    var(--dialog-fill) 0%,
    var(--dialog-fill) 52%,
    transparent 100%
  );
}
.dialog-chrome-footer :deep(button),
.dialog-chrome-footer :deep([role='button']),
.dialog-chrome-footer :deep(a) {
  pointer-events: auto;
}
/* 默认 footer 行容器也要可点（包住按钮与 footer-start） */
.dialog-chrome-footer > * {
  pointer-events: auto;
}
</style>
