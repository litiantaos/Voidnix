import { t } from '@/runtime/i18n'

export function getParentPath(path: unknown): string {
  if (typeof path !== 'string' || !path) return ''
  const lastSlashIndex = path.lastIndexOf('/')
  if (lastSlashIndex === -1) return path
  if (lastSlashIndex === 0) return '/' // 根目录
  return path.substring(0, lastSlashIndex)
}

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'] as const
const BYTE_UNITS_COMPACT = ['B', 'K', 'M', 'G', 'T', 'P'] as const

export interface FormatBytesOptions {
  /** 小数位，默认 1；compact 下 G 及以上固定 2 位（对齐原 proxy 口径） */
  decimals?: number
  /** 非正数 / null / undefined 时返回值；默认标准 `'0 B'`、compact `'0B'` */
  empty?: string
  /** 紧凑单位无空格（B/K/M/G），proxy 流量用；默认 false → `1.2 KB` */
  compact?: boolean
}

/**
 * 字节数格式化（列表副标题 / 详情元数据 / 仪表盘 / 代理流量共用）。
 * 标准：`512 B` · `1.5 KB` · `2 GB`；compact：`512B` · `1.5K` · `2.00G`。
 */
export function formatBytes(bytes: number | null | undefined, opts?: FormatBytesOptions): string {
  const compact = opts?.compact ?? false
  const empty = opts?.empty ?? (compact ? '0B' : '0 B')
  if (bytes == null || !Number.isFinite(bytes) || bytes <= 0) return empty

  const units = compact ? BYTE_UNITS_COMPACT : BYTE_UNITS
  const k = 1024
  const i = Math.min(Math.floor(Math.log(bytes) / Math.log(k)), units.length - 1)

  if (i === 0) {
    const n = Math.round(bytes)
    return compact ? `${n}${units[0]}` : `${n} ${units[0]}`
  }

  const decimals = compact && i >= 3 ? 2 : (opts?.decimals ?? 1)
  const raw = bytes / Math.pow(k, i)
  // 标准模式 strip 尾零（1.0 → 1）；compact 保留 toFixed 宽度与原 proxy 一致
  const num = compact ? raw.toFixed(decimals) : String(parseFloat(raw.toFixed(decimals)))
  return compact ? `${num}${units[i]}` : `${num} ${units[i]}`
}

/**
 * 「已完成/总量」大小（下载进度用）：两侧共用总大小的单位，如 `1.2/2.4 MB`，
 * 避免 `1.2 MB / 2.4 MB` 的重复单位。总量未知（≤0 / 非有限值）时退化为 `formatBytes(done)`。
 */
export function formatBytesPair(done: number, total: number): string {
  if (!Number.isFinite(total) || total <= 0) return formatBytes(done)
  const k = 1024
  const i = Math.min(Math.floor(Math.log(total) / Math.log(k)), BYTE_UNITS.length - 1)
  const unit = BYTE_UNITS[i]
  const scale = k ** i
  const clamp = Math.min(Math.max(done, 0), total)
  const value = (n: number) =>
    i === 0 ? String(Math.round(n)) : String(parseFloat((n / scale).toFixed(1)))
  return `${value(clamp)}/${value(total)} ${unit}`
}

/**
 * 速率格式化（字节/秒）。标准空值 `0 KB/s`；compact 空值 `0B/s`。
 * 调用方无需再拼 `/s`。
 */
export function formatRate(
  bytesPerSec: number | null | undefined,
  opts?: FormatBytesOptions,
): string {
  const compact = opts?.compact ?? false
  if (bytesPerSec == null || !Number.isFinite(bytesPerSec) || bytesPerSec < 1) {
    return compact ? '0B/s' : '0 KB/s'
  }
  return `${formatBytes(bytesPerSec, opts)}/s`
}

/**
 * 家目录缩写（列表副标题 / 输出目录 / 保存位置共用）：`/Users/<name>` → `~`。
 * 空值 / 非字符串返回空串，调用方自行给默认文案。
 */
export function formatDisplayPath(path: unknown): string {
  if (typeof path !== 'string' || !path) return ''
  return path.replace(/^\/Users\/[^/]+/, '~')
}

export function formatPathParts(path: unknown): { head: string; tail: string } {
  if (typeof path !== 'string' || !path) return { head: '', tail: '' }

  const displayPath = formatDisplayPath(path)

  const lastSlashIndex = displayPath.lastIndexOf('/')

  if (lastSlashIndex === -1 || lastSlashIndex === 0) {
    return { head: displayPath, tail: '' }
  }

  return {
    head: displayPath.substring(0, lastSlashIndex + 1),
    tail: displayPath.substring(lastSlashIndex + 1),
  }
}

/** 统一错误文案：Error.message / 字符串透传 / 其余 fallback（Tauri invoke reject 常为 string）。 */
export function toErrorMessage(e: unknown, fallback?: string): string {
  const fb = fallback ?? t('common.unknownError')
  if (typeof e === 'string') {
    const s = e.trim()
    return s || fb
  }
  if (e instanceof Error) return e.message || fb
  return fb
}

const SHORTCUT_KEY_SYMBOLS: Record<string, string> = {
  CommandOrControl: '⌘',
  Command: '⌘',
  Cmd: '⌘',
  Control: '⌃',
  Ctrl: '⌃',
  Alt: '⌥',
  Option: '⌥',
  Shift: '⇧',
  Space: 'Space',
  Tab: '⇥',
}

/** 快捷键串（`Alt+Space`）→ 显示键列表（`['⌥', 'Space']`）。ShortcutInput 与首启引导卡共用。 */
export function formatShortcutKeys(shortcut: string): string[] {
  if (!shortcut) return []
  return shortcut.split('+').map((k) => {
    const symbol = SHORTCUT_KEY_SYMBOLS[k]
    if (symbol) return symbol
    // 小键盘键位与主键区物理区分（Alt+1 不等于 Alt+Numpad1）
    if (k.startsWith('Numpad')) return `Num${k.slice(6)}`
    return k.toUpperCase()
  })
}

export function providerLabelFromUrl(url: string, fallback: string): string {
  if (!url) return fallback
  try {
    const parts = new URL(url).hostname.split('.')
    if (parts.length >= 2) return parts[parts.length - 2].toUpperCase()
    return parts[0].toUpperCase()
  } catch {
    return fallback
  }
}

/**
 * 多值元信息（列表副标题 / 行内 meta）的规范分隔符。
 * 视觉与 `BaseMeta` 组件里 CSS 生成的圆点完全一致（同一字形 + 两侧空格宽度），
 * 业务侧禁止再手写点号或自行用 margin 拼间距。
 */
export const META_SEP = ' · '

/**
 * 拼接多值元信息字符串：自动过滤空段，避免前导点 / 连续点。
 *
 * - 纯字符串副标题：`joinMeta([formatBytes(n), t('x.entries')])`
 * - 需分段着色 / 图标 / 点击等富内容时改用 `BaseMeta`，值作为直系子元素传入，
 *   分隔点由组件样式生成（同样等价于本函数的 `META_SEP`）。
 */
export function joinMeta(parts: readonly (string | null | undefined | false)[]): string {
  return parts
    .filter((p): p is string => typeof p === 'string' && p.trim().length > 0)
    .map((p) => p.trim())
    .join(META_SEP)
}
