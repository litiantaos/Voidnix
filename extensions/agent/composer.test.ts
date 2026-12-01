import { describe, it, expect, beforeAll } from 'vitest'
import { pinyinReady } from '@/utils/fuzzy'
import {
  SLASH_COMMANDS,
  formatFilePaths,
  isFileClipboard,
  matchSlashCommands,
  parseSlashInput,
} from './composer'

// 拼音模块延迟加载：测试前等待就绪（运行时 main.ts prewarm）
beforeAll(async () => {
  await pinyinReady()
})

describe('parseSlashInput', () => {
  it('裸 / 返回空查询（展示全部命令）', () => {
    expect(parseSlashInput('/')).toEqual({ query: '', start: 0 })
  })

  it('命令 token 原样返回（不含 /）', () => {
    expect(parseSlashInput('/new')).toEqual({ query: 'new', start: 0 })
    expect(parseSlashInput('/模型')).toEqual({ query: '模型', start: 0 })
  })

  it('已输入内容后用空白隔开的 / 也触发（草稿保留，start 指向 token）', () => {
    expect(parseSlashInput('帮我看看 /mod')).toEqual({ query: 'mod', start: 5 })
    expect(parseSlashInput('第一行\n/history')).toEqual({ query: 'history', start: 4 })
  })

  it('词中斜杠不触发（路径/除号）', () => {
    expect(parseSlashInput('etc/hosts')).toBeNull()
    expect(parseSlashInput('a/b')).toBeNull()
  })

  it('token 后出现空白/换行即结束命令态（按普通消息处理）', () => {
    expect(parseSlashInput('/new ')).toBeNull()
    expect(parseSlashInput('/new\t')).toBeNull()
    expect(parseSlashInput('/new\nnext')).toBeNull()
    expect(parseSlashInput('帮我 /mod 继续')).toBeNull()
  })

  it('空输入返回 null', () => {
    expect(parseSlashInput('')).toBeNull()
  })
})

describe('matchSlashCommands', () => {
  it('空查询返回全部命令（保持定义顺序）', () => {
    expect(matchSlashCommands('').map((c) => c.id)).toEqual(['new', 'model', 'history'])
    expect(matchSlashCommands('').length).toBe(SLASH_COMMANDS.length)
  })

  it('英文命令名/前缀命中', () => {
    expect(matchSlashCommands('new').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('mod').map((c) => c.id)).toEqual(['model'])
    expect(matchSlashCommands('hist').map((c) => c.id)).toEqual(['history'])
  })

  it('大小写不敏感', () => {
    expect(matchSlashCommands('NEW').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('History').map((c) => c.id)).toEqual(['history'])
  })

  it('中文关键词命中（中英双写）', () => {
    expect(matchSlashCommands('新会话').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('模型').map((c) => c.id)).toEqual(['model'])
    expect(matchSlashCommands('历史').map((c) => c.id)).toEqual(['history'])
  })

  it('拼音全拼命中（含多字命令全拼）', () => {
    expect(matchSlashCommands('moxing').map((c) => c.id)).toEqual(['model'])
    expect(matchSlashCommands('xinhui').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('lishi').map((c) => c.id)).toEqual(['history'])
    expect(matchSlashCommands('qiehuanmoxing').map((c) => c.id)).toEqual(['model'])
  })

  it('拼音首字母命中', () => {
    expect(matchSlashCommands('mx').map((c) => c.id)).toEqual(['model'])
    expect(matchSlashCommands('xh').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('lsxx').map((c) => c.id)).toEqual(['history'])
  })

  it('短查询按最强匹配排序（破坏性「新会话」不得被弱匹配顶到首位）', () => {
    // /h：history 英文前缀 > 新会话/切换模型的拼音弱匹配
    expect(matchSlashCommands('h')[0]?.id).toBe('history')
    // /l、/ls：历史拼音命中，不得被 models 的英文子串抢到前面
    expect(matchSlashCommands('l')[0]?.id).toBe('history')
    expect(matchSlashCommands('ls').map((c) => c.id)).toEqual(['history'])
    // /q：只保留切换模型（原「清空」别名会与拼音 /q 冲突并让新会话成为默认项）
    expect(matchSlashCommands('q').map((c) => c.id)).toEqual(['model'])
    // /c → 新会话（chat 前缀），/s → 切换模型（switch 前缀）
    expect(matchSlashCommands('c').map((c) => c.id)).toEqual(['new'])
    expect(matchSlashCommands('s')[0]?.id).toBe('model')
  })

  it('英文关键词按单词前缀匹配，不因词中子串误命中', () => {
    // history 含 is、switch model 含 witch、chat 含 a，都不是词首 → 不再命中
    expect(matchSlashCommands('is')).toEqual([])
    expect(matchSlashCommands('witch')).toEqual([])
    expect(matchSlashCommands('a')).toEqual([])
  })

  it('无匹配返回空数组（菜单随之收起）', () => {
    expect(matchSlashCommands('xyz')).toEqual([])
  })
})

describe('isFileClipboard', () => {
  it('files 非空视为文件粘贴', () => {
    expect(isFileClipboard(['text/plain'], 1)).toBe(true)
  })

  it('WebKit 的 Files type 标记视为文件粘贴（即便 files 未填充）', () => {
    expect(isFileClipboard(['Files', 'text/plain'], 0)).toBe(true)
  })

  it('纯文本剪贴板不拦截（走原生粘贴）', () => {
    expect(isFileClipboard(['text/plain', 'text/html'], 0)).toBe(false)
    expect(isFileClipboard([], 0)).toBe(false)
  })
})

describe('formatFilePaths', () => {
  it('单文件 → 反引号框住并补一个尾随空格', () => {
    expect(formatFilePaths(['/Users/me/报告.pdf'])).toBe('`/Users/me/报告.pdf` ')
  })

  it('多文件 → 各自框住、空格分隔、末尾补一个空格', () => {
    expect(formatFilePaths(['/a.txt', '/b/c.png'])).toBe('`/a.txt` `/b/c.png` ')
  })

  it('空串项丢弃；路径内空格/首尾空白原样保留（合法文件名字符）', () => {
    expect(formatFilePaths(['/a b.txt', '', '/c'])).toBe('`/a b.txt` `/c` ')
    expect(formatFilePaths(['/with trailing '])).toBe('`/with trailing ` ')
  })

  it('无路径返回空串', () => {
    expect(formatFilePaths([])).toBe('')
  })
})
