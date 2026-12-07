#!/usr/bin/env bun
// 校验 Rust 侧不出现裸 `Command::new("open")`——所有 LaunchServices 打开必须经
// platform::process::open_command()（绝对路径 + env_clear）。
//
// 背景：`open` 会把启动器自身环境原样透传给被启动应用（man open 明示）；Voidnix
// 若从带 ELECTRON_RUN_AS_NODE=1 的 shell / agent 启动，Electron 应用会退化成 Node
// 进程（进程启动、无窗口、秒退）——ZCode / WorkBuddy「回车没反应」的根因。
// 裸 open 的回归是静默的，靠这个门禁拦住。
import { readdirSync, readFileSync, type Dirent } from 'node:fs'
import { join, relative } from 'node:path'

const ROOT = process.cwd()
const SCAN_DIRS = ['src-tauri/src', 'extensions']
const SKIP_DIRS = new Set(['target', 'node_modules', '.git'])
/** 唯一允许出现裸 open 的文件：open_command() 本体。 */
const ALLOWED = new Set(['src-tauri/src/platform/process.rs'])
/** 禁止：Command::new("open") / Command::new("/usr/bin/open")（允许任意空白）。 */
const BARE_OPEN = /Command::new\(\s*"(?:\/usr\/bin\/)?open"\s*\)/

function walk(dir: string, out: string[] = []): string[] {
  let entries: Dirent[]
  try {
    entries = readdirSync(dir, { withFileTypes: true })
  } catch {
    return out
  }
  for (const entry of entries) {
    const full = join(dir, entry.name)
    if (entry.isDirectory()) {
      if (!SKIP_DIRS.has(entry.name)) walk(full, out)
    } else if (entry.name.endsWith('.rs')) {
      out.push(full)
    }
  }
  return out
}

const files = SCAN_DIRS.flatMap((d) => walk(join(ROOT, d)))
const hits: string[] = []
for (const file of files) {
  const rel = relative(ROOT, file)
  if (ALLOWED.has(rel)) continue
  const lines = readFileSync(file, 'utf8').split('\n')
  lines.forEach((line, i) => {
    // 注释行（含 /// 文档注释）跳过：规则说明本身会引用该写法
    if (/^\s*\/\//.test(line)) return
    if (BARE_OPEN.test(line)) hits.push(`${rel}:${i + 1}: ${line.trim()}`)
  })
}

if (hits.length > 0) {
  console.error('[check:open] ✗ 发现裸 open 调用（必须改用 platform::process::open_command）：')
  for (const h of hits) console.error(`  ${h}`)
  process.exit(1)
}
console.log(`[check:open] ✓ ${files.length} 个 Rust 文件无裸 open 调用`)
