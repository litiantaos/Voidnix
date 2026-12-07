import { type Ref, type ComputedRef } from 'vue'
import { onKeyStroke } from '@/composables/events'
import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { getExtension } from '@/runtime/extension-registry'
import { useAppStore } from '@/stores/app'
import { SEARCH } from '@/runtime/constants'
import type { Extension, SearchResult } from '@/runtime/types'
import { hideWindow } from '@/utils/tauri'
import { buildSearchUrl, parseWebSearchQuery } from '@/utils/web-search'
import { isModalDialogOpen } from '@/utils/dom'
import { showToast } from '@/composables/useToast'
import { t } from '@/runtime/i18n'

interface ResultNavOptions {
  results: Ref<SearchResult[]>
  selectedIndex: Ref<number>
  activeExtension: ComputedRef<Extension | null>
  clearSearch: (value?: string) => void
  loadDefaultResults: () => Promise<void>
  activateExtension: (extId: string) => void
  goHome: () => void
  exitExtension: () => void
  /** 打开 `/` 工具列表（useSearchInput 提供；默认列表尾部提示行回车分派） */
  openToolList?: () => void
  /** 恢复最近使用的一屏（useSearchInput 提供；保留实例现场 + 还原过滤词） */
  resumeScreen?: (extId: string, subview: string | null, query: string) => void
}

/// 结果键盘导航：ArrowUp/Down 移动、Enter 执行分派、Escape 返回主界面/关闭窗口。
/// 搜索状态由 useSearchInput 持有，通过 opts 注入（clearSearch/loadDefaultResults 等）。
export function useResultNavigation(opts: ResultNavOptions) {
  const appStore = useAppStore()
  const {
    results,
    selectedIndex,
    clearSearch,
    loadDefaultResults,
    activateExtension,
    goHome,
    exitExtension,
    openToolList,
    resumeScreen,
  } = opts

  // --- execute ---

  async function handleExecute(result: SearchResult, _index?: number, e?: KeyboardEvent) {
    if (e) e.preventDefault()
    // 框架合成提示行（空查询默认列表尾部）：打开 / 工具列表
    if (result.id === SEARCH.TOOLS_HINT_ID) {
      openToolList?.()
      return
    }
    // 最近使用行（框架平铺在默认列表顶部）：恢复该活的视图实例（KeepAlive 命中，
    // 不触发新会话重置），同一 tick 内还原离开时的过滤词；子视图以 external
    // 打开（ESC 回主界面）。
    if (result.data?.kind === 'recent' && result.data.extId) {
      resumeScreen?.(
        result.data.extId as string,
        (result.data.subview as string | undefined) ?? null,
        (result.data.query as string | undefined) ?? '',
      )
      return
    }
    if (result.data?.kind === 'extension' && result.data.extId) {
      activateExtension(result.data.extId as string)
      return
    }
    // 扩展私有回车动作（result.extId = 产出扩展 id，框架注入）
    const ext = getExtension(result.extId)
    await ext?.onExecute?.(result)
    appStore.setActiveExtension(null)
    hideWindow()
  }

  // --- keyboard ---

  function onKeydown(e: KeyboardEvent) {
    if (appStore.isComposing || e.isComposing || e.keyCode === 229) return
    // 整窗视图（框架级 fullscreen）接管中：正常层键盘导航整体让位，视图自管按键
    if (appStore.fullscreenView) return
    // 模态弹窗（全局 confirm / UpdateDialog / 扩展 BaseDialog）打开：焦点与回车归弹窗，
    // 不执行列表项（焦点不在弹窗内时回车会落到搜索框，经此让位防误触）
    if (isModalDialogOpen()) return

    switch (e.key) {
      case 'ArrowDown':
        if (appStore.activeExtId) return
        e.preventDefault()
        if (results.value.length > 0) {
          selectedIndex.value =
            selectedIndex.value >= results.value.length - 1 ? 0 : selectedIndex.value + 1
        }
        break
      case 'ArrowUp':
        if (appStore.activeExtId) return
        e.preventDefault()
        if (results.value.length > 0) {
          selectedIndex.value =
            selectedIndex.value <= 0 ? results.value.length - 1 : selectedIndex.value - 1
        }
        break
      case 'Enter':
        if (!appStore.activeExtId && appStore.searchQuery.startsWith('//')) {
          const parsed = parseWebSearchQuery(appStore.searchQuery)
          if (parsed.type === 'url' || parsed.keyword) {
            e.preventDefault()
            // 打开失败保留窗口与查询供重试（静默吞错 + 无条件隐藏会让用户
            // 见窗口消失而浏览器没开），成功路径才清查询隐藏
            invoke(CMD.openExternal, { url: buildSearchUrl(parsed) })
              .then(() => {
                clearSearch()
                loadDefaultResults().finally(() => {
                  hideWindow()
                })
              })
              .catch(() => {
                showToast(t('common.openLinkFailed'), { kind: 'error' })
              })
          }
          return
        }
        if (appStore.activeExtId) {
          // 扩展模式下 Enter 由各 View / BaseList 自行处理（不介入）
          return
        }
        e.preventDefault()
        e.stopImmediatePropagation()
        if (results.value.length > 0) {
          // H7：selectedIndex 可能因竞态（多选删除、扩展动态返回较短结果）越界
          const result = results.value[selectedIndex.value]
          if (!result) return
          handleExecute(result)
        }
        break

      case 'Escape': {
        // 统一「退出当前层」：esc 到达即退出扩展/子视图/窗口（输入框聚焦也直接退出，
        // 不先失焦；模态弹窗期已在顶部让位，非模态弹窗/下拉/录制态由各自组件 stopPropagation 自行关闭，不冒泡到此）。
        if (appStore.activeSubview) {
          e.preventDefault()
          if (appStore.subviewExternal) {
            goHome()
          } else {
            appStore.closeSubview()
          }
          return
        }
        e.preventDefault()
        if (appStore.activeExtId) {
          exitExtension()
        } else {
          hideWindow()
        }
        break
      }
    }
  }

  onKeyStroke(['ArrowDown', 'ArrowUp', 'Enter', 'Escape'], onKeydown)

  return {
    onKeydown,
    handleExecute,
  }
}
