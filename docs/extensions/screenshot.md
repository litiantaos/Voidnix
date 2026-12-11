# screenshot

区域截屏 + 标注 + OCR/二维码识别 + 钉图 + 滚动长截图 + 区域录屏。原生 CALayer 直接渲染 CGImage（零拷贝），WKWebView 透明覆盖做交互层。

## 架构

- 截图渲染走 ObjC++ 桥（`screenshot_overlay.mm`）把 CGImage 直接设为 `CALayer.contents`，按键到显示 ~20-30ms
- 标注/选区/工具栏走 Vue（`windows/Operation.vue` + `composables/`）
- 文字标注双样式：纯文本 / 底色模式（`input-method-line/fill` 字母图标切换，位于颜色选择器之前，后接字号滑杆；状态 `annotTextBg` 落 `Shape.textBg`），选中已有标注时参数（字号/颜色/底色）回灌、切换即改形（同 blurMode 范式，颜色实时作用于编辑中占位 shape）
- 底色模式：整块圆角底（宽度 = max(换行盒宽, 实际最大行宽) + 内边距——自适应时贴合内容，手动拉宽后保留手动宽度），文字按底色亮度自动取黑/白对比色；编辑态 textarea 同步底色/内边距/对比色所见即所得，外侧虚线拖动框圆角统一按「底色块圆角 + 4px 间隙」随字号缩放（底色模式与色块同心，纯文本同公式，两模式切换圆角不跳变），右侧控制点贴住虚线编辑框右边框（含内边距 + 触控边距，垂直中心按实时内容行数跟随）
- 文字编辑中全局快捷键整体让位（`textInput.visible` 早退）：编辑框 keydown 冒泡到根节点，不拦下时输入 `f` 会触发 F 全屏（选区被改写整屏 + rootEl 抢焦，编辑中断），Cmd+Z/Backspace 会误删标注；Esc/Cmd+Enter 由编辑框自身消费并 `stopPropagation`（否则 `cancelText`/`commitText` 同步改写 visible 后，根节点会二次当成取消截屏 / 复制）
- 文字框宽度自适应：初始 40（`TEXT_MIN_WIDTH`）、下限 16（`TEXT_AUTO_MIN_WIDTH`），measureText 实测最大行宽、直读 textarea 值使拼音组词期间实时跟随；宽度变化联动高度重算，拖手柄改宽时换行与编辑框实时贴合，编辑器挂载帧即校正高度（多行不闪单行），字号变化后宽度按实时内容重自适应并同步编辑输入框（提交用输入框宽度，不同步会造成进/出编辑态底色宽度跳变）；拖手柄手动调宽后自适应让位（重开编辑复位）；文字原点建框/拖动时取整（小数坐标下 DOM 与 canvas 栅格取整不同，会产生提交偏移）
- 编辑态↔提交态零位移：提交文字由 DOM 呈现层渲染（`pre-wrap` div，与编辑态 textarea 同渲染管线）；仅导出（复制/保存/钉图/OCR）时经 canvasText begin/end 临时烧录进标注 canvas（`alphabetic` 基线 + CSS 行盒 max 公式 + 实测基线补偿 `Shape.baselineAdjust`）。烧录前先 `commitText()` 固化编辑中的文本（未点外部确认也能进导出图：shape 写入完整 text/换行/基线补偿后撤除 textarea，四条导出路径统一在 `beginCanvasText` 覆盖）
- 工具条 / 色板：`acrylic-bar`（与主搜索框同款，soft-surface 材质 + `--shadow-bar`）；工具、颜色触发器与色板色块统一为 ghost 按钮（色点是按钮内容，选中色 / 展开中的触发器走 `ui-active` 面）；文字样式 / 模糊模式 / 录屏帧率统一为 28px 高 ghost 单按钮切换（宽度自适应；当前图标 / 值 + 右侧线性小箭头）；贴图悬停条：`mica-bar`
- 放大镜底图：capture 成功后与 enter **并行** ImageIO 编码 `picker.jpg`（任务独立 Retain CGImage；原子 rename）；前端 `loadPickerImage` 轮询就绪（主屏 Retina 编码更慢，禁止单次读空即放弃）
- 选区阶段（`phase === 'select'`，尚无工具栏）底部居中轻量快捷键提示：`Esc` 取消 / `F` 全屏 / `C` 复制色值；有上次选区时追加 `R` 恢复（`mica-panel` + kbd 样式，与 `onKeyDown` 对齐）
- 取色复制（`C`）是终点动作：写入剪贴板成功后立即退出截屏（`doCancel`，交还原前台焦点），同时 toast「已复制 #RRGGBB」。toast 窗口层级为 `NSStatusWindowLevel + 2`（27，高于截图浮层 25），关窗淡出期间反馈即已可见；截图窗口是独立入口（无页内 toast）。写入失败时保留浮层不动、不报成功（用户可继续取色）
- 提示条与标注工具栏进出场：`Transition` + 浮层范式（进 150ms `ease-out` opacity/translate-y/scale，出 100ms `ease-in` 反向；`appear` 首次挂载亦进场）
- 工具栏位置 = `f(选区, 实测尺寸)`：尺寸由根节点 `ResizeObserver` 单一维护（不维护估算值）；尺寸未就绪时只渲染 `visibility:hidden` 占位，首次可见帧即正确 gap；工具切换/字体/语言等布局变化自动重算。`watch` 只消费结果（scroll 工具栏矩形 + 已打开子面板锚点），不再触发测量
- crop 两条路径（PNG / CGImage）均整体包 `objc2::rc::autoreleasepool`——compose 与编码链上的便捷构造对象（NSGraphicsContext/NSDictionary/NSData/rep.CGImage）均 autoreleased，worker 线程无 pool 时 autorelease 永不执行，实测每次 OCR 泄漏约 12MB（40 次累计 475MB）；pool 修复后零增长。autoreleased（+0）对象一律交 pool 释放、禁止手动 release——`representationUsingType:properties:` 返回的 PNG NSData 曾被手动 release，加 pool 后变成过度释放，pool drain 二次释放已析构对象，走 PNG 路径的复制/保存/钉图即 SIGSEGV 崩溃（alloc+init 自持有的 rep/NSImage 除外，仍配对手动 release；OCR 走 CGImage 路径不受影响）。`compose_annotated_rep` 与 `detect_text_regions` 借用会话 CGImage 期间均 `CGImageRetain` 防合成/识别中 `store_cg_image` 换图释放旧图（use-after-free），出口配对 Release
- `native/` 按职责分：session（截图会话）、ocr（Vision 进程内识别）、pin（钉图窗口）、scroll_capture/（滚动长截图：state / encode / stitch / mouse / 命令）、crop（裁剪 + 标注合成：`compose_annotated_rep` 统一合成，PNG 路径供 copy/save/pin、CGImage 路径供 OCR）、record（录屏：SCK 桥 + 状态机 + 菜单栏计时）、ffi（ObjC++ 桥）、setup（启动钩子/快捷键）

## 约束

- 需**录屏权限**（`CGDisplayCreateImage`），未授权返回中文错误

### 多屏捕获

- **捕获光标所在显示器**：`CGMainDisplayID` 初始化 → 安全 `CGGetDisplaysWithPoint` → 优先 `CGDisplayCreateImage`，失败改 `CGWindowListCreateImage` 同 bounds，**不回落主屏**
- **overlay 几何**：以 capture 时 `surface.display_id` 对应 `NSScreen` 为第一优先（enter 时点仅 fallback）
- **Space 绑定**：SkyLight 把窗口绑到**所有显示器** Current Space（副屏独立 Space）；`CanJoinAllSpaces`
- **不跨屏框选**

### 坐标

- 前端选区为**屏内本地坐标**
- `CaptureSurface.origin` 仅 native 出口换算

### 窗口与焦点

- enter 即 contentView **opacity=1**，`claim_key` 多拍 + `overlay_ready` 再 claim
- 换屏/冷启动会丢 key；`acceptsFirstMouse` 可重试安装；启动预热 WebView

### 指针注入

- **select 阶段指针由原生 NSEvent local+global monitor 注入 `__screenshotPointer`**：global 仅在未 key 时注入，避免与 local 双份；冷启动首击常被系统当激活 / 穿到下层，DOM mousedown 不可靠
- **annotate/scroll 仍走 DOM**

### 快捷键

- 分发路径**禁止提前 `activate_app`**（会让前台 app resign active 可见失焦）；activation 延迟到 capture 完成后 enter 阶段的 `voidnix_screenshot_claim_key`（activate → makeKey，此时 overlay 已全屏可见，失焦被遮住用户无感）
- 会话中再按截屏快捷键 = **取消/解卡**

### 智能吸附

- `CGWindowListCopyWindowInfo` 枚举可见窗口矩形（layer∈[0,24)，含本应用 Floating 主窗；截屏 overlay/钉图在 Status=25 已排除），与目标屏相交后减 origin 变本地（智能吸附选区）
- 候选过滤（`is_snap_candidate`）：`kCGWindowSharingState = NSWindowSharingNone(0)` 的窗口**不纳入**——不可截屏的窗口在截图里本就是空洞，且系统/第三方全屏透明浮层常以 sharing=none 出现（典型：工具/系统类全屏透明浮层，纳入后命中恒为整屏——表现即整屏高亮、尺寸标签恒为整屏）。另排除 WindowManager / Window Server 系统浮层与自身全屏窗口（预热截屏 overlay），本应用主窗（780×520）不受影响
- 全屏工具浮层降级（`is_deferred_overlay`）：非前台 App 的 floating 及以上全屏窗口（HazeOver / Bartender / Lunar / 录屏控件等透明覆盖层，截屏图里不出现；不区分在前台窗口之上还是之下——调暗背景类浮层可能压在前台窗口下面）排到候选末尾——真实窗口优先，只有无其它命中时才兜底选中；layer 0 的后台全屏窗口与前台全屏 App 保持原序，前台是 Voidnix 自身/未知时非自身 floating 全屏窗口一律降级

### OCR / 跨 Space

- Vision OCR 经 `objc2-vision` 进程内调用 `VNRecognizeTextRequest` + `VNDetectBarcodesRequest`（zh-Hans / zh-Hant / en-US / ja 文字 + QR/条码），一次请求同时返回文字和二维码内容（`OcrResult { text, qr }`）。原实现 `swift -e` 子进程每次要启动 Swift 解释器 + 编译脚本 + 冷加载 Vision/AppKit（实测 0.3s 起步）叠加 PNG 编码落盘/解码往返；进程内 `crop_cg_with_annotation` 直接产出合成标注的 CGImage 喂 `VNImageRequestHandler`，零子进程零落盘。`detect_text_regions` 直接消费截屏会话的原始 CGImage（不再绕道 picker.jpg 磁盘解码——原落盘仅为跨进程传图）
- OCR 会话状态（预览图/识别文本/错误/加载态）存模块级 `ocrSession`（index.ts 导出，OcrView 绑定而非组件局部）：KeepAlive 缓存超限 LRU 驱逐会销毁视图，重挂载直接从会话恢复现场（识别进行中被驱逐亦然，invoke 回调写会话；窗口隐藏走 content-visibility 冻结，状态原样保留）；新 OCR 数据注入（`pendingOcrData`）时经视图 watch 重置。跨 navigate 重载不存活（重载后 `activeSubview` 已丢，无恢复入口）
- 结果窗口高度封顶（subview `auto` 高度）：输入框高度弹性——内容自然撑高、超限框内滚动；上限从 `get_window_max_height` 命令推导（placement/光标屏 visibleFrame × 0.9，与 `set_main_frame` 的 Rust clamp 同源）− 固定部分（chrome + 预览 h-44 + 操作按钮行 ≈ 318）− 余量，内容恒不超窗，窗口级零滚动
- 识别期间预览区覆磨砂加载遮罩（浅色磨砂底 `--mica-shell-fill` + `backdrop-blur-xs` + `BaseEmptyState` loading 居中，进出场 opacity 过渡；`ocrSession.loading` 驱动，识别中被 LRU 驱逐重挂载遮罩仍在）：预览图即时显示（注入 `pendingOcrData` 即写 `ocrSession.imageUrl`），结果到达即卸载遮罩渲染文本与操作按钮行。预览区滚动层与遮罩分层（同为外层容器直接子级）——滚动容器内的 absolute 遮罩只覆盖初始视口且随长图滚走，分层后遮罩钉住视口不参与滚动（e2e `screenshot.spec.ts` 回归锁）；外层 `overflow-hidden` + `radius-panel` 把图片与遮罩四角裁进圆角（分层后圆角与滚动不在同一元素，须显式裁剪防直角溢出）
- 操作按钮行（横排 `BaseButton` + `gap-2`，识别完成后渲染）：左右键环形切换选中（`ui-active` 高亮），回车触发当前项，点击即选中并执行；默认选中首项（复制）。让位语义与 BaseList 对齐——textarea 聚焦（编辑识别结果）时左右键移动光标、回车换行，blur（点击预览区等）恢复导航；KeepAlive deactivate / 模态弹窗 / IME 合成 / 整窗视图期间不响应；Enter 执行即消费（`stopImmediatePropagation`，防全局导航重复响应），auto-repeat 不触发。跨扩展转移归首项，subview 往返与窗口唤起保留
- Skylight `move_window_to_active_space` 跨 Space

## 录屏（复用截屏选区 + 剪辑台）

录屏是截屏域的第二条出口：**选区与入口完全复用截屏 overlay 的标注工具栏**（冻结画面 +
智能窗口吸附 + 放大镜 + 上次选区 `R` 恢复），点工具栏「录屏」把「抓一帧」换成「录一段」，
落盘后自动进 video 扩展的独立剪辑台，形成「截屏选区 → 录屏 → 剪辑 → 导出」闭环。

### 交互

- 入口：`Alt+S` 截屏 overlay → 拉选区（或 `F` 全屏 / `R` 恢复）→ 标注工具栏「录屏」
  按钮（与 OCR / 滚动截屏 / 钉图同组）。**无独立录屏快捷键**。录制的是实时选区画面，
  标注工具画的形状不入镜（overlay 被 SCK 排除，工具栏只是入口）。
- 点「录屏」展开与主工具栏同款的**单行子面板**（同一 `palette-surface` 材质），
  「录屏」触发按钮在子面板展开期间保持 active（与颜色子面板一致）：
  系统声音 / 麦克风图标开关（按状态换 mute/mic-off 图标 + active 高亮）、
  帧率 30 / 60 单按钮切换（28px 高 ghost 按钮、宽度自适应，值 + 右侧线性小箭头，点击循环；配置为其它合法值时直接显示当前值，点击归一到 30/60）、打开剪辑开关 + 图标主按钮（title 开始录屏）。改动即时经
  `screenshot-record-prefs` 事件交给 main 窗口写 config 持久化（子窗口无 store
  权限）；overlay 初始值由 Rust 注入 `ScreenshotData.record_prefs`（main 窗口
  config watch 同步的当前值）。
- 点「开始录屏」后 overlay 显示 **3 秒倒计时**（选区中心，Esc 取消；倒计时期间 Palette
  隐藏、整层吞鼠标），倒计时结束才真正调用 SCK；启动失败则 Palette 恢复可重试。
  **键盘锁覆盖倒计时到 native 启动返回的全程**（`starting`，仅放行 Esc）：倒计时归零后
  Palette 已重现但 SCK 仍在启动，不锁则 Enter/C/F 会关 overlay 触发 `cancel_pending_start`，
  录制被静默取消还弹「已取消」错误。`Starting` 的 native 在途取消仍保留（Esc / 再按截屏快捷键）。
- 录制中再按截屏快捷键（`Alt+S`）= 停止（复用既有快捷键，不新增绑定）；菜单栏
  「录屏」段「停止录屏 00:12」为主入口（每秒刷新）。开始 toast 提示这两个停止入口。
  `Stopping` 期间再按不重复停流，Rust emit `screenshot-recording-stopping` → 扩展入口
  模块级 `listen` 弹 i18n toast「正在保存录屏，请稍候」（Rust 侧不硬编码语言）。
- **启动在途可取消**：`Starting` 期间 Esc 关 overlay / 再按截屏快捷键 → `Cancelling`，
  启动命令返回后 abort 原生实例并删除半成品，不会出现「界面已关、后台在录」；
  正常启动（毫秒级）完成后 overlay 才关闭，此时 Esc 已不触发取消。
- 开始后 overlay 淡出并把焦点还给原前台 app。
- 停止 → ScreenCaptureKit 收尾（moov 落盘）→ Rust emit `screenshot-recording-saved`
  （或 `-failed`）→ 主窗 toast「录屏已保存 · 时长」；`openClipAfterRecord` 开启时
  经同页 CustomEvent `video-clip-open` 交给 video 扩展打开剪辑窗口（video 侧先查
  FFmpeg core，缺失时 toast 提示而不打开必然报错的窗口）。
- **收尾异常不删数据**：停流报错 / moov 超时但文件非空时仍按 saved 上报（payload 带
  `warning`，toast 提示「已保存但收尾异常」）并尝试进剪辑台；仅空文件按 failed 清理。
- **麦克风预检**：开启麦克风且 TCC 已拒绝/受限时，启动前返回可读错误（而不是 SCK 的
  `-3820` 英文错误）；未决时由 SCK 触发系统授权弹窗。
- 录屏归属截屏扩展的边界：剪辑台交接只走跨扩展事件（`video/index.ts` setup 监听），
  不在 Rust/TS 侧 import video 内部，保持扩展自治。

### 采集（`native/record.mm` + `native/record.rs`）

- **ScreenCaptureKit + `SCRecordingOutput`**（macOS 15+）：`SCContentFilter(display:
excludingApplications:)` 排除本应用（overlay 淡出、toast、菜单栏都不入镜），
  `SCStreamConfiguration.sourceRect` 取显示器**本地 points**（左上原点），
  `width/height = 选区 × backing scale`（H.264 要求偶数）保住 Retina 原生分辨率；
  H.264 + MP4 由系统直接落盘，无自建 AVAssetWriter/帧调度。
- 音频：默认录系统声音（`capturesAudio` + `excludesCurrentProcessAudio`），麦克风可选
  （`captureMicrophone`，需 `NSMicrophoneUsageDescription` 与 TCC）。两者同时开启时
  系统混为一条 AAC 音轨（`mixesAudioWithMicrophone` 默认 YES）。
- 帧率：录屏弹出菜单 30 / 60（Rust clamp 15–60）。SCK 按内容变化出帧，**产物是 VFR**
  （静态画面帧少、平均帧率可能低于设定值），剪辑台按 ffprobe `avg_frame_rate`
  量化时间线，属已知边界。
- 状态机 `Idle → Starting → Recording → Stopping → Idle`（Starting 可被取消到
  `Cancelling → Idle`）：启动是异步 completion（桥内信号量同步后由 `spawn_blocking`
  承接，不占 tokio worker），停止为异步收尾（结果经 finish 回调回报）；
  终态收束统一走 `finish()`（delegate / 双端看门狗 / 启动失败），CAS 幂等。
- 停止入口两处：截屏快捷键（录制中语义变为停止，`setup::register_shortcut_hook`）、
  菜单栏贡献段（`menubar::register`，录制中才非空，1s ticker 刷新计时）。**停止时
  显式 `stopCapture` 并释放 recorder**（系统录屏指示器/采集会话随之结束，不只等
  RecordingOutput 收尾）；菜单项收尾后补一拍延迟刷新，防菜单打开期间重建被跳过导致
  「停止录屏」项残留。app 退出中断录制不保证文件可播（v1 边界）。

### 存储与配置

- 输出与截屏**共用 `savePath`**（空 = `~/Downloads`）下 `recording_<unix-ms>.mp4`，
  同毫秒冲突加序号。截屏保存也读 Rust 注入的同一路径（overlay 子窗口无 store 权限，
  此前只读子窗口默认值导致设置不生效，现由 `ScreenshotData.save_path` 下发）。
- 配置（`extensions/screenshot/config.ts`）：`savePath` / `recordFps` /
  `recordSystemAudio` / `recordMicrophone` / `openClipAfterRecord`。四个录制选项在
  工具栏弹出菜单里改（即时落 config）；设置页只保留「保存位置」一行（副标题显示
  当前路径，右侧「选择」按钮打开目录选择器；空 = `~/Downloads`）。
  **录屏参数权威在 Rust**（overlay 子窗口无 store 权限）：main 窗口 setup 内的
  config watch（`immediate`）经 `set_screenshot_record_config` 同步；overlay 只发选区。
- 录制依赖 `SCRecordingOutput`（macOS 15+）；bundle 声明 `LSMinimumSystemVersion 26.0`
  （与 README 系统要求一致），避免更老系统在 dyld 解析 `SCRecordingOutput` 时整个
  启动器起不来。
- 命令：`start_screen_recording`（工具栏按钮 → 选区 + scale + 本次 prefs，返回启动结果）、
  `set_screenshot_record_config`。停止由 Rust 内部（截屏快捷键/菜单栏）触发，不暴露 IPC。

## 钉图

- **两个入口**：`pin_image`（截屏选区：裁剪+标注合成，按选区屏内坐标落位）与 `pin_image_data`（外部图片数据 URL，如剪贴板图片记录：像素 ÷ 光标屏 backing scale 得点尺寸，超可见区 90% 等比缩小，光标居中后 clamp 进可见区；主窗先 `hide_main` 归还焦点再建窗，关闭时 `restore_pin_focus` 归还），共用 `create_pin_window` 收尾（CGImage 引用 + 临时文件所有权在 guard/Drop 里结算）。
- **多窗**：每次钉图创建独立 `WebviewWindow`（`pin.html`，label 取毫秒时间戳），可同时钉多张；`NSStatusWindowLevel` + `always_on_top` + `CanJoinAllSpaces | FullScreenAuxiliary | Stationary`，`setHidesOnDeactivate:false`，切应用/切 Space 常驻，圆角 10（对齐 `radius-panel`）。
- **渲染**：截图经 `crop_with_annotation` 合成标注后直接装 `CALayer` 背景（`kCAGravityResize`），不走 `<img>`；每窗一个临时 PNG（`TempHandle` guard），窗口 `Destroyed` 时移除注册并自动删文件。
- **拖动**：无装饰窗口整面 `mousedown` → 全局 `mousemove` 按屏幕坐标差 `setPosition`（rAF 合帧，工具栏 `stop` 不接管），不用原生 drag region。
- **缩放**：滚轮累积经 rAF 转绝对 scale（前端 clamp 0.2–8 倍；Rust 侧 0.01–100 硬 clamp），以窗口中心为锚，尺寸由 `orig × scale` 一次算出（不读当前 frame 迭代相乘，避免系统规整 origin 造成的比例漂移）；缩放期间底部控件淡出，停滚 220ms 后恢复。
- **透明度**：悬停工具栏滑杆 20%–100%（Rust clamp 0.1–1.0）实时 `setAlphaValue`；窗口窄于 180px 时滑杆隐藏、只留关闭按钮。
- **悬停**：失焦 NSWindow 的 WKWebView 不派发 `mouseenter/leave`，前端每 80ms 轮询 `pin_global_mouse` 与窗口 frame 比较驱动工具栏显隐。
- **关闭**：`Esc`（exact）或工具栏关闭按钮 → `restore_pin_focus` 把焦点还给钉图前的应用 PID → `close()`；钉图不占用主窗，也不改变主窗显隐。

## 数据存储

`last-selection.json`（屏内本地坐标，上次确认选区）：动作执行（copy/save/pin/ocr/scroll/record）时经 `save_last_selection` 命令落盘到 ext_data_dir，启动时回灌内存，供下次截图 `R` 键恢复（跨屏/分辨率变化时 clamp 到当前屏）。其余临时文件落 `$TMPDIR/voidnix*`（picker.jpg 预览、clip/pin/scroll 中间 PNG、voidnix-icon- 图标缓存），由 `runtime::storage::cleanup_all_voidnix_temps()` 在 `lib.rs` setup 启动期统一清理（覆盖 `voidnix_*` / `voidnix-icon-*` / `voidnix/picker.jpg` 三个前缀族，另清 `voidnix/clip/` 剪辑台中间产物）。`save_png_safely()` 提供 create_dir_all + path_guard + write 统一接口，供 save_screenshot / save_scroll_result 共用。配置通过 `extensions/screenshot/config.ts`（defineConfig 自管 `savePath` 与录屏参数）。

## 滚动截屏拼接算法

纯像素路径（`scroll_capture/stitch.rs` + `encode.rs`）：CG 选区抓帧（12ms/帧）→ 行签名位移匹配（`find_offset_from_sigs_masked`，正文行 mask）→ 底部固定带检测（`detect_bottom_band`）→ 追加式拼接（`apply_viewport_frame`）。方案调研与取舍（T 检测为何被否决、业界同类对照）见 [scroll-capture.md](scroll-capture.md)。

**长图布局**：`buf = header + body + footer`。首帧整帧写入；之后**只追加正文**，header 永远停留在首帧位置、不需要检测——这从根上避免了「header 被当成正文反复拷贝」的拖影，毛玻璃/动态 header 天然只出现一次；正文里的 sticky 子表头同理：卡住时其行静态（不进 mask、不进底部追加条），只随正文入图一次，被它遮挡的内容先经过底部追加条（捕获）才滚到顶部（遮挡），零丢失。footer 是底部固定带 B，需要识别，避免每步把 footer 当新内容追加。

**位移匹配**：多项式滚动哈希（base 31），按精确匹配计数（match ratio），置信度阈值 0.25。全程只用「同位置行差异 > 2」的正文行做 mask（不足 4 行回退全行）：固定 header/footer 不参与，避免大 footer 单独让 `k=0` 拿到 25% 匹配率。

**底部固定带检测**：从帧底向上找「同位置跨帧不变」的行（允许 1 行 gap，覆盖闪烁光标/小动画），得到 B；连续两次候选相差 ≤2px 锁定（取较大值，宁高勿低）；最多 6 次或累计位移 ≥ h/2 仍无一致结论则强制锁定——取最后一次候选（<8px 视为无 footer），无候选才回退 B=0。半透明 footer 顶部像素会变、静态后缀会低估 B（实测 124px vs 实际 141px，顶部 17px 被当正文反复追加）；因此再在 B 上方 64px 内找「跨帧同位置、覆盖≥75% 宽度的水平过渡」，候选 ≤4 条时取最靠近静态带的一条把 B 补到该边界（周期表格线候选过多则忽略）。锁定前不拼接，只累计位移 S；锁定时先用「首帧 ↔ 当前帧」直接匹配校准 S（解锁窗口内丢帧会让累计值低估、catch_up 接缝出现缺口），再一次 `catch_up` 把当前帧 footer 上方的 S 行新正文追加到首帧正文尾部。

**追加式拼接**：Forward 在 `old_total - B` 处插入当前帧 `[h-B-k, h-B)` 的 k 行新正文，再把 footer 挪到新的底部并用当前帧刷新；Backward 截掉尾部 k 行并上移 footer；`k=0` 只刷新 footer。正文旧像素不再被整段重写，k 有 1px 误差时最多影响接缝（误差不复合：每步追加内容锚定当前帧实际行号），不会把整段正文拖花。`k > h-B`（无重叠）时丢帧。**B 误判不对称**：高估无害——被多算进 footer 的正文会随滚动经过 `h-B` 边界照常入图，末帧底部 B 行恰好补齐收尾，零丢失零重复；低估才会每步重复 `min(k, B真−B)` 行 footer。锁定取 max、refine 只向上补，都是向无害侧倾斜。

**取舍**：正文像素一次写入不回访——视口内迟到加载的内容（懒加载图片出图）不再像旧「末尾刷新」那样自愈；全窗口回写需要识别顶部固定带 T，已被否决（T 失败会把 header 反复贴进正文，见 scroll-capture.md 的 v1 记录）。视口中部悬浮元素（FAB/浮窗）不在顶部也不构成 footer，仍会随底部条重复——像素级工具的共同局限，选区规避是兜底。

**输出**：header（首帧一次）+ body + footer（最后帧一次）。固定 footer、动态 footer、无 footer 都走同一条路径；header 不需要识别，毛玻璃/动态 header 也不会被反复拷贝。

**自动停止检测**：`capture_loop` 追踪 `static_streak`（连续无可判定位移的帧数，**含被丢弃的帧**——无滚动 + ≥4 行原地动画的页面 mask 全失配、帧被永久丢弃，不计入则提示永不出现），达到 20 帧（~240ms）时发 `screenshot-scroll-stopped` 事件，前端显示"已到底部"提示。

**工具栏布局**：scroll 模式下 AnnotationPalette 通过 `set_scroll_toolbar_rect` 命令把屏幕矩形同步给 Rust，`mouse_monitor` 的穿透洞排除该区域（`in_hole = in_sel && !in_toolbar`），工具栏即使落在选区内（insideBottom 布局）也可点击；显式 `pointerEvents:auto` 覆盖父级 `none`。
