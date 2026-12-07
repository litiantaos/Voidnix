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
      <!-- MRU 平铺：每个窗口一张瓦片（缩略图 + app 图标 + 标题），首项当前窗口、次项
           上一窗口（AltTab / Windows Alt+Tab 语义，不按 app 分组）；
           TransitionGroup FLIP 承担关闭瓦片后的补位过渡，离场瓦片由 before-leave 钉在原位 -->
      <TransitionGroup
        name="switcher-grid"
        tag="div"
        class="switcher-grid hide-scrollbar"
        @before-leave="pinLeavingTile"
      >
        <div
          v-for="(w, i) in windows"
          :key="w.id"
          class="switcher-tile"
          :class="{ 'switcher-tile-selected': sel === i }"
          @click="activate(w)"
          @mouseenter="enterTile(i)"
        >
          <div class="switcher-thumb radius-panel">
            <img v-if="thumbOf(w)" :src="thumbOf(w)" alt="" class="switcher-shot" />
            <img
              v-else-if="appOf(w.pid)?.icon"
              :src="appOf(w.pid)?.icon ?? undefined"
              alt=""
              class="switcher-placeholder"
            />
            <span v-else class="switcher-placeholder i-ri-window-line text-muted" />
            <BaseButton
              v-if="sel === i"
              variant="default"
              icon="i-ri-close-line !text-xs"
              class="switcher-close"
              :title="t('windowManager.closeWindow')"
              @mousedown.prevent
              @click.stop="closeWindow(i)"
            />
          </div>
          <div class="switcher-caption">
            <img
              v-if="appOf(w.pid)?.icon"
              :src="appOf(w.pid)?.icon ?? undefined"
              alt=""
              class="switcher-app-icon"
            />
            <span v-else class="switcher-app-icon i-ri-window-line text-muted" />
            <div class="switcher-text">
              <span v-if="appOf(w.pid)?.app" class="switcher-app">{{ appOf(w.pid)?.app }}</span>
              <span class="switcher-title" :title="w.title || undefined">
                {{ w.title || appOf(w.pid)?.app }}
              </span>
            </div>
          </div>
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
  clampIndex,
  rowTarget,
  step,
  type SwitcherApp,
  type SwitcherData,
  type SwitcherWindow,
} from '../switcherLogic'

const data = ref<SwitcherData | null>(null)
/** 实时采集到的缩略图（按 wid 覆盖 Rust 快照里的缓存图） */
const thumbs = reactive(new Map<number, string>())
/** MRU 平铺序（定序权威在 Rust，这里不重排） */
const windows = computed(() => data.value?.windows ?? [])
/** pid → app 身份（名称 + 图标）：图标每 app 下发一次，瓦片按窗口 pid 取用 */
const apps = computed(() => new Map((data.value?.apps ?? []).map((a) => [a.pid, a])))
/** 选中瓦片的平铺下标 */
const sel = ref(0)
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

function thumbOf(w: SwitcherWindow): string | undefined {
  return thumbs.get(w.id) ?? w.thumb ?? undefined
}

function appOf(pid: number): SwitcherApp | undefined {
  return apps.value.get(pid)
}

/** 悬浮瓦片：选中（不切换，点击才切换） */
function enterTile(i: number) {
  if (hoverReady()) sel.value = i
}

/** 在场瓦片（排除离场中的）：DOM 序 = 数据序，下标即选中下标 */
function liveTiles(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('.switcher-tile:not(.switcher-grid-leave-active)'),
  )
}

/** 待离场瓦片的布局位（`removeWindow` 在 splice 前记录）：`leave-active` 脱流为 absolute
 *  后静态位在居中 flex 容器里会跳向中央，before-leave 按此钉回原位再淡出 */
let leavingPos: { left: number; top: number } | null = null

function pinLeavingTile(el: Element) {
  const tile = el as HTMLElement
  if (leavingPos) {
    tile.style.left = `${leavingPos.left}px`
    tile.style.top = `${leavingPos.top}px`
  }
  leavingPos = null
}

function move(delta: number) {
  sel.value = step(sel.value, windows.value.length, delta)
}

/** 上下移动：几何取自在场瓦片（DOM 序 = 数据序），行 / 列判定在纯逻辑 rowTarget */
function moveRow(delta: 1 | -1) {
  const pos = liveTiles().map((el) => ({ top: el.offsetTop, left: el.offsetLeft }))
  sel.value = rowTarget(pos, sel.value, delta)
}

function activate(w: SwitcherWindow | undefined) {
  if (!w || switching.value) return
  switching.value = true
  invoke(CMD.switchToWindow, { pid: w.pid, wid: w.id }).catch((e: unknown) => {
    switching.value = false
    console.error('[window-manager] switch failed:', e)
  })
}

/** 关闭指定瓦片的窗口；成功后本地移除并顺延选中，不关闭面板 */
async function closeWindow(i: number) {
  if (closing.value) return
  const w = windows.value[i]
  if (!w) return
  closing.value = true
  try {
    await invoke(CMD.closeWindow, { pid: w.pid, wid: w.id })
    removeWindow(i)
  } catch (e) {
    console.error('[window-manager] close window failed:', e)
  } finally {
    closing.value = false
  }
}

function removeWindow(i: number) {
  const d = data.value
  if (!d) return
  const tile = liveTiles()[i]
  if (tile) leavingPos = { left: tile.offsetLeft, top: tile.offsetTop }
  const [w] = d.windows.splice(i, 1)
  if (!w) return
  thumbs.delete(w.id)
  if (d.windows.length === 0) {
    cancel()
    return
  }
  sel.value = clampIndex(i, d.windows.length)
}

function cancel() {
  invoke(CMD.hideWindowSwitcher).catch((e: unknown) => {
    console.error('[window-manager] hide switch failed:', e)
  })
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
  switching.value = false
  // 上一次离场瓦片的钉位坐标：正常由 before-leave 消费置空，跨会话残留会把旧坐标
  // 钉到新面板的离场瓦片上
  leavingPos = null
  // 初始选中权威在 Rust：主窗隐藏（从别的 app 唤出）且前台 app 有窗口入列 → 次项
  // （上一窗口）；否则（从主界面唤出 / 前台 app 无窗口）首项已是上一窗口，选首项
  sel.value = clampIndex(d.initialIndex, d.windows.length)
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
  activate(windows.value[sel.value])
}

function onKey(e: KeyboardEvent) {
  // 输入法合成期间的按键归 IME
  if (e.isComposing) return
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'w') {
    e.preventDefault()
    e.stopPropagation()
    void closeWindow(sel.value)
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
    activate(windows.value[sel.value])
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
    moveRow(e.key === 'ArrowDown' ? 1 : -1)
    return
  }
  // Tab 不移动焦点（Opt+Tab 已被全局快捷键接管为下一项）
  if (e.key === 'Tab') e.preventDefault()
}

// 选中瓦片跟随滚动：瓦片进视口（两轴 nearest，不抢滚动容器的其它位置）
watch(sel, async () => {
  await nextTick()
  liveTiles()[sel.value]?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
})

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
  /* 5 列大瓦片：瓦片宽与面板上限同源计算，避免列数、内边距、间距三者各写一份而脱钩。
     扣除项 = 左右内边距 ×2 + 描边 ×2 + 4 道列距 + 2px 余量（防亚像素取整把第 5 列
     挤到下一行）；面板 width: max-content，少窗时随内容收缩、多窗时正好 5 列。
     列距 14、行距 24：行与行之间夹着上一行的说明行，需要比列间更松才不粘连。 */
  --switcher-col-gap: 14px;
  --switcher-row-gap: 24px;
  --switcher-pad: 14px;
  --switcher-tile: max(
    160px,
    calc(
      (min(92vw, 1600px) - 2 * var(--switcher-pad) - 2px - 4 * var(--switcher-col-gap) - 2px) / 5
    )
  );
  display: flex;
  flex-direction: column;
  align-items: center;
  width: max-content;
  box-sizing: border-box;
  max-width: min(92vw, 1600px);
  padding: var(--switcher-pad);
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
.switcher-grid {
  display: flex;
  flex-wrap: wrap;
  justify-content: center;
  gap: var(--switcher-row-gap) var(--switcher-col-gap);
  overflow-y: auto;
  min-height: 0;
  /* 离场脱流瓦片（switcher-grid-leave-active）的包含块：不定位会漂到更高祖先
     （面板 pop 动画的 transform 期间还会临时改变包含块），FLIP 定位不确定 */
  position: relative;
}
.switcher-tile {
  position: relative;
  width: var(--switcher-tile);
  /* 不收缩：固定瓦片宽参与换行，否则第 5 列会被 flex 挤窄成不齐的宽度 */
  flex: none;
}
/* 瓦片阵列 FLIP 布局过渡（关闭瓦片后兄弟平滑补位）。被移除的瓦片脱流让兄弟
   即刻滑入新位；脱流静态位在居中容器会跳向中央，由 before-leave 钉回原位。 */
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
   描边升到控件级 border 且**恒 2px**：选中态只换描边色（见下），环就是描边本身，
   没有第二层盒——外沿 / 圆角 / 媒体可见区在选中前后构造上完全一致。
   子元素（缩略图 / 占位 / 关闭钮）全部绝对定位，无流内子元素。 */
.switcher-thumb {
  position: relative;
  aspect-ratio: 16 / 10;
  overflow: hidden;
  background: var(--color-fill-8);
  border: 2px solid var(--color-border);
  transition: border-color var(--duration-fast) var(--ease-out);
}
/* 缩略图等比铺满瓦片、顶对齐裁切：窗口顶部（标题栏 / 工具栏）信息优先，
   高窗裁底部、宽窗裁两侧，所有瓦片等高成整齐网格（圆角由井的 overflow 裁切） */
.switcher-shot {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  object-position: top center;
}
/* 占位图标绝对定位居中（与关闭钮互不挤占流内位置） */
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
/* 选中 = 描边换色（设计系统「聚焦只改边框色」同源，同 ui-field / ui-chip）。
   环与描边同一盒，不存在内缩 / 角缝 / 选中时媒体被盖掉 1px 的可能。 */
.switcher-tile-selected .switcher-thumb {
  border-color: var(--focus-ring-color);
}
.switcher-tile-selected .switcher-placeholder {
  opacity: 0.9;
}
/* 浮在缩略图上的关闭钮：复用通用 BaseButton（soft-chip 交互 + a11y），
   收小为 20px 圆形小钮（icon 走 !text-xs 单源覆盖）；面必须实底不透出截图，
   并加 elevation 与瓦片分离。 */
.switcher-close {
  position: absolute;
  top: 6px;
  left: 6px;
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
.switcher-close:hover {
  /* soft-chip 的 hover 在深色是透明 fill；这里保持实底，仅靠描边 + 阴影加深反馈 */
  background: var(--panel-fill) !important;
  border-color: var(--panel-border-hover) !important;
  box-shadow: var(--shadow-dialog);
}
/* 说明行：41px app 图标 + 右侧「应用名 / 说明」两行，垂直居中。
   Apple 图标 PNG 自带约 10% 透明边距（64px 画布里可见图形约 57px，约 0.89），41px 盒子
   实际画出 ~37px；右侧两行文本块 13×1.3 + 1 + 12×1.3 = 33.5px——图标刻意略高出约 3.5px，
   作为「哪个 app」的识别锚点，视觉上不显小。应用名加粗深色作主信息，说明小一号 + 浅色
   退后；两行之间留 1px gap，配合 1.3 行高的 leading，说明行紧凑，呼吸留给瓦片行距（24px）。
   标题单行省略号 + title 悬浮看全。 */
.switcher-caption {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 10px;
  color: var(--color-text-primary);
}
.switcher-app-icon {
  width: 41px;
  height: 41px;
  flex: none;
}
.switcher-text {
  display: flex;
  flex: 1;
  flex-direction: column;
  gap: 1px;
  min-width: 0;
}
.switcher-app {
  overflow: hidden;
  font-size: 13px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--color-text-primary);
  text-overflow: ellipsis;
  white-space: nowrap;
}
.switcher-title {
  overflow: hidden;
  font-size: 12px;
  line-height: 1.3;
  color: var(--color-text-muted);
  text-overflow: ellipsis;
  white-space: nowrap;
}
.switcher-warn {
  padding: 6px 6px 4px;
  text-align: center;
}
</style>
