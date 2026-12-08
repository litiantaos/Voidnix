<template>
  <!-- 单窗口 overlay：顶部布局面板 + 居中切换面板共用 One NSWindow / One WebView，
       但两者显隐完全独立——布局面板随顶部悬停出现、移出即收起；切换面板仅快捷键唤出。 -->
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

/// 点空白取消：收起当前呈现的任意面板（两个面板互斥呈现）
function cancel() {
  invoke(CMD.hideWindowPanels).catch((e: unknown) => {
    console.error('[window-manager] hide panels failed:', e)
  })
}
</script>

<style scoped>
.wm-overlay {
  position: fixed;
  inset: 0;
}
</style>
