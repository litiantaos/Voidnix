import { test, expect, type Page } from '@playwright/test'

// 检查更新弹窗的视觉回归：
// 1) 错误提示：插件把 Rust 侧技术错误原样抛给前端，长 URL 不可断行，直接铺进 40% 宽弹窗
//    会横向溢出（曾出现两行红字被弹窗裁切）。
// 2) 下载进度：无分母期不得在条右侧预留空百分比槽位（曾出现条尾 40px 空白）。

const NETWORK_ERROR =
  'error sending request for url (https://github.com/litiantaos/Voidnix/releases/latest/download/latest.json)'

interface DialogState {
  info?: { currentVersion: string; newVersion: string; body: string | null }
  downloading?: boolean
  downloaded?: boolean
  progress?: number
  downloadedBytes?: number
  totalBytes?: number
  error?: string
}

async function openDialog(page: Page, state: DialogState) {
  await page.addInitScript(() => {
    let cbId = 0
    ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      transformCallback: () => ++cbId,
      invoke: async (cmd: string, args: Record<string, unknown>) => {
        if (cmd === 'plugin:store|get')
          return args?.key === 'onboarded' ? [true, true] : [null, false]
        if (cmd === 'plugin:app|version') return '0.1.51'
        return null
      },
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { windowLabel: 'main', label: 'main' },
      },
    }
  })
  await page.goto('/')
  await page.waitForSelector('#main-search-input', { timeout: 10000 })
  await page.evaluate(async (s) => {
    const el = document.querySelector('#app') as HTMLElement & {
      __vue_app__?: { config: { globalProperties: { $pinia?: Record<string, unknown> } } }
    }
    const pinia = el.__vue_app__?.config?.globalProperties?.$pinia
    if (!pinia) throw new Error('pinia not exposed')
    const { useUpdateStore } = await import('/src/stores/update.ts')
    const store = useUpdateStore(pinia)
    Object.assign(store, s)
    store.dialogVisible = true
    // 供后续在页面内推进下载进度（模拟进度事件到达）
    ;(window as unknown as Record<string, unknown>).__dialogStore = store
  }, state)
  await expect(page.locator('[role="dialog"]')).toBeVisible()
}

async function openWithError(page: Page, error: string) {
  await openDialog(page, { error })
}

/** 弹窗正文横向溢出量（>0 即内容撑出容器）。 */
function bodyOverflowX(page: Page) {
  return page.evaluate(() => {
    const body = document.querySelector('[role="dialog"] .dialog-body') as HTMLElement
    return body.scrollWidth - body.clientWidth
  })
}

/** 进度组几何：条/说明行（是否有、左大小、右百分比、是否在条下方、右缘距离）。 */
function progressBlock(page: Page) {
  return page.evaluate(() => {
    const body = document.querySelector('[role="dialog"] .dialog-body') as HTMLElement
    const bar = document.querySelector('[role="progressbar"]') as HTMLElement
    const group = bar.parentElement!.parentElement as HTMLElement
    const caption = group.querySelector('.progress-caption')
    const spans = caption ? Array.from(caption.querySelectorAll('span')) : []
    const style = getComputedStyle(body)
    // clientWidth 已排除滚动条：左 + 宽 − 右内边距 = 内容右缘
    const contentRight =
      body.getBoundingClientRect().left + body.clientWidth - parseFloat(style.paddingRight)
    const b = bar.getBoundingClientRect()
    const c = caption ? caption.getBoundingClientRect() : null
    const percent = spans[1] ? spans[1].getBoundingClientRect() : null
    return {
      barRightGap: contentRight - b.right,
      barWidth: b.width,
      sizeText: spans[0] ? spans[0].textContent : null,
      percentText: spans[1] ? spans[1].textContent : null,
      captionBelow: c ? c.top >= b.bottom : null,
      percentRightGap: percent ? contentRight - percent.right : null,
    }
  })
}

/** 等弹窗入场动画（scale 0.96 → 1）结束：否则量到的几何量被整体缩放。 */
function waitDialogSettled(page: Page) {
  return page.waitForFunction(() => {
    const el = document.querySelector('[role="dialog"]') as HTMLElement | null
    if (!el) return false
    const t = getComputedStyle(el).transform
    return t === 'none' || t === 'matrix(1, 0, 0, 1, 0, 0)'
  })
}

test.describe('检查更新失败提示', () => {
  test.use({ viewport: { width: 780, height: 520 } })

  test('网络失败：本地化说明替代原始错误串，正文不横向溢出', async ({ page }) => {
    await openWithError(page, NETWORK_ERROR)

    await expect(page.getByText('网络连接失败，请检查网络后重试。')).toBeVisible()
    // 原始技术串（长 URL 溢出根因）不再进入弹窗
    await expect(page.getByText('error sending request')).toHaveCount(0)
    expect(await bodyOverflowX(page)).toBeLessThanOrEqual(0)
  })

  test('未知错误：原始详情可见、可断行且不横向溢出', async ({ page }) => {
    await openWithError(
      page,
      'signature verification failed for https://github.com/litiantaos/Voidnix/releases/latest/download/latest.json',
    )

    await expect(page.getByText('更新失败，请稍后重试。')).toBeVisible()
    await expect(page.getByText(/signature verification failed/)).toBeVisible()
    expect(await bodyOverflowX(page)).toBeLessThanOrEqual(0)
  })
})

test.describe('下载进度条', () => {
  test.use({ viewport: { width: 780, height: 520 } })

  test('两端对齐：条满宽，说明行左大小 / 右百分比，不改变条宽', async ({ page }) => {
    const info = { currentVersion: '0.1.51', newVersion: '0.1.52', body: null }
    await openDialog(page, { info, downloading: true })
    await waitDialogSettled(page)

    const marquee = await progressBlock(page)
    // 大小与百分比都未到：说明行不渲染（不留空行）
    expect(marquee.sizeText).toBeNull()
    expect(marquee.percentText).toBeNull()
    // 条右缘贴弹窗内容右缘：两端对齐
    expect(marquee.barRightGap).toBeCloseTo(0, 0)
    expect(marquee.barWidth).toBeGreaterThan(200)

    const MB = 1024 * 1024
    await page.evaluate(
      ({ total, done }) => {
        const store = (window as unknown as Record<string, unknown>).__dialogStore as {
          progress: number
          totalBytes: number
          downloadedBytes: number
        }
        store.totalBytes = total
        store.downloadedBytes = done
        store.progress = 0.42
      },
      { total: 2.4 * MB, done: 1.2 * MB },
    )
    await expect.poll(async () => (await progressBlock(page)).percentText).toBe('42%')
    // 等 BaseDialog 高度动画落定（说明行使内容长高一行）
    await page.waitForTimeout(300)

    const determinate = await progressBlock(page)
    // 条宽/两端对齐不受说明行影响（没有槽位让位）
    expect(determinate.barWidth).toBeCloseTo(marquee.barWidth, 0)
    expect(determinate.barRightGap).toBeCloseTo(0, 0)
    // 说明行在条下方：左大小、右百分比，百分比右缘对齐内容右缘
    expect(determinate.captionBelow).toBe(true)
    expect(determinate.sizeText).toBe('1.2/2.4 MB')
    expect(determinate.percentRightGap).toBeCloseTo(0, 0)
  })
})
