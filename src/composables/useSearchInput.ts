import { ref, watch, type Ref, type ComputedRef, onMounted, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { useTauriListener } from '@/composables/useTauriListener'
import { searchEngine, getGroupKey, groupRank } from '@/runtime/search-engine'
import { getAllExtensions, getExtension } from '@/runtime/extension-registry'
import { scoreExtensionEntry } from '@/utils/fuzzy'
import { resolveLocalized, t } from '@/runtime/i18n'
import { useAppStore } from '@/stores/app'
import { useRecentsStore } from '@/stores/recents'
import { CMD } from '@/commands'
import { LIMITS, SEARCH } from '@/runtime/constants'
import type { Extension, SearchResult } from '@/runtime/types'
import { isTauri } from '@/utils/tauri'
import { buildOpenUrlResult, buildWebSearchResult, parseWebSearchQuery } from '@/utils/web-search'
import { probeMem, trackResults } from '@/utils/mem-probe'
import { parseUtcMs } from '@/utils/datetime'
import { joinMeta } from '@/utils/format'
import { isModalDialogOpen } from '@/utils/dom'

interface SearchInputOptions {
  searchInput: Ref<HTMLInputElement | undefined>
  results: Ref<SearchResult[]>
  selectedIndex: Ref<number>
  activeExtension: ComputedRef<Extension | null>
  reset: () => void
}

/** 主界面模式现场：扩展模式期间暂存，返回主界面时整体恢复（两态模型：
 *  活动 results/selectedIndex/query 始终属于当前模式，模式切换时交换）。 */
interface HomeState {
  results: SearchResult[]
  selectedIndex: number
  query: string
}

/** 全选但不触发系统选中动画：macOS 26 WKWebView 对聚焦元素的选区变更播放选中动画
 *  （从当前光标位展开，唤起场景锚点在末端 → 蓝色从右到左扫过）。先 blur 使选区变更
 *  落在元素未聚焦态（不动画），同步设全选后回焦；三步同一任务内完成，下一帧直接
 *  以最终态（聚焦蓝全选）呈现。 */
function selectAllWithoutAnimation(el: HTMLInputElement) {
  el.blur()
  el.setSelectionRange(0, el.value.length)
  el.focus()
}

/** 同 query 刷新的稳定合并：内容取 next（新对象/新数据），顺序以 prev 为基——
 *  本次搜索的排序已定，外部 usage/recency 加权变化不改当前会话排序；从结果列表打开
 *  条目触发的本地 usage 升位经 search-usage-updated 置脏，在下一次获焦重跑时才落规范序。
 *  唤起时（无打开动作）零重排、选中零跳位。
 *  新条目插到同组末尾（组头按相邻组值渲染，天然连续），无同组项追加尾部。
 *  prev 缺席的组不尾插而是按 GROUP_ORDER 定位插入：组晚到说明此前的列表建立在
 *  残缺数据上（冷启动应用缓存未就绪时首个搜索被 abort/超时，列表只剩提示行），
 *  prev 顺序不可作为组间序依据，尾插会把应用组拼到扩展组（提示行）之后——
 *  「扩展组显示在应用组上方」的根因。
 *  dropMissing：final 精确对齐（next 缺席 = 已消失，移除）；增量 partial 的缺席
 *  = 未到达，prev 条目保留（防子集 partial 收缩列表引发闪烁）。 */
function stableMerge(
  prev: SearchResult[],
  next: SearchResult[],
  dropMissing: boolean,
): SearchResult[] {
  const key = (r: SearchResult) => `${r.extId}:${r.id}`
  const nextMap = new Map(next.map((r) => [key(r), r]))
  const known = new Set(prev.map(key))
  const merged = prev
    .filter((r) => !dropMissing || nextMap.has(key(r)))
    .map((r) => nextMap.get(key(r)) ?? r)
  for (const item of next) {
    if (known.has(key(item))) continue
    const group = getGroupKey(item)
    let at = -1
    for (let i = merged.length - 1; i >= 0; i--) {
      if (getGroupKey(merged[i]) === group) {
        at = i + 1
        break
      }
    }
    if (at < 0) {
      // 新组：插到首个更低优先级组之前（无则尾部），保持 GROUP_ORDER 规范序
      const rank = groupRank(group)
      at = merged.length
      for (let i = 0; i < merged.length; i++) {
        if (groupRank(getGroupKey(merged[i])) > rank) {
          at = i
          break
        }
      }
    }
    merged.splice(at, 0, item)
    known.add(key(item))
  }
  return merged
}

/// 搜索输入处理：query 防抖、web 搜索/工具列表解析、默认结果加载、清空与回退。
/// 全局与搜索型扩展均走 searchEngine 单通道（超时/abort/extId 注入统一）；本 composable 只做 UX 外壳。
/// 搜索状态（results/selectedIndex）由调用方持有并传入，便于与键盘导航共享。
export function useSearchInput(opts: SearchInputOptions) {
  const appStore = useAppStore()
  const recents = useRecentsStore()
  const { searchInput, results, selectedIndex, activeExtension, reset } = opts

  let searchTimeout: ReturnType<typeof setTimeout> | null = null
  let currentSearchId = 0
  // 默认列表序脏标记：app-cache-updated（元数据代际变更）置位，下次默认列表刷新
  // 落规范序重新 settle（见 loadDefaultResults）。图标事件不置位——内容未变。
  let defaultOrderDirty = false
  // 使用记录序脏标记：打开条目或 Spotlight TTL 刷新（Rust emit usage-updated）后置位。
  // 下次获焦重跑直接落规范序，让频次/近因升位生效；普通显隐刷新仍走稳定合并，
  // 保持「唤起零重排零跳位」。
  let usageOrderDirty = false
  // 主界面模式现场：扩展模式期间暂存（结果列表 / 选中 / query），退出时整体恢复。
  // 活动 results/selectedIndex/query 始终属于当前模式；主界面 → 扩展 / 扩展 → 主界面
  // 由入口/退出函数显式保存与恢复（不依赖 watch 的批量时序）。
  // 仅用户从主界面选中一行进入（activateExtension / resumeScreen）才暂存；快捷键 /
  // 程序化 subview 等入口不暂存，退出按旧语义重置默认列表（兼防残留结果被紧接的回车执行）。
  let homeState: HomeState | null = null

  const isLoading = ref(false)

  /** 增量结果到达时保留用户已做的导航：selectedIndex 仍在新列表有效范围内则不动，
   *  仅越界时回 0。避免慢扩展（mdfind）的增量 flush 打断用户方向键导航。 */
  function clampSelected(len: number) {
    if (selectedIndex.value >= len) selectedIndex.value = 0
  }

  function clearSearch(value = '') {
    appStore.setSearchQuery(value)
    if (searchInput.value) searchInput.value.value = value
  }

  /** 从主界面进入扩展（用户从主界面选中一行）时暂存主界面模式现场。 */
  function saveHomeState() {
    if (appStore.activeExtId) return
    homeState = {
      results: results.value,
      selectedIndex: selectedIndex.value,
      query: appStore.searchQuery,
    }
  }

  /** 退出扩展回主界面：恢复暂存的主界面现场；无暂存（快捷键 / 程序化入口）重置默认列表。 */
  function restoreHomeState() {
    const home = homeState
    homeState = null
    ++currentSearchId
    searchEngine.abort()
    if (searchTimeout) {
      clearTimeout(searchTimeout)
      searchTimeout = null
    }
    if (home) {
      results.value = home.results
      selectedIndex.value = Math.min(home.selectedIndex, Math.max(0, home.results.length - 1))
      clearSearch(home.query)
      isLoading.value = false
      searchInput.value?.focus()
      return
    }
    clearSearch()
    isLoading.value = false
    loadDefaultResults(true)
  }

  /** 激活扩展：先暂存主界面模式现场，再切扩展模式并清空扩展内 query。handleExecute 专用。 */
  function activateExtension(extId: string) {
    saveHomeState()
    appStore.setActiveExtension(extId)
    clearSearch()
  }

  /** 退出扩展：优先回扩展间导航的来源（setActiveExtension 带 from 记忆的返回目标，消费即
   *  清空——返回跳转不带 from，来源扩展再 Esc 回主界面）；否则回主界面并恢复主界面现场。 */
  function exitExtension() {
    const back = appStore.extensionReturnExtId
    if (back) {
      searchEngine.abort()
      appStore.setActiveExtension(back)
      clearSearch()
      return
    }
    appStore.setActiveExtension(null)
    restoreHomeState()
  }

  /** 回主界面（外部 subview ESC / 标签关闭）：恢复主界面模式现场。 */
  function goHome() {
    appStore.setActiveExtension(null)
    restoreHomeState()
  }

  /** 强制回主界面并重建默认列表（主快捷键 fresh 唤起 = 搜索）：丢弃暂存现场后重置。 */
  function resetHome() {
    homeState = null
    if (appStore.activeExtId) appStore.setActiveExtension(null)
    restoreHomeState()
  }

  useTauriListener('app-cache-updated', () => {
    if (!appStore.activeExtId && !appStore.searchQuery) {
      // 会话序 settle 在旧元数据上（冷启动 fs 兜底零分序等），代际变更后重新 settle
      defaultOrderDirty = true
      loadDefaultResults()
    }
  })

  // 使用记录变更（打开条目 / Spotlight TTL 刷新）：不立即刷新，只置脏；下次获焦的
  // 默认列表/同 query 重跑据此落规范序，打开过的条目按新频次前置。
  useTauriListener('search-usage-updated', () => {
    usageOrderDirty = true
    // 会话级 query→结果缓存可能含旧 boost；清掉，避免退回旧 query 时命中旧排序。
    searchEngine.clearResultCache()
  })

  // 图标就绪（后台提取完成）：补全图标后刷新默认列表
  // 后台批量提取时可能频繁触发，trailing debounce 合并为一次重载
  let iconTimer: ReturnType<typeof setTimeout> | undefined
  useTauriListener('app-icons-updated', () => {
    if (appStore.activeExtId || appStore.searchQuery) return
    clearTimeout(iconTimer)
    iconTimer = setTimeout(() => loadDefaultResults(), 150)
  })

  // --- helpers ---

  /** 扩展 → 扩展入口结果（回车走框架内置激活）。不产出 description：
   *  扩展列表为单行图标+名称，描述冗余，由 ContentView 的 v-if=item.description 自然过滤。 */
  function extToEntryResult(ext: Extension, score = 1000): SearchResult {
    return {
      id: `ext-entry-${ext.meta.id}`,
      title: resolveLocalized(ext.meta.name),
      icon: ext.meta.icon,
      extId: ext.meta.id,
      score,
      data: { kind: 'extension', extId: ext.meta.id },
    }
  }

  /** 可见扩展（非 hidden），按 order 排序 */
  function getVisibleExtensions(): Extension[] {
    return getAllExtensions()
      .filter((e) => !e.meta.hidden)
      .sort((a, b) => a.meta.order - b.meta.order)
  }

  function buildExtensionList(): SearchResult[] {
    return getVisibleExtensions().map((e) => extToEntryResult(e, 1000))
  }

  /** `/` 工具列表结果：空关键词全量 order 序；有关键词则 scoreExtensionEntry 过滤排序。
   *  onInput 与 exitExtension 共用，避免退出扩展后丢过滤。 */
  function buildToolListResults(query: string): SearchResult[] {
    const keyword = query.slice(1).trim().toLowerCase()
    if (!keyword) return buildExtensionList()

    return getVisibleExtensions()
      .map((ext) => ({ ext, score: scoreExtensionEntry(ext.meta, keyword) }))
      .filter((item) => item.score > 0)
      .sort((a, b) => b.score - a.score)
      .map(({ ext, score }) => extToEntryResult(ext, score))
  }

  /** 空查询默认列表尾部固定提示行：引导发现 `/` 工具列表（kind=extension 入扩展组，
   *  无 extId 不走扩展激活；回车分派见 useResultNavigation）。 */
  function toolsHintResult(): SearchResult {
    return {
      id: SEARCH.TOOLS_HINT_ID,
      title: t('search.browseToolsHint'),
      icon: 'i-ri-apps-2-line',
      extId: 'voidnix',
      data: { kind: 'extension' },
    }
  }

  /** 可展示的最近记录：扩展存在且非 hidden（陈旧 / 已卸载记录不占位）。 */
  function visibleRecentViews() {
    return recents.views.filter((v) => {
      const ext = getExtension(v.extId)
      return !!ext && !ext.meta.hidden
    })
  }

  /** 最近行的屏标题：扩展名；子视图屏追加「· 子视图名」。同一扩展的多级界面各自成行
   *  （如 proxy 主视图 / 订阅），标题只取扩展名会得到两条无法区分的同名项——子视图
   *  无内容摘要且无过滤词时副标题也为空，用户无从判断哪条进哪一屏。 */
  function recentTitle(ext: Extension, subview: string | null): string {
    const name = resolveLocalized(ext.meta.name)
    const subName = subview ? resolveLocalized(ext.subviews?.[subview]?.title) : ''
    return subName ? joinMeta([name, subName]) : name
  }

  /** 最近使用行（平铺在默认列表顶部，无二级列表）：按屏（extId + subview）记录，
   *  标题取屏标题（扩展名 + 子视图名）；副标题优先用扩展上报的内容摘要（如打开的文件 /
   *  对话 / 文本首行），无摘要时回退离开时的过滤词。data 携带离开时的 query，回车经
   *  useResultNavigation → resumeScreen 恢复。 */
  function buildRecentResults(): SearchResult[] {
    const out: SearchResult[] = []
    for (const view of visibleRecentViews()) {
      if (out.length >= LIMITS.maxRecentViews) break
      const ext = getExtension(view.extId)!
      out.push({
        id: `${SEARCH.RECENT_ID}:${view.extId}:${view.subview ?? 'main'}`,
        title: recentTitle(ext, view.subview),
        description: view.summary || view.query.trim() || undefined,
        icon: ext.meta.icon,
        extId: 'voidnix',
        data: {
          kind: 'recent',
          extId: view.extId,
          subview: view.subview ?? undefined,
          query: view.query,
        },
      })
    }
    return out
  }

  /** 默认列表固定行：顶部最近屏（平铺，最多 maxRecentViews 条）+ 尾部工具列表提示行。 */
  function withPinned(list: SearchResult[]): SearchResult[] {
    return [...buildRecentResults(), ...list, toolsHintResult()]
  }

  /** 打开 `/` 工具列表（提示行回车入口）：等价于输入 / 的完整链路。 */
  function openToolList() {
    ++currentSearchId
    searchEngine.abort()
    if (searchTimeout) clearTimeout(searchTimeout)
    clearSearch('/')
    results.value = buildToolListResults('/')
    selectedIndex.value = 0
    searchInput.value?.focus()
    searchInput.value?.select()
  }

  /** 从最近使用恢复一屏：KeepAlive 命中同一实例（不触发扩展的新会话重置，见
   *  appStore.entryIntent），同一 tick 内还原离开时的过滤词——搜索型扩展的激活
   *  watch 在 flush 时读到并按其重跑，mainView 扩展直接按 query 重新过滤。 */
  function resumeScreen(extId: string, subview: string | null, query: string) {
    saveHomeState()
    ++currentSearchId
    searchEngine.abort()
    if (searchTimeout) {
      clearTimeout(searchTimeout)
      searchTimeout = null
    }
    isLoading.value = false
    appStore.setActiveExtension(extId, null, 'resume')
    appStore.setSearchQuery(query)
    if (searchInput.value) searchInput.value.value = query
    if (subview) appStore.openSubview(subview, true)
  }

  async function loadDefaultResults(resetSelection = false) {
    if (!isTauri) return
    const searchId = ++currentSearchId
    // 显式重置入口（主快捷键 fresh / 非主界面入口返回 / 清空输入）归首项、规范序；后台刷新（图标就绪/缓存变更/
    // 窗口获焦）同 query 稳定合并（旧序为基 + 选中身份跟随），外部 usage/recency 变化
    // 不改当前会话排序；从结果列表打开条目的本地 usage 升位经 search-usage-updated
    // 置脏，获焦重跑时落规范序。
    if (resetSelection) {
      // 同步落固定行（最近使用入口 + 提示行）：默认列表异步到达前的窗口期（IPC + 缓存扫描
      // 约 10-50ms）内，残留的上一会话结果仍占据列表且可被回车执行——非主界面入口返回后
      // 紧接的回车会把残留剪贴板记录直接粘贴出去（无 toast 即关窗）。同步替换杜绝该窗口
      // （与下方 catch 分支的兜底同款，无空态闪烁）。
      results.value = withPinned([])
      selectedIndex.value = 0
    }
    const prevList = resetSelection ? [] : results.value
    const prevSel = resetSelection ? undefined : results.value[selectedIndex.value]
    const apply = (list: SearchResult[], final: boolean) => {
      // app-cache-updated（Rust 元数据代际变更：冷启动就绪/Spotlight 自愈/目录变更重建）
      // 与 search-usage-updated（刚打开过条目）置脏：默认列表的会话序 settle 在旧数据上，
      // 直接落 list 规范序重新 settle（分数/use_count 变化不改 id 集合，stableMerge 不会
      // 自愈残缺序）；干净的同集刷新（唤起/图标就绪）仍走稳定合并——唤起零重排零跳位语义不变。
      const applied =
        resetSelection || defaultOrderDirty || usageOrderDirty
          ? list
          : stableMerge(prevList, list, final)
      results.value = applied
      applyListWithSelection(applied, prevSel)
    }
    try {
      const defaultResults = await searchEngine.search('', (partial) => {
        if (searchId === currentSearchId) apply(withPinned(partial), false)
      })
      if (searchId === currentSearchId) {
        apply(withPinned(defaultResults), true)
        defaultOrderDirty = false
        usageOrderDirty = false
      }
    } catch {
      if (searchId === currentSearchId) {
        // 后台刷新失败保留现有列表（不闪空态）；转移入口（resetSelection）或本就为空
        // 才落固定行兜底
        if (resetSelection || results.value.length === 0) {
          results.value = withPinned([])
          selectedIndex.value = 0
        }
      }
    }
  }

  /** 搜索型扩展：统一走 searchEngine.search（activeExtension 已由 setActiveExtension 注入）。
   *  延迟 loading：同步 dynamic 通常 <50ms 不闪；网络/IPC 超过阈值才显示占位。 */
  async function runExtensionSearch(query: string) {
    const searchId = ++currentSearchId
    const loadingTimer = setTimeout(() => {
      if (searchId === currentSearchId) isLoading.value = true
    }, 50)
    try {
      const res = await searchEngine.search(query, (partial) => {
        if (searchId === currentSearchId) {
          results.value = partial
          clampSelected(partial.length)
        }
      })
      if (searchId === currentSearchId) {
        results.value = res
        clampSelected(res.length)
      }
    } catch {
      if (searchId === currentSearchId) {
        results.value = []
        selectedIndex.value = 0
      }
    } finally {
      clearTimeout(loadingTimer)
      if (searchId === currentSearchId) isLoading.value = false
    }
  }

  /** 用当前 searchQuery 重新调扩展 dynamic 装填结果（ESC/tag 清空后回到扩展默认列表）。 */
  function refreshExtension() {
    const ext = activeExtension.value
    if (!ext || ext.mainView || !ext.search) return
    runExtensionSearch(appStore.searchQuery)
  }

  /** 后台刷新应用新列表时的选中策略：按条目身份（extId+id）跟随而非钉死索引。
   *  稳定合并下条目不动、选中天然不动；此策略兜底移除场景（上方条目消失使索引前移错位）。
   *  条目不在新列表（增量未到/已消失）时仅 clamp 越界，索引原地等后续增量补到再跟随。 */
  function applyListWithSelection(list: SearchResult[], prev?: SearchResult) {
    if (prev) {
      const idx = list.findIndex((r) => r.id === prev.id && r.extId === prev.extId)
      if (idx >= 0) {
        selectedIndex.value = idx
        return
      }
    }
    clampSelected(list.length)
  }

  /** 焦点重跑（窗口重新唤起刷新数据）：不传 onUpdate —— 增量 partial 会把已显示的完整列表
   *  先替换为较短中间态（应用缓存先 flush、文件索引后至），文件组瞬间消失再恢复：
   *  列表闪烁 + scrollTop 随内容收缩被 clamp + 选中越界被 clampSelected 归零。
   *  静默重跑仅在最终结果就绪时经 stableMerge 稳定合并一次性应用：内容刷新（新缓存/剪贴板/
   *  文件）、顺序保持隐藏前列表（query 不变排序不变）；从结果列表打开过条目时
   *  usageOrderDirty 置位，落到规范序让频次/近因升位生效。行 DOM 按 id 复用零重排零跳位；
   *  上次结果为空（搜索失败/中断）退回流式 + loading 占位。 */
  async function rerunSearch(query: string) {
    if (results.value.length === 0) {
      searchEngine.clearResultCache()
      runExtensionSearch(query)
      return
    }
    const searchId = ++currentSearchId
    // 刷新语义要求数据新鲜：清结果缓存防命中（onWindowHiding 已清，此处兜底 blur 未藏窗的获焦刷新）
    searchEngine.clearResultCache()
    // 身份捕获于 await 前：await 期间用户输入会开新搜索（searchId 守卫），prev 不受影响
    const prevList = results.value
    const prevSel = prevList[selectedIndex.value]
    try {
      const res = await searchEngine.search(query)
      if (searchId === currentSearchId) {
        // 刚打开过条目（usageOrderDirty）：本次重跑落规范序，让频次升位生效；
        // 普通获焦刷新仍稳定合并（顺序保持隐藏前，零重排零跳位）。
        const reorder = usageOrderDirty && !appStore.activeExtId
        const merged = reorder ? res : stableMerge(prevList, res, true)
        if (reorder) usageOrderDirty = false
        results.value = merged
        applyListWithSelection(merged, prevSel)
      }
    } catch {
      // 重跑失败保留现有结果（不空屏）
    }
  }

  // --- input ---

  async function onInput(e: Event) {
    const query = (e.target as HTMLInputElement).value
    const wasToolListMode = appStore.searchQuery.startsWith('/')
    appStore.setSearchQuery(query)
    if (searchTimeout) clearTimeout(searchTimeout)

    if (!appStore.activeExtId && query.startsWith('//')) {
      const parsed = parseWebSearchQuery(query)

      if (parsed.type === 'url') {
        results.value = [buildOpenUrlResult(parsed.url!)]
        selectedIndex.value = 0
        return
      }

      results.value = [buildWebSearchResult(parsed)]
      selectedIndex.value = 0
      return
    }

    if (!appStore.activeExtId && query.startsWith('/')) {
      if (!wasToolListMode) {
        reset()
        selectedIndex.value = 0
      }
      results.value = buildToolListResults(query)
      if (selectedIndex.value >= results.value.length) selectedIndex.value = 0
      return
    }

    const searchId = ++currentSearchId

    if (appStore.activeExtId) {
      // 搜索型扩展（无 mainView、有 search）：标准列表走 searchEngine 扩展模式
      // mainView 扩展自管列表（resolvedView），无 search 的扩展无标准列表 → 均跳过
      const ext = activeExtension.value
      if (!ext || ext.mainView || !ext.search) return
      if (searchTimeout) clearTimeout(searchTimeout)
      searchTimeout = setTimeout(() => runExtensionSearch(query), 100)
      return
    }

    if (query.trim()) {
      // 全局搜索 30ms 防抖：应用缓存同步命中 + fieldScore 缓存使打分近乎即时，
      // searchEngine abort 机制保证竞态安全，文件搜索走 Rust 内存索引（~3ms）随打随出。
      // 30ms 合并快速连续按键，减少 ~60-80% 废弃搜索周期（打分/groupAndSort/对象分配），
      // 用户无感知延迟；扩展搜索保留 100ms 防抖（可能含 DB/网络慢查询）。
      searchTimeout = setTimeout(async () => {
        // partial 经 stableMerge 稳定合并（追加不重排，与 rerunSearch 同语义）：跨过引擎
        // 首帧合批窗口的错峰到达（应用缓存冷重建、高负载下文件索引 IPC 超 50ms）不再
        // 「顶部插入 + 整表重排」跳动，新条目落同组尾部；prev 条目保留至 final 规范序
        // 一次性替换（缺席 = 未到达，防收缩闪烁）。合并不前插，选中索引天然稳定。
        const prevList = results.value
        const finalResults = await searchEngine.search(query, (partial) => {
          if (searchId === currentSearchId) {
            const merged = stableMerge(prevList, partial, false)
            results.value = merged
            clampSelected(merged.length)
          }
        })
        if (searchId === currentSearchId) {
          results.value = finalResults
          clampSelected(finalResults.length)
          // 注册本次结果对象的 GC 追踪（控制台 __mem() 手动查看回收情况）
          trackResults(query, finalResults)
        }
      }, 30)
    } else {
      await loadDefaultResults(true)
    }
  }

  // --- tag & focus ---

  const handleTagClose = () => {
    if (appStore.searchQuery) {
      clearSearch()
      if (appStore.activeExtId) {
        refreshExtension()
      } else {
        loadDefaultResults(true)
      }
    } else if (appStore.activeExtId) {
      // 标签关闭 = 回主界面(全局语义),不走 ext→ext 的 Esc 返回跳转
      goHome()
    }
    searchInput.value?.focus()
  }

  /** 扩展标签点击 = 回到该扩展一级界面（mainView）：子视图（二级/三级）收起，扩展保持
   *  打开。与悬停 × 的关闭扩展语义（handleTagClose）分离——标签点击不退出扩展，
   *  已在一级界面时无目标可返（不动作）。焦点不在此处理：标签 mousedown 已 preventDefault
   *  （点击搜索栏 chrome 不夺焦），子视图收起后由 MainView 的 activeSubview watch 统一回焦。 */
  const handleTagBack = () => {
    if (appStore.activeSubview) appStore.closeSubview()
  }

  /** 唤起路径的输入框全选。三重时序约束（macOS 26 WKWebView，show 不 activate_app）：
   *  1) 页面获焦前 select：以非聚焦选中色（灰）绘制，获焦后翻系统蓝——灰→蓝跳变；
   *  2) 页面获焦后对聚焦元素 select：系统选中动画从当前光标位展开（锚点=隐藏时折叠的
   *     末端 → 蓝色从右到左扫过）；
   *  3) 原生 focus 事件在无激活唤起下迟发/被 show 过程的瞬时页面 blur 打断（实测约 2s
   *     后由激活链路稳态的二次 onFocusChanged 补发）——不能只等事件。
   *  解法：hasFocus 已真立即三步落位；未真则「原生 focus 事件 + rAF 轮询 hasFocus 状态」
   *  双通道探测，状态翻转即落位（键盘输入可达 = 状态已翻转，事件迟发不影响）。落位一律经
   *  selectAllWithoutAnimation（blur → 全选 → focus 同任务三步）：选区变更落在元素未聚焦
   *  态不触发动画，下一帧直接以聚焦蓝完整呈现。清理只由 window-hiding / 卸载 / 下次调用
   *  触发，瞬时页面 blur 不取消（否则待定全选被杀、迟至二次触发才选中）。 */
  let cancelPendingSelect: (() => void) | null = null
  function selectAllWhenPageFocused() {
    cancelPendingSelect?.()
    const el = searchInput.value
    if (!el) return
    if (document.hasFocus()) {
      selectAllWithoutAnimation(el)
      return
    }
    let settled = false
    let rafId: number | null = null
    const cleanup = () => {
      window.removeEventListener('focus', onFocus)
      if (rafId !== null) cancelAnimationFrame(rafId)
      cancelPendingSelect = null
    }
    const settle = () => {
      if (settled) return
      settled = true
      cleanup()
      selectAllWithoutAnimation(el)
    }
    const onFocus = () => settle()
    const poll = () => {
      if (settled) return
      if (document.hasFocus()) return settle()
      rafId = requestAnimationFrame(poll)
    }
    cancelPendingSelect = cleanup
    window.addEventListener('focus', onFocus)
    rafId = requestAnimationFrame(poll)
  }

  const focusHandler = async () => {
    if (activeExtension.value?.disableSearchInput) return
    // 模态弹窗打开（如菜单栏「检查更新」唤起同时弹 UpdateDialog）：焦点归弹窗
    //（mount 时已落位按钮），不抢搜索框、不启动唤起全选轮询；数据刷新照旧
    const modalOpen = isModalDialogOpen()
    if (!modalOpen) searchInput.value?.focus()
    if (appStore.searchQuery) {
      if (!modalOpen) selectAllWhenPageFocused()
      // 重跑搜索刷新数据（results 虽保留可见，但隐藏期间可能有新缓存/剪贴板记录）。
      // 一律走 rerunSearch 静默重跑：无增量 partial 替换，唤起时滚动/选中与隐藏前一致
      const ext = activeExtension.value
      if (appStore.activeExtId) {
        // 搜索型扩展重跑；mainView 扩展不走 results 无需处理
        if (ext && !ext.mainView && ext.search) rerunSearch(appStore.searchQuery)
      } else if (!appStore.searchQuery.startsWith('/')) {
        // 全局搜索重跑。工具列表（/）/ 网页搜索（//）结果由 query 确定性生成，
        // 隐藏期间不会过期且 DOM 已保留，走全局搜索会把工具列表替换成应用搜索结果
        if (appStore.searchQuery.trim()) rerunSearch(appStore.searchQuery)
      }
    } else if (!appStore.activeExtId) {
      await loadDefaultResults()
    }
  }

  /** 无目标唤起（主快捷键从隐藏呼出）：扩展屏回主界面——fresh 重置（丢弃进入前暂存的
   *  主界面现场，默认列表 + 首项，扩展内 query 一并清除）。已在主界面时本函数不动作，
   *  已输入的 query 保留（唤起后的全选让直接输入覆盖）。由 useAppLifecycle 在 show
   *  之前派发，保证窗口第一帧就是搜索主界面。 */
  function onWindowHome() {
    if (appStore.activeExtId) resetHome()
  }

  /** 窗口唤起（主快捷键从隐藏呼出）时检查剪贴板：最新记录为文本且 3 秒内 → 填充搜索框。
   *  仅主界面填充（「快速搜刚复制内容」特性，query 变化属内容切换）；整窗视图接管 /
   *  扩展激活时跳过——扩展内 query 是列表过滤参数，填充会破坏浏览上下文（剪贴板等
   *  用搜索框过滤的扩展），窗口显隐不得改变扩展内容状态。 */
  async function maybeFillFromClipboard() {
    if (!isTauri) return
    if (appStore.fullscreenView) return
    if (appStore.activeExtId) return
    // 模态弹窗打开：不填充（query 不被污染）、不启动会抢焦点全选轮询
    if (isModalDialogOpen()) return
    if (!searchInput.value) return
    try {
      // previewOnly 截断至 200 字符：搜索框不宜承载超长文本，避免模糊匹配 O(n×m) 开销
      const items = await invoke<
        Array<{ content: string; content_type: string; created_at: string }>
      >(CMD.getClipboardHistory, {
        filterFavorite: null,
        limit: 1,
        previewOnly: true,
      })
      if (items.length === 0) return
      const latest = items[0]
      if (latest.content_type !== 'text') return
      // created_at 为 SQLite UTC（YYYY-MM-DD HH:MM:SS），经 parseUtcMs 解析
      const createdAt = parseUtcMs(latest.created_at)
      if (Date.now() - createdAt > 3000) return
      // 设值后派发 input 事件，复用 onInput 完整搜索链路（防抖/搜索引擎/结果更新）；
      // select 使后续输入直接替换填充内容（focusHandler 在 IPC 往返前已执行，此时 query 仍空不会 select）。
      // 同样经 selectAllWhenPageFocused：window-invoked 与 window-focused 同源先于页面焦点翻转
      if (searchInput.value) {
        searchInput.value.value = latest.content
        searchInput.value.dispatchEvent(new Event('input', { bubbles: true }))
        selectAllWhenPageFocused()
      }
    } catch {
      // 剪贴板不可用时静默降级
    }
  }

  /** 窗口隐藏时取消进行中的搜索 + 清理防抖定时器。
   *  不清空 results：主快捷键由 Rust 直接 show 窗口（前端 IPC 回调在 show 之后），
   *  若 results 已清空则第一帧渲染空态，待 loadDefaultResults 异步完成才出列表——产生闪烁。
   *  保留 DOM 使唤起时列表立即可见，focusHandler 后台刷新补增量。
   *  输入框折叠残留选中并取消待定全选：唤起首帧页面焦点未落定，残留选中以非聚焦灰绘制、
   *  获焦后翻蓝（灰→蓝跳变）；折叠后唤起由 selectAllWhenPageFocused 在获焦时一次到位。
   *  compositing layer 释放由 ContentView.clearCache 统一承担：content-visibility:hidden
   *  跳过子树渲染并释放 tile backing，结果列表与扩展视图的 DOM/状态冻结保留。 */
  function onWindowHiding() {
    searchEngine.abort()
    // 会话级结果缓存随会话结束清空：隐藏期间剪贴板/应用缓存可能变更
    searchEngine.clearResultCache()
    if (searchTimeout) {
      clearTimeout(searchTimeout)
      searchTimeout = null
    }
    cancelPendingSelect?.()
    cancelPendingSelect = null
    const el = searchInput.value
    if (el && el.selectionStart !== el.selectionEnd) {
      const end = el.value.length
      el.setSelectionRange(end, end)
    }
  }

  onMounted(async () => {
    if (!activeExtension.value?.disableSearchInput) searchInput.value?.focus()
    if (appStore.activeExtId) {
      // WebContent 重载恢复扩展模式：主界面默认列表不属于当前模式（带最近屏/提示行的
      // 全局列表不能落进扩展标准列表）；搜索型扩展补一次自己的 dynamic 装填。
      if (isTauri) refreshExtension()
    } else {
      await loadDefaultResults(true)
    }
    // 启动基线：默认结果加载完成后的 JS 堆水位
    probeMem('boot')
    window.addEventListener('window-focused', focusHandler)
    window.addEventListener('window-invoked', maybeFillFromClipboard)
    window.addEventListener('window-home', onWindowHome)
    window.addEventListener('window-hiding', onWindowHiding)
  })

  onUnmounted(() => {
    clearTimeout(iconTimer)
    if (searchTimeout) clearTimeout(searchTimeout)
    searchEngine.abort()
    cancelPendingSelect?.()
    cancelPendingSelect = null
    window.removeEventListener('window-focused', focusHandler)
    window.removeEventListener('window-invoked', maybeFillFromClipboard)
    window.removeEventListener('window-home', onWindowHome)
    window.removeEventListener('window-hiding', onWindowHiding)
  })

  // 进入扩展（含 ext→ext 切换）：失效上一模式在途搜索；搜索型扩展清空活动列表并装填
  // 自己的 dynamic 结果。主界面现场的保存/恢复在入口/退出函数中显式完成——同 tick
  // 批量 setActiveExtension（进入+退出）不会触发本 watch，现场恢复不能挂在 watch 上。
  watch(
    () => activeExtension.value?.meta.id,
    (newId, oldId) => {
      if (!newId || newId === oldId) return
      ++currentSearchId
      searchEngine.abort()
      if (searchTimeout) {
        clearTimeout(searchTimeout)
        searchTimeout = null
      }
      isLoading.value = false
      const ext = activeExtension.value
      if (!ext || ext.mainView || !ext.search) return
      // 搜索型扩展：清空活动列表并装填自己的结果
      results.value = []
      selectedIndex.value = 0
      isLoading.value = true
      runExtensionSearch(appStore.searchQuery)
    },
  )

  return {
    isLoading,
    onInput,
    clearSearch,
    loadDefaultResults,
    activateExtension,
    goHome,
    handleTagClose,
    handleTagBack,
    refreshExtension,
    exitExtension,
    openToolList,
    resumeScreen,
  }
}
