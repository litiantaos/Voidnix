<template>
  <div v-if="layout === 'inline'" class="flex gap-2 items-center tabular-nums" :class="textClass">
    <!-- 行尾：条固定 10rem + 右侧百分比槽位恒占（垂直居中，适配列表行尾） -->
    <div class="shrink-0 w-40">
      <BaseProgress :value="value" />
    </div>
    <span class="text-left shrink-0 w-8">{{ percentLabel }}</span>
  </div>

  <div
    v-else-if="layout === 'compact'"
    class="flex shrink-0 gap-1.5 w-28 items-center tabular-nums"
    :class="textClass"
  >
    <!-- 紧凑行内（112px）：左侧百分比槽位恒占（32px）+ 条余宽（74px）；
         无分母期槽位留空——条宽不变，数字出现不推挤行内容 -->
    <span class="text-right shrink-0 w-8">{{ percentLabel }}</span>
    <div class="flex-1 min-w-0">
      <BaseProgress :value="value" />
    </div>
  </div>

  <div v-else class="flex flex-col gap-1 tabular-nums" :class="textClass">
    <!-- 两端对齐：条吃满整行；说明行在条下方——左侧大小、右侧百分比（各自缺失时留空） -->
    <div>
      <BaseProgress :value="value" />
    </div>
    <div v-if="label || percent != null" flex justify="between" class="progress-caption">
      <span>{{ label }}</span>
      <span>{{ percentLabel }}</span>
    </div>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import BaseProgress from './BaseProgress.vue'

/**
 * 进度条 + 百分比的统一组合（文件行尾 / 弹窗 / 剪辑导出等）。
 *
 * `layout` 三种形态：
 * - `inline`（默认，行尾）：条固定 10rem + 右侧百分比槽位恒占（无分母期留空）。数字出现 /
 *   位数变化都不改变整组宽度——右邻按钮与左侧标题不跳；垂直居中，适配列表行尾。
 * - `compact`（紧凑行内，如 homebrew 逐包）：112px 固定槽（左侧百分比 32px 恒占 + 条余宽
 *   74px）；无分母期槽位留空、条宽不变——数字出现不推挤行内容。
 * - `stacked`（两端对齐，如弹窗）：条吃满整行，说明行在条下方——左侧 `label`（如已下载/总量
 *   大小）、右侧百分比。两者都未到时该行不渲染（有其一即渲染，不留空行），出现时弹窗高度由
 *   内容动画吸收。
 */
const props = withDefaults(
  defineProps<{
    value?: number | null
    /** 百分比数值；null = 无分母 / 未起步 */
    percent?: number | null
    /** 布局：inline = 行尾（% 在右）；compact = 紧凑行内（112px，% 在左）；stacked = 两端对齐 */
    layout?: 'inline' | 'compact' | 'stacked'
    /** stacked 布局说明行左侧文案（如 `1.2/2.4 MB`）；其他布局不用 */
    label?: string
    /** 百分比文字类（挂根节点由数字继承） */
    textClass?: string
  }>(),
  {
    layout: 'inline',
    label: '',
    textClass: 'text-xs text-secondary',
  },
)

const percentLabel = computed(() => (props.percent == null ? '' : `${Math.round(props.percent)}%`))
</script>
