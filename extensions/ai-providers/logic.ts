/** 副标题用：首尾保留、中间省略。 */
export function maskKey(key: string): string {
  const k = key.trim()
  if (!k) return ''
  if (k.length <= 10) return `${k.slice(0, 2)}…${k.slice(-2)}`
  return `${k.slice(0, 6)}…${k.slice(-4)}`
}

/** `2.0` → `2`：整数值去 `.0` 尾零（紧凑数字展示共用）。 */
function trimDotZero(s: string): string {
  return s.endsWith('.0') ? s.slice(0, -2) : s
}

/**
 * 窗口剩余时间：紧凑单位小数；无效时间戳用横杠。
 * 5h 窗 → `2.3h` / `2h`；7d 窗 → `5.1d`。
 */
export function formatWindowRemain(
  nextResetTimeMs: number | undefined,
  unit: 'h' | 'd',
  now = Date.now(),
): string {
  if (
    typeof nextResetTimeMs !== 'number' ||
    !Number.isFinite(nextResetTimeMs) ||
    nextResetTimeMs <= 0
  ) {
    return '—'
  }
  const ms = nextResetTimeMs - now
  if (ms <= 0) return unit === 'h' ? '0h' : '0d'
  if (unit === 'h') {
    const h = ms / 3_600_000
    if (h < 0.1) return `${Math.max(1, Math.round(ms / 60_000))}m`
    return h >= 10 ? `${Math.round(h)}h` : `${trimDotZero(h.toFixed(1))}h`
  }
  const d = ms / 86_400_000
  if (d < 0.1) {
    const h = ms / 3_600_000
    return h >= 10 ? `${Math.round(h)}h` : `${trimDotZero(Math.max(0.1, h).toFixed(1))}h`
  }
  return d >= 10 ? `${Math.round(d)}d` : `${trimDotZero(d.toFixed(1))}d`
}

/** 用量数字：1.2K / 45.3M / 240K / 1.2B（整数值去 `.0` 尾零，单位后缀由消费方排布） */
export function formatCompactCount(n: number): string {
  if (!Number.isFinite(n) || n < 0) return '0'
  const fmt = (v: number, suffix: string): string => `${trimDotZero(v.toFixed(1))}${suffix}`
  if (n >= 1_000_000_000) return fmt(n / 1_000_000_000, 'B')
  if (n >= 1_000_000) return fmt(n / 1_000_000, 'M')
  if (n >= 1_000) return fmt(n / 1_000, 'K')
  return String(Math.round(n))
}

/** 配额窗口标签（5h 小时窗 / 7d 周窗）。 */
export type UsageWindowLabel = '5h' | '7d'

/** 仪表语义色：与 BaseProgress tone 同源。 */
export type UsageMeterTone = 'accent' | 'warning' | 'danger'

/** 单个配额窗口的呈现数据（百分比 + 阈值色 + 重置倒计时）。 */
export interface UsageWindow {
  label: UsageWindowLabel
  /** 已用百分比，0-100 取整 */
  percent: number
  tone: UsageMeterTone
  /** 距重置的紧凑剩余时间（直接作卡右下角 caption），如 `2.3h`；无重置时间 `—` */
  remain: string
  /** 重置时间戳（毫秒），无则 0；caption 显隐与 tooltip 用 */
  resetAt: number
}

/** 百分比 → 仪表 tone：<70 accent / 70-89 warning / >=90 danger。 */
export function meterTone(percent: number): UsageMeterTone {
  if (percent >= 90) return 'danger'
  if (percent >= 70) return 'warning'
  return 'accent'
}

/** 百分比收敛到 0-100 整数（后端偶发越界 / 浮点）。 */
function clampPercent(n: number): number {
  if (!Number.isFinite(n)) return 0
  return Math.min(100, Math.max(0, Math.round(n)))
}

/**
 * 智谱配额窗 → 仪表数据。
 * 5h / 7d 是两条独立窗口，任意一条缺失都只渲染另一条（不补 0）。
 */
export function buildZhipuUsageWindows(m: ZhipuMonitor, now = Date.now()): UsageWindow[] {
  const out: UsageWindow[] = []
  const pick = (
    label: UsageWindowLabel,
    slice: { percentage: number; nextResetTime: number } | undefined,
    unit: 'h' | 'd',
  ) => {
    if (!slice) return
    const percent = clampPercent(slice.percentage)
    out.push({
      label,
      percent,
      tone: meterTone(percent),
      remain: formatWindowRemain(slice.nextResetTime, unit, now),
      resetAt: slice.nextResetTime,
    })
  }
  pick('5h', m.fiveHour, 'h')
  pick('7d', m.weekly, 'd')
  return out
}

/** 智谱近 30 天用量（tokens 总数 + 调用次数 + 日曲线）。 */
export interface ZhipuUsage {
  /** 档位（MAX / LITE…）；未知为空 */
  plan: string
  windows: UsageWindow[]
  totalCalls: number
  totalTokens: number
  series: number[]
}

export function buildZhipuUsage(m: ZhipuMonitor, now = Date.now()): ZhipuUsage {
  const plan = m.level && m.level !== 'unknown' ? m.level.toUpperCase() : ''
  const series = Array.isArray(m.tokensSeries)
    ? m.tokensSeries.map((v) => (Number.isFinite(v) ? v : 0))
    : []
  return {
    plan,
    windows: buildZhipuUsageWindows(m, now),
    totalCalls: m.totalCalls,
    totalTokens: m.totalTokens,
    series,
  }
}

/** 余额条目：货币符号与数值分开，便于符号弱化、数字放大。 */
export interface BalanceView {
  currency: string
  symbol: string
  amount: string
  granted: string
  toppedUp: string
}

/** 币种 → 符号；未知币种保留代码作前缀（如 `EUR 12.3`）。 */
export function currencySymbol(currency: string): string {
  if (currency === 'CNY') return '¥'
  if (currency === 'USD') return '$'
  return currency ? `${currency} ` : ''
}

/** DeepSeek 余额 → 展示数据。 */
export interface DeepseekUsage {
  isAvailable: boolean
  balances: BalanceView[]
}

export function buildDeepseekUsage(m: DeepseekBalance): DeepseekUsage {
  return {
    isAvailable: m.isAvailable,
    balances: m.balanceInfos.map((b) => ({
      currency: b.currency,
      symbol: currencySymbol(b.currency),
      amount: b.totalBalance,
      granted: b.grantedBalance,
      toppedUp: b.toppedUpBalance,
    })),
  }
}

export interface ZhipuMonitor {
  kind: 'zhipu'
  level: string
  fiveHour?: { percentage: number; nextResetTime: number }
  weekly?: { percentage: number; nextResetTime: number }
  totalCalls: number
  totalTokens: number
  tokensSeries: number[]
  error?: string | null
}

export interface DeepseekBalanceInfo {
  currency: string
  totalBalance: string
  grantedBalance: string
  toppedUpBalance: string
}

export interface DeepseekBalance {
  kind: 'deepseek'
  isAvailable: boolean
  balanceInfos: DeepseekBalanceInfo[]
  error?: string | null
}

export type KeyMonitor = ZhipuMonitor | DeepseekBalance

/** 用量失败分类：传输 / 解析类原始错误（含长 URL）收敛为短语类别，原文恒进 tooltip。 */
export type UsageErrorKind = 'network' | 'parse' | 'raw'

/** Rust 侧错误前缀 → 类别：`请求失败` / `读取响应失败` 为传输类，`解析响应失败` 为解析类。 */
export function usageErrorKind(error: string): UsageErrorKind {
  if (error.startsWith('请求失败') || error.startsWith('读取响应失败')) return 'network'
  if (error.startsWith('解析响应失败')) return 'parse'
  return 'raw'
}

/** 归一化 invoke 返回（camelCase；兼容 snake_case 兜底）。 */
export function normalizeZhipuMonitor(raw: Record<string, unknown>): ZhipuMonitor {
  const slice = (v: unknown) => {
    if (!v || typeof v !== 'object') return undefined
    const o = v as Record<string, unknown>
    const percentage = Number(o.percentage ?? 0)
    const nextResetTime = Number(o.nextResetTime ?? o.next_reset_time ?? 0)
    return { percentage, nextResetTime }
  }
  const seriesRaw = raw.tokensSeries ?? raw.tokens_series
  let series: number[] = []
  if (Array.isArray(seriesRaw)) {
    series = (seriesRaw as unknown[]).map((x) => {
      const n = typeof x === 'number' ? x : Number(x)
      return Number.isFinite(n) ? n : 0
    })
  } else if (seriesRaw && typeof seriesRaw === 'object') {
    // 伪数组 / 对象 map
    series = Object.keys(seriesRaw as object)
      .filter((k) => /^\d+$/.test(k))
      .sort((a, b) => Number(a) - Number(b))
      .map((k) => {
        const n = Number((seriesRaw as Record<string, unknown>)[k])
        return Number.isFinite(n) ? n : 0
      })
  }
  return {
    kind: 'zhipu',
    level: String(raw.level ?? 'unknown'),
    fiveHour: slice(raw.fiveHour ?? raw.five_hour),
    weekly: slice(raw.weekly),
    totalCalls: Number(raw.totalCalls ?? raw.total_calls ?? 0) || 0,
    totalTokens: Number(raw.totalTokens ?? raw.total_tokens ?? 0) || 0,
    tokensSeries: series,
    error: (raw.error as string | null | undefined) ?? null,
  }
}

export function normalizeDeepseekBalance(raw: Record<string, unknown>): DeepseekBalance {
  const infosRaw = raw.balanceInfos ?? raw.balance_infos
  const balanceInfos: DeepseekBalanceInfo[] = []
  if (Array.isArray(infosRaw)) {
    for (const item of infosRaw) {
      if (!item || typeof item !== 'object') continue
      const o = item as Record<string, unknown>
      balanceInfos.push({
        currency: String(o.currency ?? ''),
        totalBalance: String(o.totalBalance ?? o.total_balance ?? '0'),
        grantedBalance: String(o.grantedBalance ?? o.granted_balance ?? '0'),
        toppedUpBalance: String(o.toppedUpBalance ?? o.topped_up_balance ?? '0'),
      })
    }
  }
  return {
    kind: 'deepseek',
    isAvailable: !!(raw.isAvailable ?? raw.is_available),
    balanceInfos,
    error: (raw.error as string | null | undefined) ?? null,
  }
}
