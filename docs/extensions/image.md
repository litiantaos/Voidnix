# 图片处理（image）

移除背景与拼接长图。移除背景默认 macOS 原生 Vision，可选接入云端 Bria RMBG-2.0（质量对齐 remove.bg 级模型）；拼接为 CoreGraphics 本地实现。

## 能力

- **移除背景**：两种引擎，设置页切换
  - **系统 Vision**（默认）：`VNGenerateForegroundInstanceMaskRequest`（macOS 14+ 内置模型，与「照片」抬起主体同一引擎），本地、免费、无网络；对毛发 / 半透明 / 复杂前景弱于专用模型
  - **Bria RMBG-2.0**（云端）：Bria `remove_background` 接口，新账户 100 次免费，之后 $0.018/张；需要 API Token（存本地扩展配置）；云端输入最长边默认 2048（可切 4096 / 1024 / 原始），>2MB 的图上传前重编码 JPEG q0.9；处理中显示「准备 / 上传并处理 / 下载结果」三阶段
  - 选型背景：remove.bg API 于 2026-12-01 迁移到 Leonardo（$0.1047/张、无免费层），故接入 Bria RMBG-2.0（同档质量、100 次免费 + $0.018/张）
- **拼接长图**：横向 / 纵向合成，支持间距（正值）与重叠（负值，如电影截图台词拼接避免截断字幕），统一尺寸（宽度 / 高度等比缩放，消除异型图参差）
- 支持 macOS 原生解码格式：PNG / JPEG / HEIC / HEIF / WebP / TIFF / BMP / GIF（Bria 引擎本地转码后上传）
- **移除背景支持多选批量**：一次「开始」逐张串行处理清单中所有未出结果的图（失败项可重试），结果按路径缓存；点行查看各自结果，复制当前张 / 保存全部
- 预览（棋盘格背景直观展示透明区域）、复制到剪贴板、保存到文件
- 输出默认与源文件同目录，命名 `{stem}.{nobg|stitch}.png`；可改输出目录

## UI

与 video 同构（见 [design.md](../design.md)「处理态」）：表单首组「通用」两项（模式 → 图片文件）+ 列表上方已选清单面板，主操作与进度归文件行尾；选图 / 投递后列表焦点落在文件行（回车即主操作）。`disableSearchInput` + `windowHeight: 'auto'`。

**媒体预览区**（列表上方、面板之上）：移除背景 = 棋盘格画布（画面 = 当前张结果优先、否则原图；切换 600ms **交叉淡入**——旧画面保留到新画面就绪，画布随当前张常驻、加载间隙不卸载，零空白零布局跳变；读取失败占位「无法预览」且不残留上一张画面）；拼接 = 实时预览（列表即预览，多图按布局合二为一，序号徽标；画布只读，点图切换当前张）。高度按屏高统一比例 30%（`currentMonitor` 逻辑高度，进入扩展 + 窗口获焦时刷新——窗口每次 show 定位光标屏，扩展保持激活下跨屏唤起不触发 deactivate/activate 周期、由获焦事件补刷新屏基数；模式/方向切换零高度跳变）。预览区**直接渲染、无布局动画**（高度一步到位，列表随布局直接落位）；窗口高度变化经 `animate_frame` 系统动画。

**已选图片面板**（`soft-card`，有图才出现；容器同 proxy 流量面板 / video 已选清单）：

- 头部：标题「已选图片」+ 数量（同标题字号）；处理中切为任务名（`正在移除背景 / 正在拼接长图`）+ muted 后缀（移除背景批量 `i/n` + Bria `准备图片… → 上传并处理中… → 下载结果…` / 本地 `正在抠图…`，拼接 `正在拼接…`），完成闪「处理完成」600ms（整批全成功才闪；有失败由 toast 说明，面板直接复位空闲态）。右侧「清空」/「添加」（清空全部已选 / 追加选择去重；处理中、完成闪现与保存导出期间隐藏，头部 `min-h-7` 不塌行高）。
- 行：文件名（`text-sm` 主信息）+ 三列元数据（尺寸 / 大小 / 格式，12px 固定列宽、统一左对齐，跨行纵向对齐，未探测显示 `—`）+ 移除背景结果勾（已出结果行点亮 `check`，未处理留空占位；批量处理时随队列逐行点亮）+ 行尾操作。行区限高 `max-h-48` 只滚清单、头部固定；追加滚到新增行，替换选择回顶。
- 行尾操作：拼接 = 上移 / 下移 / 移除（顺序即拼接顺序，首尾对应方向禁用）；移除背景 = 移除。处理中 / 完成闪现 / 保存导出期间隐藏（清单是任务输入基准），保留同宽占位防列跳动。
- **点行切换当前张**（标题 accent 着色，同 proxy 节点选中语义）；当前张 = 预览对象（复制也作用于它）。移除当前张时顺序接管下一张（末位取上一张）。
- 清空 / 排序 / 移除属面板内的次要操作，主操作（开始 / 复制 / 保存）归文件行（未选图时行尾「选择文件」做入口），面板操作可 Tab 到达。

**图片文件行**：标题 = 当前模式（**移除背景** / **拼接长图**）。副标题：移除背景 = 引擎核心状态（`移除背景引擎：系统 Vision（本地）` / Bria RMBG-2.0；Bria 未配 Token 时提示「使用前需配置 Bria API Token」）；拼接 = 不足两张时提示「至少需要两张图片」，凑够两张后不占副标题（行退化为单行）。副标题不换成文件元数据（文件信息归面板）。行尾未选 = 「选择文件」；已选 = 主操作（追加、去重归面板「添加」）：

- 移除背景：有未出结果的图 = **开始**（批量处理清单中所有未出结果的图，已出结果的复用；失败项/新加项因此可补齐重试）；有结果 = 复制（当前张）+ 保存（全部）
- 拼接 = 复制 + 保存（**凑够两张才渲染**，不足两张行尾无操作按钮；两张起点击惰性生成）
- 处理中 = 不定进度条（`BaseProgress`；图片链路无原生分母：Vision 同步推理 / 拼接 CoreGraphics / Bria 三段，绝不伪造百分比；图片处理不可取消故无取消按钮）

行回车 = 行尾主操作：无图 → 选择文件；移除背景有未出结果的图 → 开始；全部有结果 / 拼接就绪 → 保存。完成后闪满进度 600ms 再换结果操作按钮（批量全成功 toast 汇总，部分失败 toast `完成 x/n，y 张失败`）。

**共享输入集合**：两工具单一图片源（`images`，顺序即拼接序）——选择 / 添加 / 清空 / finder-ext 投递同一集合（去重追加、清空整体重置），移除背景批量消费全列表（结果按路径缓存，切换 / 排序不丢），拼接消费全列表；切换工具不重选图。首次选择按文件名升序（拼接顺序的确定性默认），后续添加按选择顺序追加。引擎 / 云端最长边变更时既有结果失效（避免用旧引擎结果复制 / 保存）；处理期间变更则本轮沿用发起时快照、结束后整批作废（不产生混源结果）。新会话（搜索 / 工具列表进入）清空现场（工具选择保留）；处理中 / 保存导出中 fresh 重入保留现场，完成闪现期照常重置。

**跨扩展接收**：finder-ext 等经同页 window CustomEvent `image-pending-input-path` 同步投递路径数组（访达多选区全量带入），`pendingInputPaths` watch（immediate）后按张数分流——单张直达移除背景（追加 + 设为当前张，只改本地不落盘默认），多张自动切拼接模式（选区序即拼接序）并整体替换共享集合。

- **移除背景**：选图（可多张）→ 行尾开始 → **批量队列**逐张串行处理（面板 `i/n` + 阶段，行状态勾逐行点亮）→ 完成闪（整批全成功）+ 汇总 toast → 点行查看各自结果（交叉淡入）→ 复制当前张 / 保存全部
- **拼接**：添加多图；方向 / 统一尺寸（500 / 1000 / 2000）/ 间距参数；**惰性生成**——复制 / 保存时才拼接（生成期间面板显示「正在拼接长图」，行尾进度），文件或参数变更（指纹）后自动重新生成

## 核心

Vision 模型内置于系统，GPU 加速，通常 <1s；Bria 走网络，耗时取决于链路与图片尺寸。所有 ObjC 操作在 `autoreleasepool` 内执行，本地命令在 `spawn_blocking` 中调用（Vision `performRequests` 与 CoreGraphics 位图合成均同步阻塞）。

### 移除背景（remove_bg.rs / bria.rs）

- **Vision**：NSImage 加载 → CGImage → `VNImageRequestHandler` → `VNGenerateForegroundInstanceMaskRequest` → `VNInstanceMaskObservation` → `generateMaskedImageOfInstances`（背景已置透明黑 CVPixelBuffer）→ CIImage 渲染 → PNG 编码。alloc+init 对象在返回前逐一 release，错误路径交 autoreleasepool 回收
- **Bria**：路径校验 → NSImage 解码取尺寸 → 按 `maxEdge`（0 = 原始，2048 / 4096 / 1024）与 20MP 上限算缩放比 → JPEG/PNG/WEBP 且无需缩放/未超 2MB 直接透传，其余等比缩放到目标尺寸、白底绘制后 ImageIO 转 JPEG（q0.9；未缩放且重编码反而更大则回退原始字节）→ base64 → `POST /v2/image/edit/remove_background`（`api_token` 头，`sync: true`，`preserve_alpha: true`）→ 校验结果 URL（https + 公网，防 SSRF）→ 下载 PNG → 解析 IHDR 取尺寸 → 临时文件（结果）。HTTP 错误按 401/402/403/406/413/415/429/5xx 映射为可读文案。`Channel<String>` 推送 `preparing / uploading / downloading`，前端映射为面板标题的处理中阶段后缀

### 拼接（stitch.rs）

逐张加载 → 统一尺寸等比缩放 → 计算布局（纵向宽度取最大值水平居中，横向高度取最大值垂直居中）→ RGBA 位图上下文逐张绘制 → PNG。`gap` 正值=间距、负值=重叠。**逆序绘制**（painter's algorithm 后绘制者覆盖先绘制者——首张图最后绘制 = 最上层，重叠时后续图仅露出底部台词）。

### 共用（shared.rs）

`load_image`（NSImage → CGImage，path_guard 安全校验）/ `encode_png`（NSBitmapImageRep）/ `probe`（`image_probe`：NSImage representation 的像素元数据 + fs metadata，不绘制、不取 CGImage；rep 无像素尺寸时回退 CGImage）/ `build_result`（PNG 字节 → 写临时文件 `voidnix_image_` 前缀，启动期 `cleanup_all_voidnix_temps` 自动清理；结果只返回临时文件路径，预览经 `image_read_preview` 按需读取——批量处理不在 IPC 里搬运 base64）/ `save_png_safely`。

全局 `BUSY` AtomicBool：同时仅允许一个图片处理任务，互斥移除背景与拼接。

## 命令

- `image_remove_bg`（inputPath / engine?: `vision` | `bria` / token? / maxEdge? / onProgress: Channel；返回临时文件路径，批量由前端串行发起）
- `image_stitch`（inputPaths / direction / gap / resize）
- `image_read_preview`（返回 data URL，WKWebView 系统解码器预览全格式；原图与结果临时文件共用）
- `image_probe`（尺寸 / 大小 / 格式，已选清单面板的列数据源；不解码整图）
- `image_save_result`（tempPath → outputPath，复用临时文件不重复处理）
- `image_copy_to_clipboard`（PNG 含透明通道）

框架：`pick_files`（扩展名白名单）/ `pick_directory`。

## 配置

`extensions/image/config.json`（defineConfig）：

- `defaultTool`（用户主动切换工具时写回，投递直达只改会话内状态不落盘）
- `outputDir`（空 = 与源文件同目录）
- `removeBgEngine`（`vision` 默认 / `bria`）
- `briaToken`（Bria `api_token` 请求头；明文存本地配置）
- `briaMaxEdge`（云端输入最长边，默认 `2048`；`0` = 原始，`4096` / `1024` 可选）

设置入口：搜索栏右侧齿轮（`Actions.vue`）→ `config` 子视图。引擎切到 Bria 后展示最长边、Token 输入与 Bria 控制台入口；Token 为空时直接点移除背景会 toast 引导。

## 目录

```
extensions/image/
├── index.ts / config.ts / logic.ts / locales.ts
├── View.vue / Settings.vue / Actions.vue
└── native/
    ├── mod.rs       # 命令入口 + BUSY 锁
    ├── remove_bg.rs # Vision 前景分割
    ├── bria.rs      # Bria RMBG-2.0 云端请求
    ├── stitch.rs    # CoreGraphics 位图合成 + 布局计算
    └── shared.rs    # 加载 / PNG·JPEG 编码 / 临时文件 / 结果构建
```
