import { open } from '@tauri-apps/plugin-shell'
import { isTauri } from '@/utils/tauri'

/**
 * 全局链接路由：webview 内不导航——http(s) 链接统一经系统浏览器打开。
 *
 * renderMarkdown 给全部 markdown 链接加 target=_blank，wry 对新窗口请求默认拒绝，
 * 不拦即哑点击；相对 href 更会尝试窗口内导航。文档级监听一处生效：弹窗 / 动作
 * 面板 / agent / notes 预览共用，消费端不再自拦。mailto 等非 http(s) 与浏览器
 * 预览（非 Tauri）保留默认行为。main.ts 安装（与右键菜单禁用同一全局层）。
 */
export function installGlobalLinkRouter(): void {
  document.addEventListener('click', (e) => {
    const anchor = (e.target as HTMLElement | null)?.closest?.('a') as HTMLAnchorElement | null
    if (!anchor) return
    const href = anchor.getAttribute('href') || ''
    if (!/^https?:\/\//i.test(href)) return
    if (!isTauri) return
    e.preventDefault()
    open(href).catch((err) => console.warn('Failed to open URL:', err))
  })
}
