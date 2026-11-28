<template>
  <div flex items="center" gap="2">
    <div :class="barClass">
      <BaseProgress :value="value" />
    </div>
    <!-- 固定宽度槽位：百分比出现/位数变化/无分母都不改变整组宽度，条与按钮不动 -->
    <span class="text-left shrink-0 w-8 tabular-nums" :class="textClass">{{ percentLabel }}</span>
  </div>
</template>

<script setup lang="ts">
import { computed } from 'vue'
import BaseProgress from './BaseProgress.vue'

/**
 * 进度条 + 百分比的统一组合（任务行 / 更新弹窗 / 剪辑导出等）。
 * 百分比放在固定宽度槽位内：左侧紧贴条尾，槽位宽度恒定，避免百分比出现、
 * 位数变化或无分母时推挤进度条与取消按钮（视觉跳动）。
 */
const props = withDefaults(
  defineProps<{
    value?: number | null
    /** 百分比数值；null = 无分母 / 未起步，槽位留空占位 */
    percent?: number | null
    /** 进度条轨道容器类（默认任务行固定 10rem） */
    barClass?: string
    /** 百分比文字类（默认 12px secondary） */
    textClass?: string
  }>(),
  {
    barClass: 'w-40 shrink-0',
    textClass: 'text-xs text-secondary',
  },
)

const percentLabel = computed(() => (props.percent == null ? '' : `${Math.round(props.percent)}%`))
</script>
