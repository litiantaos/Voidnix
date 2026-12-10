import { watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { defineConfig } from '@/runtime/storage'

/// window-manager 扩展自管配置（持久化至 extensions/window-manager/config.json）。
export const CONFIG_PATH = 'extensions/window-manager/config'
export const config = defineConfig(CONFIG_PATH, {
  /// 布局面板：鼠标移至屏幕顶部时显示顶部布局条，移出面板即收起
  layoutEnabled: false,
  /// 切换面板：快捷键唤出屏幕居中的窗口切换器
  switcherEnabled: false,
  customWidth: 1200,
  customHeight: 800,
})

/// 面板唤出快捷键 id（键位覆盖 settings.shortcutOverrides 的键）与默认键位
export const SWITCHER_SHORTCUT_ID = 'window-switcher'
export const SWITCHER_SHORTCUT_DEFAULT = 'Alt+Tab'

/// 自定义尺寸 floor/cap（权威在 native/mod.rs WIDTH_BOUNDS/HEIGHT_BOUNDS，
/// 须手动同步，check:wm-bounds CI 强制约束）。
export const BOUNDS = {
  customWidth: { floor: 200, cap: 4096 },
  customHeight: { floor: 200, cap: 4096 },
} as const

export function clampWidth(n: number): number {
  return Math.max(BOUNDS.customWidth.floor, Math.min(BOUNDS.customWidth.cap, n))
}

export function clampHeight(n: number): number {
  return Math.max(BOUNDS.customHeight.floor, Math.min(BOUNDS.customHeight.cap, n))
}

/// Rust 状态同步：所有 config 字段一律 watch(immediate: true) 推送到 Rust。
/// immediate 关键：启动期磁盘值回填触发 watch，避免「上次开启 → 重启丢失」回归。
/// View.vue 仅改 config 不显式 invoke（与 customWidth/Height 一致）。
watch(
  () => [config.customWidth, config.customHeight] as const,
  ([w, h]) => {
    invoke(CMD.setSnapSize, { width: clampWidth(w), height: clampHeight(h) }).catch(
      (e: unknown) => {
        console.error('[window-manager] setSnapSize failed:', e)
      },
    )
  },
  { immediate: true },
)

watch(
  () => [config.layoutEnabled, config.switcherEnabled] as const,
  ([layoutEnabled, switcherEnabled]) => {
    invoke(CMD.setWindowManagerPanels, { layoutEnabled, switcherEnabled }).catch((e: unknown) => {
      console.error('[window-manager] setWindowManagerPanels failed:', e)
    })
    // 禁用时不销毁单窗口 overlay：WKWebView teardown 触发 C++ foreign exception
    //（非 ObjC NSException，objc2::exception::catch 无法拦截），前端 close()/destroy()
    // 均 abort 进程。窗口保持存活（alpha=0 + ignoresMouseEvents），监听已停。
    // 重新启用时 prepare_window 幂等跳过（窗口已存在）。
    // 代价：一个空闲 WebContent 进程 ~30-50MB（可接受，优于崩溃）。
  },
  { immediate: true },
)
