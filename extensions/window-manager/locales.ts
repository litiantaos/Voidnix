import { registerMessages } from '@/runtime/i18n'

registerMessages({
  'windowManager.group.layout': { 'zh-CN': '窗口布局', en: 'Window Layout' },
  'windowManager.group.switch': { 'zh-CN': '窗口切换', en: 'Window Switcher' },
  'windowManager.layoutEnabled': { 'zh-CN': '布局面板', en: 'Layout Panel' },
  'windowManager.layoutEnabledHint': {
    'zh-CN': '鼠标移到屏幕顶部中央时显示，移出面板后自动收起',
    en: 'Show when the mouse reaches the top center of the screen, hide when it leaves the panel',
  },
  'windowManager.switcherEnabled': { 'zh-CN': '切换面板', en: 'Switcher Panel' },
  'windowManager.switcherEnabledHint': {
    'zh-CN': '按快捷键在屏幕中心唤出窗口切换面板',
    en: 'Summon the window switcher at screen center via shortcut',
  },
  'windowManager.customSize': { 'zh-CN': '自定义尺寸', en: 'Custom Size' },
  'windowManager.closeWindow': { 'zh-CN': '关闭窗口', en: 'Close Window' },
  'windowManager.switcherNoThumbnails': {
    'zh-CN': '开启屏幕录制权限后显示窗口缩略图',
    en: 'Enable Screen Recording to show window thumbnails',
  },
})
