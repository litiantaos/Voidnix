<template>
  <div flex="~ col" gap="1" p="2.5" min-w="0" class="radius-ctrl bg-danger-soft">
    <div flex gap="1.5" items="start">
      <i class="i-ri-error-warning-line text-sm text-danger mt-0.5 shrink-0" />
      <p text="xs danger" leading="relaxed" wrap-anywhere>
        {{ message }}
      </p>
    </div>
    <!-- 原始详情（后端技术字符串）：mono 小字 + 任意断行 + 限高滚动。长 URL/路径不可断行，
         直接铺开会撑破窄弹窗/面板；已知类型由 message 本地化覆盖时不展示 -->
    <p
      v-if="detail"
      text="[10px] muted"
      font="mono"
      leading="relaxed"
      whitespace="pre-wrap"
      wrap-anywhere
      max-h="24"
      overflow="auto"
    >
      {{ detail }}
    </p>
  </div>
</template>

<script setup lang="ts">
/** 错误提示块：danger-soft 面 + 警告图标 + 可断行说明。
 *  所有原位错误提示（弹窗 / 面板 / 对话流）统一走本组件，保证长 URL、路径等技术串
 *  不会横向溢出容器。message 为本地化后的一句话；detail 为需要保留的原始错误。 */
defineProps<{
  message: string
  detail?: string | null
}>()
</script>
