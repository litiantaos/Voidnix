import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { useAppStore } from '@/stores/app'
import { useSettingsStore } from '@/stores/settings'
import { isTauri } from '@/utils/tauri'

/** 有效键位：用户覆盖优先，回退默认；空串表示「仅注销」。 */
export function effectiveShortcut(id: string, fallback?: string): string {
  return useSettingsStore().getShortcutOverride(id) || fallback || ''
}

/**
 * 注册 / 注销全局快捷键（空串仅注销）。失败写入 `appStore.shortcutErrors`，由启动
 * 改键引导与设置页红字提示消费——框架启动注册、覆盖变更重注册、扩展自管开关翻转
 * 共用同一条路径，避免扩展路径失败只落 console（用户无感知）。
 */
export async function registerGlobalShortcut(id: string, shortcut: string): Promise<void> {
  if (!isTauri) return
  const appStore = useAppStore()
  try {
    await invoke(CMD.registerGlobalShortcut, { id, shortcut })
    appStore.clearShortcutError(id)
  } catch (e) {
    appStore.setShortcutError(id, String(e))
  }
}
