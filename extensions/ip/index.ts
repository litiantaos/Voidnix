import { defineExtension } from '@/runtime/extension-registry'
import type { ProviderResult } from '@/runtime/types'
import { copyAndHide } from '@/stores/app'
import { invoke } from '@tauri-apps/api/core'
import { CMD } from '@/commands'
import { t } from '@/runtime/i18n'
import { isValidIpLike } from './logic'

import './locales'

/** 归一化后的 IP 信息（下游渲染只认这个形状）。 */
interface IpInfo {
  ip?: string
  success?: boolean
  message?: string
  country?: string
  region?: string
  city?: string
  isp?: string
  org?: string
  asn?: string
}

/** ip-api.com 原始响应（仅 fetchIpInfo 内消费，立即归一化）。 */
interface IpApiResponse {
  status?: string
  message?: string
  query?: string
  country?: string
  regionName?: string
  city?: string
  isp?: string
  org?: string
  as?: string
}

// 仅缓存指定 IP 查询（IP 归属稳定）；本机 IP（null）不缓存——用户切换代理/网络后需拿最新值。
// 失败结果不缓存，保留重试友好性
const IP_CACHE_TTL = 60_000
let ipCache: { query: string; data: IpInfo; ts: number } | null = null

async function fetchIpInfo(ip: string | null): Promise<IpInfo> {
  if (ip && ipCache && ipCache.query === ip && Date.now() - ipCache.ts < IP_CACHE_TTL) {
    return ipCache.data
  }
  // 走框架 Rust http_get：绕过 webview 的 CORS/UA 限制。
  // ip-api.com：非商用免费、支持 lang=zh-CN 与任意 IP 查询（45 次/分钟，配合 60s 缓存足够）；
  // 前源 ipwhois.app 免费额度限流（429 按月耗尽）已弃用
  const url = `http://ip-api.com/json/${ip ?? ''}?lang=zh-CN`
  const text = await invoke<string>(CMD.httpGet, { url })
  const raw = JSON.parse(text) as IpApiResponse
  const data: IpInfo = {
    ip: raw.query,
    success: raw.status === 'success',
    message: raw.message,
    country: raw.country,
    region: raw.regionName,
    city: raw.city,
    isp: raw.isp,
    org: raw.org,
    asn: raw.as,
  }
  if (data.success !== false && ip) {
    ipCache = { query: ip, data, ts: Date.now() }
  }
  return data
}

export default defineExtension({
  meta: {
    id: 'ip',
    name: { 'zh-CN': 'IP 信息', en: 'IP Info' },
    description: { 'zh-CN': '查本机 IP 与归属地', en: 'Check your IP and look up any IP' },
    icon: 'i-ri-global-line',
    keywords: ['ip', 'network', '网络', '地址'],
    order: 60,
  },

  placeholder: { 'zh-CN': '输入 IP，留空查本机', en: 'Enter an IP, leave empty for local' },

  search: {
    dynamic: async (query, ctx): Promise<ProviderResult[]> => {
      // 仅扩展内查询（全局避免 IP 形态误触网络）
      if (!ctx?.extensionMode) return []
      const trimmed = query.trim()
      if (trimmed && !isValidIpLike(trimmed)) return []
      try {
        const data = await fetchIpInfo(trimmed || null)

        if (data.success && data.ip) {
          const location = [data.country, data.region, data.city].filter(Boolean).join(' ')
          const list: ProviderResult[] = [
            {
              id: 'ip-addr',
              title: data.ip,
              description: t('ip.address'),
              icon: 'i-ri-global-line',
              data: { kind: 'extension', isHighlight: true },
            },
            {
              id: 'ip-loc',
              title: location,
              description: t('ip.location'),
              icon: 'i-ri-map-pin-line',
              data: { kind: 'extension' },
            },
            {
              id: 'ip-isp',
              title: data.isp || '',
              description: t('ip.isp'),
              icon: 'i-ri-router-line',
              data: { kind: 'extension' },
            },
            {
              id: 'ip-org',
              title: data.org || '',
              description: t('ip.org'),
              icon: 'i-ri-building-line',
              data: { kind: 'extension' },
            },
          ]
          return list.filter((i) => i.title)
        }
        return [
          {
            id: 'ip-err',
            title: t('ip.queryFailed'),
            description: data.message || t('common.unknownError'),
            icon: 'i-ri-error-warning-line',
            data: { kind: 'extension', tone: 'danger' },
          },
        ]
      } catch (e: unknown) {
        return [
          {
            id: 'ip-err',
            title: t('ip.networkFailed'),
            description: e instanceof Error ? e.message : String(e),
            icon: 'i-ri-error-warning-line',
            data: { kind: 'extension', tone: 'danger' },
          },
        ]
      }
    },
  },

  onExecute: async (result) => {
    if (result.id === 'ip-err') return
    try {
      await copyAndHide(result.title)
    } catch (e) {
      console.error('Failed to copy IP info:', e)
    }
  },
})
