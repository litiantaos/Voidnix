import { test, expect, type Page } from '@playwright/test'

// archive 扩展布局与交互回归：mock 数据经 CustomEvent 投递进入解压/压缩模式。
//
// 回归锚点 1（布局）：BaseButton 标签必须走默认插槽——`:label` prop 不存在（fallthrough
// 静默忽略），slot 缺席触发 isIconOnly() 的 icon-only chip 分支（w-7 + 无内容），在 auto
// 高度上下文中高度解析失控（实测 384px），把所在行撑到 392px（「纵向很高很散」根因）。
// 回归锚点 2（交互）：与 video / image 同构——已选清单在 soft-card 面板，主操作与进度归
// 「文件」行尾，任务名归面板标题（docs/design.md「处理态」）；密码经弹窗两次输入设置。

const ARCHIVE_ENTRIES = [
  { path: 'readme.md', kind: 'file', size: 1024 },
  { path: 'src/main.rs', kind: 'file', size: 2048 },
  { path: 'src/lib.rs', kind: 'file', size: 4096 },
  { path: 'assets/', kind: 'dir', size: 0 },
  { path: 'assets/logo.png', kind: 'file', size: 102400 },
]

async function mockAndOpen(page: Page, options: { encrypted?: boolean } = {}) {
  await page.addInitScript(
    ({ entries, encrypted }) => {
      let cbId = 0
      ;(window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
        // Channel 构造需要 transformCallback（本 spec 只断言 invoke 入参，不消费进度事件）
        transformCallback: () => ++cbId,
        invoke: async (cmd: string, args: Record<string, unknown>) => {
          if (cmd === 'archive_inspect')
            return {
              path: '/tmp/demo/demo-project.zip',
              format: 'zip',
              entries,
              totalSize: 107568,
              encrypted,
              truncated: false,
            }
          if (cmd === 'archive_extract') {
            const w = window as unknown as { __extractCalls?: Record<string, unknown>[] }
            w.__extractCalls = [...(w.__extractCalls ?? []), args]
            return { outputDir: '/tmp/demo/demo-project', fileCount: 5, skippedUnsafe: 0 }
          }
          if (cmd === 'archive_preview')
            return { payload: { type: 'text', content: '# Demo\nhello archive' }, truncated: false }
          if (cmd === 'pick_files') {
            ;(window as unknown as Record<string, unknown>).__pickFilesArgs = args
            return []
          }
          if (cmd === 'plugin:store|get')
            return args?.key === 'onboarded' ? [true, true] : [null, false]
          return null
        },
        metadata: {
          currentWindow: { label: 'main' },
          currentWebview: { windowLabel: 'main', label: 'main' },
        },
      }
    },
    { entries: ARCHIVE_ENTRIES, encrypted: options.encrypted ?? false },
  )
  await page.goto('/')
  await page.waitForSelector('#main-search-input', { timeout: 10000 })
  await page.evaluate(async () => {
    const el = document.querySelector('#app') as HTMLElement & {
      __vue_app__?: { config: { globalProperties: { $pinia?: Record<string, unknown> } } }
    }
    const pinia = el.__vue_app__?.config?.globalProperties?.$pinia
    if (!pinia) throw new Error('pinia not exposed')
    const hits = performance
      .getEntriesByType('resource')
      .map((e) => e.name)
      .filter((n) => n.includes('/src/stores/app.ts'))
    const { useAppStore } = await import(hits[hits.length - 1] ?? '/src/stores/app.ts')
    useAppStore(pinia).setActiveExtension('archive')
  })
}

function dispatch(page: Page, paths: string[]) {
  return page.evaluate((ps) => {
    window.dispatchEvent(new CustomEvent('archive-pending-input-path', { detail: ps }))
  }, paths)
}

/** 最近一次 `pick_files` 的入参快照（回归：压缩选源必须允许选文件夹）。 */
function lastPickerArgs(
  page: Page,
): Promise<{ allowsMultiple?: boolean; canChooseDirectories?: boolean }> {
  return page.evaluate(() => {
    const w = window as unknown as {
      __pickFilesArgs?: { allowsMultiple?: boolean; canChooseDirectories?: boolean }
    }
    return w.__pickFilesArgs ?? {}
  })
}

/** 点开模式行下拉并选择目标模式。 */
async function selectMode(page: Page, label: string) {
  await page.locator('#si-mode [role="combobox"]').click()
  await page.locator('[data-select-dropdown]').getByText(label, { exact: true }).click()
}

test.describe('archive', () => {
  test.beforeEach(async ({ page }) => {
    await mockAndOpen(page)
  })

  test('解压：已选清单面板 + 二级文件树预览', async ({ page }) => {
    await dispatch(page, ['/tmp/demo/demo-project.zip'])
    const panel = page.locator('.archive-view .soft-card')
    await expect(panel).toBeVisible({ timeout: 5000 })
    await expect(panel).toContainText('已选文件')
    await expect(panel).toContainText('demo-project.zip')
    await expect(panel).toContainText('ZIP · 5 个条目 · 105 KB')
    await expect(panel.getByRole('button', { name: '移除文件' })).toBeVisible()

    // 表单四行：模式 / 文件（标题=当前模式，自带主操作）/ 输出目录（并入通用、文件行下方）/ 查看压缩包（高级组末位）
    const options = page.locator('.archive-view [role="option"]')
    await expect(options).toHaveCount(4, { timeout: 5000 })
    const sourceRow = page.locator('#si-source')
    await expect(sourceRow).toContainText('解压')
    // 已选后追加归面板，文件行尾只留「开始」
    await expect(sourceRow.getByRole('button', { name: '选择', exact: true })).toHaveCount(0)
    await expect(sourceRow.getByRole('button', { name: '开始', exact: true })).toBeVisible()
    await expect(panel.getByRole('button', { name: '清空' })).toBeVisible()
    await expect(panel.getByRole('button', { name: '添加' })).toBeVisible()
    const destRow = page.locator('#si-destDir')
    await expect(destRow).toContainText('输出目录')
    await expect(destRow).toContainText('与源文件相同')
    await expect(page.locator('.archive-view .group-header')).toHaveText(['通用', '高级'])
    // 选完压缩包焦点落在文件行（回车即主操作，同 video 源行语义）
    await expect(page.locator('.archive-view .list-focus-row')).toContainText('解压')

    // 回车进入二级文件树：文件行（当前焦点）→ 输出目录 → 查看压缩包
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    const treeOptions = page.locator('.archive-view [role="option"]')
    await expect(treeOptions).toHaveCount(6, { timeout: 5000 })
    await expect(page.getByRole('option', { name: /logo\.png/ })).toBeVisible()
    await expect(page.getByRole('option', { name: /src/ })).toBeVisible()

    // 文件行回车 = 预览（覆盖层出现；搜索框聚焦时空格归输入，回车是主通道）
    await expect(page.locator('.archive-preview-overlay')).toHaveCount(0)
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect(page.locator('.archive-preview-overlay')).toBeVisible({ timeout: 5000 })
    await expect(page.locator('.archive-preview-overlay')).toContainText('# Demo')
    await page.keyboard.press('Escape')
    await expect(page.locator('.archive-preview-overlay')).toHaveCount(0)

    // 顶部搜索栏可输入过滤：输入 logo 后仅剩 logo.png 行
    await page.locator('#main-search-input').fill('logo')
    await expect(treeOptions).toHaveCount(1, { timeout: 5000 })

    // 按钮高度回归锚点：任何按钮 ≤ 40
    const btnHeights = await page.evaluate(() =>
      Array.from(document.querySelectorAll('.archive-view button')).map(
        (b) => b.getBoundingClientRect().height,
      ),
    )
    for (const h of btnHeights) expect(h).toBeLessThanOrEqual(40)
  })

  test('解压多包：整批入清单、逐行元信息、无浏览入口', async ({ page }) => {
    await dispatch(page, ['/tmp/demo/a.zip', '/tmp/demo/b.7z'])
    const panel = page.locator('.archive-view .soft-card')
    await expect(panel).toBeVisible({ timeout: 5000 })
    await expect(panel).toContainText('a.zip')
    await expect(panel).toContainText('b.7z')
    // 每个包各自 inspect（mock 同结果）：两行都带格式 / 条目元信息
    await expect(panel.locator('.py-1')).toHaveCount(2)
    await expect(panel.locator('.py-1').first()).toContainText('ZIP · 5 个条目 · 105 KB')
    // 多选无「查看压缩包」入口（仅单包可浏览），输出目录仍在通用组
    await expect(page.locator('.archive-view .group-header')).toHaveText(['通用'])
    await expect(page.locator('.archive-view [role="option"]')).toHaveCount(3)
  })

  test('空态：通用组内模式 + 文件行（压缩可选文件夹）', async ({ page }) => {
    // 主界面搜索进入（无访达上下文）：单「通用」组 = 模式行（选中解压）+ 文件行（标题=当前模式 + 行尾「选择文件」）
    const modeRow = page.locator('#si-mode')
    await expect(modeRow).toContainText('模式')
    await expect(modeRow).toContainText('解压')
    const sourceRow = page.locator('#si-source')
    await expect(sourceRow).toContainText('解压')
    await expect(sourceRow.getByRole('button', { name: '选择文件', exact: true })).toBeVisible()
    // 文件组已并入通用组：整表只有一个分组标题；空态无已选清单面板
    await expect(page.locator('.archive-view .group-header')).toHaveCount(1)
    await expect(page.locator('.archive-view .group-header')).toHaveText('通用')
    await expect(page.locator('.archive-view .soft-card')).toHaveCount(0)
    await expect(page.getByRole('button', { name: '开始' })).toHaveCount(0)

    // 解压选源：可多选压缩包，不允许目录
    await page.getByRole('button', { name: '选择文件', exact: true }).click()
    expect(await lastPickerArgs(page)).toMatchObject({ allowsMultiple: true })
    expect((await lastPickerArgs(page)).canChooseDirectories).toBe(false)

    // 切「压缩」：多选 + 允许选文件夹（源可以是目录）
    await selectMode(page, '压缩')
    await page.getByRole('button', { name: '选择文件', exact: true }).click()
    expect(await lastPickerArgs(page)).toMatchObject({ allowsMultiple: true })
    expect((await lastPickerArgs(page)).canChooseDirectories).toBe(true)

    // 文件行回车 = 与行尾按钮同动作（picker mock 返回空，仍保持空态）
    await page.evaluate(() => (document.activeElement ?? {}).blur?.())
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect(page.getByRole('button', { name: '选择文件', exact: true })).toBeVisible()
    expect((await lastPickerArgs(page)).canChooseDirectories).toBe(true)
  })

  test('压缩：清单面板 + 文件行主操作 + 密码弹窗两次输入', async ({ page }) => {
    await dispatch(page, ['/tmp/demo/报告.pdf', '/tmp/demo/图/截图.png'])
    const panel = page.locator('.archive-view .soft-card')
    await expect(panel).toBeVisible({ timeout: 5000 })

    // 面板：标题 + 数量 + 两行清单 + 清空 / 添加（清单顺序即入包顺序）
    await expect(panel).toContainText('已选文件')
    await expect(panel).toContainText('报告.pdf')
    await expect(panel).toContainText('截图.png')
    await expect(panel.getByRole('button', { name: '清空' })).toBeVisible()
    await expect(panel.getByRole('button', { name: '添加' })).toBeVisible()
    await expect(panel.getByRole('button', { name: '移除文件' })).toHaveCount(2)
    // 「添加」= 多选文件 / 文件夹（与空态文件行「选择」同口径）
    await panel.getByRole('button', { name: '添加' }).click()
    expect(await lastPickerArgs(page)).toMatchObject({ allowsMultiple: true })
    expect((await lastPickerArgs(page)).canChooseDirectories).toBe(true)

    // 表单：通用（模式 / 名称 / 文件 / 输出目录）+ 参数（格式 / 级别 / 密码）+ 过滤
    await expect(page.locator('.archive-view .group-header')).toHaveText(['通用', '参数', '过滤'])
    const sourceRow = page.locator('#si-source')
    await expect(sourceRow).toContainText('压缩')
    await expect(sourceRow.getByRole('button', { name: '选择', exact: true })).toHaveCount(0)
    await expect(sourceRow.getByRole('button', { name: '开始', exact: true })).toBeVisible()
    const destRow = page.locator('#si-destDir')
    await expect(destRow).toContainText('输出目录')
    await expect(destRow).toContainText('与源文件相同')
    await expect(destRow.getByRole('button', { name: '选择', exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: '选择目录' })).toHaveCount(0)
    await expect(page.getByText('归档名称')).toBeVisible()
    // 归档名称输入框固定 480 宽靠右（行尾默认按内容收放，右缘与行尾齐平；内层 input 扣壳内边距约 456）
    const nameInput = await page.locator('#si-name input').boundingBox()
    const nameRow = await page.locator('#si-name').boundingBox()
    expect(nameInput!.width).toBeGreaterThan(440)
    expect(nameInput!.width).toBeLessThan(500)
    const nameField = await page.locator('#si-name .ui-input').boundingBox()
    expect(Math.abs(nameRow!.x + nameRow!.width - (nameField!.x + nameField!.width))).toBeLessThan(
      20,
    )
    await expect(page.getByText('压缩级别')).toBeVisible()
    await expect(page.getByText('过滤系统垃圾文件')).toBeVisible()
    await expect(page.getByText('过滤隐藏文件')).toBeVisible()
    // 任务行已撤销：9 行各带图标井，任务名不再占列表行
    await expect(page.locator('.archive-view [role="option"]')).toHaveCount(9)
    await expect(page.locator('.archive-view [role="option"] .fill-mist')).toHaveCount(9)
    await expect(page.getByText('创建压缩包')).toHaveCount(0)
    // 仅名称一个输入框（密码行是按钮非输入框）
    expect(await page.locator('.archive-view input').count()).toBe(1)
    // 清单不进列表行：第二项只在面板出现
    await expect(page.getByRole('option', { name: /截图\.png/ })).toHaveCount(0)

    // 密码行回车 = 打开弹窗（键盘可达性，与行尾按钮同动作）；
    // 在任何 BaseSelect 交互前执行——select 收起后残留聚焦的控件会让列表键盘让位
    // 选完来源焦点在文件行：文件 → 输出目录 → 格式 → 级别 → 密码
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await expect(page.locator('[role="dialog"]')).toBeVisible()
    await page.keyboard.press('Escape')

    // 级别预设三档（点当前值展开 BaseSelect）
    await expect(page.getByText('标准')).toBeVisible()
    await page.getByText('标准').click()
    await expect(page.getByText('最快')).toBeVisible()
    await expect(page.getByText('最小')).toBeVisible()
    await page.keyboard.press('Escape')

    // 密码弹窗：两次输入；不一致报错，一致后行尾按钮变「已设置」
    await expect(page.getByRole('button', { name: '未加密' })).toBeVisible()
    await page.getByRole('button', { name: '未加密' }).click()
    await expect(page.locator('[role="dialog"]')).toBeVisible()
    await page.locator('[role="dialog"] input').first().fill('pw')
    await page.locator('[role="dialog"] input').nth(1).fill('pw2')
    await page.getByRole('dialog').getByRole('button', { name: '确定' }).click()
    await expect(page.getByText('两次输入不一致')).toBeVisible()
    await page.locator('[role="dialog"] input').nth(1).fill('pw')
    await page.getByRole('dialog').getByRole('button', { name: '确定' }).click()
    await expect(page.getByRole('button', { name: '已设置' })).toBeVisible()

    // 多文件切「解压」：拒绝并留在压缩（清单与参数保持现场）
    await selectMode(page, '解压')
    await expect(page.locator('#si-mode')).toContainText('压缩')
    await expect(page.locator('.archive-view [role="option"]')).toHaveCount(9)
    await expect(page.locator('.archive-view .soft-card')).toContainText('报告.pdf')

    // 按钮高度回归锚点
    const btnH = await page.evaluate(() => {
      const b = document.querySelector('.archive-view button') as HTMLElement
      return b.getBoundingClientRect().height
    })
    expect(btnH).toBeLessThanOrEqual(40)
  })

  test.describe('加密包', () => {
    test.beforeEach(async ({ page }) => {
      await mockAndOpen(page, { encrypted: true })
    })

    test('解压：轮到加密包弹密码，输入后带密码继续', async ({ page }) => {
      await dispatch(page, ['/tmp/demo/demo-project.zip'])
      const panel = page.locator('.archive-view .soft-card')
      await expect(panel).toContainText('demo-project.zip', { timeout: 5000 })

      await page.locator('#si-source').getByRole('button', { name: '开始', exact: true }).click()
      const dialog = page.locator('[role="dialog"]')
      await expect(dialog).toBeVisible()
      // 空密码不提交：确定禁用
      await expect(dialog.getByRole('button', { name: '确定' })).toBeDisabled()

      // 逐字符输入（弹窗重渲染不得吞焦点 / 值）
      await dialog.locator('input').click()
      await dialog.locator('input').pressSequentially('secret')
      await expect(dialog.getByRole('button', { name: '确定' })).toBeEnabled()
      await dialog.getByRole('button', { name: '确定' }).click()
      await expect(dialog).toHaveCount(0)

      const calls = await page.evaluate(
        () =>
          (window as unknown as { __extractCalls?: { request?: { password?: string } }[] })
            .__extractCalls ?? [],
      )
      expect(calls[0]?.request?.password).toBe('secret')
    })
  })

  test('模式切换：单包解压 / 压缩往返保留清单', async ({ page }) => {
    await dispatch(page, ['/tmp/demo/demo-project.zip'])
    const panel = page.locator('.archive-view .soft-card')
    await expect(panel).toContainText('ZIP · 5 个条目 · 105 KB', { timeout: 5000 })

    // 解压 → 压缩：同一清单复用为压缩源，压缩参数组展开
    await selectMode(page, '压缩')
    await expect(page.locator('.archive-view .group-header')).toHaveText(['通用', '参数', '过滤'])
    await expect(page.locator('#si-format')).toBeVisible()
    await expect(page.locator('.archive-view .soft-card')).toContainText('demo-project.zip')

    // 压缩 → 解压：单包合法，重新 inspect 后解压参数与包元信息回归
    await selectMode(page, '解压')
    await expect(page.locator('#si-destDir')).toContainText('与源文件相同', { timeout: 5000 })
    await expect(page.locator('.archive-view .soft-card')).toContainText('ZIP · 5 个条目 · 105 KB')
    await expect(page.locator('#si-browse')).toBeVisible()
  })
})
