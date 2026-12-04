import { test, expect } from '@playwright/test'
import { LIMITS } from '../../src/runtime/constants'

// 用于强制 LRU 驱逐 notes 的扩展入口（多于 KeepAlive 上限即可；取 id 精确匹配）
const EVICT_KEYWORDS = [
  '/translate',
  '/image',
  '/agent',
  '/clipboard',
  '/proxy',
  '/finder-ext',
  '/homebrew',
  '/video',
  '/system-status',
  '/awake',
  '/clean-mode',
  '/window-manager',
  '/zsh-autosuggestions',
  '/ai-providers',
  '/ai-gateway',
  '/screenshot',
  '/archive',
]

// notes 动效编辑器:渲染层结构 / 逐字进场 / ghost 离场 / 光标状态机 / IME / 选区。
// 纯浏览器环境(Vite dev server),动效以 class 状态断言(时序窗口内捕获)。
test.describe('notes 记事本', () => {
  test.beforeEach(async ({ page }) => {
    await page.goto('/')
    await page.waitForSelector('#main-search-input', { timeout: 10000 })
    const input = page.locator('#main-search-input')
    await input.fill('/notes')
    await page.waitForTimeout(200)
    // 扩展入口(kind=extension)回车 → 框架激活 notes
    await input.press('Enter')
    await expect(page.locator('.notes-layer')).toBeVisible({ timeout: 5000 })
  })

  test('空态 placeholder 与光标定位点击', async ({ page }) => {
    await expect(page.locator('.notes-ph')).toBeVisible()
    // 输入区壳:ui-field 面类 + panel 圆角
    await expect(page.locator('.notes-box.ui-field.radius-panel')).toBeVisible()
    // 点击渲染层 → textarea 聚焦 → 光标亮起
    await page.locator('.notes-layer').click()
    await expect(page.locator('.caret-on')).toBeVisible()
    // 光标在内容原点(空文本,行首)= 渲染层 p-3 内衬偏移
    const left = await page.locator('.caret').evaluate((el) => parseFloat(el.style.left))
    expect(left).toBe(12)
  })

  test('逐字输入:字符渲染 + 进场动画落地清理 + 光标右移', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('hi')
    const chars = page.locator('.notes-layer .ch')
    await expect(chars).toHaveCount(2)
    // 动画窗口内捕获进场标记;每字带伪随机微旋转注入(--rot,打破同质落定)
    expect(await page.locator('.ch.anim').count()).toBeGreaterThan(0)
    const rot = await page
      .locator('.ch.anim')
      .first()
      .evaluate((el) => el.style.getPropertyValue('--rot'))
    expect(rot).toMatch(/^-?\d+(\.\d+)?deg$/)
    // 动画结束清理(inline-block → inline 断词回归)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 光标随输入右移
    const left = await page.locator('.caret').evaluate((el) => parseFloat(el.style.left))
    expect(left).toBeGreaterThan(4)
    // IME 锚:textarea 壳几何镜像渲染层(候选栏定位依据 = 壳内原生 caret 几何)——
    // 盒重合 + 滚动同步 + 换行重合(scrollHeight 相等即内部行数与渲染层一致)
    const anchor = await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const tr = ta.getBoundingClientRect()
      const lr = layer.getBoundingClientRect()
      return {
        dx: tr.left - lr.left,
        dy: tr.top - lr.top,
        dw: tr.width - lr.width,
        scrollSync: ta.scrollTop === layer.scrollTop,
        wrapMatch: ta.scrollHeight === layer.scrollHeight,
      }
    })
    expect(Math.abs(anchor.dx)).toBeLessThan(1)
    expect(Math.abs(anchor.dy)).toBeLessThan(1)
    expect(Math.abs(anchor.dw)).toBeLessThan(1)
    expect(anchor.scrollSync).toBe(true)
    expect(anchor.wrapMatch).toBe(true)
  })

  test('光标垂直稳定:动画态与稳定态字符间测量不跳动', async ({ page }) => {
    await page.locator('.notes-layer').click()
    // 首批输入:anchor 字符处于 inline-block 动画态(rect.top = 行顶)
    await page.keyboard.type('abc')
    await expect(page.locator('.ch')).toHaveCount(3)
    const top1 = await page.locator('.caret').evaluate((el) => el.style.top)
    // 等全部字符动画结束转 inline(rect.top = 字体内容盒顶,基线差来源)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 稳定态继续输入:量化后 top 必须与动画态一致(不垂直跳动、与文字对齐)
    await page.keyboard.type('def')
    const top2 = await page.locator('.caret').evaluate((el) => el.style.top)
    expect(top1).toBe('15px')
    expect(top2).toBe('15px')
  })

  test('光标移动 Q 弹:三段形变含宽度增粗,到位后清空', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('ab')
    // 移动瞬间 caret-core 存在 WAAPI 形变动画(排除 CSS 闪烁),且为三段形变(拉伸→反弹→回正)
    const frames = await page.locator('.caret-core').evaluate((el) =>
      el
        .getAnimations()
        .filter((a) => !(a instanceof CSSAnimation))
        .flatMap((a) => a.effect?.getKeyframes?.() ?? []),
    )
    // 三段形变:两段 scale(拉伸→反弹)+ 尾帧 none 归正
    expect(frames.length).toBeGreaterThanOrEqual(3)
    const scaleFrames = frames.filter((k) => String(k.transform ?? '').includes('scale'))
    expect(scaleFrames.length).toBeGreaterThanOrEqual(2)
    // 横向位移首帧(恒 scaleY 在前):高度压扁(< 1)+ 宽度增粗(≥ 1.5,2px 基宽的可感知变宽)
    const m = String(frames[0]?.transform ?? '').match(/scaleY\(([\d.]+)\) scaleX\(([\d.]+)\)/)
    expect(m).toBeTruthy()
    expect(Number(m![1])).toBeLessThan(1)
    expect(Number(m![2])).toBeGreaterThanOrEqual(1.5)
    // 形变结束后仅剩 CSS 闪烁,无 WAAPI 残留
    await page.waitForTimeout(450)
    const rest = await page
      .locator('.caret-core')
      .evaluate((el) => el.getAnimations().filter((a) => !(a instanceof CSSAnimation)))
    expect(rest).toHaveLength(0)
    // 垂直位置不受形变影响(quantified 网格)
    const top = await page.locator('.caret').evaluate((el) => el.style.top)
    expect(top).toBe('15px')
  })

  test('光标拖尾:位移路径渐隐细条,右移左删各自向新位收缩', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('a')
    const trail = page.locator('.caret-trail').first()
    // 键入(右移):横向拖尾覆盖旧→新路径,origin 在新位端(right)
    const geo = await trail.evaluate((el) => ({
      cls: el.className,
      w: el.offsetWidth,
      h: el.offsetHeight,
      origin: el.style.transformOrigin,
    }))
    expect(geo.cls).toContain('caret-trail-x')
    // 光标全高(18)的运动模糊条,宽 ≥ 位移;渐变方向类 r = 新位在右(旧端透明 → 新端 accent)
    expect(geo.cls).toContain('caret-trail-r')
    expect(geo.w).toBeGreaterThanOrEqual(6)
    expect(geo.h).toBe(18)
    expect(geo.origin).toContain('right')
    // 动画结束自移除,不残留
    await expect(page.locator('.caret-trail')).toHaveCount(0, { timeout: 2000 })
    // 删除(左移):拖尾 origin 在左端(新位)
    await page.keyboard.press('Backspace')
    const origin2 = await page.evaluate(
      () => (document.querySelector('.caret-trail') as HTMLElement)?.style.transformOrigin ?? '',
    )
    expect(origin2).toContain('left')
    await expect(page.locator('.caret-trail')).toHaveCount(0, { timeout: 2000 })
  })

  test('上下键行导航:按渲染层行移动,即时匹配最近列', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('aaa')
    await page.keyboard.press('Enter')
    await page.keyboard.type('bbbbb')
    await expect(page.locator('.ch')).toHaveCount(9, { timeout: 3000 }) // 含换行符
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    const caret = page.locator('.caret')
    // 末尾:第二行
    expect(await caret.evaluate((el) => el.style.top)).toBe('39px')
    const xBottom = await caret.evaluate((el) => parseFloat(el.style.left))
    // 上:到第一行(当前列超出行宽,落第一行行尾)
    await page.keyboard.press('ArrowUp')
    expect(await caret.evaluate((el) => el.style.top)).toBe('15px')
    const xTop = await caret.evaluate((el) => parseFloat(el.style.left))
    expect(xTop).toBeLessThan(xBottom)
    // 首行再上:文档首
    await page.keyboard.press('ArrowUp')
    expect(await caret.evaluate((el) => parseFloat(el.style.left))).toBe(12)
    // 回第一行行尾后下:以当前列即时匹配第二行最近位置,不记忆原列
    await page.keyboard.press('Meta+ArrowRight')
    await page.keyboard.press('ArrowDown')
    expect(await caret.evaluate((el) => el.style.top)).toBe('39px')
    const xBack = await caret.evaluate((el) => parseFloat(el.style.left))
    expect(Math.abs(xBack - xTop)).toBeLessThan(5)
    // Cmd+Left/Right:行首/行尾
    await page.keyboard.press('Meta+ArrowLeft')
    expect(await caret.evaluate((el) => parseFloat(el.style.left))).toBe(12)
    await page.keyboard.press('Meta+ArrowRight')
    const xEnd = await caret.evaluate((el) => parseFloat(el.style.left))
    expect(Math.abs(xEnd - xBottom)).toBeLessThan(1)
  })

  test('中间输入:FLIP 期间换行结构不闪变(换行符不 inline-block 化)', async ({ page }) => {
    await page.locator('.notes-layer').click()
    // 两行文本,光标置于第一行中间
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = 'first line\nsecond line'
      ta.dispatchEvent(new Event('input', { bubbles: true }))
      ta.setSelectionRange(5, 5)
      ta.dispatchEvent(new Event('select', { bubbles: true }))
    })
    await page.waitForTimeout(400)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 行位量化断言:offsetTop 含 inline(+4 半行距)/inline-block(0)盒语义差,
    // FLIP 防回归的实质是「行不闪变」,取整行网格(12 = 渲染层 p-3 内衬,行网格
    // 自内容原点起)
    const secondRow = async (ti: number) =>
      page.evaluate((idx) => {
        const el = document.querySelector(`.notes-layer .ch[data-ti='${idx}']`)
        return el ? Math.round((el.offsetTop - 12) / 24) : -1
      }, ti)
    // 'first line\nsecond line':second 行首 s 的 ti=11,插入 X 后为 12
    expect(await secondRow(11)).toBe(1)
    // 中间插入触发后缀 FLIP:第二行在 FLIP 进行中必须保持原行位
    //(\n 被 inline-block 化会使其换行失效,后续文本瞬间并作一行、清理后才恢复)
    await page.keyboard.type('X')
    await page.waitForTimeout(40)
    expect(await secondRow(12)).toBe(1)
    await page.waitForTimeout(400)
    expect(await secondRow(12)).toBe(1)
  })

  test('FLIP 位移垂直分量恒零(视觉盒测量基元)', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('abcdef')
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 字形视觉盒用 Range 测(裸 gBCR 随盒语义漂移:inline 给字形盒、inline-block 给边框盒)
    const charTop = (ti: number) =>
      page.evaluate((idx) => {
        const el = document.querySelector(`.notes-layer .ch[data-ti='${idx}']`) as HTMLElement
        if (!el) return NaN
        const r = document.createRange()
        r.selectNodeContents(el)
        return r.getBoundingClientRect().top
      }, ti)
    const before = await charTop(5)
    // 光标移到中间删 'd',后缀 e/f FLIP 滑入
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('Backspace')
    await page.waitForTimeout(40)
    // FLIP 进行中(gBCR 含 transform):后缀字符垂直位置必须与静止时一致
    // (若按 offsetTop 盒语义测量,inline→inline-block 切换引入 4px 垂直漂移)
    expect(await charTop(4)).toBe(before)
    await page.waitForTimeout(400)
    expect(await charTop(4)).toBe(before)
  })

  test('连续删除无幽灵字符(ghost 飘散中再 diff)', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('abcd')
    // 快速连续删除:第一次的 ghost 还在飘散(210ms 窗口)时第二次 diff
    // 不得错抓 ghost 致真实被删字符逃逸为不可编辑的幽灵
    await page.keyboard.press('Backspace')
    await page.waitForTimeout(60)
    await page.keyboard.press('Backspace')
    await expect(page.locator('.ch')).toHaveCount(2, { timeout: 3000 })
    const ghostly = await page.locator('.ch:not(.ghost):not([data-ti])').count()
    expect(ghostly).toBe(0)
    const value = await page
      .locator('.notes-input')
      .evaluate((el) => (el as HTMLTextAreaElement).value)
    expect(value).toBe('ab')
  })

  test('中间插入光标与内容同位(FLIP 进行中测量不被污染)', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('abcd')
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.press('ArrowLeft')
    await page.keyboard.type('X') // abXcd,光标应在 X 后 = 'c'(ti=3)左缘
    await page.waitForTimeout(30) // FLIP 滑移进行中
    const aligned = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const caret = document.querySelector('.caret') as HTMLElement
      const c = layer.querySelector(".ch[data-ti='3']") as HTMLElement
      return Math.abs(parseFloat(caret.style.left) - c.offsetLeft) < 1
    })
    expect(aligned).toBe(true)
  })

  test('删除:ghost 离场 + 字符回收', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('ab')
    await expect(page.locator('.ch')).toHaveCount(2)
    await page.keyboard.press('Backspace')
    // ghost 窗口内捕获离场标记;行盒高须取被删字符内容盒实测(--gh 注入,
    // 硬编码行高在 WKWebView 下因字体 metrics 差异把字形顶出行盒,呈整体偏上)
    const ghost = page.locator('.ch.ghost').first()
    await expect(ghost).toBeVisible({ timeout: 1000 })
    const ghostLh = await ghost.evaluate((el) => parseFloat(getComputedStyle(el).lineHeight))
    expect(ghostLh).toBeGreaterThan(0)
    expect(ghostLh).toBeLessThan(20)
    // ghost 到期回收,存活字符归位
    await expect(page.locator('.ch')).toHaveCount(1, { timeout: 3000 })
    await expect(page.locator('.ch.ghost')).toHaveCount(0)
  })

  test('IME 拼音全程动画:字母逐个弹入,提交时汉字弹入', async ({ page }) => {
    await page.locator('.notes-layer').click()
    const type = (v: string) =>
      page.evaluate((val) => {
        const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
        ta.value = val
        ta.dispatchEvent(new Event('input', { bubbles: true }))
      }, v)
    // 拼音组合阶段:字母逐个输入,每个都带进场动画(组合下划线)
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.dispatchEvent(new CompositionEvent('compositionstart'))
    })
    await type('n')
    expect(await page.locator('.ch.anim').count()).toBe(1)
    await type('ni')
    await expect(page.locator('.ch')).toHaveCount(2)
    await type('nihao')
    await expect(page.locator('.ch')).toHaveCount(5)
    expect(await page.locator('.ch.comp').count()).toBe(5)
    // 提交:字母段整体替换为汉字(先 input 后 compositionend,WebKit 时序)
    await type('你好')
    // 汉字弹入动画(200ms 窗口内立即断言;字母 ghost 飘散中)
    expect(await page.locator('.ch.anim').count()).toBe(2)
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.dispatchEvent(new CompositionEvent('compositionend'))
    })
    await expect(page.locator('.ch')).toHaveCount(2, { timeout: 3000 })
    await expect(page.locator('.ch.comp')).toHaveCount(0, { timeout: 3000 })
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    const text = await page.locator('.notes-layer').evaluate((el) => el.textContent)
    expect(text).toContain('你好')
  })

  test('全选:选区高亮 + 光标隐藏,取消选区恢复', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('sel')
    await expect(page.locator('.ch')).toHaveCount(3)
    await page.keyboard.press('Meta+a')
    await expect(page.locator('.ch.sel')).toHaveCount(3)
    // 选区存在时光标隐藏
    await expect(page.locator('.caret-on')).toHaveCount(0)
    await page.keyboard.press('ArrowRight')
    await expect(page.locator('.ch.sel')).toHaveCount(0)
    await expect(page.locator('.caret-on')).toBeVisible()
  })

  test('拖选:按住拖动建立选区,前反向方向正确,高亮随动,松手保持', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('abcdef')
    await expect(page.locator('.ch')).toHaveCount(6)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 拖选起止点:字符左缘内 1px(命中 startOffset 0,cp 确定性落点)
    const pts = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const at = (ti: number) => {
        const el = layer.querySelector(`.ch[data-ti='${ti}']`) as HTMLElement
        const r = el.getBoundingClientRect()
        return { x: r.left + 1, y: r.top + r.height / 2 }
      }
      return { from: at(1), to: at(4) }
    })
    // 前向拖选:锚在左,选区 [1,4)
    await page.mouse.move(pts.from.x, pts.from.y)
    await page.mouse.down()
    await page.mouse.move(pts.to.x, pts.to.y, { steps: 6 })
    await page.mouse.up()
    const fwd = await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      return { s: ta.selectionStart, e: ta.selectionEnd, d: ta.selectionDirection }
    })
    expect(fwd).toMatchObject({ s: 1, e: 4, d: 'forward' })
    await expect(page.locator('.ch.sel')).toHaveCount(3)
    await expect(page.locator('.caret-on')).toHaveCount(0)
    // 反向拖选:活动端在锚左侧,方向 backward,选区范围不变
    await page.mouse.move(pts.to.x, pts.to.y)
    await page.mouse.down()
    await page.mouse.move(pts.from.x, pts.from.y, { steps: 6 })
    await page.mouse.up()
    const back = await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      return { s: ta.selectionStart, e: ta.selectionEnd, d: ta.selectionDirection }
    })
    expect(back).toMatchObject({ s: 1, e: 4, d: 'backward' })
    await expect(page.locator('.ch.sel')).toHaveCount(3)
  })

  test('拖选越缘自动滚动:长文拖出层底,选区随滚动扩展到视口外', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = Array.from({ length: 40 }, (_, i) => `line${i}`).join('\n')
      ta.dispatchEvent(new Event('input', { bubbles: true }))
      ta.setSelectionRange(0, 0)
      ta.dispatchEvent(new Event('select', { bubbles: true }))
    })
    await page.waitForTimeout(400)
    // 从首行拖到层底下方 40px 并按住:自动滚动持续驱动,选区端点追到滚动露出的内容
    const box = await page.locator('.notes-layer').boundingBox()
    expect(box).toBeTruthy()
    await page.mouse.move(box!.x + 20, box!.y + 8)
    await page.mouse.down()
    await page.mouse.move(box!.x + 20, box!.y + box!.height + 40, { steps: 10 })
    await page.waitForTimeout(700)
    await page.mouse.up()
    const state = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      return { scrollTop: layer.scrollTop, selEnd: ta.selectionEnd }
    })
    expect(state.scrollTop).toBeGreaterThan(0)
    // 40 行 fixture 全文 239 字符,选区须显著越过初始视口(自动滚动扩展的证据)
    expect(state.selEnd).toBeGreaterThan(160)
  })

  test('IME 锚随输入区滚动:壳镜像层盒 + 软换行重合,滚动即时同步', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      // 长行软换行夹具:壳内换行须与渲染层逐行重合(wrap=off 旧方案的内部逻辑行
      // 与渲染层软换行行数错位,中段 caret 行号错位即候选栏漂移,末行靠钳制碰巧正确)
      ta.value = `${'长'.repeat(120)}\n${Array.from({ length: 20 }, (_, i) => `line${i}`).join('\n')}`
      ta.dispatchEvent(new Event('input', { bubbles: true }))
      // 光标落软换行段中部(非末行)
      ta.setSelectionRange(80, 80)
      ta.dispatchEvent(new Event('select', { bubbles: true }))
    })
    await page.waitForTimeout(400)
    const state = await page.evaluate(async () => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const box = () => {
        const tr = ta.getBoundingClientRect()
        const lr = layer.getBoundingClientRect()
        return { dx: tr.left - lr.left, dy: tr.top - lr.top }
      }
      // scrollHeight 相等 = 壳内行数与渲染层一致(换行逐行重合的数值代理)
      const before = { ...box(), wrapDiff: ta.scrollHeight - layer.scrollHeight }
      layer.scrollTop = 40 // 滚动且不发任何输入/选区事件
      await new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)))
      return { ...before, after: { ...box(), scrollSync: ta.scrollTop === layer.scrollTop } }
    })
    // 盒重合 + 换行重合:内部 caret 布局位 == caretPos,中段不再随折行差漂移
    expect(Math.abs(state.dx)).toBeLessThan(1)
    expect(Math.abs(state.dy)).toBeLessThan(1)
    expect(Math.abs(state.wrapDiff)).toBeLessThanOrEqual(2)
    // 滚动即时同步镜像(scroll 事件内,不等下一次输入)
    expect(Math.abs(state.after.dx)).toBeLessThan(1)
    expect(Math.abs(state.after.dy)).toBeLessThan(1)
    expect(state.after.scrollSync).toBe(true)
  })

  test('点击定位:点击行中偏右处光标落到字符间', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.keyboard.type('abcdef')
    await expect(page.locator('.ch')).toHaveCount(6)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 点击渲染层中部(首行中线,避开 p-3 内衬 gutter) → 光标 cp 偏移 > 0 且 < 6
    const box = await page.locator('.notes-layer').boundingBox()
    expect(box).toBeTruthy()
    await page.mouse.click(box!.x + box!.width / 2, box!.y + 20)
    const left = await page.locator('.caret').evaluate((el) => parseFloat(el.style.left))
    expect(left).toBeGreaterThan(14)
    expect(left).toBeLessThan(70)
    // 光标处继续输入落在中部而非末尾(滤除 head 行首零宽探针的 ZWSP)
    await page.keyboard.type('X')
    const text = await page
      .locator('.notes-layer')
      .evaluate((el) => el.textContent.replace(/\u200B/g, ''))
    expect(text).toMatch(/^abcX?d/)
  })

  test('批量粘贴不产生逐字动画风暴:静态直更,秒级落定(长文不再分钟级卡死)', async ({ page }) => {
    // 回归锚:批量新增(> POP_MAX_ADDED)不走逐字 pop——animationend 逐字符清理
    // 触发全列表重渲染,千字级 stagger 是 O(字符数 × 文档长) 的渲染平方项
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = '一'.repeat(1000)
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    // 1s 内千字全部落位(修复前 animationend 风暴使渲染拖到 3s+)
    await expect(page.locator('.ch')).toHaveCount(1000, { timeout: 1000 })
    // 静态直更:无逐字进场标记
    await expect(page.locator('.ch.anim')).toHaveCount(0)
    await expect(page.locator('.caret-on')).toBeVisible()

    // 长文档(数万字)上粘贴 800 字:动画档内新增超 pop 上限,须秒级完成
    const doc50k = Array.from({ length: 2000 }, (_, i) => `第${i}行内容填充文本，`).join('\n')
    await page.evaluate((v) => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = v
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    }, doc50k)
    await page.waitForTimeout(600)
    const expected = await page.evaluate((v) => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = v + '一'.repeat(800)
      ta.setSelectionRange(v.length, v.length)
      ta.dispatchEvent(new Event('input', { bubbles: true }))
      return Array.from(ta.value).length
    }, doc50k)
    // 修复前此场景 ~2 分钟(animationend × 全列表渲染);3s 上限含 CI 机器浮动余量
    await expect(page.locator('.ch')).toHaveCount(expected, { timeout: 3000 })
    await expect(page.locator('.ch.anim')).toHaveCount(0)
    await expect(page.locator('.caret-on')).toBeVisible()
  })

  test('设置子视图:入口与快捷键配置项', async ({ page }) => {
    // 搜索栏右侧设置按钮 → config 子视图
    await page.locator('button:has(.i-ri-settings-3-line)').click()
    await page.waitForTimeout(200)
    await expect(page.locator('.notes-layer')).toHaveCount(0) // mainView 让位
    // BaseSettingsList 渲染:快捷键项 + 清空项
    await expect(page.getByText('快捷键', { exact: true })).toBeVisible({ timeout: 5000 })
    await expect(page.getByText('清空内容')).toBeVisible()
    // 再点设置按钮(激活态 fill 图标)返回正文视图
    await page.locator('button:has(.i-ri-settings-3-fill)').click()
    await page.waitForTimeout(200)
    await expect(page.locator('.notes-layer')).toBeVisible({ timeout: 5000 })
  })

  test('长文滚动跟随:输入区内部滚动,光标行保持可视', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = Array.from({ length: 40 }, (_, i) => `line${i}`).join('\n')
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await page.waitForTimeout(500)
    // 光标跳到文末(Cmd+Down 原生文档尾导航):渲染层自身滚动跟随到光标行(固定窗高)
    await page.keyboard.press('Meta+ArrowDown')
    await page.waitForTimeout(100)
    const state = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const caret = document.querySelector('.caret') as HTMLElement
      const cr = caret.getBoundingClientRect()
      const lr = layer.getBoundingClientRect()
      // 文档序在 notes-layer 之前的 .overflow-y-auto = ContentView 页面级容器
      const page = document.querySelector('.overflow-y-auto') as HTMLElement
      return {
        scrollTop: layer.scrollTop,
        inView: cr.bottom <= lr.bottom + 1 && cr.top >= lr.top - 1,
        pageScroll: page.scrollTop,
      }
    })
    // 渲染层内部滚动消化长文,页面级容器不滚
    expect(state.scrollTop).toBeGreaterThan(0)
    expect(state.inView).toBe(true)
    expect(state.pageScroll).toBe(0)
  })

  test('长文本降级:超阈值仍有渲染与光标', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = 'x'.repeat(1500)
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await expect(page.locator('.ch')).toHaveCount(1500)
    // 降级路径无进场动画标记
    await expect(page.locator('.ch.anim')).toHaveCount(0)
    await expect(page.locator('.caret-on')).toBeVisible()
  })

  test('长文编辑仍有动效:门槛按单次编辑规模,非文档长度', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = 'x'.repeat(1500)
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await expect(page.locator('.ch')).toHaveCount(1500)
    await expect(page.locator('.ch.anim')).toHaveCount(0)
    // 键入:单字符编辑照常 pop 进场
    await page.keyboard.type('a')
    await expect(page.locator('.ch.anim')).toHaveCount(1)
    await expect(page.locator('.ch.anim')).toHaveCount(0, { timeout: 3000 })
    // 删除:照常 ghost 离场
    await page.keyboard.press('Backspace')
    await expect(page.locator('.ch.ghost')).toHaveCount(1)
    await expect(page.locator('.ch')).toHaveCount(1500, { timeout: 3000 })
  })

  test('长文中段回车:编辑行逐字符 FLIP + 尾块单元素整体平移', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = Array.from({ length: 30 }, (_, i) => `第${i}行内容填充,`.repeat(8)).join('\n')
      ta.dispatchEvent(new Event('input', { bubbles: true }))
      // 光标落文档中部(约第 12 行行内)
      ta.setSelectionRange(800, 800)
      ta.dispatchEvent(new Event('select', { bubbles: true }))
    })
    await page.waitForTimeout(400)
    // 深部参照字符(尾块内):回车后 ti 整体 +1
    const deepTopBefore = await page.evaluate(
      () => (document.querySelector(".notes-layer .ch[data-ti='2000']") as HTMLElement).offsetTop,
    )
    await page.keyboard.press('Enter')
    await page.waitForTimeout(40) // 过渡进行中
    const mid = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const tail = document.querySelector('.flow-tail') as HTMLElement
      // 逐字符过渡进行中 inline transform 已清空(过渡由 transition 插值),以 getAnimations 计
      let moving = 0
      for (const el of layer.querySelectorAll('.ch')) {
        if (el.getAnimations().length > 0) moving++
      }
      return { moving, tailGlide: tail.getAnimations().some((a) => a instanceof CSSTransition) }
    })
    // 尾块滑移期间 transform 使其成为内部字符 offsetParent,位置断言须待落定
    await page.waitForTimeout(400)
    const state = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const deep = document.querySelector(".notes-layer .ch[data-ti='2001']") as HTMLElement
      return { deepTop: deep.offsetTop, chCount: layer.querySelectorAll('.ch').length }
    })
    // 逐字符动画限编辑行区(≤200);下方全量行由尾块单过渡整体平移(无接缝、O(1))
    expect(mid.moving).toBeLessThanOrEqual(200)
    expect(mid.tailGlide).toBe(true)
    expect(state.deepTop).toBe(deepTopBefore + 24)
    // 原文 2109 字符(2080 内容 + 29 换行),回车后 2110
    expect(state.chCount).toBe(2110)
  })

  test('长文恢复:重挂载停在顶部,光标在开头', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = Array.from({ length: 40 }, (_, i) => `line${i}`).join('\n')
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await expect(page.locator('.ch')).toHaveCount(269)
    const input = page.locator('#main-search-input')
    // 离开 notes 并依次激活足够多的其它扩展视图:KeepAlive 按 LRU 驱逐 notes,
    // 再次进入即全新挂载,走 config 恢复路径(onMounted → initText)。
    // 数量必须超过 LIMITS.maxCachedViews（上限调整时测试自动跟随）。
    expect(EVICT_KEYWORDS.length).toBeGreaterThan(LIMITS.maxCachedViews)
    for (const kw of EVICT_KEYWORDS.slice(0, LIMITS.maxCachedViews + 1)) {
      await input.press('Escape')
      await page.waitForTimeout(200)
      await input.fill(kw)
      await page.waitForTimeout(200)
      await input.press('Enter')
      await page.waitForTimeout(250)
    }
    await input.press('Escape')
    await page.waitForTimeout(200)
    await input.fill('/notes')
    await page.waitForTimeout(200)
    await input.press('Enter')
    await page.locator('.notes-layer').waitFor({ timeout: 5000 })
    await page.waitForTimeout(300)
    const state = await page.evaluate(() => {
      const layer = document.querySelector('.notes-layer') as HTMLElement
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      return {
        chCount: layer.querySelectorAll('.ch').length,
        scrollTop: layer.scrollTop,
        selStart: ta.selectionStart,
      }
    })
    // 长文完整恢复,但停留在顶部、选区在开头(编程置 value 默认选区落文末会滚底)
    expect(state.chCount).toBe(269)
    expect(state.scrollTop).toBe(0)
    expect(state.selStart).toBe(0)
  })

  test('Markdown 预览:渲染正文 / 代码块,与 agent 回复正文同套排版', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      ta.value = '# 标题\n\n正文 **粗体**\n\n```js\nconst a = 1\n```'
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await page.waitForTimeout(400)

    // 搜索栏配件:眼睛按钮切预览
    await page.locator('button:has(.i-ri-eye-line)').click()
    // 激活态:实心眼睛 + accent(与剪贴板收藏按钮同范式,非仅切换视图)
    const toggleIcon = page.locator('[data-search-bar-accessory] button:has(.i-ri-eye-fill) i')
    await expect(toggleIcon).toHaveClass(/i-ri-eye-fill/)
    await expect(toggleIcon).toHaveClass(/text-accent/)
    const body = page.locator('.notes-preview .markdown-body')
    await expect(body).toBeVisible({ timeout: 3000 })
    await expect(body.locator('h1')).toHaveText('标题')
    await expect(body.locator('strong')).toHaveText('粗体')
    await expect(body.locator('.md-code-copy')).toBeVisible()
    // 编辑层整体让位(不是叠加显示)
    await expect(page.locator('.notes-layer')).toBeHidden()
    await expect(page.locator('.caret-on')).toHaveCount(0)

    // 沿用 agent 回复正文的排版:全局 markdown.css + text="sm primary" leading="relaxed"
    // (14px;行高 relaxed 1.625 / markdown-body 1.65,取区间只验「同款宽松行距」)
    const typo = await body.evaluate((el) => {
      const cs = getComputedStyle(el)
      return { fontSize: cs.fontSize, lineHeight: parseFloat(cs.lineHeight) }
    })
    expect(typo.fontSize).toBe('14px')
    expect(typo.lineHeight).toBeGreaterThan(22)
    expect(typo.lineHeight).toBeLessThan(24)

    // 阅读态可拖选复制——放行在 .markdown-body（外壳 notes-preview 属 UI chrome，
    // 全局禁选策略见 theme.css 去web化节）；正文不回吃 ui-field 的
    // font-medium(agent 正文字重 400)
    const readStyle = await body.evaluate((el) => {
      const cs = getComputedStyle(el)
      return { userSelect: cs.userSelect, fontWeight: cs.fontWeight }
    })
    expect(readStyle.userSelect).toBe('text')
    expect(readStyle.fontWeight).toBe('400')
  })

  test('Markdown 预览:长文在预览层内部滚动,不撑出页面级滚动', async ({ page }) => {
    await page.locator('.notes-layer').click()
    await page.evaluate(() => {
      const ta = document.querySelector('.notes-input') as HTMLTextAreaElement
      // 80 节 markdown:远超固定窗高,验证预览层自身滚动(与编辑层同构)
      ta.value = Array.from(
        { length: 80 },
        (_, i) => `## 第 ${i} 节\n\n正文段落 ${i},包含 **加粗** 与 \`代码\`。`,
      ).join('\n\n')
      ta.dispatchEvent(new Event('input', { bubbles: true }))
    })
    await page.waitForTimeout(400)
    await page.locator('button:has(.i-ri-eye-line)').click()
    const preview = page.locator('.notes-preview')
    await expect(preview).toBeVisible({ timeout: 3000 })

    const state = await preview.evaluate((el) => {
      const pageScroll = document.querySelector('.overflow-y-auto') as HTMLElement
      return {
        overflow: el.scrollHeight > el.clientHeight,
        pageScroll: pageScroll.scrollTop,
        pageOverflow: pageScroll.scrollHeight > pageScroll.clientHeight,
      }
    })
    expect(state.overflow).toBe(true)
    // 固定窗高:滚动量由预览层自身消化,ContentView 页面级容器不动
    expect(state.pageScroll).toBe(0)
    expect(state.pageOverflow).toBe(false)

    await preview.evaluate((el) => {
      el.scrollTop = 400
    })
    await expect.poll(() => preview.evaluate((el) => el.scrollTop)).toBe(400)
  })

  test('Markdown 预览:空内容空态 + 返回编辑回焦输入区', async ({ page }) => {
    await page.locator('button:has(.i-ri-eye-line)').click()
    const preview = page.locator('.notes-preview')
    await expect(preview).toBeVisible({ timeout: 3000 })
    await expect(preview).toHaveText('还没有内容')
    await expect(page.locator('.markdown-body')).toHaveCount(0)

    await page.locator('button:has(.i-ri-eye-fill)').click()
    await expect(page.locator('.notes-layer')).toBeVisible({ timeout: 3000 })
    await expect(page.locator('.notes-preview')).toHaveCount(0)
    // 回编辑:激活态撤销,按钮回到线框眼睛
    await expect(
      page.locator('[data-search-bar-accessory] button:has(.i-ri-eye-line) i'),
    ).toHaveClass(/i-ri-eye-line/)
    // 回编辑自动回焦输入区(可直接继续输入)
    await expect(page.locator('.notes-input')).toBeFocused()
  })
})
