import { test, expect, type Page } from '@playwright/test'

// 检查更新弹窗的错误提示：更新插件把 Rust 侧技术错误原样抛给前端，长 URL 不可断行，
// 直接铺进 40% 宽弹窗会横向溢出（回归：曾出现两行红字被弹窗裁切）。

const NETWORK_ERROR =
  'error sending request for url (https://github.com/litiantaos/Voidnix/releases/latest/download/latest.json)'

async function openWithError(page: Page, error: string) {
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
  await page.evaluate(async (err) => {
    const el = document.querySelector('#app') as HTMLElement & {
      __vue_app__?: { config: { globalProperties: { $pinia?: Record<string, unknown> } } }
    }
    const pinia = el.__vue_app__?.config?.globalProperties?.$pinia
    if (!pinia) throw new Error('pinia not exposed')
    const { useUpdateStore } = await import('/src/stores/update.ts')
    const store = useUpdateStore(pinia)
    store.error = err
    store.dialogVisible = true
  }, error)
  await expect(page.locator('[role="dialog"]')).toBeVisible()
}

/** 弹窗正文横向溢出量（>0 即内容撑出容器）。 */
function bodyOverflowX(page: Page) {
  return page.evaluate(() => {
    const body = document.querySelector('[role="dialog"] .dialog-body') as HTMLElement
    return body.scrollWidth - body.clientWidth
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
