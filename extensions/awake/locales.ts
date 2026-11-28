import { registerMessages } from '@/runtime/i18n'

registerMessages({
  'awake.enable': { 'zh-CN': '开启唤醒', en: 'Enable Keep Awake' },
  'awake.group.general': { 'zh-CN': '通用', en: 'General' },
  'awake.group.screen': { 'zh-CN': '屏幕', en: 'Screen' },
  'awake.menubarToggle': { 'zh-CN': '在菜单栏中显示', en: 'Show in menu bar' },
  'awake.screenOpen': { 'zh-CN': '开盖时屏幕', en: 'Screen When Lid Open' },
  'awake.screenOpen.auto': { 'zh-CN': '跟随系统', en: 'Follow System' },
  'awake.screenOpen.zero': {
    'zh-CN': '零亮度（隐私/远控）',
    en: 'Zero Brightness (Privacy/Remote)',
  },
  'awake.screenClosed': { 'zh-CN': '合盖时屏幕', en: 'Screen When Lid Closed' },
  'awake.screenClosed.sleep': { 'zh-CN': '睡眠', en: 'Sleep' },
  'awake.screenClosed.dim': { 'zh-CN': '零亮度（远控）', en: 'Zero Brightness (Remote)' },
  'awake.privacyNeedsAwake': {
    'zh-CN': '请先开启「保持系统唤醒」；开盖零亮度依赖它保持远控',
    en: 'Enable “Keep Awake” first; the lid-open zero-brightness mode depends on it for remote capture',
  },
})
