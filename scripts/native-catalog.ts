// 同一次目录扫描装配 SwiftPM、Swift 服务和 Rust 私有模块。部署不包含扫描器。
import { existsSync, mkdirSync, readFileSync, readdirSync } from 'node:fs'
import { polyphonic } from 'pinyin-pro'
import { writeIfChanged } from './native-output'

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
      objc: existsSync(root + '/objc'),
      rust,
    }
  })
if (new Set(modules.map((m) => m.name)).size !== modules.length) throw new Error('原生模块名冲突')

const rustName = (id: string) => id.replaceAll('-', '_')

function* directImports(path: string) {
  const source = readFileSync(path, 'utf8').replace(/^[ \t]*\/\/.*$/gm, '')
  if (path.endsWith('.swift')) {
    for (const [, name] of source.matchAll(/\bimport[ \t]+(?:\w+[ \t]+)?(\w+)/g)) yield name
    return
  }
  // Rust 的 use 也可一次导入多个模块，如 super::{a, b::Item}。
  const paths = source.matchAll(/\b(?:extensions|super)\s*::\s*(\w+|\{[^}]*\})/g)
  for (const [, target] of paths) {
    for (const [, name] of target.matchAll(/(?:^|[{,])\s*(\w+)/g)) yield name
  }
}

// 验收直接检查源码，增量编译命中缓存时也不允许扩展相互导入。
if (process.argv.includes('--check')) {
  const swift = new Map<string, string>()
  const rust = new Map<string, string>()
  for (const { id, name, objc, rust: hasRust } of modules) {
    swift.set(name, id)
    if (objc) swift.set(name + 'ObjC', id)
    if (hasRust) rust.set(rustName(id), id)
  }
  const sources = new Bun.Glob('{swift,rust}/**/*.{swift,rs}')
  for (const { id } of modules) {
    const root = 'extensions/' + id
    for (const file of sources.scanSync(root)) {
      const path = root + '/' + file
      const owners = file.endsWith('.swift') ? swift : rust
      for (const name of directImports(path)) {
        const owner = owners.get(name)
        if (owner && owner !== id) {
          throw new Error(`${path} 禁止直接引用扩展 ${owner}，请由 Workspace 注入`)
        }
      }
    }
  }
}

mkdirSync('.native/Assembly', { recursive: true })
function emit(file: string, contents: string) {
  writeIfChanged('.native/' + file, contents)
}
// 从发布配置派生各版本标识。Swift 与 Rust 只编入常量，运行时不从应用包读取预期值。
const { identifier: release } = JSON.parse(readFileSync('assets/release.json', 'utf8'))
if (typeof release !== 'string' || !/^[a-z0-9-]+(\.[a-z0-9-]+)+$/.test(release)) {
  throw new Error('发布标识非法')
}
const preview = release + '.native'
const identifiers = {
  release,
  preview,
  candidate: preview + '.candidate',
  verify: preview + '.verify',
  trial: preview + '.update-trial',
}
emit('identifiers.json', JSON.stringify(identifiers))
emit(
  'identifiers.rs',
  `const RELEASE_ID: &str = "${release}";
const PREVIEW_ID: &str = "${preview}";
`,
)
mkdirSync('.native/Engine', { recursive: true })
emit(
  'Engine/AppID.swift',
  `package enum AppID {
${Object.entries(identifiers).map(([name, id]) => `  package static let ${name} = "${id}"`).join('\n')}
}
`,
)
// 码位范围与读音一起生成。空读音也占一行，保证下标与码位一一对应。
const start = 0x3400
const end = 0xa000
const ideographs = Array.from({ length: end - start }, (_, i) =>
  String.fromCharCode(start + i),
).join('')
const readings = polyphonic(ideographs, { type: 'array', toneType: 'none', v: true })
if (readings.length !== ideographs.length) throw new Error('拼音表长度异常')
const pinyin = readings.map((group) => group.filter((t) => /^[a-z]+$/.test(t)).join(' ')).join('\n')
emit(
  'pinyin.rs',
  `const CJK: std::ops::Range<usize> = ${start}..${end};
const PINYIN: &str = "${pinyin}";
`,
)
emit('modules.json', JSON.stringify(modules))
emit(
  'modules.rs',
  modules
    .filter((m) => m.rust)
    .map(
      ({ id }) => `#[path = "../extensions/${id}/rust/mod.rs"]\npub(crate) mod ${rustName(id)};\n`,
    )
    .join(''),
)
// 全局偏好和搜索引擎的输入必须齐备。其余工具只有成功初始化才参与装配。
const required = new Set(['settings', 'calculator', 'clipboard', 'currency', 'search'])
emit(
  'Assembly/Installed.swift',
  `// 由 scripts/native-catalog.ts 生成。
import Foundation
import Launcher
${modules.map((m) => 'import ' + m.name).join('\n')}

@MainActor package struct Installed {
${modules.map(({ id, field, name }) => `    package let ${field}: ${name}.Feature${required.has(id) ? '' : '?'}`).join('\n')}
    package var all: [any NativeExtension] {
        let services: [(any NativeExtension)?] = [${modules.map((m) => m.field).join(', ')}]
        return services.compactMap { $0 }
    }

    package init(loader: ExtensionLoader, settings: ExtSettings.Feature, retry: (String, Error) throws -> Bool) async throws {
        self.settings = settings
${modules
  .filter(({ id }) => id !== 'settings')
  .toSorted((a, b) => Number(required.has(b.id)) - Number(required.has(a.id)))
  .map(({ id, name, field }) => {
    const call = required.has(id) ? 'require' : 'load'
    const option = required.has(id) ? '' : ', retry: retry'
    return `        ${field} = try await loader.${call}(${name}.Feature.self, "${id}"${option})`
  })
  .join('\n')}
    }
}
`,
)
