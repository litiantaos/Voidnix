// 同一次目录扫描装配 SwiftPM、Swift 服务和 Rust 私有模块。部署不包含扫描器。
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs'
import { polyphonic } from 'pinyin-pro'

const modules = readdirSync('extensions', { withFileTypes: true })
  .filter((entry) => entry.isDirectory())
  .map((entry) => entry.name)
  .sort()
  .map((id) => {
    const root = 'extensions/' + id
    if (!existsSync(root + '/swift/Extension.swift')) {
      throw new Error('扩展入口不完整 ' + id)
    }
    const rust = existsSync(root + '/rust')
    if (rust && !existsSync(root + '/rust/mod.rs')) throw new Error('缺少 Rust 模块入口 ' + id)
    if (!/^[a-z][a-z0-9]*(-[a-z0-9]+)*$/.test(id)) throw new Error(`扩展目录非法 ${id}`)
    const name = id.replace(/(^|-)(.)/g, (_, _prefix, letter: string) => letter.toUpperCase())
    return {
      id,
      name: 'Ext' + name,
      field: name[0].toLowerCase() + name.slice(1),
      rust,
    }
  })
if (new Set(modules.map((m) => m.name)).size !== modules.length) throw new Error('原生模块名冲突')
mkdirSync('.native/Assembly', { recursive: true })
function emit(file: string, contents: string) {
  const path = '.native/' + file
  if (!existsSync(path) || readFileSync(path, 'utf8') !== contents) writeFileSync(path, contents)
}
// 编译期生成读音表。运行时无需 JS 或外部字典。
const ideographs = Array.from({ length: 0xa000 - 0x3400 }, (_, i) =>
  String.fromCharCode(0x3400 + i),
).join('')
const readings = polyphonic(ideographs, { type: 'array', toneType: 'none', v: true })
if (readings.length !== ideographs.length) throw new Error('拼音表长度异常')
emit(
  'pinyin.txt',
  readings.map((group) => group.filter((t) => /^[a-z]+$/.test(t)).join(' ')).join('\n'),
)
emit('modules.json', JSON.stringify(modules))
emit(
  'modules.rs',
  modules
    .filter((m) => m.rust)
    .map(
      ({ id }) =>
        `#[path = "../extensions/${id}/rust/mod.rs"]\npub(crate) mod ${id.replaceAll('-', '_')};\n`,
    )
    .join(''),
)
emit(
  'Assembly/Installed.swift',
  `// 由 scripts/native-catalog.ts 生成。
import Foundation
import Launcher
${modules.map((m) => 'import ' + m.name).join('\n')}

@MainActor package struct Installed {
${modules.map((m) => '    package let ' + m.field + ': ' + m.name + '.Feature').join('\n')}
    package var all: [any NativeExtension] { [${modules.map((m) => m.field).join(', ')}] }

    package init(root: URL) throws {
        try root.checkDataDirectory()
        func load<E: NativeExtension>(_ type: E.Type, _ id: String) throws -> E {
            let directory = root.appendingPathComponent(id, isDirectory: true)
            try directory.checkDataDirectory()
            let value = try E(directory: directory)
            let actual = value.tool.id
            precondition(actual == id, "扩展目录与入口 ID 不一致")
            return value
        }
${modules.map((m) => '        ' + m.field + ' = try load(' + m.name + '.Feature.self, "' + m.id + '")').join('\n')}
    }
}
`,
)
