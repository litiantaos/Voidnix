<template>
  <div
    flex="~ 1 col"
    gap="3"
    items="center"
    justify="center"
    p="x-4"
    text="center"
    :class="tone === 'danger' ? 'text-danger' : 'text-muted'"
  >
    <slot name="icon">
      <i v-if="loading" class="i-ri-loader-4-line animate-spin" text="2xl" opacity="50"></i>
      <i v-else-if="icon" :class="icon" text="2xl" opacity="50"></i>
    </slot>
    <div v-if="title || $slots.default" text="sm" font="medium" max-w="[30rem]" wrap-anywhere>
      <slot>{{ loading ? t('common.loading') : title }}</slot>
    </div>
    <div v-if="description" text="xs muted" max-w="[30rem]" wrap-anywhere>
      {{ description }}
    </div>
    <slot name="action" />
  </div>
</template>

<script setup lang="ts">
import { t } from '@/runtime/i18n'

defineProps<{
  icon?: string
  title?: string
  description?: string
  loading?: boolean
  /** 失败态：图标与标题染 danger（如加载错误/权限拒绝），描述保持 muted 作补充说明 */
  tone?: 'default' | 'danger'
}>()
</script>
