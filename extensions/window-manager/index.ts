import { watch } from 'vue'
import { defineExtension } from '@/runtime/extension-registry'
import { effectiveShortcut, registerGlobalShortcut } from '@/runtime/shortcut'
import { whenConfigReady } from '@/runtime/storage'
import { isTauri } from '@/utils/tauri'
import './locales'
import WindowManagerView from './View.vue'
import { CONFIG_PATH, config, SWITCHER_SHORTCUT_DEFAULT, SWITCHER_SHORTCUT_ID } from './config'

export default defineExtension({
  meta: {
    id: 'window-manager',
    name: { 'zh-CN': '窗口管理', en: 'Window Manager' },
    description: { 'zh-CN': '拖动窗口，自动分屏', en: 'Drag a window to snap it' },
    icon: 'i-ri-layout-grid-line',
    keywords: [
      'window',
      'manager',
      'layout',
      'snap',
      'tile',
      'switcher',
      'switch',
      'alt-tab',
      '窗口',
      '布局',
      '管理',
      '分屏',
      '切换',
    ],
    order: 120,
  },

  disableSearchInput: true,
  mainView: WindowManagerView,

  globalShortcuts: [
    {
      id: SWITCHER_SHORTCUT_ID,
      default: SWITCHER_SHORTCUT_DEFAULT,
      // 切换面板开关（config.switcherEnabled）关闭时不注册键位：关闭的功能不吞全局按键；
      // 开关翻转时的注册 / 注销由下方 setup 的 watch 负责
      isEnabled: () => config.switcherEnabled,
      onExecute: () => {
        // Rust 端快捷键钩子已处理（未开 → 唤出；已开 → 下一项），前端仅声明键位
      },
    },
  ],

  setup: async () => {
    if (!isTauri) return
    // 等配置回填后再决定初始注册：默认值（关）不是最终态，先注册再注销会留下
    // 短暂的可触发窗口。settings 一并等待，避免用默认键位覆盖用户自定义键位。
    await Promise.all([whenConfigReady(CONFIG_PATH), whenConfigReady('config/settings')])

    const syncShortcut = () => {
      void registerGlobalShortcut(
        SWITCHER_SHORTCUT_ID,
        config.switcherEnabled
          ? effectiveShortcut(SWITCHER_SHORTCUT_ID, SWITCHER_SHORTCUT_DEFAULT)
          : '',
      )
    }
    syncShortcut()
    watch(() => config.switcherEnabled, syncShortcut)
  },
})
