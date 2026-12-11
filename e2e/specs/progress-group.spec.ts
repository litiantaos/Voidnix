import { test, expect, type Page } from '@playwright/test'

// 进度组几何回归：行尾（inline）右侧预留恒定、紧凑（compact）百分比槽位恒占——数字出现 /
// 位数变化都不得改变整组宽度（否则推挤右邻按钮 / 行内容）。两端对齐（stacked）由 update.spec 覆盖。

function groupMetrics(page: Page, tag: string) {
  return page.evaluate((t) => {
    const wrapper = document.querySelector(`[data-group="${t}"]`) as HTMLElement
    const group = wrapper.firstElementChild as HTMLElement
    const bar = group.querySelector('[role="progressbar"]') as HTMLElement
    const num = group.querySelector('span') as HTMLElement
    const g = group.getBoundingClientRect()
    const b = bar.getBoundingClientRect()
    const n = num.getBoundingClientRect()
    return {
      groupWidth: g.width,
      barWidth: b.width,
      barOffset: b.left - g.left,
      reserved: g.right - b.right,
      numOffset: n.left - g.left,
      numText: num.textContent,
    }
  }, tag)
}

test('行尾进度组：数字出现前后整组宽度与槽位起点不变', async ({ page }) => {
  await page.goto('/e2e/fixtures/progress-group.html')
  await expect(page.locator('[data-group="marquee"]')).toBeVisible()

  const marquee = await groupMetrics(page, 'marquee')
  const filled = await groupMetrics(page, 'percent')

  // 条 10rem；右侧预留 2.5rem = 数字 2rem + 间距 0.5rem
  expect(marquee.barWidth).toBeCloseTo(160, 0)
  expect(marquee.groupWidth).toBeCloseTo(200, 0)
  expect(marquee.reserved).toBeCloseTo(40, 0)
  expect(marquee.numText).toBe('')

  // 数字出现：组宽 / 条宽 / 槽位起点全部不变，只是槽位里有了字
  expect(filled.groupWidth).toBeCloseTo(marquee.groupWidth, 0)
  expect(filled.barWidth).toBeCloseTo(marquee.barWidth, 0)
  expect(filled.reserved).toBeCloseTo(marquee.reserved, 0)
  expect(filled.numOffset).toBeCloseTo(marquee.numOffset, 0)
  expect(filled.numText).toBe('45%')
})

test('紧凑进度组：112px 槽，百分比恒占（左），数字出现条宽不变', async ({ page }) => {
  await page.goto('/e2e/fixtures/progress-group.html')
  await expect(page.locator('[data-group="compact-marquee"]')).toBeVisible()

  const marquee = await groupMetrics(page, 'compact-marquee')
  const filled = await groupMetrics(page, 'compact-percent')

  // 112px 槽：百分比 32 + 间距 6 + 条 74（条右缘贴槽右缘）
  expect(marquee.groupWidth).toBeCloseTo(112, 0)
  expect(marquee.barWidth).toBeCloseTo(74, 0)
  expect(marquee.barOffset).toBeCloseTo(38, 0)
  expect(marquee.numOffset).toBeCloseTo(0, 0)
  expect(marquee.reserved).toBeCloseTo(0, 0)
  expect(marquee.numText).toBe('')

  // 数字出现：槽宽 / 条宽 / 条起点全部不变（% 槽恒占，无宽度跳变）
  expect(filled.groupWidth).toBeCloseTo(marquee.groupWidth, 0)
  expect(filled.barWidth).toBeCloseTo(marquee.barWidth, 0)
  expect(filled.barOffset).toBeCloseTo(marquee.barOffset, 0)
  expect(filled.numText).toBe('42%')
})
