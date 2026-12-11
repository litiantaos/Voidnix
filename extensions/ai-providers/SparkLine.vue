<template>
  <!-- 包裹层常驻（svg 随数据 v-if）：ResizeObserver 需要稳定观测目标。
       宽度始终为容器实际宽——卡片列宽随窗口数收缩/扩张（1/2/3 卡），曲线不出现右侧死空间 -->
  <div ref="wrapEl" class="spark-wrap" aria-hidden="true">
    <svg
      v-if="points.length > 1"
      :height="height"
      :viewBox="`0 0 ${renderW} ${height}`"
      class="spark-line"
    >
      <!-- SVG stroke/stop-color 在 WKWebView 下 var() 常失效，走 ACCENT_HEX 字面值（单一 TS 源）；
           基线颜色与其它主题色走 CSS 类（元素 style 里的 var() 可靠） -->
      <defs>
        <linearGradient :id="gradId" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" :stop-color="ACCENT_HEX" stop-opacity="0.26" />
          <stop offset="100%" :stop-color="ACCENT_HEX" stop-opacity="0" />
        </linearGradient>
      </defs>
      <line class="spark-baseline" x1="0" :y1="height - 0.5" :x2="renderW" :y2="height - 0.5" />
      <path :d="areaD" :fill="`url(#${gradId})`" />
      <path
        :d="lineD"
        fill="none"
        :stroke="ACCENT_HEX"
        stroke-width="1.5"
        stroke-linecap="round"
        stroke-linejoin="round"
      />
    </svg>
  </div>
</template>

<script setup lang="ts">
import { computed, ref, watch, onBeforeUnmount } from 'vue'
import { ACCENT_HEX } from '@/runtime/constants'

const props = withDefaults(
  defineProps<{
    data: number[]
    /** 首帧 viewBox 宽度回退值；实际宽度由 ResizeObserver 测量容器后接管 */
    width?: number
    height?: number
  }>(),
  { width: 84, height: 26 },
)

const gradId = `sp-${Math.random().toString(36).slice(2, 8)}`

/** 实际渲染宽（RO 测量；首帧用 prop 回退，RO 首次回调即对齐，无可见跳变） */
const wrapEl = ref<HTMLElement | null>(null)
const renderW = ref(props.width)
let ro: ResizeObserver | null = null
watch(wrapEl, (el) => {
  ro?.disconnect()
  if (!el || typeof ResizeObserver === 'undefined') return
  ro = new ResizeObserver((entries) => {
    // 隐藏（KeepAlive 停用）时 contentRect 为 0：跳过、保留上次有效宽度
    const w = entries[0]?.contentRect.width ?? 0
    if (w > 0 && Math.abs(w - renderW.value) > 0.5) renderW.value = w
  })
  ro.observe(el)
})
onBeforeUnmount(() => ro?.disconnect())

const points = computed(() => {
  const raw = props.data.filter((n) => Number.isFinite(n))
  if (raw.length < 2) return [] as { x: number; y: number }[]
  const w = renderW.value
  const h = props.height
  const padY = 4
  const peak = Math.max(...raw, 1)
  const n = raw.length
  // 两端平齐：x 从 0 到 w 满宽铺开（无端点锚点，无需留裁切余量）
  return raw.map((v, i) => ({
    x: (i / (n - 1)) * w,
    y: h - padY - (v / peak) * (h - padY * 2),
  }))
})

const lineD = computed(() => {
  const pts = points.value
  if (pts.length < 2) return ''
  let d = `M${pts[0]!.x.toFixed(2)},${pts[0]!.y.toFixed(2)}`
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1]!
    const b = pts[i]!
    const cx = (a.x + b.x) / 2
    d += ` C${cx.toFixed(2)},${a.y.toFixed(2)} ${cx.toFixed(2)},${b.y.toFixed(2)} ${b.x.toFixed(2)},${b.y.toFixed(2)}`
  }
  return d
})

const areaD = computed(() => {
  const d = lineD.value
  if (!d) return ''
  return `${d} L${renderW.value},${props.height} L0,${props.height} Z`
})
</script>

<style scoped>
/* 满宽：viewBox 宽 = 实测容器宽（等比 1:1），无拉伸变形 */
.spark-wrap {
  width: 100%;
  min-width: 0;
}

.spark-line {
  display: block;
  width: 100%;
}

/* 基线：极淡分隔线，给曲线一个视觉地平线（不参与数据，tone 固定）；
   两端与曲线/面积满宽对齐 */
.spark-baseline {
  stroke: var(--color-divider);
  stroke-width: 1;
}
</style>
