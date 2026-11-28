import { watch } from 'vue'
import { listen } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { defineExtension } from '@/runtime/extension-registry'
import { showToast } from '@/composables/useToast'
import { CMD } from '@/commands'
import { t } from '@/runtime/i18n'
import { toErrorMessage } from '@/utils/format'
import { isTauri } from '@/utils/tauri'
import { whenConfigReady } from '@/runtime/storage'
import './locales'
import { config } from './config'
import { activateSubscription } from './subscriptions'
import ProxyView from './View.vue'
import ProxyActions from './Actions.vue'
import ProxySettings from './Settings.vue'
import SubscriptionsView from './views/SubscriptionsView.vue'
import ConnectionsView from './views/ConnectionsView.vue'
import RulesView from './views/RulesView.vue'
import LogsView from './views/LogsView.vue'

// 代理状态事件（健康监测异常 / 菜单栏连接开关失败等）：toast 通道放模块级常驻
// 监听——原先在 useProxyPanel（KeepAlive 面板生命周期），面板从未打开过时菜单栏
// 操作失败完全静默。视图内 coreError 红字仍由 useProxyPanel 的监听承载。
listen<{ kind: string; msg: string }>('proxy-status', (e) => {
  if (e.payload.msg) {
    showToast(e.payload.msg, {
      duration: 4000,
      kind: e.payload.kind === 'error' ? 'error' : 'success',
    })
  }
}).catch(() => {})

// 菜单栏「切换订阅」：Rust 只发事件不写 config——config 单一真相源在前端（reactive
// deep-watch 全量落盘，Rust 侧直写 config.json 会被前端下次落盘静默覆盖，且前端
// watch 不触发、节点列表无从失效）。与订阅二级界面共用 activateSubscription（空订阅/
// 不存在 id 的守卫一致）：写 config（useProxyPanel 的 watch 据此失效）→ invoke 热重载。
listen<{ id: string }>('proxy-menubar-set-active-sub', (e) => {
  const id = e.payload?.id
  if (!id) return
  activateSubscription(id).catch((err: unknown) => {
    showToast(toErrorMessage(err, t('proxy.switchSubscriptionFailed')), {
      duration: 4000,
      kind: 'error',
    })
  })
}).catch(() => {})

// 菜单栏订阅快照同步：config.json 落盘有 300ms 防抖，Rust 直接读盘会在切换后展示旧
// 激活订阅；菜单只做展示，数据统一由前端 config 推送（proxy_sync_menu_state 存
// ProxyState.menu_state，菜单构建读内存）。等回填完成后再首同步，避免把默认占位项推给
// Rust；签名只含菜单展示字段，元数据更新（updatedAt/lastError）不触发多余菜单重建。
if (isTauri) {
  void whenConfigReady('extensions/proxy/config').then(() => {
    const signature = () =>
      JSON.stringify([
        config.subscriptions.map((s) => [s.id, s.name, s.proxyCount]),
        config.activeSubscriptionId,
      ])
    const syncMenuState = () => {
      invoke(CMD.proxySyncMenuState, {
        subscriptions: config.subscriptions.map((s) => ({
          id: s.id,
          name: s.name,
          proxyCount: s.proxyCount,
        })),
        activeSubId: config.activeSubscriptionId,
      }).catch(() => {})
    }
    watch(signature, syncMenuState, { immediate: true })
  })
}

export default defineExtension({
  meta: {
    id: 'proxy',
    name: { 'zh-CN': '代理', en: 'Proxy' },
    description: { 'zh-CN': '一键连接，全局代理', en: 'One click to connect, system-wide proxy' },
    icon: 'i-ri-signal-tower-line',
    keywords: ['proxy', '代理', 'mihomo', 'vpn', '节点', '订阅'],
    order: 40,
  },

  mainView: ProxyView,
  searchBarAccessory: ProxyActions,
  /// config（完全卸载）内容少走 auto 自适应；订阅/诊断视图沿用固定 840
  subviews: {
    subscriptions: {
      view: SubscriptionsView,
      title: { 'zh-CN': '订阅', en: 'Subscriptions' },
    },
    config: {
      view: ProxySettings,
      title: { 'zh-CN': '设置', en: 'Settings' },
      height: 'auto',
    },
    connections: {
      view: ConnectionsView,
      title: { 'zh-CN': '连接', en: 'Connections' },
    },
    rules: {
      view: RulesView,
      title: { 'zh-CN': '规则', en: 'Rules' },
    },
    logs: {
      view: LogsView,
      title: { 'zh-CN': '日志', en: 'Logs' },
    },
  },
  windowHeight: 840,
})
