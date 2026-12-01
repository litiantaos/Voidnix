<template>
  <div class="agent-slash dropdown-panel" role="listbox" :aria-label="t('agent.slash.title')">
    <div
      v-for="(cmd, i) in commands"
      :key="cmd.id"
      class="agent-slash-item"
      :class="{ 'is-active': i === activeIndex }"
      role="option"
      :aria-selected="i === activeIndex"
      @mousedown.prevent
      @mouseenter="emit('hover', i)"
      @click="emit('select', i)"
    >
      <i :class="cmd.icon" class="agent-slash-icon" aria-hidden="true" />
      <span class="agent-slash-label">{{ t(cmd.labelKey) }}</span>
      <span v-if="showEnglish(cmd)" class="agent-slash-en">· {{ cmd.englishName }}</span>
      <span class="agent-slash-hint">{{ t(cmd.hintKey) }}</span>
    </div>
  </div>
</template>

<script setup lang="ts">
import { t } from '@/runtime/i18n'
import type { AgentSlashCommand } from './composer'

defineProps<{
  commands: AgentSlashCommand[]
  activeIndex: number
}>()

const emit = defineEmits<{
  select: [index: number]
  hover: [index: number]
}>()

/** 英文名常显；当前语言已是英文（与 label 完全相同）时不重复 */
function showEnglish(cmd: AgentSlashCommand): boolean {
  return cmd.englishName !== t(cmd.labelKey)
}
</script>

<style scoped>
/* 行样式对齐 BaseDropdownItems（dropdown-panel 提供面/描边/阴影/padding） */
.agent-slash-item {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  padding: 7px 12px;
  border-radius: var(--radius-ctrl);
  color: var(--color-text-secondary);
  font-size: 13px;
  line-height: 1.4;
  cursor: default;
}

.agent-slash-item.is-active {
  color: var(--color-accent);
  background: var(--ui-active-fill);
}

.agent-slash-icon {
  flex: none;
  font-size: 14px;
  color: var(--color-text-muted);
}

.agent-slash-item.is-active .agent-slash-icon {
  color: var(--color-accent);
}

.agent-slash-label {
  flex: none;
  font-weight: 500;
}

/* 英文名常显（中文界面下作为命令的英文别名提示） */
.agent-slash-en {
  flex: none;
  color: var(--color-text-muted);
  font-size: 11px;
}

.agent-slash-hint {
  margin-left: auto;
  min-width: 0;
  overflow: hidden;
  color: var(--color-text-muted);
  font-size: 11px;
  text-overflow: ellipsis;
  white-space: nowrap;
}
</style>
