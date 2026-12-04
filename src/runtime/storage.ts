import { reactive, watch } from 'vue'
import { load, type Store } from '@tauri-apps/plugin-store'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { isTauri } from '@/utils/tauri'

/// 自动保存防抖窗口：变更停止后落盘
const SAVE_DEBOUNCE_MS = 300
/// 持续变更下的落盘间隔上限：变更不断会一直重置防抖饿死写盘
/// （agent 流式增量等场景），pending 超此上限时强制 flush
const SAVE_MAX_WAIT_MS = 2000

// store 实例缓存：避免每次防抖保存重新 load()。
// 缓存 Promise<Store> 而非 Store，并发 getStore 共享同一 in-flight load，避免重复加载。
// 失败时清缓存：避免单次 IO 抖动演变为永久故障（rejected Promise 被缓存）。
const storeCache = new Map<string, Promise<Store>>()
// defineConfig 首次 backfill 完成（成功或失败）后 resolve；未注册的 path 立即 resolve。
const readyMap = new Map<string, Promise<void>>()

function getStore(storePath: string): Promise<Store> {
  let promise = storeCache.get(storePath)
  if (!promise) {
    promise = load(`${storePath}.json`)
    storeCache.set(storePath, promise)
    promise.catch(() => storeCache.delete(storePath))
  }
  return promise
}

/** 等待 `defineConfig(storePath)` 磁盘回填结束（setup 导出 / 读配置前 await）。 */
export function whenConfigReady(storePath: string): Promise<void> {
  return readyMap.get(storePath) ?? Promise.resolve()
}

/// 递归深度相等比较。替换原 JSON.stringify 实现：
/// - 顺序无关：{a,b} 与 {b,a} 视为相等
/// - NaN 安全：Object.is 已处理 NaN === NaN
function deepEqual(a: unknown, b: unknown): boolean {
  if (Object.is(a, b)) return true
  if (typeof a !== typeof b) return false
  // 走到这里 a/b 要么都为 null（已被 Object.is 处理），要么都不为 null
  if (a === null || b === null) return false
  if (typeof a !== 'object') return false
  const aArr = Array.isArray(a)
  const bArr = Array.isArray(b)
  if (aArr !== bArr) return false
  if (aArr) {
    const aa = a as unknown[]
    const bb = b as unknown[]
    if (aa.length !== bb.length) return false
    return aa.every((v, i) => deepEqual(v, bb[i]))
  }
  const aObj = a as Record<string, unknown>
  const bObj = b as Record<string, unknown>
  const aKeys = Object.keys(aObj).sort()
  const bKeys = Object.keys(bObj).sort()
  if (aKeys.length !== bKeys.length) return false
  return aKeys.every((k, i) => k === bKeys[i] && deepEqual(aObj[k], bObj[k]))
}

/// 默认类型守卫：typeof + Array.isArray 严格匹配。
/// 对象 vs 数组互斥（避免磁盘数组赋给默认对象字段或反之）。
function defaultValidate(_key: string, value: unknown, defaultValue: unknown): boolean {
  if (Array.isArray(defaultValue)) return Array.isArray(value)
  if (defaultValue !== null && typeof defaultValue === 'object') {
    return value !== null && typeof value === 'object' && !Array.isArray(value)
  }
  return typeof value === typeof defaultValue
}

/// 创建响应式配置对象，自动从磁盘加载 + 变更自动持久化。
///
/// @param storePath plugin-store 路径（不含 .json 后缀），如 'extensions/clipboard/config'
///                  或 'config/settings'。最终落盘 <appDataDir>/<storePath>.json
/// @param defaults  默认值（深克隆，源对象不会被污染）
/// @param onLoad    backfill 完成后的同步迁移钩子（旧字段名 / 旧结构 → 新 schema），
///                  在 resolveReady **之前**同栈执行——whenConfigReady 的全部等待者
///                  （含模块级 then）必然读到迁移后的形态，无旧形态竞态窗口。
///                  非 Tauri / 子窗口路径不回填，不调用。变更走正常持久化管线落盘。
///
/// 加载语义：load() 异步，扩展 setup / 早期命令可能读到 defaults
/// （磁盘值尚未回填）。安全参数由 Rust clamp 兜底，UI 可能短暂显示 defaults。
///
/// 退出 flush：onCloseRequested 触发 pending saveTimer 立即落盘，避免防抖窗口内变更丢失。
///
/// schema 变更：优先 onLoad 同步迁移（幂等，磁盘旧形态多次迁移无副作用）；
/// 无法迁移的破坏性变更直接删磁盘 config.json 按 defaults 重建。
export function defineConfig<T extends object>(
  storePath: string,
  defaults: T,
  onLoad?: (config: T) => void,
): T {
  const config = reactive(structuredClone(defaults)) as T

  // 仅 main 窗口持久化：pin/screenshot/window-switcher 等子窗口无 store 权限，
  // 也无需持久化（配置统一由 main 读写）；子窗口走纯内存 reactive，避免
  // store.load 权限错误 + onCloseRequested→destroy 权限错误
  if (isTauri && getCurrentWindow().label !== 'main') {
    readyMap.set(storePath, Promise.resolve())
    return config
  }

  const defaultKeys = Object.keys(defaults)
  let isLoading = true

  let resolveReady!: () => void
  const readyPromise = new Promise<void>((r) => {
    resolveReady = r
  })
  readyMap.set(storePath, readyPromise)

  // 异步从磁盘加载已保存的值
  // 竞态保护：backfill 的 store.get 异步，返回前用户可能已改某 key。
  // 写入前 deepEqual 检查「当前值是否仍为 default」——若已非 default 说明用户已改，跳过覆盖。
  // **先全部读齐、再同一同步批写入**：逐 key await 的写入间隙（await 边界出让 microtask，
  // Vue watcher flush 插队）会让消费方 watch 在「前序 key 已回填、后序 key 仍是默认」的
  // 中间态触发——如 proxy 的激活订阅归一化在 subscriptions 已落、activeSubscriptionId
  // 仍是 '' 时改写为首项，改写值使后序 key 的 deepEqual 守卫失配，磁盘值被静默丢弃
  // （重启后丢失上次激活的订阅）。同一同步批写入保证 watcher flush 看到的是完整回填态。
  getStore(storePath)
    .then(async (store) => {
      const savedEntries = await Promise.all(
        defaultKeys.map(async (key) => {
          const saved = await store.get<unknown>(key)
          if (saved === null || saved === undefined) return null
          // 类型守卫：磁盘值类型不匹配则丢弃（防止手动编辑注入错误类型）
          if (!defaultValidate(key, saved, (defaults as Record<string, unknown>)[key])) return null
          return [key, saved] as const
        }),
      )
      for (const entry of savedEntries) {
        if (!entry) continue
        const [key, saved] = entry
        const cur = (config as Record<string, unknown>)[key]
        const def = (defaults as Record<string, unknown>)[key]
        if (deepEqual(cur, def)) {
          // biome-ignore lint: dynamic key assignment
          ;(config as Record<string, unknown>)[key] = saved
        }
      }
      // 同步迁移在 resolveReady 前：等待者（setup await / 模块级 then）读到的必然是新形态
      onLoad?.(config)
      isLoading = false
      resolveReady()
    })
    .catch((e) => {
      isLoading = false
      resolveReady()
      console.error(`[config:${storePath}] load failed:`, e)
    })

  // 变更自动持久化（deep watch + 防抖 + 持续变更防饿死 + isLoading 抑制启动期冗余写）
  let saveTimer: ReturnType<typeof setTimeout> | null = null
  // 首个未落盘变更的时刻：flushSave 后由下一次变更重新起算
  let dirtySince = 0
  async function flushSave() {
    if (saveTimer) {
      clearTimeout(saveTimer)
      saveTimer = null
    }
    try {
      const store = await getStore(storePath)
      for (const key of defaultKeys) {
        await store.set(key, (config as Record<string, unknown>)[key])
      }
      await store.save()
    } catch (e) {
      console.error(`[config:${storePath}] save failed:`, e)
    }
  }
  watch(
    config,
    () => {
      if (isLoading) return
      const now = Date.now()
      if (saveTimer) {
        // 防饿死：pending 中的变更持续不断、距首个未落盘变更已超上限 → 立即 flush
        if (now - dirtySince >= SAVE_MAX_WAIT_MS) {
          void flushSave()
          return
        }
        clearTimeout(saveTimer)
      } else {
        dirtySince = now
      }
      saveTimer = setTimeout(flushSave, SAVE_DEBOUNCE_MS)
    },
    { deep: true },
  )

  // 退出 flush：防抖窗口内变更不丢失（仅 Tauri 环境）
  if (isTauri) {
    getCurrentWindow().onCloseRequested(async () => {
      if (saveTimer) await flushSave()
    })
  }

  // 不订阅 plugin-store 的 onChange 做回灌。
  // plugin-store 的 set/delete 会向「所有窗口含本进程」emit store://change，无法区分来源——
  // 本进程 flushSave 的 set 会被当作外部变更回灌：emit 到达前 config 已被后续 mutate 时，
  // 旧快照经 deepEqual 判不等后覆盖新值（实测复现：config.items=['a','b','c'] 被旧快照 ['a','b'] 覆盖）。
  // 本应用所有 config 仅在 main 窗口持有（子窗口上方已 return 纯内存 reactive），无跨窗口同步需求。

  return config
}
