import { describe, it, expect } from 'vitest'
import {
  maskKey,
  formatWindowRemain,
  formatCompactCount,
  meterTone,
  currencySymbol,
  buildZhipuUsage,
  buildDeepseekUsage,
  normalizeZhipuMonitor,
  normalizeDeepseekBalance,
  usageErrorKind,
} from './logic'

describe('helpers', () => {
  it('mask / remain / compact', () => {
    expect(maskKey('sk-abcdefghij')).toMatch(/…/)
    expect(maskKey('sk-abcdefghijklmnop')).toMatch(/^sk-abc…mnop$/)
    expect(formatWindowRemain(Date.now() + 2.3 * 3_600_000, 'h')).toBe('2.3h')
    expect(formatWindowRemain(Date.now() + 2.3 * 86_400_000, 'd')).toBe('2.3d')
    expect(formatCompactCount(12_300)).toBe('12.3K')
    expect(formatCompactCount(2_500_000)).toBe('2.5M')
    expect(formatCompactCount(1_200_000_000)).toBe('1.2B')
    // 整数倍去 `.0` 尾零（240K 而非 240.0K）
    expect(formatCompactCount(240_000)).toBe('240K')
    expect(formatCompactCount(90_000)).toBe('90K')
    expect(formatCompactCount(2_400_000)).toBe('2.4M')
    expect(formatCompactCount(1_999_999_999)).toBe('2B')
    // remain 同族去尾零：2h / 5d 而非 2.0h / 5.0d
    expect(formatWindowRemain(Date.now() + 2 * 3_600_000, 'h')).toBe('2h')
    expect(formatWindowRemain(Date.now() + 5 * 86_400_000, 'd')).toBe('5d')
  })

  it('meterTone 阈值：<70 accent / 70-89 warning / >=90 danger', () => {
    expect(meterTone(0)).toBe('accent')
    expect(meterTone(69)).toBe('accent')
    expect(meterTone(70)).toBe('warning')
    expect(meterTone(89)).toBe('warning')
    expect(meterTone(90)).toBe('danger')
    expect(meterTone(120)).toBe('danger')
  })

  it('usageErrorKind：传输 / 解析类前缀收敛，其余原文', () => {
    expect(usageErrorKind('请求失败: error sending request for url (https://x)')).toBe('network')
    expect(usageErrorKind('读取响应失败: decode error')).toBe('network')
    expect(usageErrorKind('解析响应失败: 无 data')).toBe('parse')
    expect(usageErrorKind('解析响应失败: expected value at line 1')).toBe('parse')
    expect(usageErrorKind('API Key 无效')).toBe('raw')
    expect(usageErrorKind('402: Insufficient Balance')).toBe('raw')
    // 业务拒绝兜底（HTTP 与解析已成功）：不得落网络前缀
    expect(usageErrorKind('服务端错误')).toBe('raw')
  })

  it('currencySymbol：常见币种用符号，未知币种保留代码', () => {
    expect(currencySymbol('CNY')).toBe('¥')
    expect(currencySymbol('USD')).toBe('$')
    expect(currencySymbol('EUR')).toBe('EUR ')
    expect(currencySymbol('')).toBe('')
  })
})

describe('智谱用量 → 仪表数据', () => {
  const now = Date.now()
  const raw = {
    level: 'max',
    fiveHour: { percentage: 12, nextResetTime: now + 2.3 * 3_600_000 },
    weekly: { percentage: 34, nextResetTime: now + 2.3 * 86_400_000 },
    totalCalls: 10,
    totalTokens: 1_200_000_000,
    tokensSeries: [1, 2, 3],
  }

  it('窗口 / 档位 / 30d 总量', () => {
    const m = normalizeZhipuMonitor(raw)
    const u = buildZhipuUsage(m, now)
    expect(u.plan).toBe('MAX')
    expect(u.windows).toEqual([
      {
        label: '5h',
        percent: 12,
        tone: 'accent',
        remain: '2.3h',
        resetAt: now + 2.3 * 3_600_000,
      },
      {
        label: '7d',
        percent: 34,
        tone: 'accent',
        remain: '2.3d',
        resetAt: now + 2.3 * 86_400_000,
      },
    ])
    expect(u.totalCalls).toBe(10)
    expect(u.totalTokens).toBe(1_200_000_000)
    expect(u.series).toEqual([1, 2, 3])
  })

  it('缺重置时间 → 横杠；缺失的窗口不补 0', () => {
    const m = normalizeZhipuMonitor({
      level: 'max',
      fiveHour: { percentage: 12, nextResetTime: 0 },
    })
    const u = buildZhipuUsage(m, now)
    expect(u.windows).toHaveLength(1)
    expect(u.windows[0]).toMatchObject({ label: '5h', remain: '—' })
  })

  it('阈值色随百分比切换；档位未知不渲染', () => {
    const m = normalizeZhipuMonitor({
      fiveHour: { percentage: 70, nextResetTime: 0 },
      weekly: { percentage: 90, nextResetTime: 0 },
    })
    const u = buildZhipuUsage(m, now)
    expect(u.plan).toBe('')
    expect(u.windows.map((w) => w.tone)).toEqual(['warning', 'danger'])
  })

  it('全空数据：窗口 / 序列为空，调用与 token 归零', () => {
    const m = normalizeZhipuMonitor({ level: 'unknown' })
    const u = buildZhipuUsage(m, now)
    expect(u.windows).toEqual([])
    expect(u.totalCalls).toBe(0)
    expect(u.totalTokens).toBe(0)
    expect(u.series).toEqual([])
  })

  it('snake_case 兜底 + 非法序列值归零', () => {
    const m = normalizeZhipuMonitor({
      level: 'lite',
      total_calls: 99,
      total_tokens: 1000,
      tokens_series: [1, 'x', 2],
      five_hour: { percentage: 1, next_reset_time: Date.now() + 1000 },
    })
    expect(m.totalCalls).toBe(99)
    expect(m.tokensSeries).toEqual([1, 0, 2])
    expect(buildZhipuUsage(m, now).series).toEqual([1, 0, 2])
  })
})

describe('DeepSeek 余额 → 仪表数据', () => {
  it('币种符号 / 金额 / 可用态', () => {
    const m = normalizeDeepseekBalance({
      is_available: true,
      balance_infos: [
        {
          currency: 'CNY',
          total_balance: '110.00',
          granted_balance: '10.00',
          topped_up_balance: '100.00',
        },
      ],
    })
    expect(m.kind).toBe('deepseek')
    expect(buildDeepseekUsage(m)).toEqual({
      isAvailable: true,
      balances: [
        {
          currency: 'CNY',
          symbol: '¥',
          amount: '110.00',
          granted: '10.00',
          toppedUp: '100.00',
        },
      ],
    })
  })
})
