/// 窗口切换器独立入口：只加载 Vue + SwitcherPanel + 主题 CSS + i18n（无 Pinia /
/// 扩展注册表），数据由 Rust 经 window.eval 注入。
import { createApp } from 'vue'
import { initChildTheme } from '@/runtime/child-theme'
import { initI18n } from '@/runtime/i18n'
import '@/locales'
import '@ext/window-manager/locales'
import WindowManagerOverlay from '@ext/window-manager/windows/WindowManagerOverlay.vue'
import 'virtual:uno.css'
import '../styles/theme.css'

createApp(WindowManagerOverlay).mount('#app')
initChildTheme()
initI18n()

document.addEventListener('contextmenu', (e) => e.preventDefault())
