/// Agent 输入区（composer）纯逻辑：斜杠命令解析/匹配 + 文件粘贴文本格式化。
/// 无 DOM / 无响应式，便于单测；View 只做状态绑定与副作用。

import { scoreFields } from '@/utils/fuzzy'

export type AgentSlashCommandId = 'new' | 'model' | 'history'

export interface AgentSlashCommand {
  id: AgentSlashCommandId
  icon: string
  /** 展示文案 key（当前语言的动作名） */
  labelKey: string
  /** 英文名：选项名后常显（与当前语言同名时隐藏，见 AgentSlashMenu） */
  englishName: string
  /** 右侧说明 key（一句话描述行为） */
  hintKey: string
  /**
   * 可匹配 token：英文命令名/别名 + 中文习惯输入。
   * 中英双写：切语言后仍可按自己熟悉的说法输入（如英文界面下敲 /模型）。
   * 中文经 scoreFields 走拼音/首字母匹配（/moxing、/mx），复用搜索同一套拼音规则。
   */
  keywords: readonly string[]
}

/**
 * 斜杠命令 = 搜索栏顶栏的三件事（新会话 / 切换模型 / 历史消息）。
 * 输入框内不另造一套语义：执行即调用同一份 Actions 逻辑。
 */
export const SLASH_COMMANDS: readonly AgentSlashCommand[] = [
  {
    id: 'new',
    icon: 'i-ri-add-line',
    labelKey: 'agent.newChat',
    englishName: 'New chat',
    hintKey: 'agent.slash.hintNew',
    keywords: ['new', 'new chat', 'chat', '新会话', '新建'],
  },
  {
    id: 'model',
    icon: 'i-ri-brain-line',
    labelKey: 'agent.slash.model',
    englishName: 'Switch model',
    hintKey: 'agent.slash.hintModel',
    keywords: ['model', 'models', 'switch model', '模型', '切换模型'],
  },
  {
    id: 'history',
    icon: 'i-ri-chat-history-line',
    labelKey: 'agent.history',
    englishName: 'History',
    hintKey: 'agent.slash.hintHistory',
    keywords: ['history', 'hist', 'jump', '历史', '历史消息'],
  },
]

export interface SlashInput {
  /** `/` 后的查询串（空串 = 刚输入 `/`） */
  query: string
  /** 命令 token 在输入中的起始下标（执行时只消费这一段，草稿保留） */
  start: number
}

/**
 * 解析输入末尾的斜杠命令 token：`/(\S*)$`，且 `/` 位于输入开头或空白之后。
 * 返回查询串与 token 起点；不满足（词中斜杠、token 后还有空白等）返回 null。
 *
 * 允许斜杠出现在已输入内容之后（前面是空格/换行即可）：`帮我看看 /mod` 也能唤起命令，
 * 而路径式的 `etc/hosts`（前面非空白）不触发。
 */
export function parseSlashInput(value: string): SlashInput | null {
  const match = /(^|\s)\/(\S*)$/.exec(value)
  if (!match) return null
  const query = match[2] ?? ''
  return { query, start: value.length - query.length - 1 }
}

const ASCII_KEYWORD_RE = /^[\x20-\x7e]+$/

/**
 * 单关键词得分：
 * - 英文关键词按「单词前缀」匹配（chat 不应被 h 命中），命中后复用 scoreFields 取可比分值；
 * - 中文关键词走 scoreFields（子串 + 拼音/首字母，precision=start/continuous/v）。
 * 不用 scoreFields 直接喂整个 keywords 数组：其字段权重衰减（后续字段×0.85^n）
 * 会把「排在后面的强匹配」压到弱匹配之下，短查询会对候选排序做出错误默认项。
 */
function keywordScore(keyword: string, query: string, queryLower: string): number {
  if (ASCII_KEYWORD_RE.test(keyword)) {
    const hit = keyword
      .toLowerCase()
      .split(/\s+/)
      .some((word) => word.startsWith(queryLower))
    return hit ? scoreFields([keyword], query) : 0
  }
  return scoreFields([keyword], query)
}

function commandScore(cmd: AgentSlashCommand, query: string, queryLower: string): number {
  let best = 0
  for (const keyword of cmd.keywords) {
    const score = keywordScore(keyword, query, queryLower)
    if (score > best) best = score
  }
  return best
}

/**
 * 按查询过滤命令（空查询返回全部，保持定义顺序）。
 * 非空查询按得分降序：短查询（/h、/ls 等）可能命中多个命令，必须让最强匹配成为
 * 默认选中项——「新会话」是破坏性动作，不能被拼音弱匹配顶到首位。
 */
export function matchSlashCommands(query: string): AgentSlashCommand[] {
  const q = query.trim()
  if (!q) return [...SLASH_COMMANDS]
  const qLower = q.toLowerCase()
  return SLASH_COMMANDS.map((cmd) => ({ cmd, score: commandScore(cmd, q, qLower) }))
    .filter((entry) => entry.score > 0)
    .sort((a, b) => b.score - a.score)
    .map((entry) => entry.cmd)
}

/**
 * 剪贴板是否为文件负载：WebKit 对 Finder 复制的文件在 paste 事件里标 `Files` type
 * 并填充 `clipboardData.files`（只给 File 对象、不给真实路径）。
 */
export function isFileClipboard(types: readonly string[], fileCount: number): boolean {
  return fileCount > 0 || types.includes('Files')
}

/**
 * 文件路径引用文本：每条路径用反引号框住（消息里即引用语义），空格分隔并补一个尾随
 * 空格——粘贴后可直接接着输入。不做 trim：绝对路径中的前导/尾随空格是合法文件名的一部分。
 */
export function formatFilePaths(paths: readonly string[]): string {
  const refs = paths.filter((path) => path.length > 0).map((path) => `\`${path}\``)
  return refs.length > 0 ? `${refs.join(' ')} ` : ''
}
