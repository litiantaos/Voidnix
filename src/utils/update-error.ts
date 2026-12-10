/** 检查更新失败的错误分类。
 *
 *  更新插件把 Rust 侧 Display 文本原样抛给前端（如 reqwest 的
 *  「error sending request for url (https://…)」），直接铺进 40% 窄弹窗会因长 URL
 *  不可断行而横向溢出，且纯英文技术文本对用户零信息。这里按「网络 / 服务器 / 其他」
 *  归类：前两类给本地化说明，其余原文保留为详情（未知错误的原文是唯一线索）。
 */
export type UpdateErrorKind = 'network' | 'server' | 'unknown'

export interface UpdateErrorInfo {
  kind: UpdateErrorKind
  /** HTTP 状态码（仅 server 分类且错误串带状态码时） */
  status: string | null
}

/** reqwest 连接层失败（DNS / 拒绝 / 超时 / 网络不可达）。Display 只给笼统的
 *  「error sending request」，具体原因不在错误串里，故一律归为网络问题。 */
const NETWORK_PATTERNS = [
  /error sending request/i,
  /error trying to connect/i,
  /dns error/i,
  /failed to fetch/i,
  /network is unreachable/i,
  /connection (?:refused|reset|closed|aborted)/i,
  /timed out/i,
]

/** 服务器响应异常（HTTP 状态错误 / 发布清单缺失或非法）。 */
const SERVER_PATTERNS = [
  /HTTP status (?:client|server) error/i,
  /Download request failed with status/i,
  /Could not fetch a valid release JSON/i,
  /ReleaseNotFound/,
]

export function classifyUpdateError(raw: string): UpdateErrorInfo {
  const text = raw.trim()
  if (SERVER_PATTERNS.some((re) => re.test(text))) {
    return { kind: 'server', status: extractHttpStatus(text) }
  }
  if (NETWORK_PATTERNS.some((re) => re.test(text))) {
    return { kind: 'network', status: null }
  }
  return { kind: 'unknown', status: null }
}

/** reqwest Display 的两种状态码形状：
 *  「HTTP status client error (404 Not Found) for url (…)」
 *  「`Download request failed with status: 404 Not Found`」。 */
function extractHttpStatus(text: string): string | null {
  const m =
    /HTTP status (?:client|server) error \((\d{3})\b/.exec(text) ?? /status:\s*(\d{3})\b/.exec(text)
  return m ? m[1] : null
}
