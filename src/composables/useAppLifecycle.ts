import { onMounted, onUnmounted, watch, type WatchStopHandle } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { CMD } from '@/commands'
import { listen } from '@tauri-apps/api/event'
import { useSettingsStore } from '@/stores/settings'
import { useAppStore } from '@/stores/app'
import { useUpdateStore } from '@/stores/update'
import { useSystemStore } from '@/stores/system'
import { UPDATE } from '@/runtime/constants'
import { whenConfigReady } from '@/runtime/storage'
import { t, resolveLocalized } from '@/runtime/i18n'
import { formatShortcutKeys } from '@/utils/format'
import { isTauri, hideWindow, showWindow } from '@/utils/tauri'
import { ensureRenderPulse } from '@/utils/render-pulse'
import { resumeInfiniteAnimations, isModalDialogOpen } from '@/utils/dom'
import { getAllExtensions, getExtension } from '@/runtime/extension-registry'
import type { ShortcutBinding } from '@/runtime/types'

type Win = ReturnType<typeof import('@tauri-apps/api/window').getCurrentWindow> | null

/// 主窗口生命周期：全局快捷键注册/注销、窗口显隐、失焦防抖隐藏、扩展/子视图事件监听。
export function useAppLifecycle(win: Win) {
  const settings = useSettingsStore()
  const appStore = useAppStore()
  const updateStore = useUpdateStore()
  const systemStore = useSystemStore()

  function effectiveShortcut(id: string, fallback?: string): string {
    return settings.getShortcutOverride(id) || fallback || ''
  }

  let lastShortcutTime = 0
  function markSkip() {
    lastShortcutTime = Date.now()
  }

  // 渲染脉搏兜底巡检：可见窗口的渲染时钟必须活着（冻结 = 唤出空白且 hide/show
  // 不自愈，见 utils/render-pulse.ts）。获焦触发的 ensureRenderPulse 覆盖常规唤起，
  // 但 onFocusChanged 序列偶发丢失（瞬时 blur 打掉/补发迟至数秒），低频轮询兜底
  // 全覆盖唤起路径（快捷键 / 菜单栏 / 单实例 / 自动 show）。5s 一次可见性 IPC +
  // 可见时一次立即通过的 rAF 探测，开销与 system-status 采样同级。
  let renderPulseTimer: ReturnType<typeof setInterval> | null = null

  async function toggleWindow() {
    if (!win) return
    const visible = await win.isVisible()
    if (visible) {
      hideWindow()
    } else {
      await win.show()
      await win.setFocus()
    }
  }

  function onLocalShortcut(e: KeyboardEvent) {
    if (appStore.shortcutRecording) return
    if ((e.metaKey || e.ctrlKey) && e.shiftKey && e.code === 'Space') {
      e.preventDefault()
      markSkip()
      toggleWindow()
    }
  }

  // 统一管理事件订阅的清理函数，避免新增监听时漏接 unlisten（曾导致 open-extension-subview 泄漏）
  const unlistenList: Array<() => void> = []
  const track = (fn: () => void): void => {
    unlistenList.push(fn)
  }
  // M-fe1：watch stop handle + update 检查 timer 一并纳入清理，避免 HMR/测试场景累积
  const watchStops: WatchStopHandle[] = []
  let updateTimer: ReturnType<typeof setTimeout> | null = null
  let lastCheckAt = 0
  let allGlobalShortcuts: ShortcutBinding[] = []

  async function setupGlobalShortcut(id: string, shortcut: string) {
    if (!isTauri) return
    try {
      await invoke(CMD.registerGlobalShortcut, { id, shortcut })
      appStore.clearShortcutError(id)
    } catch (e) {
      const msg = String(e)
      appStore.setShortcutError(id, msg)
    }
  }

  /// 启动注册失败（快捷键被 Raycast 等占用）改键引导：列出失败项，一键直达设置。
  /// 任何失败均 show 窗口承载引导——扩展快捷键冲突同样静默失效（用户无感知），
  /// 且隐藏窗口中的弹窗会被「切扩展按取消收束」路径（如扩展快捷键唤起）静默吞掉。
  async function guideShortcutConflicts() {
    const entries = Object.entries(appStore.shortcutErrors)
    if (entries.length === 0) return
    void showWindow()
    const lines = entries.map(([id]) => {
      if (id === 'main') {
        return `- ${formatShortcutKeys(settings.globalShortcut).join(' ')} — ${t('settings.shortcut')}`
      }
      const owner = getAllExtensions().find((e) => e.globalShortcuts?.some((s) => s.id === id))
      const binding = owner?.globalShortcuts?.find((s) => s.id === id)
      const keys = formatShortcutKeys(effectiveShortcut(id, binding?.default)).join(' ')
      const name = owner ? resolveLocalized(owner.meta.name) : id
      return `- ${keys || id} — ${name}`
    })
    const ok = await appStore.showConfirm({
      title: t('shortcut.conflictTitle'),
      message: `${t('shortcut.conflictBody')}\n\n${lines.join('\n')}`,
      markdown: true,
      size: 'md',
      okLabel: t('shortcut.conflictOpenSettings'),
      cancelLabel: t('shortcut.conflictLater'),
    })
    if (ok) appStore.setActiveExtension('settings')
  }

  // 唤起节流：窗口获焦触发，冷却期内秒退。lastCheckAt 先记后查防并发重入。
  // 仅静默检查（发现更新后显示搜索栏角标，点击经 startCheck 弹 UpdateDialog 承载下载安装）；
  // 已知有更新则不再重复检查。check() 内部已 catch，外层仅兜底。失败也计入冷却。
  async function maybeCheckUpdate() {
    if (updateStore.info) return
    if (Date.now() - lastCheckAt < UPDATE.checkIntervalMs) return
    lastCheckAt = Date.now()
    try {
      await updateStore.check()
    } catch (e) {
      console.error('Update check failed:', e)
    }
  }

  // 授权会话钉住（blur/frontmost/click-outside 让位）：会话期为 permGrantKind，
  // 授权后为 linger（防系统重启确认弹窗的失焦路径藏窗）。linger 滑动续期——弹窗
  // 链路（出现/点击/关闭）每次触发被让位的事件都续 15s，静默 15s 解除；不随 focus
  // 事件解除（弹窗期点击主窗/自动聚焦都会产生 focus，误解除会让藏窗路径复活）
  let permLinger = false
  let permLingerKind: string | null = null
  let permLingerTimer: ReturnType<typeof setTimeout> | null = null

  function armPermLinger(kind: string) {
    permLinger = true
    permLingerKind = kind
    if (permLingerTimer) clearTimeout(permLingerTimer)
    permLingerTimer = setTimeout(() => {
      permLingerTimer = null
      permLinger = false
      if (permLingerKind && systemStore.permGrantKind === permLingerKind) {
        systemStore.permGrantKind = null
      }
      permLingerKind = null
    }, 15000)
  }

  /// linger 期间每次让位续期（被保护事件持续发生则不解除）
  function bumpPermLinger() {
    if (permLinger && permLingerKind) armPermLinger(permLingerKind)
  }

  onMounted(async () => {
    // settings store 走 defineConfig，启动时自动异步加载（无需显式 loadSettings）

    if (isTauri) {
      // 等配置回填完成再注册快捷键：注册一次即为最终值（避免「默认值注册 → 回填再注册」抖动），
      // 注册失败检测（guideShortcutConflicts）也因此读到确定结果
      await whenConfigReady('config/settings')

      // 菜单栏图标显隐：回填后应用当前值（Rust 生效值到位前不建托盘，惰性创建由此触发）
      // + watch 设置页实时切换
      watchStops.push(
        watch(
          () => settings.menubarIconVisible,
          (v) => {
            void invoke(CMD.setMenubarVisible, { visible: v }).catch(() => {})
          },
          { immediate: true },
        ),
      )

      updateTimer = setTimeout(() => {
        void maybeCheckUpdate()
      }, 3000)

      // 首启引导：未完成 onboarding 时自动唤出主窗口展示引导卡（新用户不知晓呼出快捷键）。
      // 自测门控读 appStore.selfTestMode：is_self_test_mode 是一次性命令，首次 invoke 已被
      // main.ts 消费（再 invoke 恒 false）；置位经单次 IPC，先于多轮 IPC 的配置回填落定
      if (!appStore.selfTestMode && !settings.onboarded) void showWindow()

      await setupGlobalShortcut('main', settings.globalShortcut)

      allGlobalShortcuts = getAllExtensions()
        .flatMap((e) => e.globalShortcuts || [])
        .filter((s) => s.id !== 'main')

      for (const sc of allGlobalShortcuts) {
        await setupGlobalShortcut(sc.id, effectiveShortcut(sc.id, sc.default))
      }

      // 关键快捷键注册失败 → 改键引导（自测模式下窗口由测试脚本驱动，跳过）
      if (!appStore.selfTestMode) void guideShortcutConflicts()

      watchStops.push(
        watch(
          () => settings.globalShortcut,
          async (newVal) => {
            await setupGlobalShortcut('main', newVal)
          },
        ),
      )

      watchStops.push(
        watch(
          () => settings.shortcutOverrides,
          async () => {
            for (const sc of allGlobalShortcuts) {
              await setupGlobalShortcut(sc.id, effectiveShortcut(sc.id, sc.default))
            }
          },
          { deep: true },
        ),
      )

      const unlistenShortcut = await listen<{ id: string; wasVisible: boolean }>(
        'shortcut-pressed',
        async (event) => {
          if (appStore.shortcutRecording) return
          markSkip()
          const shortcutId = event.payload.id
          const wasVisible = event.payload.wasVisible

          if (shortcutId === 'main') {
            if (wasVisible) {
              hideWindow()
              return
            }
            // 无目标唤起 = 搜索：扩展屏回主界面（已输入的 query 保留，唤起的全选让
            // 直接输入覆盖）。重置必须在 show 之前——窗口第一帧即主界面。
            // 模态弹窗（如 agent 审批）期间不重置：setActiveExtension 会 resolveConfirm(false)
            // 把审批误拒；整窗视图（首启引导）同理让位。
            const resetHome =
              !isModalDialogOpen() && !appStore.fullscreenView && !!appStore.activeExtId
            if (resetHome) window.dispatchEvent(new CustomEvent('window-home'))
            // 视图切换时等双帧 paint 再 show（避免合成上一帧旧视图）；未切换则直接 show
            void showWindow({ waitForPaint: resetHome })
            // 主快捷键从隐藏唤起：通知搜索层检查剪贴板填充
            window.dispatchEvent(new CustomEvent('window-invoked'))
            return
          }
          // 扩展快捷键动态分发
          for (const ext of getAllExtensions()) {
            if (ext.globalShortcuts) {
              const sc = ext.globalShortcuts.find((s) => s.id === shortcutId)
              if (sc) {
                sc.onExecute(wasVisible)
                return
              }
            }
          }
        },
      )
      track(unlistenShortcut)

      const unlistenOpenExtension = await listen<{ id: string; wasVisible: boolean }>(
        'open-extension',
        (event) => {
          markSkip()
          const { id: extId, wasVisible } = event.payload
          if (extId) {
            appStore.setActiveExtension(extId)
            appStore.setSearchQuery('')
            // 窗口隐藏时（菜单栏点击）：先切视图再 show，避免渲染旧视图闪现
            if (!wasVisible) void showWindow()
          }
        },
      )
      track(unlistenOpenExtension)

      const unlistenClickOutside = await listen('click-outside', () => {
        // 授权会话钉住（含授权后 linger）：设置界面授权期间点击外部不隐藏
        if (systemStore.permGrantKind || permLinger) {
          bumpPermLinger()
          return
        }
        hideWindow(true)
      })
      track(unlistenClickOutside)

      // 菜单栏「检查更新」：唤起主窗口承载 UpdateDialog（立即弹窗、弹窗内检查）
      const unlistenCheckUpdate = await listen('check-update', () => {
        markSkip()
        void showWindow()
        updateStore.startCheck()
      })
      track(unlistenCheckUpdate)

      // 系统弹窗关闭后用户切到其他 app（frontmost ≠ 原前台 app）→ dismiss。
      // 授权会话钉住（含授权后 linger）：用户在系统设置授权/处理重启确认期间不隐藏
      const unlistenFrontmostChanged = await listen('frontmost-changed', () => {
        if (systemStore.permGrantKind || permLinger) {
          bumpPermLinger()
          return
        }
        hideWindow(true)
      })
      track(unlistenFrontmostChanged)

      // 权威「已隐藏」广播：Rust hide_main 覆盖不经前端 hideWindow 的直调隐藏路径
      // （video 剪辑交接 / 剪贴板粘贴 / 截图 / clean-mode / finder-ext），隐藏后转发为
      // DOM 事件供瞬态浮层收口。window-hiding 仍是前端隐藏前的同步编排（compositing
      // 释放 / 搜索作废 / 剪贴板归位），直调路径各有补偿语义，两者不合并。
      const unlistenWindowHidden = await listen('window-hidden', () => {
        window.dispatchEvent(new CustomEvent('window-hidden'))
      })
      track(unlistenWindowHidden)

      // Rust 直发的授权会话（finder-ext 设备控制引导无前端入口置钉）：经事件统一
      // 置 permGrantKind 并显示拖拽指引浮窗，与 startPermGrant 共享钉住/linger
      // 链路；仅空位时置钉，不覆盖更新的前端会话
      const unlistenPermSession = await listen<string>('perm-session', (e) => {
        if (systemStore.permGrantKind === null) systemStore.permGrantKind = e.payload
        invoke(CMD.showPermDragHint, { text: t('common.permDragHint') }).catch(() => {})
      })
      track(unlistenPermSession)

      // 授权会话结束（授权完成 / 10min 超时，Rust open_privacy_settings 会话发出）：
      // 收起拖拽指引浮窗 + 完成即刷新权限状态（引导面板/设置页状态即时翻转，不等
      // 获焦刷新）。授权后钉住不立即解除——完全访问/录屏授权会弹系统重启确认，
      // 弹窗失焦与其关闭后的 frontmost-changed 藏窗路径须继续让位（滑动续期，见
      // armPermLinger）
      const unlistenPermFlow = await listen<{ kind: string; granted: boolean }>(
        'perm-flow',
        (e) => {
          const { kind, granted } = e.payload
          invoke(CMD.hidePermDragHint).catch(() => {})
          if (!granted) {
            if (systemStore.permGrantKind === kind) systemStore.permGrantKind = null
            return
          }
          void systemStore.refresh()
          armPermLinger(kind)
        },
      )
      track(unlistenPermFlow)

      // 通用扩展子视图事件：任何扩展都可以通过 Rust `open_extension_subview` 触发
      const unlistenSubview = await listen<{
        extId: string
        subviewId: string
        payload: unknown
        wasVisible: boolean
      }>('open-extension-subview', (e) => {
        markSkip()
        const { extId, subviewId, payload, wasVisible } = e.payload
        appStore.setActiveExtension(extId)
        appStore.setSearchQuery('')
        appStore.openSubview(subviewId, true)
        const ext = getExtension(extId)
        if (ext?.onOpenSubview) {
          ext.onOpenSubview(subviewId, payload)
        }
        // 窗口隐藏时：先切视图再 show，避免渲染旧视图闪现
        if (!wasVisible) void showWindow()
      })
      track(unlistenSubview)

      const unlistenFocus = await win!.onFocusChanged(
        ({ payload: focused }: { payload: boolean }) => {
          if (focused) {
            window.dispatchEvent(new CustomEvent('window-focused'))
            // 渲染脉搏检测：唤起获焦即探测 rAF 活性（冻结 = 开机自启竞态下唤出空白，
            // 两级自愈见 utils/render-pulse.ts；正常路径仅一次 ~16ms 的 rAF 探测）
            void ensureRenderPulse()
            // 窗口隐藏期间 WKWebView 冻结 CSS 动画且恢复可见后不推进：唤起获焦重启无限循环动画
            resumeInfiniteAnimations()
            // 主动接完 responder 链（wry: makeFirstResponder(webview)，不 activate_app）：
            // 无激活唤起下窗口 key 聚焦后 WKWebView 页面焦点状态要迟些才自然翻转，
            // 显式落位使其当帧翻转——输入框聚焦/唤起全选（selectAllWhenPageFocused 双通道
            // 探测）随即就位，消除「窗口已显示、选中/输入稍后才到」的滞后
            void getCurrentWebview()
              .setFocus()
              .catch(() => {})
            // 系统对话框（文件选择器 / 授权弹窗）返回时解除抑制
            appStore.suppressBlur = false
            // 刷新系统状态（权限/自启）：覆盖用户从系统设置改完权限返回的场景。
            // 权限变更唯一入口是系统设置，返回必经窗口获焦；Rust 侧 preflight 纳秒级，单次开销可忽略。
            systemStore.refresh()
            // 唤起节流：冷却期内秒退，无网络开销
            void maybeCheckUpdate()
          } else if (
            Date.now() - lastShortcutTime > 200 &&
            Date.now() - appStore.lastDialogCloseTime > 300 &&
            !appStore.isDialogOpen &&
            !appStore.suppressBlur
          ) {
            // 授权会话钉住（含授权后 linger）：设置/重启弹窗链路的失焦不隐藏，且续期
            if (systemStore.permGrantKind || permLinger) {
              bumpPermLinger()
            } else {
              invoke<boolean>(CMD.isAppActive)
                .then((active) => {
                  if (active) return
                  hideWindow(true)
                })
                .catch(() => {
                  hideWindow(true)
                })
            }
          }
        },
      )
      track(unlistenFocus)

      // 渲染脉搏兜底巡检（focus 事件丢失时的慢路径兜底，见声明处注释）
      renderPulseTimer = setInterval(() => {
        void invoke<boolean>(CMD.isMainWindowVisible)
          .then((visible) => {
            if (visible) ensureRenderPulse()
          })
          .catch(() => {})
      }, 5000)
    }

    document.addEventListener('keydown', onLocalShortcut)
  })

  onUnmounted(() => {
    document.removeEventListener('keydown', onLocalShortcut)
    // M-fe1：清理 watch + timer，与 unlisten 一并回收
    watchStops.forEach((stop) => stop())
    watchStops.length = 0
    if (updateTimer) {
      clearTimeout(updateTimer)
      updateTimer = null
    }
    if (permLingerTimer) {
      clearTimeout(permLingerTimer)
      permLingerTimer = null
    }
    if (renderPulseTimer) {
      clearInterval(renderPulseTimer)
      renderPulseTimer = null
    }
    if (isTauri) {
      unlistenList.forEach((fn) => {
        try {
          fn()
        } catch (e) {
          console.error('unlisten failed:', e)
        }
      })
      unlistenList.length = 0

      // 同步触发注销（fire-and-forget）：Tauri app 退出前会等待当前 task tick
      void invoke(CMD.registerGlobalShortcut, {
        id: 'main',
        shortcut: '',
      }).catch(() => {})

      for (const sc of allGlobalShortcuts) {
        void invoke(CMD.registerGlobalShortcut, {
          id: sc.id,
          shortcut: '',
        }).catch(() => {})
      }
    }
  })
}
