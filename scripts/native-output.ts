import { existsSync, readFileSync, writeFileSync } from 'node:fs'

export function writeIfChanged(path: string, contents: string | Buffer) {
  const bytes = typeof contents === 'string' ? Buffer.from(contents) : contents
  if (!existsSync(path) || !readFileSync(path).equals(bytes)) writeFileSync(path, bytes)
}
