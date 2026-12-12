import { test, expect } from '@playwright/test'

// translate 未配置空态（纯浏览器环境 youdao/AI 均无凭证）→ 统一「去配置」进入自身设置子视图。
test.describe('translate 未配置引导', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/')
    await page.waitForSelector('#main-search-input', { timeout: 10000 })
  })

  test('未配置空态按钮进入翻译设置', async ({ page }) => {
    const input = page.locator('#main-search-input')
    await input.fill('/translate')
    await page.waitForTimeout(200)
    await input.press('Enter')

    // 未配置空态：提示 + 统一「去配置」按钮（BaseSetupState）
    await expect(page.getByText('请先配置翻译服务')).toBeVisible({ timeout: 5000 })
    const goConfig = page.getByRole('button', { name: '去配置' })
    await expect(goConfig).toBeVisible()
    await goConfig.click()

    // 进入 translate 设置子视图：「翻译服务」分组（有道 / AI 两项）
    await expect(page.getByText('翻译服务', { exact: true })).toBeVisible({ timeout: 5000 })
    await expect(page.getByText('有道翻译')).toBeVisible()
  })
})

// 已配置态结果行：mock __TAURI_INTERNALS__（有道已配置 + translate_youdao 返回固定结果，
// onboarded=true 跳过首启引导，其余命令兜底 null），记录 invoke 调用以断言点击链路。
test.describe('translate 结果行朗读图标', () => {
  test.beforeEach(async ({ page }) => {
    await page.addInitScript(() => {
      let cbId = 0
      let ridSeq = 0
      const ridToPath = new Map<number, string>()
      const invoked: Array<{ cmd: string; args: unknown }> = []
      ;(window as unknown as Record<string, unknown>).__invoked = invoked
      ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
        transformCallback: () => ++cbId,
        invoke: async (cmd: string, args: Record<string, unknown>) => {
          invoked.push({ cmd, args })
          if (cmd === 'plugin:store|load') {
            const rid = ++ridSeq
            ridToPath.set(rid, String(args?.path ?? ''))
            return rid
          }
          if (cmd === 'plugin:store|get') {
            if (args?.key === 'onboarded') return [true, true]
            const path = ridToPath.get(args?.rid as number) ?? ''
            if (path.includes('extensions/translate/config') && args?.key === 'configs')
              return [
                [
                  {
                    id: 'service-youdao',
                    type: 'youdao',
                    appKey: 'mock-key',
                    appSecret: 'mock-secret',
                  },
                  { id: 'service-ai', type: 'ai', selections: [], prompt: '' },
                ],
                true,
              ]
            return [null, false]
          }
          if (cmd === 'translate_youdao')
            return { source: args?.text, translation: 'hello world', engine: '有道翻译' }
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
    const input = page.locator('#main-search-input')
    await input.fill('/translate')
    await page.waitForTimeout(200)
    await input.press('Enter')
    const textarea = page.locator('textarea').first()
    await textarea.fill('你好世界')
    await textarea.press('Enter')
    await page.waitForSelector('[role="option"]', { timeout: 5000 })
  })

  test('喇叭图标可见（作 flex 子项有盒子）· meta 分隔点 · 点击发起朗读', async ({ page }) => {
    const row = page.locator('[role="option"]').first()
    const icon = row.getByRole('button', { name: '朗读' })

    // 回归锁：裸 <i> 图标不声明 display，包装层非 flex 时计算为 inline、零尺寸不可见
    //（DOM 存在但 Playwright 判定 hidden——toBeVisible 要求非空包围盒）
    await expect(icon).toBeVisible()
    const box = await icon.boundingBox()
    expect(box).not.toBeNull()
    expect(box!.width).toBeGreaterThan(0)
    expect(box!.height).toBeGreaterThan(0)

    // 引擎标签 · 图标：分隔点由 meta-line 样式生成在图标包装层（非手写点号 / margin）。
    // 浏览器序列化 content 时已把 \00a0 转义解析为字面 NBSP，期望值须用真实字符
    const separator = await icon.evaluate(
      (el) => getComputedStyle(el.parentElement!, '::before').content,
    )
    expect(separator).toBe(`"${'\u00a0'}·${'\u00a0'}"`)
    await expect(row.locator('.meta-line')).toContainText('有道翻译')

    // 点击 → speak_text（语种按译文脚本推断为 en）。invoke 记录在浏览器 window 上，
    // 须经 page.evaluate 读取（expect.poll 回调在 Node 侧执行，无 window）
    await icon.click()
    await expect
      .poll(() =>
        page.evaluate(() =>
          (window as unknown as { __invoked: { cmd: string; args: unknown }[] }).__invoked.find(
            (c) => c.cmd === 'speak_text',
          ),
        ),
      )
      .toEqual({ cmd: 'speak_text', args: { text: 'hello world', lang: 'en' } })
  })
})
