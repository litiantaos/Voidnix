import { describe, it, expect } from 'vitest'
import { getFileIcon, isFontIcon, isImageIcon, iconImageSrc } from './icons'
import type { SearchResult } from '@/runtime/types'

function makeResult(
  overrides: Omit<Partial<SearchResult>, 'data'> & { data?: Record<string, unknown> },
): SearchResult {
  const { data, ...rest } = overrides
  return {
    id: 'test',
    title: rest.title ?? 'file',
    extId: 'test',
    ...rest,
    data: { kind: 'file', ...data },
  } as SearchResult
}

describe('图标形态判定与拼装（统一来源）', () => {
  it('i- 前缀 = 字体图标，其余非空 = 图片图标，空值两者皆否', () => {
    expect(isFontIcon('i-ri-apps-2-line')).toBe(true)
    expect(isImageIcon('i-ri-apps-2-line')).toBe(false)
    expect(isFontIcon('aGVsbG8=')).toBe(false)
    expect(isImageIcon('aGVsbG8=')).toBe(true)
    expect(isImageIcon('data:image/png;base64,aGVsbG8=')).toBe(true)
    for (const empty of [undefined, null, '']) {
      expect(isFontIcon(empty)).toBe(false)
      expect(isImageIcon(empty)).toBe(false)
    }
  })

  it('裸 base64 补数据 URI，已带前缀原样透传，空值回归空串', () => {
    expect(iconImageSrc('aGVsbG8=')).toBe('data:image/png;base64,aGVsbG8=')
    expect(iconImageSrc('data:image/png;base64,aGVsbG8=')).toBe('data:image/png;base64,aGVsbG8=')
    expect(iconImageSrc('data:image/svg+xml,x')).toBe('data:image/svg+xml,x')
    expect(iconImageSrc('')).toBe('')
    expect(iconImageSrc(undefined)).toBe('')
  })
})

describe('getFileIcon', () => {
  describe('文件夹类型', () => {
    it('.app 文件夹', () => {
      const r = makeResult({
        title: 'Safari.app',
        data: { kind: 'folder', path: '/Applications/Safari.app' },
      })
      expect(getFileIcon(r)).toEqual({ icon: 'i-ri-apps-2-fill', color: 'text-blue-500' })
    })

    it('包含 .app 的路径', () => {
      const r = makeResult({
        title: 'Contents',
        data: { kind: 'folder', path: '/Safari.app/Contents' },
      })
      expect(getFileIcon(r).icon).toBe('i-ri-apps-2-fill')
    })

    it('.git 目录', () => {
      const r = makeResult({ title: '.git', data: { kind: 'folder', path: '/project/.git' } })
      expect(getFileIcon(r)).toEqual({ icon: 'i-ri-git-branch-fill', color: 'text-orange-500' })
    })

    it('普通文件夹', () => {
      const r = makeResult({
        title: 'Documents',
        data: { kind: 'folder', path: '/Users/test/Documents' },
      })
      expect(getFileIcon(r)).toEqual({ icon: 'i-ri-folder-fill', color: 'text-zinc-500' })
    })
  })

  describe('文件扩展名', () => {
    it('图片文件', () => {
      const r = makeResult({ data: { path: '/img/photo.png' } })
      expect(getFileIcon(r).icon).toBe('i-ri-image-fill')
    })

    it('代码文件', () => {
      for (const ext of ['ts', 'js', 'vue', 'rs', 'py']) {
        const r = makeResult({ data: { path: `/file.${ext}` } })
        expect(getFileIcon(r).icon).toBe('i-ri-code-fill')
      }
    })

    it('PDF 文件', () => {
      const r = makeResult({ data: { path: '/doc/file.pdf' } })
      expect(getFileIcon(r)).toEqual({ icon: 'i-ri-file-pdf-fill', color: 'text-danger' })
    })

    it('压缩文件', () => {
      for (const ext of ['zip', 'tar', 'gz', '7z']) {
        const r = makeResult({ data: { path: `/archive.${ext}` } })
        expect(getFileIcon(r).icon).toBe('i-ri-file-zip-fill')
      }
    })

    it('音频文件', () => {
      const r = makeResult({ data: { path: '/music/song.mp3' } })
      expect(getFileIcon(r).icon).toBe('i-ri-music-fill')
    })

    it('视频文件', () => {
      const r = makeResult({ data: { path: '/video/movie.mp4' } })
      expect(getFileIcon(r).icon).toBe('i-ri-video-fill')
    })

    it('未知扩展名返回默认图标', () => {
      const r = makeResult({ data: { path: '/file.xyz' } })
      expect(getFileIcon(r)).toEqual({ icon: 'i-ri-file-fill', color: 'text-muted' })
    })

    it('无路径信息返回默认图标', () => {
      const r = makeResult({})
      expect(getFileIcon(r).icon).toBe('i-ri-file-fill')
    })
  })
})
