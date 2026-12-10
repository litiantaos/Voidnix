import { describe, it, expect } from 'vitest'
import { classifyUpdateError } from './update-error'

describe('classifyUpdateError', () => {
  it('连接层失败（reqwest Display 只给 error sending request）归为网络', () => {
    expect(
      classifyUpdateError(
        'error sending request for url (https://github.com/litiantaos/Voidnix/releases/latest/download/latest.json)',
      ),
    ).toEqual({ kind: 'network', status: null })
  })

  it('连接层原因可见时同样归为网络', () => {
    for (const raw of [
      'error trying to connect: tcp connect error: Connection refused (os error 61)',
      'dns error: failed to lookup address information',
      'operation timed out',
      'TypeError: Failed to fetch',
    ]) {
      expect(classifyUpdateError(raw)).toEqual({ kind: 'network', status: null })
    }
  })

  it('HTTP 状态错误归为服务器并提取状态码', () => {
    expect(
      classifyUpdateError(
        'HTTP status client error (404 Not Found) for url (https://github.com/litiantaos/Voidnix/releases/latest/download/latest.json)',
      ),
    ).toEqual({ kind: 'server', status: '404' })
    expect(
      classifyUpdateError('`Download request failed with status: 503 Service Unavailable`'),
    ).toEqual({ kind: 'server', status: '503' })
    expect(
      classifyUpdateError('HTTP status server error (500) for url (https://example.com)'),
    ).toEqual({ kind: 'server', status: '500' })
  })

  it('发布清单缺失或非法归为服务器（无状态码）', () => {
    expect(classifyUpdateError('Could not fetch a valid release JSON from the remote')).toEqual({
      kind: 'server',
      status: null,
    })
    expect(classifyUpdateError('ReleaseNotFound')).toEqual({ kind: 'server', status: null })
  })

  it('未知错误保留原分类，供界面展示原文', () => {
    expect(classifyUpdateError('Signature verification failed')).toEqual({
      kind: 'unknown',
      status: null,
    })
    expect(classifyUpdateError('   ')).toEqual({ kind: 'unknown', status: null })
  })
})
