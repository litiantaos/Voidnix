<template>
  <div class="flex-col-full">
    <BaseSettingsList :items="settingsItems">
      <template #trailing-wm-custom-size>
        <div class="bare-number-input" flex gap="1.5" items="center" @click.stop>
          <BaseInput
            ref="widthInputRef"
            type="number"
            :model-value="draftWidth"
            class="w-16"
            @update:model-value="draftWidth = $event"
            @keydown="onInputKeydown($event, 'width')"
            @focus="onFocus('width')"
            @blur="onBlur('width')"
          />
          <span text="xs secondary" select="none">×</span>
          <BaseInput
            ref="heightInputRef"
            type="number"
            :model-value="draftHeight"
            class="w-16"
            @update:model-value="draftHeight = $event"
            @keydown="onInputKeydown($event, 'height')"
            @focus="onFocus('height')"
            @blur="onBlur('height')"
          />
        </div>
      </template>
    </BaseSettingsList>
  </div>
</template>

<script setup lang="ts">
import { ref, computed } from 'vue'
import { focusSearchInput, useAppStore } from '@/stores/app'
import { t } from '@/runtime/i18n'
import {
  config as wmConfig,
  clampWidth,
  clampHeight,
  SWITCHER_SHORTCUT_DEFAULT,
  SWITCHER_SHORTCUT_ID,
} from './config'
import BaseSettingsList from '@/components/ui/BaseSettingsList.vue'
import BaseInput from '@/components/ui/BaseInput.vue'
import type { SettingItem } from '@/types/settings'
import { useShortcutConfig } from '@/composables/useShortcutConfig'

const widthInputRef = ref<InstanceType<typeof BaseInput>>()
const heightInputRef = ref<InstanceType<typeof BaseInput>>()

const draftWidth = ref(String(wmConfig.customWidth))
const draftHeight = ref(String(wmConfig.customHeight))
const focusedField = ref<'width' | 'height' | null>(null)
const appStore = useAppStore()

// 快捷键项 id 即键位 id（BaseSettingsList 以 item.id 作 ShortcutInput 录制标识）
const { value: switcherShortcutValue, update: handleSwitcherShortcutChange } = useShortcutConfig(
  SWITCHER_SHORTCUT_ID,
  SWITCHER_SHORTCUT_DEFAULT,
)
const switcherShortcutError = computed(() => appStore.shortcutErrors[SWITCHER_SHORTCUT_ID])

const settingsItems = computed<SettingItem[]>(() => [
  {
    id: 'wm-enabled',
    title: t('windowManager.enable'),
    subtitle: t('windowManager.enableHint'),
    type: 'toggle',
    value: wmConfig.enabled,
    update: (v: boolean) => {
      wmConfig.enabled = v
    },
    group: t('windowManager.group.manage'),
  },
  {
    id: 'wm-custom-size',
    title: t('windowManager.customSize'),
    type: 'custom',
    group: t('windowManager.group.manage'),
  },
  {
    id: 'wm-switcher-enabled',
    title: t('windowManager.switcher'),
    type: 'toggle',
    value: wmConfig.switcherEnabled,
    update: (v: boolean) => {
      wmConfig.switcherEnabled = v
    },
    group: t('windowManager.group.switcher'),
  },
  {
    id: SWITCHER_SHORTCUT_ID,
    title: t('windowManager.switcherShortcut'),
    subtitle: switcherShortcutError.value ? t('settings.shortcutConflictHint') : undefined,
    tone: switcherShortcutError.value ? 'danger' : undefined,
    type: 'shortcut',
    value: switcherShortcutValue.value,
    update: handleSwitcherShortcutChange,
    group: t('windowManager.group.switcher'),
  },
])

function onFocus(field: 'width' | 'height') {
  focusedField.value = field
  if (field === 'width') draftWidth.value = String(wmConfig.customWidth)
  else draftHeight.value = String(wmConfig.customHeight)
}

function onBlur(field: 'width' | 'height') {
  focusedField.value = null
  if (field === 'width') {
    const n = parseInt(draftWidth.value, 10)
    if (n > 0) wmConfig.customWidth = clampWidth(n)
    draftWidth.value = String(wmConfig.customWidth)
  } else {
    const n = parseInt(draftHeight.value, 10)
    if (n > 0) wmConfig.customHeight = clampHeight(n)
    draftHeight.value = String(wmConfig.customHeight)
  }
  // Tab 切到另一个输入框时焦点转移晚于 blur，延迟一帧再判断
  requestAnimationFrame(() => {
    if (!document.activeElement?.hasAttribute('data-settings-control')) {
      focusSearchInput()
    }
  })
}

function onInputKeydown(e: KeyboardEvent, field: 'width' | 'height') {
  if (e.key === 'Tab' && !e.shiftKey) {
    e.preventDefault()
    if (field === 'width') heightInputRef.value?.focus()
    else widthInputRef.value?.focus()
  }
}
</script>
