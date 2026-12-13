<template>
  <!-- 铺满整屏的透明覆盖层：面板由 CSS 绘制；点空白（self）取消 -->
  <div
    v-show="visible"
    class="switcher-root"
    :class="{ 'switcher-root-exit': exiting }"
    @mousedown.self="cancel"
  >
    <!-- :key 会话自增：每次唤出重挂，进场动画重走；面板在屏幕内居中 -->
    <div :key="session" class="switcher-panel radius-window" :class="{ 'switcher-exit': exiting }">
      <!-- MRU 平铺：每个窗口一张卡片（帧图铺满 + 底部悬浮 app 图标/标题），首项当前窗口、次项
           上一窗口（AltTab / Windows Alt+Tab 语义，不按 app 分组）；
           TransitionGroup FLIP 承担关闭卡片后的补位过渡，离场卡片由 before-leave 钉在原位 -->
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
          <div class="switcher-thumb">
            <img v-if="thumbOf(w)" :src="thumbOf(w)" alt="" class="switcher-shot" />
            <span v-else class="switcher-placeholder i-ri-window-line text-muted" />
            <!-- 浮层：48px app 图标 + 单行窗口标题 pill，悬浮在帧图底部 -->
            <div class="switcher-overlay">
              <img
                v-if="appOf(w.pid)?.icon"
                :src="appOf(w.pid)?.icon ?? undefined"
                alt=""
                class="switcher-overlay-icon"
              />
              <span v-else class="switcher-overlay-icon i-ri-window-line text-muted" />
              <div class="switcher-overlay-bar">
                <span class="switcher-title" :title="w.title || appOf(w.pid)?.app">
                  {{ w.title || appOf(w.pid)?.app }}
                </span>
              </div>
            </div>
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
/** pid → app 身份（名称 + 图标）：图标每 app 下发一次，卡片按窗口 pid 取用 */
const apps = computed(() => new Map((data.value?.apps ?? []).map((a) => [a.pid, a])))
/** 选中卡片的平铺下标 */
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

function hoverReady() {
  return performance.now() - shownAt >= HOVER_GUARD_MS
}

function thumbOf(w: SwitcherWindow): string | undefined {
  return thumbs.get(w.id) ?? w.thumb ?? undefined
}

function appOf(pid: number): SwitcherApp | undefined {
  return apps.value.get(pid)
}

/** 悬浮卡片：选中（不切换，点击才切换） */
function enterTile(i: number) {
  if (hoverReady()) sel.value = i
}

/** 在场卡片（排除离场中的）：DOM 序 = 数据序，下标即选中下标 */
function liveTiles(): HTMLElement[] {
  return Array.from(
    document.querySelectorAll<HTMLElement>('.switcher-tile:not(.switcher-grid-leave-active)'),
  )
}

/** 待离场卡片的布局位（`removeWindow` 在 splice 前记录）：`leave-active` 脱流为 absolute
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

/** 上下移动：几何取自在场卡片（DOM 序 = 数据序），行 / 列判定在纯逻辑 rowTarget */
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

/** 关闭指定卡片的窗口；成功后本地移除并顺延选中，不关闭面板 */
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
  invoke(CMD.hideWindowPanels).catch((e: unknown) => {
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
  data.value = d
  thumbs.clear()
  switching.value = false
  // 上一次离场卡片的钉位坐标：正常由 before-leave 消费置空，跨会话残留会把旧坐标
  // 钉到新面板的离场卡片上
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

// 选中卡片跟随滚动：卡片进视口（两轴 nearest，不抢滚动容器的其它位置）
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
  /* 屏幕居中：不依赖布局面板顶位，两个面板完全独立 */
  align-items: center;
  justify-content: center;
  background: transparent;
}
/* 离场中不拦截指针：hide 事件可能因新面板 show 的代次守卫被跳过，
   残留的透明根 / 面板不得继续吃掉布局面板的点击 */
.switcher-root.switcher-root-exit,
.switcher-panel.switcher-exit {
  pointer-events: none;
}
/* 面 = 实底 panel（完全不透桌面）+ 中性描边 + shadow-overlay：
   与桌面明确分层；不使用 backdrop-filter，避免透明窗上的采样闪烁。 */
.switcher-panel {
  /* 5 列大卡片：卡片宽与面板上限同源计算，避免列数、内边距、间距三者各写一份而脱钩。
     扣除项 = 左右内边距 ×2 + 描边 ×2 + 4 道列距 + 2px 余量（防亚像素取整把第 5 列
     挤到下一行）；面板 width: max-content，少窗时随内容收缩、多窗时正好 5 列。
     列距 14、行距 24：行与行之间留呼吸，需要比列间更松才不粘连。 */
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
  /* 居中呈现：上下各留 48px 呼吸位，超出由卡片网格内部滚动 */
  max-height: calc(100vh - 96px);
  padding: var(--switcher-pad);
  overflow: hidden;
  background: var(--panel-fill);
  border: 1px solid var(--panel-border);
  box-shadow: var(--shadow-overlay);
  /* 屏幕中心弹出：origin 居中，轻微缩放升起 */
  transform-origin: center center;
  animation: switcher-pop var(--duration-slow) var(--ease-spring) both;
}
/* 单段弹簧：曲线自带轻微过冲且收敛平滑（同 SnapPanel / WelcomeView 键帽语汇），
   替代旧 60% 手写回弹关键帧的生硬顿挫 */
@keyframes switcher-pop {
  0% {
    opacity: 0;
    transform: scale(0.94);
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
  transform: scale(0.97);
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
  /* 离场脱流卡片（switcher-grid-leave-active）的包含块：不定位会漂到更高祖先
     （面板 pop 动画的 transform 期间还会临时改变包含块），FLIP 定位不确定 */
  position: relative;
}
.switcher-tile {
  position: relative;
  width: var(--switcher-tile);
  /* 卡片：帧图铺满，底部信息层悬浮其上；描边与圆角统一由卡片承担，
     选中只换卡片描边色。overflow:hidden 让帧图 / 浮层跟随卡片圆角裁切。 */
  overflow: hidden;
  background: var(--color-fill-4);
  border: 2px solid var(--color-border);
  border-radius: var(--radius-panel);
  transition: border-color var(--duration-fast) var(--ease-out);
  /* 不收缩：固定卡片宽参与换行，否则第 5 列会被 flex 挤窄成不齐的宽度 */
  flex: none;
}
/* 卡片阵列 FLIP 布局过渡（关闭卡片后兄弟平滑补位）。被移除的卡片脱流让兄弟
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
/* 媒体井：卡片上半部的 16:10 帧图；井底 fill-8，顶部圆角由卡片 overflow 裁切。
   子元素（缩略图 / 占位 / 关闭钮）全部绝对定位，无流内子元素。 */
.switcher-thumb {
  position: relative;
  aspect-ratio: 16 / 10;
  overflow: hidden;
  background: var(--color-fill-8);
}
/* 缩略图等比铺满卡片、顶对齐裁切：窗口顶部（标题栏 / 工具栏）信息优先，
   高窗裁底部、宽窗裁两侧，所有卡片等高成整齐网格（圆角由井的 overflow 裁切） */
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
/* 选中 = 卡片描边换色（设计系统「聚焦只改边框色」同源）：描边包住帧图与
   底部浮层，环与卡片同一盒，无第二道环 / 角缝。 */
.switcher-tile-selected {
  border-color: var(--focus-ring-color);
}
.switcher-tile-selected .switcher-placeholder {
  opacity: 0.9;
}
/* 浮在缩略图上的关闭钮：复用通用 BaseButton（soft-chip 交互 + a11y），
   收小为 20px 圆形小钮（icon 走 !text-xs 单源覆盖）；面必须实底不透出截图，
   并加 elevation 与卡片分离。 */
.switcher-close {
  position: absolute;
  top: 4px;
  left: 4px;
  width: 20px;
  height: 20px;
  padding: 0;
  border-radius: 9999px;
  corner-shape: round;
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
/* 帧图上的底部浮层：48px app 图标 + 单行标题 pill。
   浮层本身 pointer-events:none（不挡卡片点击）；标题单独恢复 pointer-events
   以保留原生 title 悬浮看全，点击仍冒泡到卡片。
   左缘 4px = 关闭钮 left 4px（图标左缘对齐关闭钮）；右缘 10px：
   左侧图标 PNG 带透明边、视觉偏小，右侧外部略留大一点做视觉平衡。 */
.switcher-overlay {
  position: absolute;
  left: 4px;
  right: 10px;
  bottom: 4px;
  height: 48px;
  pointer-events: none;
}
.switcher-overlay-icon {
  position: absolute;
  left: 0;
  bottom: 0;
  z-index: 1;
  width: 48px;
  height: 48px;
  filter: drop-shadow(0 2px 6px rgb(var(--shadow-ink) / 0.5));
}
/*
 * 标题 pill：左侧伸进图标下层（left 24px = 图标一半），图标盖住 pill 左段；
 * padding-left 28px = 图标 48px + 4px 间隙 − pill 左缘 24px，文字从图标右侧
 * 4px 起，不被遮挡。pill 高 24px、字号 12px、右内距 8px；bottom 8px 比
 * 一个圆角半径（--radius-ctrl）再上移一点。宽度 fit-content，随标题长度收缩。
 */
.switcher-overlay-bar {
  position: absolute;
  left: 24px;
  bottom: 8px;
  z-index: 0;
  display: flex;
  align-items: center;
  /* 宽度随文字收缩；最多到浮层右缘，超长标题再省略 */
  width: fit-content;
  max-width: calc(100% - 24px);
  height: 24px;
  /* 左侧 28px 已含图标 48px + 4px 视觉间隙 − 左伸 24px；右侧内距回到 8px，
     外部间距由浮层 right:10px 控制 */
  padding: 0 8px 0 28px;
  /* 实底面板 + 描边/较大阴影：浮在截图上的可读性优先，不再透出画面 */
  background: var(--panel-fill);
  border: 1px solid var(--panel-border);
  border-radius: var(--radius-ctrl);
  box-shadow: var(--shadow-dialog);
}
.switcher-title {
  display: block;
  flex: 0 1 auto;
  min-width: 0;
  overflow: hidden;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.3;
  color: var(--color-text-primary);
  text-overflow: ellipsis;
  white-space: nowrap;
  /* 字形视觉重心偏低，上移 1px 与 pill 几何中心对齐 */
  transform: translateY(-1px);
  /* 恢复命中以保留原生 title tooltip；点击冒泡到卡片，不改变激活语义 */
  pointer-events: auto;
}
.switcher-warn {
  padding: 6px 6px 4px;
  text-align: center;
}
</style>
