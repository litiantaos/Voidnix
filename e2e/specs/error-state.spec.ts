import { test, expect, type Page } from '@playwright/test'

// 错误提示布局回归：后端错误串含不可断行长 URL，窄容器/居中空态必须收进容器。
// （update.spec.ts 覆盖检查更新弹窗；这里覆盖整页错误空态。）

const LONG_ERROR =
  'Failed to run brew status: error sending request for url (https://raw.githubusercontent.com/litiantaos/homebrew-tap/main/Formula/voidnix.rb)'

const HTTP_ERROR = 'error sending request for url (https://open.er-api.com/v6/latest/USD)'

/** 通用 Tauri mock：http_get 失败，驱动 ip/currency 的接口错误结果行。 */
async function openWithHttpError(page: Page) {
  await page.addInitScript((error) => {
    let cbId = 0
    ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      transformCallback: () => ++cbId,
      invoke: async (cmd: string, args: Record<string, unknown>) => {
        if (cmd === 'plugin:store|get')
          return args?.key === 'onboarded' ? [true, true] : [null, false]
        if (cmd === 'plugin:app|version') return '0.1.51'
        if (cmd === 'http_get') throw error
        return null
      },
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { windowLabel: 'main', label: 'main' },
      },
    }
  }, HTTP_ERROR)
  await page.goto('/')
  await page.waitForSelector('#main-search-input', { timeout: 10000 })
}

async function openHomebrewWithError(page: Page) {
  await page.addInitScript((error) => {
    let cbId = 0
    ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      transformCallback: () => ++cbId,
      invoke: async (cmd: string, args: Record<string, unknown>) => {
        if (cmd === 'plugin:store|get')
          return args?.key === 'onboarded' ? [true, true] : [null, false]
        if (cmd === 'plugin:app|version') return '0.1.51'
        if (cmd === 'brew_status') throw error
        if (cmd === 'brew_services') return []
        if (cmd === 'brew_run_state') return null
        return null
      },
      metadata: {
        currentWindow: { label: 'main' },
        currentWebview: { windowLabel: 'main', label: 'main' },
      },
    }
  }, LONG_ERROR)
  await page.goto('/')
  await page.waitForSelector('#main-search-input', { timeout: 10000 })
  const input = page.locator('#main-search-input')
  await input.fill('/homebrew')
  await page.waitForTimeout(200)
  await input.press('Enter')
}

test.describe('整页错误空态', () => {
  test.use({ viewport: { width: 780, height: 520 } })

  test('长 URL 错误：居中限宽任意断行，窗口无横向溢出', async ({ page }) => {
    await openHomebrewWithError(page)

    // 标题节点即挂 wrap-anywhere 的限宽容器；按属性定位，避免祖先节点文本重复命中
    const title = page
      .locator('div[wrap-anywhere]')
      .filter({ hasText: 'Failed to run brew status' })
    await expect(title).toBeVisible()

    const layout = await title.evaluate((el) => ({
      overflowX: document.documentElement.scrollWidth - document.documentElement.clientWidth,
      titleWrap: getComputedStyle(el).overflowWrap,
      titleWidth: el.getBoundingClientRect().width,
    }))
    expect(layout.overflowX).toBeLessThanOrEqual(0)
    expect(layout.titleWrap).toBe('anywhere')
    // 限宽 30rem：长文案不铺满整窗，也不被窗口边缘裁切
    expect(layout.titleWidth).toBeLessThanOrEqual(480)
  })
})

test.describe('结果行级错误', () => {
  test.use({ viewport: { width: 780, height: 520 } })

  test('汇率接口失败：仅副标题小字 danger', async ({ page }) => {
    await openWithHttpError(page)
    const input = page.locator('#main-search-input')
    await input.fill('1 usd')

    const row = page.locator('[role="option"]').filter({ hasText: '汇率获取失败' })
    await expect(row).toBeVisible({ timeout: 5000 })

    const classes = await row.evaluate((el) => {
      const cls = (sel: string) => (el.querySelector(sel) as HTMLElement | null)?.className ?? ''
      return {
        title: cls('span.block.truncate'),
        icon: cls('i'),
        desc: cls('span.flex-1.min-w-0.truncate'),
      }
    })
    // 仅副标题小字染红；标题与图标保持普通结果行色
    expect(classes.title).not.toContain('text-danger')
    expect(classes.icon).not.toContain('text-danger')
    expect(classes.icon).toContain('text-accent')
    expect(classes.desc).toContain('text-danger')
  })
})
