<template>
  <!-- 铺满整屏的透明覆盖层：面板由 CSS 绘制；点空白（self）取消 -->
  <div v-show="visible" class="switcher-root" @mousedown.self="cancel">
    <!-- :key 会话自增：每次唤出重挂，进场动画重走；顶位 = 布局条底 + 间距（靠近布局条） -->
    <div
      :key="session"
      class="switcher-panel radius-window"
      :class="{ 'switcher-exit': exiting }"
      :style="panelStyle"
    >
      <!-- 每个 app 一张卡片：左上角 app 图标 + 名称，大图显示选中窗口，
           下方标题行显示窗口标题，胶片展示该 app 的全部窗口；
           TransitionGroup FLIP 承担增删卡片 / 换位的布局过渡 -->
      <TransitionGroup name="switcher-grid" tag="div" class="switcher-stacks hide-scrollbar">
        <div
          v-for="(g, gi) in groups"
          :key="g.pid"
          class="switcher-stack"
          :class="{ 'switcher-stack-selected': sel.gi === gi }"
          :data-gi="gi"
          @click="activateStack(gi)"
          @mouseenter="enterStack(gi)"
        >
          <div class="switcher-caption">
            <img v-if="g.icon" :src="g.icon" alt="" class="switcher-app-icon" />
            <span class="switcher-app">{{ g.app }}</span>
            <span v-if="g.windows.length > 1" class="switcher-count tabular-nums">
              {{ g.windows.length }}
            </span>
          </div>
          <div class="switcher-thumb radius-panel">
            <!-- 选中窗口切换（键盘轮换 / 悬浮胶片）交叉淡入：默认 mode 新旧图同时
                 过渡叠位，out-in 会先露井底再进新图（闪背景色的回归记录） -->
            <Transition name="switcher-fade">
              <img
                v-if="thumbOf(topWindow(gi))"
                :key="'shot-' + topWindow(gi)?.id"
                :src="thumbOf(topWindow(gi))"
                alt=""
                class="switcher-shot"
              />
              <img
                v-else-if="g.icon"
                :key="'icon-' + topWindow(gi)?.id"
                :src="g.icon"
                alt=""
                class="switcher-placeholder"
              />
              <span
                v-else
                :key="'none-' + topWindow(gi)?.id"
                class="switcher-placeholder i-ri-window-line text-muted"
              />
            </Transition>
            <BaseButton
              v-if="sel.gi === gi"
              variant="default"
              icon="i-ri-close-line !text-xs"
              class="switcher-close"
              :title="t('windowManager.closeWindow')"
              @mousedown.prevent
              @click.stop="closeWindow(gi)"
            />

            <!-- 窗口胶片：常显叠在多窗口卡片的大图底部，不额外占卡片高度；
                 完整小缩略图横向滚动，点击直切、悬浮预览。
                 外层 Transition 承担整条显隐（缩到单窗时淡出而非瞬时卸载），
                 内层 TransitionGroup FLIP 承担行内增删的补位滑动 -->
            <Transition name="switcher-strip-out">
              <div
                v-if="g.windows.length > 1"
                class="switcher-strip"
                :class="{ 'switcher-strip-center': g.windows.length <= 4 }"
                @click.stop
                @wheel="onStripWheel"
              >
                <TransitionGroup name="switcher-film" tag="div" class="switcher-film-row">
                  <button
                    v-for="(w, wi) in g.windows"
                    :key="w.id"
                    type="button"
                    class="switcher-mini"
                    :class="{ 'switcher-mini-active': sel.gi === gi && sel.wi === wi }"
                    :data-wi="wi"
                    :title="w.title || g.app"
                    @mousedown.prevent
                    @mouseenter="previewWindow(gi, wi)"
                    @click.stop="activate(g, w)"
                  >
                    <img v-if="thumbOf(w)" :src="thumbOf(w)" alt="" />
                    <img v-else-if="g.icon" :src="g.icon" alt="" class="switcher-mini-icon" />
                    <span v-else class="switcher-mini-fallback i-ri-window-line text-muted" />
                  </button>
                </TransitionGroup>
              </div>
            </Transition>
          </div>
          <div class="switcher-title">{{ topWindow(gi)?.title || g.app }}</div>
        </div>
      </TransitionGroup>

      <div v-if="data && !data.thumbnails" class="switcher-warn text-xs text-warning">
        {{ t('windowManager.switcherNoThumbnails') }}
      </div>
    </div>
  </div>
</template>

<script setup lang="ts">
import { ref, reactive, computed, watch, nextTick, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import BaseButton from '@/components/ui/BaseButton.vue'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { CMD } from '@/commands'
import { t } from '@/runtime/i18n'
import { isTauri } from '@/utils/tauri'
import {
  cycleWindow,
  moveGroup,
  selectionAt,
  type Selection,
  type SwitcherData,
  type SwitcherGroup,
  type SwitcherWindow,
} from '../switcherLogic'

const data = ref<SwitcherData | null>(null)
/** 实时采集到的缩略图（按 wid 覆盖 Rust 快照里的缓存图） */
const thumbs = reactive(new Map<number, string>())
const groups = computed(() => data.value?.groups ?? [])
const sel = reactive<Selection>({ gi: 0, wi: 0 })
/** 各卡片未被选中时显示的窗口下标（pid → wi）：悬浮抬起 / 键盘轮换后留在原处 */
const tops = reactive(new Map<number, number>())
const session = ref(0)
/** 切换器视图显隐：与顶部布局条同窗，独立控制 */
const visible = ref(false)
/** 切换命令在途：面板即将隐藏，防重复点击重复聚焦 */
const switching = ref(false)
/** 离场前奏：Vue 面板自身收缩/淡出，随后 NSWindow alpha 淡出 */
const exiting = ref(false)
/** 关闭窗口在途：防连点导致误关下一个窗口 */
const closing = ref(false)
/** 唤出时刻：面板重挂后 WebKit 按旧指针位置补发合成 mouseenter，短窗口内忽略悬浮 */
let shownAt = 0
const HOVER_GUARD_MS = 250

/** 面板顶位：布局条（p-3×2 + h-14 = 80 高）底边 + 间距，与顶部布局条靠近成一列；
 *  布局条顶位（菜单栏高度 + 8）由 Rust 先行注入 __snapPanelData，此处随事件读取 */
const SNAP_BAR_HEIGHT = 80
const SNAP_GAP = 24
const FALLBACK_SNAP_TOP = 47
const panelTop = ref(FALLBACK_SNAP_TOP + SNAP_BAR_HEIGHT + SNAP_GAP)
const panelStyle = computed(() => ({
  marginTop: `${panelTop.value}px`,
  maxHeight: `calc(100vh - ${panelTop.value + 16}px)`,
}))

function hoverReady() {
  return performance.now() - shownAt >= HOVER_GUARD_MS
}

function thumbOf(w: SwitcherWindow | undefined): string | undefined {
  return w ? (thumbs.get(w.id) ?? w.thumb ?? undefined) : undefined
}

/** 卡片当前大图对应的窗口：选中组取选中项，其余取各自 tops */
function topWindow(gi: number): SwitcherWindow | undefined {
  const g = groups.value[gi]
  if (!g) return undefined
  const wi = sel.gi === gi ? sel.wi : (tops.get(g.pid) ?? 0)
  return g.windows[wi] ?? g.windows[0]
}

function setSel(next: Selection) {
  sel.gi = next.gi
  sel.wi = next.wi
  const g = groups.value[next.gi]
  if (g) tops.set(g.pid, next.wi)
}

/** 悬浮卡片：选中该组并恢复它上次停留的窗口 */
function enterStack(gi: number) {
  if (!hoverReady()) return
  const g = groups.value[gi]
  if (g) setSel({ gi, wi: tops.get(g.pid) ?? 0 })
}

/** 悬浮胶片：只更新选中/大图/标题，不切换；点击才切换 */
function previewWindow(gi: number, wi: number) {
  if (!hoverReady()) return
  setSel({ gi, wi })
}

function move(delta: number) {
  setSel(moveGroup(groups.value, { gi: sel.gi, wi: sel.wi }, delta))
}

function cycle(delta: number) {
  const next = cycleWindow(groups.value, { gi: sel.gi, wi: sel.wi }, delta)
  setSel(next ?? moveGroup(groups.value, { gi: sel.gi, wi: sel.wi }, delta))
}

function activate(g: SwitcherGroup, w: SwitcherWindow) {
  if (switching.value) return
  switching.value = true
  invoke(CMD.switchToWindow, { pid: g.pid, wid: w.id }).catch((e: unknown) => {
    switching.value = false
    console.error('[window-manager] switch failed:', e)
  })
}

/** 点击卡片空白/大图 = 切到当前展示的窗口；胶片小图各自直切 */
function activateStack(gi: number) {
  const g = groups.value[gi]
  const w = topWindow(gi)
  if (g && w) activate(g, w)
}

/** 关闭当前卡片展示的窗口；成功后本地移除并顺延选中，不关闭面板 */
async function closeWindow(gi: number) {
  if (closing.value) return
  const g = groups.value[gi]
  const w = topWindow(gi)
  if (!g || !w) return
  closing.value = true
  try {
    await invoke(CMD.closeWindow, { pid: g.pid, wid: w.id })
    removeWindow(gi, w.id)
  } catch (e) {
    console.error('[window-manager] close window failed:', e)
  } finally {
    closing.value = false
  }
}

function removeWindow(gi: number, wid: number) {
  const d = data.value
  const g = d?.groups[gi]
  if (!d || !g) return
  const wi = g.windows.findIndex((w) => w.id === wid)
  if (wi < 0) return
  thumbs.delete(wid)
  tops.delete(g.pid)
  if (g.windows.length <= 1) {
    d.groups.splice(gi, 1)
    if (d.groups.length === 0) {
      cancel()
      return
    }
    setSel({ gi: Math.min(gi, d.groups.length - 1), wi: 0 })
    return
  }
  g.windows.splice(wi, 1)
  setSel({ gi, wi: Math.min(wi, g.windows.length - 1) })
}

function cancel() {
  invoke(CMD.hideWindowSwitcher).catch((e: unknown) => {
    console.error('[window-manager] hide switch failed:', e)
  })
}

/** 胶片横向滚动：无溢出时交还外层纵向滚动 */
function onStripWheel(e: WheelEvent) {
  const el = e.currentTarget as HTMLElement
  if (el.scrollWidth <= el.clientWidth) return
  if (Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return
  el.scrollLeft += e.deltaY
  e.preventDefault()
}

async function focusPage() {
  if (!isTauri) return
  // NonactivatingPanel 下先接完 responder 链（makeFirstResponder），按键才进页面
  try {
    await getCurrentWebview().setFocus()
  } catch (e) {
    // 缺 capability 时 invoke 被 ACL 拒绝；不静默吞掉，否则键盘失效无从定位
    console.error('[window-manager] focus switcher webview failed:', e)
  }
}

function handleShow() {
  const d = (window as unknown as { __switcherData?: SwitcherData }).__switcherData
  if (!d) return
  // 布局条顶位由 inject_show 先行写入（先于本事件）：菜单栏高度随屏可变
  const snapTop = (window as unknown as { __snapPanelData?: { top?: number } }).__snapPanelData?.top
  if (typeof snapTop === 'number') {
    panelTop.value = snapTop + SNAP_BAR_HEIGHT + SNAP_GAP
  }
  data.value = d
  thumbs.clear()
  tops.clear()
  switching.value = false
  // 初始选中权威在 Rust：主窗未隐藏且前台 app 有窗口入列 → 次项（上一窗口）；否则首项
  setSel(selectionAt(d.groups, d.initialIndex))
  visible.value = true
  exiting.value = false
  session.value += 1
  shownAt = performance.now()
  void focusPage()
}

function handleThumb(e: Event) {
  const { id, data: url } = (e as CustomEvent<{ id: number; data: string }>).detail
  if (typeof id !== 'number' || typeof url !== 'string') return
  // 面板打开期间周期重采：先解码再换 src，直接换会有一帧空白闪烁
  const img = new Image()
  img.onload = () => thumbs.set(id, url)
  img.src = url
}

function handleNext() {
  move(1)
}

/** Option 松开（Cmd+Tab 语义）：提交当前选中窗口，复用点击同一条切换路径 */
function handlePrehide() {
  if (!visible.value) return
  exiting.value = true
}

function handleHide() {
  visible.value = false
  exiting.value = false
}

function handleCommit() {
  const g = groups.value[sel.gi]
  const target = g?.windows[sel.wi]
  if (g && target) activate(g, target)
}

function onKey(e: KeyboardEvent) {
  // 输入法合成期间的按键归 IME
  if (e.isComposing) return
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'w') {
    e.preventDefault()
    e.stopPropagation()
    void closeWindow(sel.gi)
    return
  }
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    cancel()
    return
  }
  if (e.key === 'Enter') {
    e.preventDefault()
    e.stopPropagation()
    const g = groups.value[sel.gi]
    const target = g?.windows[sel.wi]
    if (g && target) activate(g, target)
    return
  }
  if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
    e.preventDefault()
    e.stopPropagation()
    move(e.key === 'ArrowRight' ? 1 : -1)
    return
  }
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault()
    e.stopPropagation()
    cycle(e.key === 'ArrowDown' ? 1 : -1)
    return
  }
  // Tab 不移动焦点（Opt+Tab 已被全局快捷键接管为下一项）
  if (e.key === 'Tab') e.preventDefault()
}

// 选中卡片 / 窗口跟随滚动：卡片进视口，胶片把选中项滚到可见
watch(
  () => [sel.gi, sel.wi] as const,
  async () => {
    await nextTick()
    const card = document.querySelector(
      `.switcher-stack[data-gi="${sel.gi}"]`,
    ) as HTMLElement | null
    card?.scrollIntoView({ block: 'nearest' })
    const mini = card?.querySelector(`[data-wi="${sel.wi}"]`) as HTMLElement | null
    const strip = mini?.parentElement
    if (!mini || !strip) return
    const sr = strip.getBoundingClientRect()
    const mr = mini.getBoundingClientRect()
    if (mr.left < sr.left) strip.scrollLeft -= sr.left - mr.left
    else if (mr.right > sr.right) strip.scrollLeft += mr.right - sr.right
  },
)

onMounted(() => {
  window.addEventListener('__switcher_show', handleShow)
  window.addEventListener('__switcher_thumb', handleThumb)
  window.addEventListener('__switcher_next', handleNext)
  window.addEventListener('__switcher_commit', handleCommit)
  window.addEventListener('__switcher_prehide', handlePrehide)
  window.addEventListener('__switcher_hide', handleHide)
  window.addEventListener('keydown', onKey, true)
})

onUnmounted(() => {
  window.removeEventListener('__switcher_show', handleShow)
  window.removeEventListener('__switcher_thumb', handleThumb)
  window.removeEventListener('__switcher_next', handleNext)
  window.removeEventListener('__switcher_commit', handleCommit)
  window.removeEventListener('__switcher_prehide', handlePrehide)
  window.removeEventListener('__switcher_hide', handleHide)
  window.removeEventListener('keydown', onKey, true)
})
</script>

<style scoped>
.switcher-root {
  position: fixed;
  inset: 0;
  display: flex;
  /* 顶边锚定：面板贴布局条下方（margin-top 由 panelStyle 注入），不再垂直居中 */
  align-items: flex-start;
  justify-content: center;
  background: transparent;
}
/* 面 = 实底 panel（完全不透桌面）+ 中性描边 + shadow-overlay：
   与桌面明确分层；不使用 backdrop-filter，避免透明窗上的采样闪烁。 */
.switcher-panel {
  display: flex;
  flex-direction: column;
  align-items: center;
  width: max-content;
  /* 4 × 280 卡片 + 四周 10px 内边距 + 左右各 1px 描边；
     否则 4 列会被 padding/边框挤成 3 列 */
  max-width: min(1142px, 92vw);
  padding: 10px;
  overflow: hidden;
  background: var(--panel-fill);
  border: 1px solid var(--panel-border);
  box-shadow: var(--shadow-overlay);
  /* 自布局条方向滑入（顶部一列的进方向），origin 落在顶边与布局条呼应 */
  transform-origin: top center;
  animation: switcher-pop var(--duration-slow) var(--ease-spring) both;
}
/* 单段弹簧：曲线自带轻微过冲且收敛平滑（同 SnapPanel / WelcomeView 键帽语汇），
   替代旧 60% 手写回弹关键帧的生硬顿挫 */
@keyframes switcher-pop {
  0% {
    opacity: 0;
    transform: translateY(-14px) scale(0.96);
  }
  100% {
    opacity: 1;
    transform: none;
  }
}
/* 离场前奏：NSWindow alpha 淡出之前先让面板自己收一下，避免空窗淡出 */
.switcher-panel.switcher-exit {
  animation: none;
  opacity: 0;
  transform: translateY(-8px) scale(0.97);
  transition:
    opacity var(--duration-fastest) var(--ease-in),
    transform var(--duration-fastest) var(--ease-in);
}
.switcher-stacks {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  overflow-y: auto;
  min-height: 0;
  /* 离场脱流卡片（switcher-grid-leave-active）的包含块：不定位会漂到更高祖先
     （面板 pop 动画的 transform 期间还会临时改变包含块），FLIP 定位不确定 */
  position: relative;
}
.switcher-stack {
  position: relative;
  width: 280px;
  padding: 16px;
}
/* 卡片阵列 FLIP 布局过渡（增删卡片 / 换位平滑补位）。被移除的卡片脱流让兄弟
   即刻滑入新位；脱流静态位在居中容器会跳向中央，以收缩 + 快速淡出掩盖。 */
.switcher-grid-move {
  transition: transform 0.24s var(--ease-out);
}
.switcher-grid-enter-active {
  transition:
    opacity 0.2s var(--ease-out),
    transform 0.2s var(--ease-out);
}
.switcher-grid-leave-active {
  position: absolute;
  transition:
    opacity 0.16s var(--ease-in),
    transform 0.16s var(--ease-in);
}
.switcher-grid-enter-from {
  opacity: 0;
  transform: scale(0.92);
}
.switcher-grid-leave-to {
  opacity: 0;
  transform: scale(0.86);
}
/* 缩略图 = 媒体井：面板是实底 panel-fill，fill-ctrl（6%）+ divider（10%）在其上
   过浅不可辨（浅色面板 × 浅色井观感不清的回归记录）——井底加深一档 fill-8，
   描边升到控件级 border；选中仍用 focus-ring 单线，不自发光。
   子元素（缩略图 / 占位 / 关闭钮 / 胶片）全部绝对定位，无流内子元素。 */
.switcher-thumb {
  position: relative;
  aspect-ratio: 16 / 10;
  overflow: hidden;
  background: var(--color-fill-8);
  border: 1px solid var(--color-border);
  transition:
    border-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out);
}
/* 缩略图定比贴容器宽、顶部对齐：窄窗口（比例 < 16:10）短于容器时底部露井底，
   高窗口超出部分被 overflow hidden 裁掉（窗口顶部信息优先，底部长短不拘）。
   绝对定位使新旧图叠位——交叉淡入（out-in 序列淡入会先露井底色再进新图，
   「切换闪背景色」的回归记录） */
.switcher-shot {
  position: absolute;
  top: 0;
  left: 0;
  width: 100%;
  height: auto;
}
/* 占位图标同走绝对定位居中：交叉淡入期间新旧占位不并排挤占 flex 行 */
.switcher-placeholder {
  position: absolute;
  left: 50%;
  top: 50%;
  width: 36%;
  height: 36%;
  transform: translate(-50%, -50%);
  object-fit: contain;
  opacity: 0.55;
}
.switcher-stack-selected .switcher-thumb {
  border-color: var(--focus-ring-color);
  box-shadow: 0 0 0 1px var(--focus-ring-color);
}
.switcher-stack-selected .switcher-placeholder {
  opacity: 0.9;
}
/* 浮在缩略图上的关闭钮：复用通用 BaseButton（soft-chip 交互 + a11y），
   收小为 20px 圆形小钮（icon 走 !text-xs 单源覆盖）；面必须实底不透出截图，
   并加 elevation 与卡片分离。 */
.switcher-close {
  position: absolute;
  top: 6px;
  left: 6px;
  /* 高于交叉淡入的进场图（z-1）：淡入期间不被新图盖压 */
  z-index: 2;
  width: 20px;
  height: 20px;
  padding: 0;
  border-radius: 9999px;
  background: var(--panel-fill) !important;
  border: 1px solid var(--panel-border) !important;
  box-shadow: var(--shadow-panel);
  transition:
    background-color var(--duration-fast) var(--ease-out),
    border-color var(--duration-fast) var(--ease-out),
    box-shadow var(--duration-fast) var(--ease-out);
}
/* 窗口计数：卡片头 app 标题右侧的静默 chip（fill-8 底、无描边——面板上徽章
   不需要媒体井那套边框） */
.switcher-count {
  margin-left: auto;
  padding: 1px 7px;
  font-size: 12px;
  line-height: 1.3;
  font-weight: 500;
  color: var(--color-text-secondary);
  background: var(--color-fill-8);
  border-radius: 6px;
}
.switcher-close:hover {
  /* soft-chip 的 hover 在深色是透明 fill；这里保持实底，仅靠描边 + 阴影加深反馈 */
  background: var(--panel-fill) !important;
  border-color: var(--panel-border-hover) !important;
  box-shadow: var(--shadow-dialog);
}
/* 窗口胶片：多窗口 app 全部窗口的完整小缩略图，横向滚动；选中项 focus-ring 描边。
   底部渐隐复用 dialog-chrome（dialog-fill → transparent），不再硬编码黑色。
   外层容器承担定位 / 渐隐底 / 滚动，内层 film-row 承担 flex 行（拆分后
   TransitionGroup 的离场子元素与整条显隐互不牵扯）。 */
.switcher-strip {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 0;
  /* 高于交叉淡入的进场图（z-1）：淡入期间胶片不被新图盖压 */
  z-index: 2;
  padding: 6px;
  overflow-x: auto;
  overscroll-behavior-x: contain;
  scrollbar-width: none;
  background: linear-gradient(to top, var(--dialog-fill) 0%, transparent 100%);
}
.switcher-strip::-webkit-scrollbar {
  display: none;
}
.switcher-film-row {
  display: flex;
  gap: 4px;
}
.switcher-strip-center .switcher-film-row {
  justify-content: center;
}
/* 胶片小图与关闭钮同族：浮在大图媒体上的小瓦片——实底 + panel 描边 + elevation，
   否则近透明瓦片叠在截图/渐隐上揉成一团（回归记录：fill-4 + 透明描边不可辨）。 */
.switcher-mini {
  flex: none;
  display: flex;
  align-items: center;
  justify-content: center;
  width: 56px;
  height: 35px;
  padding: 0;
  overflow: hidden;
  background: var(--panel-fill);
  border: 1px solid var(--panel-border);
  border-radius: 6px;
  box-shadow: var(--shadow-panel);
  opacity: 0.8;
  transition:
    opacity var(--duration-fast) var(--ease-out),
    border-color var(--duration-fast) var(--ease-out);
}
.switcher-mini:hover {
  opacity: 0.95;
}
.switcher-mini-active {
  border-color: var(--focus-ring-color);
  opacity: 1;
}
.switcher-mini img {
  display: block;
  width: 100%;
  height: 100%;
  object-fit: cover;
}
.switcher-mini-icon {
  width: 100%;
  height: 100%;
  object-fit: contain;
  padding: 6px;
  box-sizing: border-box;
  opacity: 0.6;
}
.switcher-mini-fallback {
  width: 16px;
  height: 16px;
  opacity: 0.5;
}
/* 胶片 FLIP 过渡：被移除的小图脱流且立即消失（脱流后 flex 静态位会瞬移，
   淡出会放大瞬移感），其余小图平滑滑动补位 */
.switcher-film-move {
  transition: transform 0.18s var(--ease-out);
}
.switcher-film-enter-active {
  transition: opacity 0.16s var(--ease-out);
}
.switcher-film-leave-active {
  position: absolute;
  transition: none;
}
.switcher-film-enter-from {
  opacity: 0;
}
/* 胶片整条显隐：缩到单窗时淡出收起——v-if 同 tick 卸载 TransitionGroup 连
   子元素的离场动画都没机会跑，瞬时消失即「胶片跳变」的根因 */
.switcher-strip-out-enter-active {
  transition: opacity 0.18s var(--ease-out);
}
.switcher-strip-out-leave-active {
  transition: opacity 0.15s var(--ease-in);
}
.switcher-strip-out-enter-from,
.switcher-strip-out-leave-to {
  opacity: 0;
}
/* 卡片头：app 图标 + 名称 + 窗口计数（右侧），缩略图上方左侧 */
.switcher-caption {
  display: flex;
  align-items: center;
  justify-content: flex-start;
  gap: 8px;
  margin-bottom: 8px;
  font-size: 13px;
  line-height: 1.3;
  color: var(--color-text-primary);
  font-weight: 500;
}
.switcher-app-icon {
  width: 22px;
  height: 22px;
  flex: none;
}
.switcher-app {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.switcher-title {
  margin-top: 8px;
  font-size: 12px;
  line-height: 1.3;
  color: var(--color-text-secondary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  text-align: center;
}
.switcher-warn {
  padding: 0 16px 16px;
  text-align: center;
}
/* 大图交叉淡入：进场图置顶（z-index）0→1 淡入，离场图垫底保持不透明直至进场
   完成后移除——合成透明度恒 ≥ 垫底图，新插入的 img 解码滞后（WebKit 解码完成前
   什么都不画）也不露井底。双淡（out-in / 同时对淡）的合成透明度随进度下降，
   叠加未解码新图即「切换仍闪背景色」的回归记录。离场仅借 transition 声明的
   时长延迟移除（值不变不触发 transitionend，Vue 按计算时长超时移除），
   须 ≥ 进场时长。 */
.switcher-fade-enter-active {
  transition: opacity var(--duration-fast) var(--ease-out);
  /* 置顶于垫底离场图之上完成交叉淡入；胶片条 / 关闭钮（z-2）在其上不受盖压 */
  z-index: 1;
}
.switcher-fade-leave-active {
  transition: opacity var(--duration-fast) linear;
}
.switcher-fade-enter-from {
  opacity: 0;
}
</style>
