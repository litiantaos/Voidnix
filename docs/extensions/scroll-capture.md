# 滚动截屏：固定头部 / 固定脚部区域

> 结论先行：**能支持**。最终做法是「首帧整帧写入 + 之后只追加正文 + 检测底部固定带 B + 刷新 footer」：header 永远停在首帧位置，**不需要检测**；只需要检测底部 footer，避免它被当作新正文反复追加。
>
> **v2 最终实现（重要）**：T-based「视口重锚」在真机上被 `append + footer 检测` 取代。原因：只要 T 检测失败（毛玻璃/动态 header、亚像素），重锚就会把 header 当正文反复覆盖，产生用户看到的「行会花」；而 **header 根本不需要检测**——首帧整帧写入后只追加正文，header 自然只出现一次。最终模型是：header 首帧一次 + 正文追加 + 底部固定带 B 检测 + footer 刷新。Section 3 的 T 方案作为被否决的中间设计保留，用于说明取舍；当前行为以 `docs/extensions/screenshot.md` 的「滚动截屏拼接算法」为准。
>
> **实现状态**：`state.rs` / `stitch.rs` / `mod.rs` 已按 v2 改造，13 条合成帧单测通过；`refine_footer_top` 的设计阈值来自一处真实 Retina 实测（半透明 footer 静态后缀 124px vs 实际 141px），系统性真机阈值校准与视觉验收待做（见 §4.4 验证矩阵）。
>
> **v2 审查后修正**（两处，均有回归锁）：① 丢弃帧计入 `static_streak`——无滚动 + ≥4 行原地动画的页面 mask 全失配、帧被永久丢弃，不计入则「已到底部」提示永不出现；② 锁定时 `refine_pending_delta` 用「首帧 ↔ 当前帧」直接匹配校准累计 S——解锁窗口内丢帧会让累计值低估、catch_up 接缝出现缺口。已知取舍：正文像素一次写入不回访，迟到加载内容（懒加载图片出图）不再自愈，见 screenshot.md「取舍」段。

## 1. 当前实现为什么在固定 footer 下必然坏

当前 `extensions/screenshot/native/scroll_capture/stitch.rs` 的模型：

- 首帧：整帧写入 `buf`（header + 滚动内容 + footer）。
- 后续帧：`find_offset_from_sigs` 求位移 k，Forward 时把新帧**最后 k 行**追加到 `buf`；Backward 时裁剪 k 行。
- 「末尾刷新」把新帧写进 `buf` 末尾 h 行，`static_mask` 只用于跳过固定行，避免把 header 贴到末尾。

问题在 Forward 的追加单位。设帧高 h，顶部固定带 T，底部固定带 B，滚动视口 V = h - T - B。滚动 k 像素后，真正的新内容是**当前视口底部、footer 上方的那 k 行**；而新帧的最后 k 行是 footer（只要 B ≥ k）。于是：

- 每步丢掉 k 行正文；
- 每步把 k 行 footer 追加到长图；
- `static_mask` 虽然能识别 footer 行，但它只参与「末尾刷新」，不参与 append，救不了。

用合成帧量化（h=100，T=12，B=20，11 帧从 offset 0 滚到 100，期望 12 header + 168 body + 20 footer = 200 行）：

| 模型                 | 总行数 | header |    body |               footer |
| -------------------- | -----: | -----: | ------: | -------------------: |
| 当前 append 末 k 行  |    200 |     12 |  **68** | **120（重复 6 份）** |
| 视口重锚（本文方案） |    200 |     12 | **168** |               **20** |

这不是「footer 会随 append 自然重复，保持可预测的完整段落」——固定 footer 不是段落，是被当成滚动内容反复粘贴的 UI，同时正文被静默丢失。

## 2. 调研：别人怎么处理固定头尾

### 2.1 浏览器 / DOM 级整页截图

浏览器领域有两类完全不同的做法，结论对像素级工具有直接借鉴意义。

**原生「扩大视口 / captureBeyondViewport」类**（Chrome DevTools、Playwright/Puppeteer `fullPage`、Firefox/WebKit 原生整页）：fixed/sticky 只布局一次，因此**不重复**；但它们固定在**捕获时的滚动位置**，不是自动钉到长图顶部/底部。Chrome `Page.captureScreenshot` 的 `captureBeyondViewport` 默认 false，DevTools 的 Capture full size screenshot 显式用 true 且不先滚到顶；Chromium 会临时放大渲染视图并置 `record_whole_document`，所以先 `scrollTo(0,0)` 才会让 fixed 头落在长图顶部，否则 fixed 头会落在长图中部（Puppeteer 协作者原话）。Playwright 在 Chromium 传同一参数，Firefox/WebKit 走各自整页快照，不再分段。

RenderScreenshot 用一张 4742px 高、带 72px fixed header、48px sticky 子导航、60px fixed cookie bar 的测试页实测（从顶部开始）：

- 滚动拼帧：header 和 cookie bar 各重复 6~7 次；
- 原生整页：header 1 次，cookie bar 1 次但落在 740–800px 的正文上；sticky 子导航回到文档流；
- 注入 CSS（fixed header 改 `absolute`、sticky 改 `static`、底部条 `display:none`）后：header 1 次、无 cookie bar、hero 高度正常。

来源：[Sticky Headers in Full Page Screenshots: 4 Bugs, 1 Fix](https://renderscreenshot.com/blog/full-page-screenshot-sticky-header)、[CDP captureScreenshot](https://chromedevtools.github.io/devtools-protocol/tot/Page/#method-captureScreenshot)、[Chromium page_handler](https://chromium.googlesource.com/chromium/src/+/main/content/browser/devtools/protocol/page_handler.cc)、[DevTools ScreenCaptureModel](https://github.com/ChromeDevTools/devtools-frontend/blob/main/front_end/core/sdk/ScreenCaptureModel.ts#L125-L152)、[Puppeteer #8191](https://github.com/puppeteer/puppeteer/issues/8191#issuecomment-6320869608)、[Playwright crPage](https://github.com/microsoft/playwright/blob/main/packages/playwright-core/src/server/chromium/crPage.ts#L316)。

**滚动拼帧类浏览器扩展**（GoFullPage、FireShot、ScrollShot、Fullshot、FullScreen Screenshot 等）：都在 DOM 层做「浮动元素策略」——sticky 回文档流、fixed 顶栏固定到顶部一次、fixed 底栏/悬浮条隐藏或只画一次，然后滚动截图，避免每屏重复。商店文案明确把「不重复 sticky header / fixed 元素只出现一次」作为卖点：

- [GoFullPage](https://addons.mozilla.org/en-US/firefox/addon/gofullpage-screenshot-free/)
- [ScrollShot](https://chromewebstore.google.com/detail/scrollshot-full-page-chat/lgeebehachiheiichjkfddngkfacnkef)
- [Fullshot](https://addons.mozilla.org/zh-TW/firefox/addon/fullshot-full-page-screenshot/)
- [GoFullScreenshot 问题清单](https://gofullscreenshot.com/blog/screenshot-problems)（明确说 fixed 元素必须在第一段和最后一段之间被抑制）

Playwright 的 `page.screenshot({ fullPage: true, style: '...' })` 也提供了截图期注入 CSS 的官方口子；这是 DOM 级方案里最干净的：截图前改页面，截完还原。来源：[Playwright Page.screenshot](https://playwright.dev/docs/api/class-page#page-screenshot)。

**对像素级工具的启示**：DOM 方案之所以能做对，是因为它知道「谁是 fixed、fixed 在文档坐标的哪里」，并且能把 fixed 重新钉到文档边界。屏幕工具拿不到 DOM，但可以拿到**同一屏幕坐标跨帧不变的像素**，用它反推固定带；输出语义同样应该是「header 一次 + body + footer 一次」。Chrome 原生整页把 footer 留在捕获时视口位置，正是因为它没有把 footer 重锚到长图底部——这一点我们的方案可以做得更好。

### 2.2 Android：以「滚动容器」为拼接单位

Android 12+ 的 `ScrollCaptureCallback` / `ScrollCaptureSession` 不拼接整窗帧，而是由 App 提供**可滚动元素的 scrollBounds**，系统按内容坐标请求 tile、按坐标落位：

- `onScrollCaptureSearch` 要求把 bounds 收缩到「只随滚动移动的内容」；
- 固定 Toolbar、底部导航栏不在 scrollBounds 内，因此天然不入镜；
- SystemUI 侧按内容 top 取 tile、按坐标拼接，**不做图像匹配**。

来源：[ScrollCaptureCallback](https://developer.android.com/reference/android/view/ScrollCaptureCallback)、[ScrollCaptureSession](https://developer.android.com/reference/android/view/ScrollCaptureSession)、[AOSP ScrollCaptureClient](https://android.googlesource.com/platform/frameworks/base/+/a8af3fe996c3/packages/SystemUI/src/com/android/systemui/screenshot/ScrollCaptureClient.java)。

这是「正确抽象」的范例：**拼接单位应该是滚动视口，而不是整窗帧**。macOS 没有等价的跨 App 协议；AX 的 `AXScrollArea` 只能覆盖部分原生 App，WebView/Electron/Canvas 不可靠。因此我们只能用像素反推视口，但可以把「视口」这个模型搬过来。

OEM 长截图（华为/荣耀等）在固定表头、悬浮窗、大量相似内容下仍会丢行/多行；华为官方支持页明确说「悬浮窗内容、动态刷新、较多相同或相似内容」会自动停止，社区实测冻结首行会删掉中间数据。来源：[华为滚动截屏自动停止](https://consumer.huawei.com/cn/support/content/zh-cn15945844/)、[华为开发者论坛：滚动截屏会删除或增加数据](https://developer.huawei.com/consumer/cn/forum/topic/0201228997131287277)。

### 2.3 华为专利：header + 滚动区 + footer 的显式拼接模型

WO2025261291A1（Huawei，优先权 2024-06-20）把界面拆成：

- 非页面滚动区 = 顶部固定区域（状态栏 + 应用头部）和/或底部固定区域（应用底部、系统导航栏）；
- 页面滚动区位于两者之间。

拼接时「依次按照顶部固定区域、处理后的第一页面内容、第二页面内容、底部固定区域拼接」，并且可以「每执行一次截屏先把头部固定区域和滚动区拼成不含尾部固定区域的长图，识别到截屏结束后再把尾部固定区域拼上」。重复区域的高度不是靠图像匹配，而是靠**滚动视图控件的高度 + 两次截屏的累积滚动距离差**计算。来源：[WO2025261291A1](https://patents.google.com/patent/WO2025261291A1/en)。

这个模型和我们的结论一致：**固定头尾各保留一次，滚动内容在中间**。差别是专利能拿到滚动容器布局信息（App → 系统服务 → 滚动截屏应用），macOS 通用工具拿不到，只能用像素检测顶部带；而底部固定区一旦采用「视口重锚」模型，根本不需要检测。

### 2.4 macOS / Windows 桌面工具

**BetterShot（开源 macOS，最接近的先行实现）**：

- `ScrollFrameAnalyzer.frozenTopRows` 逐行算 RGB 绝对差之和（阈值 8），从第 0 行向下找第一处变化行，得到 frozen header 高度；每 4 列采样，右侧滚动条宽度作为 margin 排除。
- `detectHeader` 要求位移 > 5px、10 ≤ frozenRows < 0.6×帧高，否则判无 header；只检测一次，失败后永久 headerHeight=0。
- `visionScrollOffset` 在配准前裁掉 header 和右缘滚动条，用 Vision `VNTranslationalImageRegistrationRequest` 求 ty。
- `mergedImage` 把当前帧裁掉 header 后作为 body 画到新图底部，旧图上移 offset；每帧用最新帧重绘重叠区。

来源：[ScrollFrameAnalyzer.swift](https://github.com/KartikLabhshetwar/better-shot/blob/0e005e9ce4bcf0c35f6672367e659039bbb85f90/Sources/Capture/ScrollFrameAnalyzer.swift#L131-L152)、[ScrollCaptureController.swift](https://github.com/KartikLabhshetwar/better-shot/blob/0e005e9ce4bcf0c35f6672367e659039bbb85f90/Sources/Capture/ScrollCaptureController.swift#L233-L266)、[CHANGELOG 0.5.7](https://github.com/KartikLabhshetwar/better-shot/blob/main/CHANGELOG.md)。

关键点：它的 **body 重锚**写法（整段 body 画到底部）在数学上会让固定 footer 留在底部并只保留最后一次——虽然项目文档只提 fixed header，没有提 footer。这正好印证了「footer 不需要检测，重锚模型自然处理」；它的不足是只检测顶部、只检测一次，且没有对固定 header 做多帧确认。

**ShareX（Windows，开源）**：`AutoIgnoreBottomEdge` 默认 true，从帧底向上逐行比较当前帧和已拼结果，量出跨帧不变带的高度，裁剪掉且不参与匹配；左右各忽略 `max(50, w/20)` 去滚动条；匹配从结果底部向上找连续相同行。**它只自动处理底部，顶部固定栏没有自动检测**。来源：[ScrollingCaptureManager.cs](https://github.com/ShareX/ShareX/blob/develop/ShareX.ScreenCaptureLib/ScrollingCaptureManager.cs)、[ScrollingCaptureOptions.cs](https://github.com/ShareX/ShareX/blob/develop/ShareX.ScreenCaptureLib/ScrollingCaptureOptions.cs)、[ShareX 文档](https://getsharex.com/docs/scrolling-screenshot)。

**CleanShot X**：官方只宣传「任意可滚动内容、垂直/水平」，更新日志没有 fixed/sticky 处理条目；第三方实测仍可能重复一行。来源：[CleanShot Features](https://cleanshot.com/features)、[CleanShot 评测](https://www.thinkdifferent.blog/blog/cleanshot-x-measured/)。

**Shottr**：官方 KB 直接承认 sticky/fixed 元素「会在每一帧被截入，从而在长图中反复出现」，建议把窗口拉大重拍或事后裁剪；悬浮在页面中间的固定元素「几乎无法去除」。来源：[Shottr Scrolling Capture KB](https://shottr.cc/kb/scrollingcapture)。

**Xnip / PicPick / Snagit**：都是「选区规避 + 事后裁剪」路线。Xnip 要求选区不要包含浮动视图或滚动条；PicPick 帮助让用户把框画在 header 下方；Snagit 提供手动/自动滚动，完成后进 Editor 裁剪，没有 fixed/sticky 选项。来源：[Xnip 文档](https://xnipapp.com/scrolling-capture/)、[PicPick 帮助](https://picpick.app/en/help/capture/)、[Snagit Help](https://www.techsmith.com/learn/wp-content/uploads/2025/01/Snagit-Help-2024-EN.pdf)、[SnagitPro 排障](https://snagitpro.com/snagit-scrolling-capture-not-working/)。

**FastStone / Windows 11 截图工具**：FastStone 与 PicPick 同路线（自动滚动 + 可调刷新时间，无固定栏选项）；Windows 11 截图工具只有矩形/自由/窗口/全屏/视频，没有滚动截屏，因此不存在固定头尾问题。来源：[FastStone 功能](http://www.faststone.org/FSCaptureDetail.htm)、[Microsoft Snipping Tool](https://support.microsoft.com/en-us/windows/use-snipping-tool-to-capture-screenshots-00246869-1843-655f-f220-97299b865f6b)。

**Snipaste（macOS）**：没有滚动截屏；官方 issue 明确说 Super Screenshot 不是长截图。来源：[feedback#3817](https://github.com/Snipaste/feedback/issues/3817)、[feedback#19](https://github.com/Snipaste/feedback/issues/19)。

**PicSew（iOS）**：录屏式滚动截屏，官方文档只要求相邻帧有重叠；URL scheme 有 `clean_status` / `remove_scrollbar`，但没有固定头尾自动处理的文档。来源：[PicSew Scrolling Capture](https://docs.picsew.app/getting-started/extensions/scrolling-capture/)。

### 2.5 算法 / 开源拼接

**scrollweave（Rust core）** 是目前公开资料里最系统的像素级方案：

- 构建灰度 + 梯度场，按时间变化给行加权，降低 permanent chrome 在位移搜索中的权重；
- 行/列投影 + 多带 2D 梯度 NCC + 图一致性求位移；
- 用「屏幕空间 vs 文档空间」双空间证据识别持久 UI；
- 用 persistent full-width edge、stable plateau、temporal variance jump 推断内容矩形，**把 fixed header/footer/sidebar 裁掉**再做分层重建（输出是纯内容，固定带出现 0 次，不是「头尾各一次」）；
- 批次处理、依赖图松弛，不是 12ms 实时管线；作者自述周期/空白页仍有歧义、仅在 Windows 验证过。

来源：[scrollweave ARCHITECTURE](https://github.com/xtr-hub/scrollweave/blob/main/docs/ARCHITECTURE.md)、[PyPI](https://pypi.org/project/scrollweave/)。

**通用配准方法在固定带下的偏差**：template matching（模板含固定带时最佳位置就是 0）、NCC（固定带抬高 0 峰、平坦区分母不稳）、phase correlation（静态区形成强 0 峰、大位移 wraparound）、ORB/SIFT + RANSAC（固定带特征全是 dy=0 内点，可能直接选出 0 模型）、光流（固定区 flow≈0，正文 flow≈dy，可取中值但大位移/遮挡会失败）——都不是「更鲁棒」就能解决，必须先把固定带 mask 掉。行哈希精确匹配在无损帧上最稳；NCC 的抗亮度变化、相位相关的亚像素能力可以作为补充，但不能替代 mask。来源：[OpenCV template matching](https://docs.opencv.org/4.x/dc/dc3/tutorial_py_template_matching.html)、[OpenCV phase correlation](https://docs.opencv.org/4.x/d7/d16/tutorial_phase_correlation.html)、[Lewis NCC](http://scribblethink.org/Work/nvisionInterface/nip.pdf)、[ORB](https://www.willowgarage.com/sites/default/files/orb_final.pdf)、[RANSAC](https://dl.acm.org/doi/10.1145/358669.358692)、[Szeliski: Image Alignment and Stitching](https://www.microsoft.com/en-us/research/publication/image-alignment-and-stitching-a-tutorial/)。

**社区共识**：固定带会让全局配准偏向 0 位移，必须先 mask 再求位移；行哈希精确匹配在无损帧上最稳；固定带检测要用「屏幕坐标跨帧不变」而不是单帧纹理；空白/重复纹理是像素拼接的死穴。来源：[ShareX 源码](https://github.com/ShareX/ShareX/blob/develop/ShareX.ScreenCaptureLib/ScrollingCaptureManager.cs)、[screenshot-splicing](https://github.com/baotlake/screenshot-splicing)、[wayscrollshot](https://github.com/jswysnemc/wayscrollshot)、[scrollweave](https://github.com/xtr-hub/scrollweave)。

### 2.6 用户真实抱怨

- Shottr 用户：「完全不行，图片都是重影、重复的」；iShot 能成但质量/水印差：<https://global.v2ex.co/t/1197183>
- PixPin 长截图「缺失一部分或者重复」，大片相同空白/字符是死穴：<https://linux.do/t/topic/1518806>
- 华为/荣耀：冻结首行时中间数据被删、企业微信长图多出/拼凑：<https://developer.huawei.com/consumer/cn/forum/topic/0201228997131287277>
- Snagit：重复表头是常见症状，官方建议排除 fixed 区域：<https://snagitpro.com/snagit-scrolling-capture-not-working/>

这些抱怨的共同点不是「配准不够鲁棒」，而是**把固定 UI 当成滚动内容参与拼接**。

## 3. 方案：视口重锚 + 顶部固定带检测

### 3.1 场景模型

把每一帧写成三层：

```text
frame(t) = Header[0, T) + Viewport_t[T, h) + （Viewport 底部包含 Footer）
```

其中 `Viewport_t` 的顶部 T 是屏幕坐标固定带；底部固定带 B 也在 `Viewport_t` 内，但它**始终贴着视口底部**。长图的不变式：

```text
BUF = Header(T 行，取首帧) + Body(累积滚动内容) + Footer(B 行，始终在 BUF 底部)
```

### 3.2 核心改动：每帧重锚，而不是追加 k 行

设当前长图总行数 `total`，本帧位移 k（向下滚动为正）：

```text
if k > 0: total += k
if k < 0: total = max(h, total - k)      // 反向只回退，不向上扩展
resize BUF to total 行
copy frame[T .. h]  →  BUF[total-(h-T) .. total]
```

也就是：**把当前滚动视口（去掉顶部固定带）整段贴到长图底部**，而不是只取末尾 k 行。

```text
frame(t) : [ header T ][ ---- 滚动视口 V ---- ][ footer B ]
                              │
                              ▼  copy frame[T..h]
BUF      : [ header T ][ ---- body 不断增长 ---- ][ footer B ]
                              ▲
                              └── 贴到 BUF 底部，重叠区用最新帧覆盖
```

为什么这能同时解决 header 和 footer：

- 目标区间底部与当前帧视口底部对齐，footer 在视口底部，所以 footer 永远贴在长图底部，只保留最后一次；
- 源区间从 T 开始，header 不会被贴到底部；header 只在首帧位于长图顶部；
- 目标区间覆盖了「新增长的 k 行 + 上一次视口的重叠部分」，用最新帧重写重叠区，天然消除累积漂移、迟到加载、半透明变化；
- `k=0` 且正文确实没变化时，执行一次「不增长的尾部重锚」：total 不变，把当前视口贴回底部，用于刷新动画 footer / 迟到加载内容 / 预览；若 `k=0` 但正文 mask 显示有明显变化，说明位移没算准，直接丢帧，避免按 0 位移重写正文造成重影；
- 不需要知道 B。固定 footer、会变的 footer、根本没有 footer，都走同一条路径；
- 无固定区时 T=0，退化为「整帧贴到底部」，与现有无固定区行为等价（且比只追加 k 行更自愈）。

数学上，源区间高度 `h-T = V+B`，目标起点 `total-(h-T)`。只要 `total ≥ h`，目标起点 ≥ T，header 永远不会被覆盖。向下滚动时 `total ≥ h` 恒成立；反向 clamp 到 h，也成立。

### 3.3 顶部固定带 T 的检测

T 不能从单帧看出来，必须在「已经发生滚动、但还没锁 T」的窗口里检测。设计：

1. **延迟拼接，先检测**。首帧留在 `buf` 不动，记录累计位移 `S`（按每帧 k 有符号累加）。`S < 4px` 时不判定（防止抗锯齿/微动噪声）。
2. **以首帧为参考**，对当前帧逐行算 RGB 平均绝对差 `mad[y]`（每 `max(1, w/384)` 列采样一次，三通道取平均），得到 `moving[y] = mad[y] > 6.0`。
3. 在帧高上半部分找**第一段连续 moving 行**（至少 4 行，允许 1 行 gap），并做三层过滤：① 这段里的行在「参考帧平移 S 后」是否与当前帧一致（`run_moves_with_document`，滤掉 header 里钟表/hover/进度条这种「会变但不随文档移动」的动画）；② 变化列并集占宽度 ≥0.05（滤掉 spinner/单列光标；小聊天气泡也可作为正文起点）；③ 这段自身水平纹理够，或高度 ≥8px（细纯色条更像进度条，跳过；高纯色块更可能是正文图片/色块，保留）。这段的起点就是候选 T。
4. **带纹理校验**：候选带 `[0, T)` 必须有足够的水平边缘/文字（例如 ≥2 行水平梯度 > 8，或边界行有强分隔线）；否则视为空白页眉，T=0。
5. **稳定性**：连续两次检测（`S` 再增加 ≥4px）候选 T 相差 ≤2px 才锁定；否则继续等。
6. **兜底**：检测窗口最多 6 次或 `S ≥ h/2`，仍未锁定则 T=0（不排除，宁可重复也不误裁）。
7. **补帧**：锁定后用一次「catch-up」把当前帧按 3.2 重锚到 `total = h + S`。因为 `S ≤ h/2`、`T ≤ h/2`，`S ≤ h-T`，首帧 body 与当前帧 body 必然重叠，一次重锚就能无损覆盖这段延迟，**不需要缓存所有中间帧**（内存只多一个当前帧）。
8. 锁定后后续帧正常走 3.2；每帧位移用现有行签名匹配，锁定后可把匹配范围限制在 `[T, h)`，避免 header 参与。

阈值是初值，需用真实 Retina 截图调：`mad > 6` 对文字行滚动 4px 有足够裕量；固定 header 的时钟/小动画通常 `mad < 1`；整段 moving run 的列覆盖率能过滤局部 hover。

**为什么检测顶部而不是底部**：底部由重锚模型隐式处理；如果为了「去掉 footer」去检测 B，反而多一个可能误判的维度。只有需要「纯内容模式」时才需要 B（见 3.6）。

**为什么没有直接复用旧 static_mask 思路**：旧 mask 是「同位置行哈希精确相等」投票，能标记 header/footer，但它：

- 只在 k>0 时更新，且需要 2 帧才达到阈值；
- 对动态 header（时钟、hover）会漏；
- 不区分「顶部固定带」和「正文里恰好相同的行」；
- 没有带宽/纹理/稳定性约束，容易把正文空白误判。

新检测保留「多帧投票」的思想，但用 `mad` 而不是精确哈希，并加上 moving run、列覆盖率、纹理、稳定性四道门。

### 3.4 位移估计

沿用行哈希精确匹配（现为 `find_offset_from_sigs_masked`，match ratio 0.25），但必须加 mask。原因：固定行在真实 k 上也会匹配，k=0 也有 T+B 行匹配；小步长时真 k 通常胜出，但「固定区大 + 大步长」会反转。以 h=100、T+B=50、真实 k=40 为例，真 k 只有约 `(h-2k)/(h-k)=20/60=0.33`，而 k=0 有 0.50——全局匹配会选 0。这正是社区说的「固定带把位移拉向 0」。

- **锁定 T 前**：用「同位置 mad > 3 的行」作为 content mask，只在 mask 行上统计匹配率；mask 行太少（< h/8）时回退全行。mask 行是正文，k=0 在 mask 上匹配率接近 0，真实 k 接近 1，避免固定带干扰。
- **锁定 T 后**：mask 仍是「同位置有变化」的正文行（并排除 `[0, T)`），不把 footer 整体放进去——大 footer 单独也能让 k=0 拿到 25% 匹配率，一旦正文匹配失败就会按 0 位移重写、产生重影。
- `match_ratio < 0.25` 时丢帧（保留 prev），维持现有语义。
- **物理约束**：单帧 k 不能大于内容视口高度 `V = h - T - B`，否则新旧正文完全无重叠，中间内容不可恢复。实现不知道 B，用 `h-T` 做硬上限；k 接近 V 时 content mask 的 match ratio 会下降并丢帧。正常 12ms 抓帧的 k 远小于 V；只有极快甩动才可能触发丢帧/内容缺口。正常帧不会静默重复固定 footer；`k > V` 的极端帧通常先被 content mask 的低 match ratio 拦下并丢帧（极小窗口理论上仍可能留下旧 footer，P1 可加 B 估计做精确上限）。
- 反向滚动沿用 `ScrollDir::Backward`，只回退不向上扩展；如果要支持「从底部向上截聊天记录」，需要另行设计前置缓冲（见 5.3）。

### 3.5 预览与输出

- 预览直接编码 `buf`：顶部 header 固定，底部 footer 固定，中间 body 增长；语义与最终图一致。
- 完成时若 T 尚未锁定：用当前候选（或 0）补一次 catch-up，再编码。不能把「只有首帧」的结果当成长图。
- 输出默认：header 一次 + body + footer 一次。与华为专利的拼接顺序一致。
- 如果用户只想要纯内容，可以后续加「裁掉固定头尾」选项：输出 `buf[T .. total-B]`，需要额外检测 B（用同一套检测从底部扫，或复用静态行）。默认不做，因为「保留窗口上下文」更符合截图工具的直觉，也避免 B 误判。

### 3.6 边界与失败模式

| 场景                   | 行为                                    | 说明                                     |
| ---------------------- | --------------------------------------- | ---------------------------------------- |
| 无固定头尾             | T=0，整帧重锚                           | 与现有行为等价，且重叠区用最新帧刷新     |
| 只有固定 header        | T>0，body 重锚                          | header 一次；无 footer                   |
| 只有固定 footer        | T=0，整帧重锚                           | footer 始终在底部，一次                  |
| 固定头 + 固定脚        | T>0，body 重锚                          | 目标场景                                 |
| 没有滚动               | buf=首帧                                | 完成直接返回首帧                         |
| 反向滚动               | 回退 total，clamp h                     | 回到起点后不再向上扩展                   |
| header 有钟表/小动画   | mad 低或 moving run 被 gap/列覆盖率过滤 | 仍可检测                                 |
| header 整块动画/视频   | 可能漏检 T=0                            | 退化为重复；可用选区避开                 |
| 毛玻璃/半透明 header   | 背景随内容变，mad 高，可能漏检          | 已知限制；选区避开或后续加边缘持久性检测 |
| header 高度随滚动变化  | T 锁定后不重检                          | 可能多/少留一段；不展开                  |
| 正文里的 sticky 子表头 | 不在顶部，T 检测不到                    | 会重复；后续可做多带检测                 |
| 固定侧栏               | 不在顶部带，整帧重锚会把它逐行重复      | 选区只框滚动面板                         |
| 水平滚动               | 现有算法不支持                          | 不展开                                   |
| 滚动条                 | 右侧可能被拼入                          | 现有问题；可后续裁右缘                   |
| 超长图                 | 现有 buf 增长                           | 完成时 PNG 编码；沿用现有上限策略        |

> **v2 修正**：上表是 v1（视口重锚）模型的结论，其中两行对 v2 已反转——
>
> - **正文里的 sticky 子表头**：v2 追加式拼接下**天然正确**。sticky 卡住时其行静态（不进位移 mask、不进底部追加条），只随正文入图一次；被它遮挡的内容先经过底部追加条（捕获）才滚到顶部（遮挡），零丢失。v1 的重锚每帧重写整个视口，才会把卡住的 sticky 反复贴进正文。
> - **毛玻璃/半透明 header**：v1 下 T 检测失败致 header 重复（表中「已知限制」）；v2 下 header 是首帧冻结像素，天然只出现一次，无任何检测参与。
>
> 仍对 v2 成立的局限：视口中部悬浮元素（FAB/浮窗，既不在顶部也不构成 footer）会随底部追加条重复——所有像素级工具的共同局限，选区规避是兜底。

**检测误判的代价不对称**：T 偏大（多裁）只丢首屏顶部一段内容，且通常落在空白/纯色区；T 偏小（少裁）会让固定行在正文里反复出现，影响整张长图。因此有明确 moving boundary 时，边界取 moving run 的起点、不向正文内缩（宁可略微偏大）；但完全没把握时回退 T=0，不冒险把正文裁进 header。纹理/稳定性门用于防止把正文当 header。

### 3.7 与现有方案的对比

| 方案                                  | 固定 header          | 固定 footer         | 适用性                        |
| ------------------------------------- | -------------------- | ------------------- | ----------------------------- |
| 旧实现 static_mask + append           | 部分（只防末尾刷新） | 坏（重复 + 丢正文） | 改造前                        |
| 只靠选区避开                          | 用户手动             | 用户手动            | 所有工具的最后退路            |
| 检测 T+B，header+body+footer 显式拼接 | 需要 T               | 需要 B              | 专利/Android 有布局信息时最优 |
| **视口重锚 + 只检测 T**               | **T 一次**           | **天然一次**        | **本文推荐，通用像素级**      |
| AX 滚动区                             | 依赖 App 暴露        | 依赖 App            | 可作为补充信号，不作主路径    |
| DOM/CSS                               | 最干净               | 最干净              | 仅浏览器，非通用              |
| scrollweave 批量分层                  | 自动裁掉             | 自动裁掉            | 离线后处理，非实时            |

## 4. 实施计划

### 4.1 改动范围

**`extensions/screenshot/native/scroll_capture/state.rs`**

- 删除 `static_mask` / `static_votes`（或保留但不再作为主路径）。
- 新增：
  - `top_fixed: usize`（T）
  - `top_locked: bool`
  - `band_candidate: Option<usize>`
  - `band_checks: u32`
  - `band_last_check_delta: i64`（上次检测时的 S，防同一位置反复计票）
  - `pending_delta: i64`（S）
  - 可保留 `static_streak`（自动停止）。

**`extensions/screenshot/native/scroll_capture/stitch.rs`**

- 新增 `row_diff_stats(prev, cur, w, h) -> Vec<RowDiff>`（采样版 `mad` / changed columns）。
- 新增 `detect_top_band(ref_frame, cur_frame, w, h) -> Option<usize>`。
- 新增 `try_lock_top_band(session, cur_frame) -> bool`（稳定性/兜底）。
- 新增 `catch_up(session, cur_frame)`（一次重锚）。
- 新增 `apply_viewport_frame(session, frame, k)`（3.2 的 copy，替换原 append/末尾刷新）。
- `append_frame` 流程改为：
  1. 未初始化：buf=首帧；
  2. 求 k；
  3. 未锁 T：累加 S，按 3.3 检测；锁定则 catch-up；未锁定返回「未变化」；
  4. 已锁 T：`apply_viewport_frame`。
- 新增 `finalize_session(session)`：完成时补锁/补 catch-up。
- 单测：见 4.3。

**`extensions/screenshot/native/scroll_capture/mod.rs`**

- 初始化新字段。
- `finish_scroll_capture` 在 `guard.take()` 前调用 `finalize_session`（当前只 sleep 50ms，可能 T 未锁）。
- 可选：锁定 T 时 emit `screenshot-scroll-fixed-chrome`（`{ top, locked }`），前端只做状态提示，不影响核心。

**前端**

- 核心不需要改：`useScrollCapture` 的预览事件不变。
- 可选（V1.5）：在 scroll 模式的底部提示或 Palette 显示「已识别固定头部 N px」；不显示也不影响功能。
- 不做手动拖拽调 T（V2 再考虑）；用户仍可用选区避开。

**文档**

- 更新 `docs/extensions/screenshot.md` 的「滚动截屏拼接算法」，把「底部 footer 不做去重」改为「视口重锚，footer 天然一次」，并链接本文。

### 4.2 关键伪代码

```rust
fn append_frame(session: &mut ScrollSession, new_frame: Vec<u8>) -> (usize, bool) {
    let h = session.ph_per_frame;
    if session.buf.is_empty() {
        session.buf = new_frame.clone();
        session.total_rows = h;
        session.prev_frame = new_frame;
        return (h, true);
    }

    let (k, dir, ratio) = find_offset(session, &new_frame);
    if ratio < 0.25 { session.prev_frame = new_frame; return (0, false); }

    if !session.top_locked {
        let signed = if dir == Forward { k as i64 } else { -(k as i64) };
        session.pending_delta += signed;
        let new_motion = (session.pending_delta - session.band_last_check_delta).abs() >= 4;
        if new_motion {
            session.band_last_check_delta = session.pending_delta;
            update_band_votes(session, &new_frame);
            if try_lock_top_band(session, &new_frame) {
                catch_up(session, &new_frame); // total = h + max(0, S)
            }
        }
        session.prev_frame = new_frame;
        return (0, session.top_locked);
    }

    apply_viewport_frame(session, &new_frame, k, dir);
    session.prev_frame = new_frame;
    (k, true)
}

fn apply_viewport_frame(s: &mut ScrollSession, frame: &[u8], k: usize, dir: ScrollDir) {
    let h = s.ph_per_frame;
    let rb = s.row_bytes();
    match dir {
        Forward => s.total_rows += k,
        Backward => s.total_rows = s.total_rows.saturating_sub(k).max(h),
    }
    s.buf.resize(s.total_rows * rb, 0);
    let body_start = s.top_fixed * rb;
    let body = &frame[body_start..h * rb];
    let dst = (s.total_rows - (h - s.top_fixed)) * rb;
    s.buf[dst..dst + body.len()].copy_from_slice(body);
}

fn catch_up(s: &mut ScrollSession, frame: &[u8]) {
    let h = s.ph_per_frame;
    let s_delta = s.pending_delta.max(0) as usize; // 反向不扩展
    let s_delta = s_delta.min(h / 2);
    s.total_rows = h + s_delta;
    let body_start = s.top_fixed * s.row_bytes();
    let body = &frame[body_start..h * s.row_bytes()];
    s.buf.resize(s.total_rows * s.row_bytes(), 0);
    let dst = (s.total_rows - (h - s.top_fixed)) * s.row_bytes();
    s.buf[dst..dst + body.len()].copy_from_slice(body);
}
```

（`update_band_votes` / `try_lock` 的细节见 3.3；生产代码需处理 `buf` 未初始化、帧尺寸变化、锁内错误等。）

### 4.3 单测清单

用合成帧（行内容唯一、header/footer 行固定）覆盖：

1. 无固定区：输出与文档逐行一致，总高 = 首帧 + 总位移。
2. 仅固定 header：header 只出现一次，body 连续。
3. 仅固定 footer：footer 只在底部一次，body 连续。
4. header + footer：输出 = header + 文档 body + footer，正则。
5. 反向滚动：回退后 body 连续，header/footer 不重复。
6. 检测延迟 + catch-up：首帧后滚 8/16px 才锁 T，输出仍逐行正确。
7. 动态 header 行（每隔几帧变化）：T 仍锁定，输出无重复。
8. 无滚动完成：返回首帧。
9. `finish` 前未锁 T：finalize 后输出正确。
10. 空白开头/纹理校验：不把大片空白误判为 header（T=0 或保守值）。

更好的是加一个「行号编码」的测试帧：每行像素编码文档行号，拼接后直接断言行号序列，能精确发现丢行/重复。

### 4.4 验证矩阵

- **合成图**：`cargo test --lib scroll_capture`（新增 11 条）。
- **本地 HTML 测试页**：造 200 行表格 + 固定 header（含文字/按钮）+ 固定 footer（输入栏），Safari/Chrome 各截一次，校验首尾行、总行数、header/footer 出现次数。
- **真实 App**：Notes（固定工具栏）、Finder 列表、VS Code（非原生滚动）、终端、微信/飞书/Slack 聊天（固定头部 + 输入栏）、Xcode 文档。
- **异常**：毛玻璃 header、动态 header、滚动条、两栏布局、反向滚动。
- **性能**：12ms 帧间隔下 CPU/内存；行 diff 采样应 <1ms/帧，copy 与现有末尾刷新同量级。
- **回归**：无固定区的普通网页/文档，输出与旧版视觉一致；自动停止、预览、保存/复制、取消不回归。

### 4.5 分阶段

- **P0（已实现）**：重锚模型 + T 检测 + catch-up + finalize + 11 条合成帧单测。默认开启，无 UI。
- **P1（待真机）**：用真实 Retina 截图校准 `MOVING_MAD` / 列覆盖率 / 纹理门限；动态 header/毛玻璃 header 的漏检统计；可选状态提示。
- **P2**：手动固定带（拖拽/键盘微调）、纯内容模式（检测 B）、内部 sticky 带、侧栏、向上滚动。

### 4.6 旧 T 方案落地记录（已被 v2 覆盖）

> 以下记录的是 4.1-4.5 的 T-based 重锚实现；最终代码已改为 append+B，见顶部 v2 与 `docs/extensions/screenshot.md`。

- `state.rs`：`static_mask` / `static_votes` 移除，新增 `top_fixed` / `top_locked` / `band_candidate` / `band_checks` / `band_last_check_delta` / `pending_delta`。
- `stitch.rs`：新增 `row_mad` / `row_edge` / `changed_columns_union` / `detect_top_band` / `find_offset_from_sigs_masked` / `catch_up` / `apply_viewport_frame` / `finalize_session`；`append_frame` 改为「锁定前累计 S、锁定后视口重锚」。
- `mod.rs`：初始化新字段；`finish_scroll_capture` 在 `guard.take()` 前调用 `finalize_session`，防止用户在 T 锁定前完成导致只返回首帧。
- 单测：13 条（v2 落地 11 条 + 审查后补 2 条：动画静止页 streak 计数、解锁窗口丢帧后 catch_up 接缝），覆盖无固定区 / 仅 header / 仅 footer / header+footer / 反向 / 动态 header / 空白页眉不裁 / 检测延迟 + catch-up / 完成前未锁定 / mask 位移避免 0 峰。
- `cargo test --lib`：453 passed；`cargo clippy --lib -- -D warnings` 通过。
- **未完成**：真实 App（Safari/Chrome/Notes/飞书等）的阈值校准与视觉验收；毛玻璃/整块动画 header 仍按 5.1 的边界处理。

## 5. 风险与取舍

### 5.1 已知失败模式

- **毛玻璃/半透明 header**：背景随滚动变化，逐行 mad 高，可能 T=0；header 会重复。纯像素方案很难与「正文」区分；可后续用固定边缘持久性检测，或让用户选区避开。
- **整块动画 header**：同上；moving run 可能把 header 当正文。
- **header 高度变化**：T 锁定后不重检；折叠/展开型 header 会留错边界。
- **正文顶部大片空白/纯色**：T 可能偏大，裁掉首屏顶部一段（通常不可见）；用纹理/稳定性缓解。
- **内部 sticky 子表头**：不在顶部带，仍会重复；需要多带检测。
- **固定侧栏**：整帧重锚会把侧栏逐行重复；选区只框滚动面板。
- **滚动条 / 光标**：现有问题，不在本次范围。
- **向上滚动截聊天**：现有实现只回退不向上扩展；需要前置缓冲，本次不做。

### 5.2 为什么不做「检测 B + 显式 header/body/footer 拼接」

- B 检测多一个误判维度；footer 可能半透明、动画、高度变化。
- 重锚模型在数学上已经让 footer 只出现一次，无需知道 B。
- 只有「纯内容模式」需要 B；可作为 P2 的可选输出。

### 5.3 为什么不做「向上滚动扩展」

聊天场景常常从底部向上滚。当前 `Backward` 只裁剪，不向上加内容。要支持需要：

- 在 header 之后预留可增长的前置区（`VecDeque` 分段或带 headroom 的缓冲区）；
- 反向滚动时把当前 body 贴到 body 顶部，并保留 footer；
- 处理与正向滚动的坐标系切换。

这是独立特性，和固定头尾正交；先不做，避免把本次改动扩大。

### 5.4 为什么不直接用 AX / DOM

- AX `AXScrollArea` 只能覆盖部分原生 App；WebView/Electron/Canvas/游戏不可靠，且需要额外权限。
- DOM/CSS 只对浏览器有效，无法覆盖原生 App；本工具的核心价值是「任意 App」。
- 像素检测 + 视口重锚是唯一通用路径；AX 可以作为 P2 的辅助信号（例如用 AX 给出候选 T，再用像素验证）。

## 6. 结论

1. **改造前实现对固定 footer 的失败是结构性的**：append 末 k 行把 footer 当正文，同时丢正文；static_mask 只影响末尾刷新，修不了。
2. **正确模型是「滚动视口」而不是「整窗帧」**：长图 = header 一次 + body + footer 一次；每帧把当前视口重锚到底部，footer 天然一次，不需要检测 B。
3. **唯一需要检测的是顶部固定带 T**：用首帧 vs 当前帧的逐行 mad、moving run、列覆盖率、纹理、稳定性五道门；锁定前延迟拼接，锁定后一次 catch-up，内存只多一帧。
4. **这是现有代码的小改动**：主要改 `stitch.rs` 的 append 模型和 `state.rs` 的字段，前端零改动；可用合成帧单测精确验证。
5. **边界要诚实**：毛玻璃/动画 header、内部 sticky、侧栏、向上滚动不在 V1；选区规避仍是有效退路。

## 7. 参考

- 当前实现：`extensions/screenshot/native/scroll_capture/stitch.rs`、`state.rs`、`docs/extensions/screenshot.md`
- BetterShot：<https://github.com/KartikLabhshetwar/better-shot>（`ScrollFrameAnalyzer.swift`、`ScrollCaptureController.swift`）
- ShareX：<https://github.com/ShareX/ShareX/blob/develop/ShareX.ScreenCaptureLib/ScrollingCaptureManager.cs>
- scrollweave：<https://github.com/xtr-hub/scrollweave>、<https://github.com/xtr-hub/scrollweave/blob/main/docs/ARCHITECTURE.md>
- 华为专利：<https://patents.google.com/patent/WO2025261291A1/en>
- Android ScrollCapture：<https://developer.android.com/reference/android/view/ScrollCaptureCallback>、<https://developer.android.com/reference/android/view/ScrollCaptureSession>
- Chrome/Puppeteer/Playwright fixed 元素实测：<https://renderscreenshot.com/blog/full-page-screenshot-sticky-header>
- Playwright screenshot style：<https://playwright.dev/docs/api/class-page#page-screenshot>
- Shottr KB：<https://shottr.cc/kb/scrollingcapture>
- CleanShot：<https://cleanshot.com/features>、<https://www.thinkdifferent.blog/blog/cleanshot-x-measured/>
- Xnip：<https://xnipapp.com/scrolling-capture/>
- PicPick：<https://picpick.app/en/help/capture/>
- Snagit：<https://www.techsmith.com/learn/wp-content/uploads/2025/01/Snagit-Help-2024-EN.pdf>、<https://snagitpro.com/snagit-scrolling-capture-not-working/>
- PicSew：<https://docs.picsew.app/getting-started/extensions/scrolling-capture/>
- 华为滚动截屏限制：<https://consumer.huawei.com/cn/support/content/zh-cn15945844/>
- 社区：<https://global.v2ex.co/t/1197183>、<https://linux.do/t/topic/1518806>、<https://developer.huawei.com/consumer/cn/forum/topic/0201228997131287277>
