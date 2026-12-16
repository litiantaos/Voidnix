<template>
  <div ref="bodyRef" class="dropdown-items relative">
    <!-- 选中滑层：脱流色块，随 activeIndex 经 transform 平滑滑动（与 BaseList 选中滑层
         同款）。绘制序在行文本之下——行 relative 定位（见 rowClass），与滑层同为 z-auto
         定位元素按树序绘制，居前的滑层落在行之下；行自身 ui-active 保留文本色语义，背景让位滑块 -->
    <div ref="indicatorRef" class="selection-indicator" aria-hidden="true" />
    <template v-for="(item, i) in items" :key="item.key ?? i">
      <div v-if="item.type === 'divider'" class="border-t border-divider" m="y-1" />
      <div v-else-if="item.type === 'header'" class="group-header">{{ item.label }}</div>
      <div
        v-else-if="item.type === 'meta'"
        flex
        items="center"
        justify="between"
        gap="3"
        px="3"
        py="1"
      >
        <span text="xs secondary" shrink="0">{{ item.label }}</span>
        <span text="xs primary" font="medium" class="text-right min-w-0 truncate">{{
          item.value
        }}</span>
      </div>
      <div
        v-else
        :ref="(el: unknown) => setRowRef(el, i)"
        class="menu-item"
        @click="onSelect(i)"
        @mouseenter="onHover(i)"
        :class="rowClass(item, i)"
      >
        <i v-if="item.icon" :class="item.icon" text="sm" />
        <span truncate>{{ item.label }}</span>
      </div>
    </template>
  </div>
</template>

<script setup lang="ts">
import { ref, watch, onMounted, onBeforeUnmount } from 'vue'

export interface PanelItem {
  key?: string | number
  label?: string
  value?: string
  icon?: string
  type?: 'item' | 'header' | 'divider' | 'meta'
  disabled?: boolean
  danger?: boolean
}

const props = withDefaults(
  defineProps<{
    items: PanelItem[]
    activeIndex?: number
  }>(),
  { activeIndex: -1 },
)

const emit = defineEmits<{
  select: [index: number]
  hover: [index: number]
}>()

// 行须 relative（同 BaseList）：static 行的文字在绘制序上先于一切 z-auto 定位元素，
// 脱流滑层会罩住行文字；行定位后与滑层同按树序绘制，居前的滑层落在行之下
function rowClass(item: PanelItem, i: number) {
  const active = i === props.activeIndex && !item.disabled
  return [
    'flex items-center gap-2 text-sm font-medium px-3 py-1.5 radius-ctrl truncate relative',
    item.disabled ? 'opacity-40 cursor-not-allowed' : '',
    active ? 'ui-active menu-focus-row' : '',
    item.danger ? 'text-danger' : active ? 'text-accent' : 'text-secondary',
  ]
}

// ── 选中高亮滑层 ──
// 与 BaseList 同模型：聚焦行色块由脱流 overlay 承载，选中切换经 transform / height 过渡
// （GPU 合成属性，滑层脱流无 reflow 传播）；行自身 ui-active 保留（文本色），背景由
// .menu-focus-row 规则让位滑块。菜单项均为本组件直系子节点，offsetTop 直接相对容器
const bodyRef = ref<HTMLElement | null>(null)
const indicatorRef = ref<HTMLElement | null>(null)
// 行元素引用仅 placeIndicator 读取（非渲染期），无需响应式；函数 ref 在节点卸载时收到
// null 自动释放，面板随 v-if 整体卸载——不需要 BaseList 长列表的裁尾 / 清空纪律
const rowRefs: Array<HTMLElement | null> = []
let bodyObserver: ResizeObserver | null = null
let indicatorVisible = false

function setRowRef(el: unknown, i: number) {
  rowRefs[i] = el as HTMLElement | null
}

/// 滑层落位。animated=false 瞬时（挂载 / items 替换 / 尺寸变化 / 从隐藏态显现——
/// 不从过期位置滑来）；true 走 CSS 过渡
function placeIndicator(animated: boolean) {
  const layer = indicatorRef.value
  if (!layer) return
  const item = props.items[props.activeIndex]
  const row = rowRefs[props.activeIndex]
  if (!item || item.disabled || !row) {
    indicatorVisible = false
    layer.style.display = 'none'
    layer.style.transition = ''
    return
  }
  if (!animated || !indicatorVisible) {
    indicatorVisible = true
    layer.style.transition = 'none'
    layer.style.display = ''
    layer.style.height = `${row.offsetHeight}px`
    layer.style.transform = `translateY(${row.offsetTop}px)`
    // 强制同步 layout 锁定落位帧后恢复过渡，后续移动从新位置起滑
    void layer.offsetHeight
    layer.style.transition = ''
    return
  }
  layer.style.height = `${row.offsetHeight}px`
  layer.style.transform = `translateY(${row.offsetTop}px)`
}

// 两 watcher 均 post flush（读渲染后的行几何，行 ref 已就位）。同 tick 内 items 与
// activeIndex 同变时二者顺序随 props 更新顺序而定，但结果一致——瞬时分支写入同值
// 不起过渡，或把动画分支刚起的过渡经 transition:none 就地取消落到终值（同一次 flush
// 内无帧间隙），均不从过期位置滑来
watch(
  () => props.items,
  () => placeIndicator(false),
  { flush: 'post' },
)
watch(
  () => props.activeIndex,
  () => placeIndicator(true),
  { flush: 'post' },
)

onMounted(() => {
  placeIndicator(false)
  // 面板宽度 / 字体变化（matchWidth 随窗口 resize）重落位；无 RO 的环境跳过
  //（happy-dom 的 RO 为空实现，observe 不回调）
  if (typeof ResizeObserver !== 'undefined' && bodyRef.value) {
    bodyObserver = new ResizeObserver(() => placeIndicator(false))
    bodyObserver.observe(bodyRef.value)
  }
})

onBeforeUnmount(() => {
  bodyObserver?.disconnect()
  bodyObserver = null
})

function onSelect(i: number) {
  if (props.items[i]?.disabled) return
  emit('select', i)
}

function onHover(i: number) {
  if (props.items[i]?.disabled) return
  emit('hover', i)
}
</script>

<style scoped>
/* 滑层：仅过渡 transform / height，曲线与时长与 BaseList 选中滑层同源 */
.selection-indicator {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  pointer-events: none;
  border-radius: var(--radius-ctrl);
  background: var(--ui-active-fill);
  transition:
    transform var(--duration-fast) var(--ease-out),
    height var(--duration-fast) var(--ease-out);
}

/* 聚焦行背景交由滑块承载：特异性（0,4,0，含 scoped 属性）压过 theme .ui-active 色块的 !important */
.dropdown-items > .menu-item.menu-focus-row {
  background: transparent !important;
}
</style>
