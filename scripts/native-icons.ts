// 将 Swift 和 Rust 中静态引用的 Remix 图标打包成矢量资源。仅在首次出现时创建 NSImage。
import { join } from 'node:path'
import { readFileSync, readdirSync, unlinkSync } from 'node:fs'
import { writeIfChanged } from './native-output'

const [, , source, destination] = process.argv
const { icons } = JSON.parse(readFileSync(source, 'utf8'))
const names = new Set<string>(['text', 'translate-2', 'draggable', 'font-size-2'])
function scan(root: string) {
  for (const file of readdirSync(root, { recursive: true, encoding: 'utf8' })) {
    if (!/\.(swift|rs)$/.test(file)) continue
    const parts = file.split('/')
    if (parts.includes('Verify') || parts.at(-1) === 'Verify.swift') continue
    const contents = readFileSync(join(root, file), 'utf8')
    for (const match of contents.matchAll(/"([a-z0-9-]+-(?:line|fill))"/g)) {
      names.add(match[1])
    }
  }
}
for (const dir of [
  'src/ui',
  'src/ai/swift',
  'src/launcher/swift',
  'src/launcher/rust',
  'src/app/macos',
  'src/platform/macos/swift',
])
  scan(dir)
for (const { id, rust } of JSON.parse(readFileSync('.native/modules.json', 'utf8'))) {
  scan(join('extensions', id, 'swift'))
  if (rust) scan(join('extensions', id, 'rust'))
}

function svg(name: string) {
  const icon = icons[name]
  if (!icon) throw new Error('缺少图标 ' + name)
  return `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24">${icon.body}</svg>`
}

for (const file of ['bar_icon.png', 'icon.icns']) {
  writeIfChanged(join(destination, file), readFileSync(join('assets', file)))
}
for (const name of names) writeIfChanged(join(destination, name + '.svg'), svg(name))

// 增量构建只清理可由当前图标库逐字节重建的旧资源。
for (const file of readdirSync(destination, { withFileTypes: true })) {
  if (!file.isFile() || !file.name.endsWith('.svg')) continue
  const name = file.name.slice(0, -4)
  if (names.has(name) || !icons[name]) continue
  const path = join(destination, file.name)
  if (readFileSync(path, 'utf8') === svg(name)) unlinkSync(path)
}
