<template>
  <!-- 单窗口 overlay：顶部布局条 + 中间切换器共用 One NSWindow / One WebView。
       透明根只承担外部取消；两个子面板各自控制显隐。 -->
  <div class="wm-overlay" @mousedown.self="cancel">
    <SnapPanel />
    <SwitcherPanel />
  </div>
</template>

<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import SnapPanel from './SnapPanel.vue'
import SwitcherPanel from './SwitcherPanel.vue'

function cancel() {
  invoke(CMD.hideWindowSwitcher).catch((e: unknown) => {
    console.error('[window-manager] hide overlay failed:', e)
  })
}
</script>

<style scoped>
.wm-overlay {
  position: fixed;
  inset: 0;
}
</style>
