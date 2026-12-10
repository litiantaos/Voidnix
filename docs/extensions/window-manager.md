# window-manager

拖动窗口，自动分屏。两个**独立**的面板共用同一个全屏 overlay 窗口：**布局面板**（鼠标移至任意屏顶部中央触发区显示，移出面板即自动收起）与**切换面板**（`Option+Tab` 唤出，屏幕居中）。两者互斥呈现，各自有独立开关。

## 能力

- 两个独立开关：`config.layoutEnabled`（布局面板：顶部触发区 + 顶部布局条）与 `config.switcherEnabled`（切换面板：快捷键注册 + 居中切换器），watch immediate → `set_window_manager_panels`；关闭时不吞全局按键、对应面板无响应
- **单窗口 overlay 生命周期**：两个面板共用一个 `window-switcher` NSWindow/WebView；任一面板启用即预建（启动配置启用走 `setup`，运行时开关翻转到启用走 `set_window_manager_panels` 内 spawn_blocking `prepare_window`，幂等跳过已存在窗口——首次唤出不冷启动）；两个开关都关闭后快捷键已注销、顶部触发区已停；禁用只停监听 + 注销键位，不再销毁 WKWebView（teardown 会抛 C++ foreign exception）
- 自定义尺寸：`customWidth` / `customHeight`（floor/cap 权威在 `native/mod.rs`，CI `check:wm-bounds` 镜像 TS `BOUNDS`）
- 布局：四角 / 上下半 / 左右半 / 全屏 / 居中 / 自定义居中尺寸
- **多屏**：布局相对窗口所在屏；多屏时面板末组提供 prev/next display（相对几何映射到邻屏）
- **窗口切换器**：`Option+Tab`（默认）唤出切换面板，按最近使用平铺浏览全部窗口缩略图，按住 Option 循环、松开切换；键位注册随切换面板开关（框架 `isEnabled` 启动 / 覆盖重注册跳过 + 扩展 setup watch 运行时翻转）
- **布局面板独立显隐**：顶部触发区只唤出布局面板，鼠标移出面板（含 10px 外扩命中区）即自动收起；触发后 2s 内未把鼠标移进面板视为路过自动收起；未进入面板前离开「触发区 → 面板」竖直通道立即收起（长宽限只服务下移进面板，不拖住放弃操作）。切换面板打开期间不响应顶部悬停；切换面板唤出时布局面板静默收起（同一窗口复用，不闪空窗）
- **设置分组**：「窗口布局」（布局面板开关 + 自定义尺寸）与「窗口切换」（切换面板开关 + 快捷键，默认 `Alt+Tab`）

## 多屏坐标

两套坐标系严格分离，禁止混用：

- **Cocoa**（`NSScreen.frame`，左下原点、y 向上）：snap 面板定位、鼠标命中（与 `NSEvent.mouseLocation` 一致）
- **AX**（primary 左上原点、y 向下）：`AXPosition` / `AXSize` / System Events position

翻转锚点是 **primary**（frame 原点近 (0,0) 的菜单栏屏），**不是** `NSScreen.mainScreen`（随键盘焦点漂移）。`ax_y = primary_max_y − cocoa_y − h`。

**布局区**（`layout_*`）以 `visibleFrame` 为底，但全局只认一屏为底 Dock 宿主：

- 底 Dock 宿主判定：`bottom_inset` 最大，并列时 primary 优先
- 其它屏若被系统误扣 Dock 高，则把底边拉回 `frame` 底（修副屏下半/左下/右下贴底留白）
- 菜单栏顶 inset 与侧边 Dock 仍跟 visible；结果始终夹进 `frame`

**写入顺序**：AX / AppleScript 均 `size → position → size`：

- macOS 按当前屏钳制尺寸；先 position 再 size 时，下半/左下/右下会以旧高度短暂跨出副屏底边（竖排副屏时直接压到主屏）
- 目标矩形再夹进 `layout_*`

**EnhancedUI guard**（`apply_ax_layout` 入口）：写窗口前若目标 app 的 `AXEnhancedUserInterface == true` 则关 false，写完恢复。Chromium 系（Chrome 等）默认开启该属性，使 AX 写窗口触发异步动画（~250ms）且 `size → position` 连续写入时 position 被吞、size 漂移；关闭后写入瞬时精确（0ms 动画）。无此属性的应用（大多数）为 no-op（Rectangle 同款策略）。

**前置检查**（`apply_ax_layout` 入口，AX 路径）：

- **全屏窗口跳过**：读 `AXFullScreenButton` 子元素 `AXSubrole`，`AXZoomButton` = 全屏中。原生全屏窗口 AX 写 frame 行为不可预测，直接 no-op
- **固定尺寸窗口**：`AXUIElementIsAttributeSettable(AXSize)` 检测。不可缩放时只写 position（区域左上角定位），尺寸保持不变。跨屏迁移只按比例移动位置

窗口归属屏：读 AX 位置 + 尺寸，用**中心点**命中 `ax_frame_*`；重叠时取面积更小屏。AppleScript 回退同样先取窗口几何再选屏。

## 架构

- `native/mod.rs`：扩展入口、命令、`ScreenInfo`；单窗口 overlay 预建
- `native/platform.rs`：枚屏、布局计算、AX / AppleScript 应用
- `native/window_snap.rs`：布局面板——全局/本地 mouseMoved 捕获顶部触发、指针轮询看护（60ms）判断移出 / 宽限超时；向同窗 overlay 注入布局条 show/hide 与 hover 坐标
- `native/window_switcher.rs`：overlay 宿主——窗口创建 / 呈现 / 离场 / 焦点记录；切换面板的枚举 / 定序 / 缩略图采集与缓存 / 快捷键钩子
- `windows/SnapPanel.vue`：顶部布局条（嵌入 overlay）；`__snapPanelData.screens > 1` 时显示跨屏组
- `windows/SwitcherPanel.vue` + `switcherLogic.ts`：屏幕居中的切换面板 UI 与纯逻辑（MRU 卡片网格 / 环形 + 按行导航 / 初始下标钳位）
- `windows/WindowManagerOverlay.vue`：单窗口根——外部取消 / 两个独立子面板
- `View.vue` / `config.ts`：设置页 + defineConfig

需**设备控制权限**（AX）；未授权时走 System Events AppleScript。

## 命令

- `set_frontmost_window_layout` — layout + 可选 custom 尺寸 + prev_pid
- `set_window_manager_panels` — `layoutEnabled` / `switcherEnabled` 两个开关同步（预建窗口、启停顶部触发区、关闭时收起对应面板）
- `set_snap_size`
- `close_window` — 选中窗口的 `AXCloseButton` → `AXPress`；AX 失败经 WindowServer 轮询复核（窗口消失 = 已关），前端移除并顺延选中
- `hide_window_panels` — overlay 取消（淡出 + 焦点归还；收起当前呈现的面板）
- `switch_to_window` — pid + wid：overlay 淡出（不归还焦点）+ 后台聚焦序列

## 面板尺寸

`p-3×2 + n×w-14 + (n−1)×gap-3`，高固定 80。单屏 n=5（352），多屏 n=6（420）。Rust `panel_width_for()` 与 Vue 组数同步。

## 窗口切换器（window switcher）

`Option+Tab`（默认，设置页「窗口切换」组可改键）唤出**屏幕居中**的切换面板，**按最近使用（MRU）平铺**展示**全部**窗口（含其它 Space / 已最小化）的缩略图：每个窗口一张卡片（帧图铺满 + 底部浮层：app 图标 + 单行窗口标题），聚焦窗口居首，在屏窗口按真 z 序（≈ **最近使用**），离屏窗口（其它 Space / 已最小化 / 收起）排在其后——AltTab / Windows Alt+Tab 语义，**不按 app 分组**（分组会把跨 app 的近期序打散，且「次项 = 上一窗口」落到前台 app 的第二个窗口而非真正的上一窗口，找窗口得找一会）；**按住 Option 循环、松开即切到当前选中**（与系统 Cmd+Tab 同语义）。解决台前调度两个痛点：不占屏（按需唤出的覆盖层）、不限数量（全部窗口自适应网格，无搜索框）。键位注册随切换面板开关（框架 `isEnabled` 启动 / 覆盖重注册跳过 + 扩展 setup watch 运行时翻转）。

面板**屏幕居中**：`switcher-root` 整屏 flex 双向居中，高度钳 `calc(100vh - 96px)`（上下各 48px 呼吸位，卡片区内部滚动）；不再读取布局条顶位、不与布局面板成列；选中态**就是卡片描边换色**：卡片描边恒 2px（未选中 `--color-border`，选中 `--focus-ring-color`），环与描边同一盒——没有第二道环 / 伪元素，外沿、圆角、媒体可见区在选中前后构造上完全一致（不会内缩 1px 或出现角缝）；环在描边盒内不越出卡片，滚动容器裁不到贴边卡片；帧图与浮层由卡片的 `overflow: hidden` 裁切，进出场为居中弹簧缩放（`--ease-spring` 弹簧语汇）。**无可切换窗口（枚举为空）时不组装 / 不注入切换器数据**——空态切换面板不呈现（无缩略图克隆 / 图标编码 / 采集），overlay 窗口也不因此显示。

### 交互

- 唤出：`globalShortcuts` id=`window-switcher`（默认 `Alt+Tab`，设置页「窗口切换」组可改键）；按住 Option 期间再按 Tab = **下一个窗口**，`←→` / `↑↓` 可继续导航；**松开 Option = 提交当前选中并关闭面板**（Cmd+Tab 语义）。show 在途（冷启动等页面 / 枚举）的连按记 pending，面板呈现后补前进一项，不并发建窗
- **每个窗口一张卡片**（约 245–305 宽、5 列自适应，上限 `min(92vw, 1600px)`）：16:10 帧图铺满卡片（缩略图等比铺满、顶对齐裁切，标题栏 / 工具栏信息优先，高窗裁底、宽窗裁两侧，所有卡片等高）；**底部悬浮信息层**（左缘 4px 对齐关闭钮、右缘 10px，不占流布局）：**48px app 图标 + 单行标题 pill**（高 24px、字号 12px、宽度 `fit-content` 随标题长度收缩；左侧伸入图标下层 24px、文字从图标右侧 4px 起避开遮挡；`bottom: 8px` 比一个圆角半径再上移一点，位置偏图标下半部；实底 `panel-fill` + `panel-border` 描边 + `shadow-dialog`，字重 500 主色、文字上移 1px 校正视觉重心；右侧内距 8px，右缘离卡片 10px（左侧图标透明边视觉偏小 → 右侧外部留更大间距平衡），单行省略号、原生 `title` 悬浮看全（标题单独恢复 pointer-events），为空回退 app 名）；卡片统一 2px 描边 + `radius-panel`，选中只换卡片描边色（`focus-ring-color`，环与卡片同一盒，无第二道环）；图标经 `apps` 身份表按 pid 取用，每 app 下发一次不随窗口数重复；左上角关闭钮。没有当前窗口圆点，无搜索框、无按键提示
- **点击卡片 = 切到该窗口**；悬浮卡片只选中（不切换）
- 初始选中由 Rust 判定并随数据下发（`initialIndex`）：主窗隐藏（快捷键从别的 app 唤出）且前台 app 有窗口入列 → 平铺次项（上一窗口，Cmd+Tab 语义）；**当前窗口不在列表内**（从主界面唤出——主窗自身是 NonactivatingPanel、被排除；或前台 app 无窗口入列）→ 首项已是上一窗口，选首项
- **关闭窗口**：选中卡片左上角 ×（20px 圆形小钮，`!text-xs` 图标）或 `Cmd+W`；`AXCloseButton` → `AXPress`，成功后本地移除并顺延选中（卡片阵列走 `TransitionGroup` FLIP 补位），面板不关闭；**AX 失败 ≠ 未关闭**（目标窗口拆除期 AXPress 常在动作送达后报错、或窗口已被其它途径关闭）——Rust 以 WindowServer 事实轮询复核（150ms × 5，覆盖 app 异步关窗的动画期），窗口消失即视为已关并移除，仍存活（无关闭按钮 / app 拒绝关闭）才保留原卡片并记录错误
- 键盘：`←→` 环形步进、`↑↓` 按实际换行取上 / 下一行中水平最近的卡片（首尾行环形，单行退化为左右——方向键不「没反应」）、`Enter` 立即切换、`Esc` 关闭；选中卡片自动滚动到可见位置
- 鼠标：悬浮卡片选中（唤出后 250ms 内忽略合成 `mouseenter`，防 WebKit 按旧指针位置补发造成幽灵选中）；点卡片即切换、点面板外空白取消；卡片超出面板高度时网格内滚动
- 取消（Esc / 点空白 / **面板失去 key**——点击另一块屏上的 app、系统弹窗抢焦点）淡出：Esc / 点空白把焦点还给唤出前的 app，失 key 路径不抢回已交给别处的焦点；切换 / 松手提交则直接聚焦目标（不归还）
- 面板宽度随卡片数量自适应：卡片宽 = `(min(92vw, 1600px) - 88px) / 5`（88px = 左右内边距 28 + 描边 2 + 四道列距 56 + 2 余量），5 列封顶、少窗时随内容收缩；卡片列距 14px、行距 24px（行与行之间留呼吸，需要比列间更松）；屏幕较窄时卡片宽保底 160px，容纳不下的列自然换行；无录屏权限时仅显示一行提示，帧图区显示窗口占位图标（浮层仍显示 app 图标）
- 面板材质遵循设计系统：`panel-fill` / `panel-border` / `shadow-overlay` / `radius-panel`（实底，不透桌面）；卡片用 2px `color-border` 描边 + `radius-panel`，选中只换卡片描边色（`focus-ring-color`，同一盒换色，不叠第二道环）；帧图井底 `fill-8`（无图占位时可见）；浮层标题条用实底 `panel-fill` + `panel-border` 描边 + `shadow-dialog`（更大浮起阴影）；不硬编码 hex / rgba

松手提交链路：`show_impl` 的 `hold` 模式（仅快捷键路径）在面板呈现后安装 `platform/input.rs::on_option_release`（NSEvent 全局 + 本 app 双侧 `flagsChanged`），`hide_impl` 负责移除；监听回调切主线程后 `eval` 派发 `__switcher_commit`，前端复用点击同一条 `switch_to_window` 路径。面板呈现时若 Option 已松开（快速点按），直接派发 commit，不等不会到来的 flagsChanged。布局面板没有按住语义，`hold=false` 的路径只服务内部收起。

### 单窗口 overlay（One NSWindow / One WebView）

- 布局面板与切换面板共用 `window-switcher` 一个 NSWindow/WebView；根组件 `WindowManagerOverlay.vue` 统一承载外部取消、`SnapPanel` 与 `SwitcherPanel`；不绘制整屏压暗层。**两个面板显隐独立、互斥呈现**：顶部触发区只走布局面板路径（`window_switcher::show_layout_panel`，不枚举窗口、不注入切换器数据）；快捷键只走切换器路径（`show_flow` → `show_impl`，不注入布局条）。
- 呈现：两条路径共用 `prepare_show`（主窗避让 + 原前台 PID 记录）与 `present_overlay`（光标屏全帧 + 事件捕获 + alpha 淡入 + 取 key）；窗口已可见时（从布局面板切到切换面板）只复用窗口与 key，不重播淡入。切换面板唤出时布局条先 `inject_hide` 静默收起；布局面板触发时若切换面板可见则直接不响应。
- 关闭：各自独立发起——布局面板移出命中区 / 点布局 / 开关关闭 → `hide_layout_panel`；切换面板 Esc / 点空白 / 选窗口 / 失去 key → `hide_impl`。离场都是「Vue 面板自身收缩淡出 → NSWindow alpha 淡出 → 派发对应 hide 事件复位状态」，淡出结束后按需归还焦点。`hide_window_panels` 命令收起当前呈现的面板（点空白路径）。
- 顶部布局条在 overlay 内用 DOM 固定定位（`top` 由 Rust 按菜单栏高度注入）。**鼠标离开面板自动收起**：非激活 NonactivatingPanel 上 `mouseMoved` 事件不可靠（实测面板呈现后全局 / 本地 monitor 均收不到），呈现期间由 Rust 60ms 指针轮询看护——在面板内则标记已进入并转发 hover 坐标，已进入后离开面板、未进入时离开接近通道立即收起；留在通道内超过 2s 视为路过收起；命中区 = 布局条矩形外扩 10px。
- 布局点击：`set_frontmost_window_layout` 应用后 `window_snap::hide_panel` 只收起布局面板；切换器选窗口：`switch_to_window` 收起切换面板并聚焦目标；此后重新悬浮顶部再次唤出布局面板。

### 枚举与定序（`native/window_switcher.rs`）

准入口径取自 AltTab（`lwouis/alt-tab-macos`）的 WindowServer 批量事实，而非 AX：**macOS 27 上被台前调度收起的 app 其 `AXWindows` 为空**，按 AX 枚举会漏掉全部收起窗口（Safari / 微信 / 邮件 / WPS…），AX 只能服务当前在屏的 app。

- **CG 层**：两份列表合并——在屏窗口取 `CGWindowListCopyWindowInfo(OnScreenOnly | ExcludeDesktopElements)`（**真 z 序，前台到后台**），离屏窗口（其它 Space / 最小化 / app 隐藏 / 台前调度收起）只在 `All | ExcludeDesktopElements` 里有、按 All 序追加在在屏窗口之后（`merge_z_order` 按 wid 去重）。**`All` 列表不是 z 序**——实测前台 app 的窗口排在全部在屏窗口之后，离屏项还与在屏项交错，只能用来取「有哪些窗口」；两份都过滤 layer≠0 / 本进程 / alpha<0.05 / 边长<40（与 `find_topmost_window_pid` 同阈值）；提供 z 序、尺寸与在屏标志
- **进程准入** `app_admission`（每 pid 一次）：无 `NSRunningApplication` 的进程（`textunderstandingd` 等守护进程、ExtensionKit 扩展）、`Prohibited` 后台进程（XPC 服务如 SafariPlatformSupport.Helper / 输入法游标服务全在此列——曾用 Carbon `GetProcessInformation.processType == 'XPC!'` 判定，该 API 对部分进程直接 SIGSEGV，已移除）、系统 `com.apple.WindowManager`（台前调度条带的缩略窗在屏且真实存在，不是切换目标）；Regular / Accessory 一视同仁（菜单栏 app 的真实窗口如 UU远程 需纳入）
- **WindowServer 事实** `platform::skylight::query_windows`：`SLSWindowQueryWindows` 一次批量 IPC 取 ordered-in / minimized（tag bit 60）/ app-hidden（tag bit 39）/ fullscreen（Space 类型 0x20）/ parent / alpha / 标题；`space_window_ids` 经 `SLSCopyWindowsWithOptionsAndTags` 逐 Space 取含不可见窗口的归属集合；`visible_space_window_ids` 只取各显示器 `Current Space`；`stage_app_ids` 解析 `WindowManagerInfo.windowSets` 得台前调度舞台 app 集合
- **窗口准入** `is_real_window`：`alpha > 0 && parent == 0` 硬过滤后，ordered-in / 最小化 / app 隐藏任一成立即真实（点击可恢复 / 切换）。其余 ordered-out 且未最小化 / 未隐藏的窗口按 Space 归属判定：
  - 挂在**当前可见 Space** → `orderOut:` / `show:false` 幽灵（关闭窗口、Chrome 地址栏下拉、菜单栏 app 辅助窗；实测 UU远程 / 微信关闭窗），切换必然落空，**排除**（即便 app 在台前调度舞台集合、窗口有标题）；
  - 只属于**其它 Space** → 跨 Space 的真实窗口，保留；
  - 不属于任何 Space → 台前调度收起，以「app 在舞台集合 且 WindowServer 有标题」放行（Safari「登录 · 智办」、邮件、WPS 这类），否则幽灵
- **可见 Space 判据**：AltTab `PhantomWindowDetector` 的「ordered-out on a visible Space = phantom」；不再用 AX 窗口集合担保——AX 对收起 / 其它 Space 的 app 常为空，既不能证明也不能排除，而且每 app 一次 IPC 会拖慢枚举；AX 现在只服务前台 app 的聚焦窗口
- 标题取 WindowServer（不经 app、跨 Space / 收起窗口都有），回退 `kCGWindowName`，UI 再回退 app 名；聚焦窗口经前台 app 的 `AXFocusedWindow` 判定
- **MRU 平铺定序**（纯函数 `order_windows`）：聚焦窗口置顶（稳定排序——z 序首项可能是另一 app 的非激活浮窗，不夺前台），其余保持枚举序（在屏窗口 = `OnScreenOnly` 真 z 序，离屏窗口已追加在后），**不按 app 分组**：分组会把跨 app 的近期序打散（真实近期序 A1→C1→A2→B1 在分组下呈现为 A 组[A1, A2] | C 组 | B 组），且初始下标 1 会落到前台 app 的第二个窗口而非真正的上一窗口。精确性：在屏窗口（当前 Space 可见的全部窗口，含同 app 内点窗换窗——点击即抬升 z 序，无需激活事件）≈ MRU，但不是严格逐窗口 MRU——**app 激活会把该 app 的全部窗口整组抬前**，同 app 多窗且乱序使用时，该 app 较早的窗口会被抬到其它 app 的较新窗口之前（使用序 A1→B1→A2 应得 A2→B1→A1，z 序实为 A2→A1→B1）；离屏窗口在 CG 列表里没有可靠的 recency（`All` 序实测不可信）。**使用序台账**（`RECENCY`，wid → Instant）补这两个盲区——MRU 是事件历史而非快照可推导属性，AltTab 即自维护台账。排序：聚焦置顶 → 有章按时间降序 → 无章保持枚举序（台账空 = 冷启动精确退化为纯 z 序现状）；盖章点三处：激活观察者（复用缩略图后台采集的 NSWorkspace 观察者，给前台 app 的 AX 聚焦窗盖章，与采集门控解耦）、切换器提交目标（`switch_to`）、show 时的聚焦窗（前台 app 窗内换窗无激活事件，show 是唯一捕获点）；show 时台账随 live 窗口集裁剪。同 app 未盖章窗口**继承该 app 最新盖章时间**（锚点，在列表内推导而非独立 pid 台账——进程退出后的 pid 复用不会误锚新 app）：窗内换窗无激活事件、z 序即逐窗序，锚点让「A 激活后换到 A2」的 A2 仍压 A1（等值内稳定排序保持 z 序）；**前台 app 的未盖章窗口不继承**——继承会把前台兄弟窗整组抬到真上一窗（常在别的 app / 离屏）之前，击穿「次项 = 上一窗口」，未知即排尾。修复的体验破损：跨 Space / 最小化 / 台前调度收起 / app 隐藏后「松手 = 回上一窗」（离屏窗有章回 index 1）、A1→B1→A2 跨 app 交错序、离屏组按使用序稳定排列（空间记忆成立）。残余误差（接受，不修）：前台 app 窗内换窗后立即唤出且期间无任何激活——被换下的窗口排尾，下次激活自愈；盖章任务到执行时才查 frontmost，快速连切 app（Cmd+Tab 风暴）时个别中间 app 丢章——不会错盖（`stamp_recency` 的 max 语义保证晚到的旧时间戳不落地），受影响 app 排序退回锚点 / 旧章，下次激活自愈，精确解需从通知 payload 提取激活 pid（unsafe objc2，未做）；同 app 窗内换窗的完整逐窗追踪需 AX 聚焦窗观察者（未做）。初始下标由纯函数 `initial_flat_index` 判定（主窗隐藏且前台 app 有窗口入列才选次项）
- 全部窗口跨 Space 纳入：切换到其它 Space 的窗口由 SkyLight 前置顺带切 Space

### 缩略图

- 采集走私有 `CGSHWCaptureWindowList(.fullSize | .bestResolution | .ignoreGlobalClipShape)`（`platform::skylight::capture_window`，AltTab 同款）：直接取**窗口自身表面**而非合成后的屏幕帧——被台前调度堆叠在前台窗口之下的窗口也是原始分辨率。同步 IPC，实测 20–80ms/窗，show 后台线程内**顺序采集**（串行天然限流，不冲击 WindowServer）。不用 SCK：`captureImageWithFilter` 对被系统缩放显示的窗口交出的是缩放后的条带帧（斜、糊），且异步桥带来所有权 / 并发 / 悬垂缓冲三类坑；不用 `CGWindowListCreateImage`：14 起废弃且拿不到其它 Space 窗口内容
- 全尺寸帧经 `platform::image::scaled_jpeg_cover_top` 按卡片 16:10 宽高比**从顶部居中裁剪**后缩进 `THUMB_MAX_W×THUMB_MAX_H`（640×400 px，覆盖 2x 屏 302 CSS px 卡片约 605 物理像素）编码 JPEG data URL（q0.9，透明角落合成白底）——先裁后缩与卡片 `object-fit: cover; object-position: top center` 完全一致，竖窗 / 超宽窗不会因 contain 后被 CSS 放大而发糊
- **可用性判定**（不可用帧不入缓存，保留在屏时的好帧）：被台前调度收起（ordered-out）的窗口没有全尺寸表面，采集只得到「全尺寸画布上一小块快照」（不透明像素占比 < 50%）或全透明 / 近全白（非白像素占比 < 0.5%）——均视为不可用
- **wid → data URL 缓存**两条写入路径：show 时全量采集；前台 app 激活时后台补缓存。后台目标集 = **前台 app 的在屏窗口 + 本轮新上屏窗口 + 尚无缓存的窗口**，其余已有可用帧的在屏窗口不重复采；单飞（一次只跑一个采集任务），快速切 app 不堆叠 WindowServer IPC。观察者在首次唤出切换面板时注册，常驻（同一观察者兼做使用序盖章，见定序节）。激活通知在转场开始时触发，转场中的窗口交出缩放残帧：首采延迟 0.8s，失败的窗口隔 0.5s 只重试自身（成功的不重采），至多 3 轮；非前台窗口失败时保留旧帧。收起的窗口系统只留一份**带透视的缩小条带快照**（即 SCK 会交出的斜糊帧），不能作兜底——无缓存的收起窗口显示窗口占位图标（app 图标仍叠在左下角），上过一次舞台即有清晰帧。每次 show 按 live wid 集合 `retain`，关闭的窗口不累积
- 无录屏权限：不采集，`thumbnails=false` 让前端显示提示，卡片显示窗口占位图标（app 图标仍在左下角）
- 投递：首帧快照内联缓存缩略图，实时采集经 `window.eval` 的 `__switcher_thumb` 事件逐张覆盖（前端先解码再换 src，避免空白闪烁）；`SHOW_GEN` 代次守卫（hide / 再次 show 后到达的帧只缓存不投递）
- **打开期间实时刷新**：show 的阻塞线程在首轮采集后每 1s 重采**在屏**的、首轮采到有效帧的窗口，每轮最多 6 张轮转（窗口多时不整轮占满 WindowServer），面板关闭即停——无定时器机制，只是同一个阻塞线程的循环

### 覆盖窗口 `window-switcher`

- 唯一入口 `window-switcher.html` → `src/entries/window-switcher.ts`（Vue + 主题 + i18n，不使用 Pinia store）；页面根为 `WindowManagerOverlay.vue`，同时挂载 `SnapPanel` 与 `SwitcherPanel`。任一面板启用（启动配置或运行时开关）即 `prepare_window` 预建；之后常驻不 orderOut
- **capability**：`core:default` + `core:webview:allow-set-webview-focus`（`getCurrentWebview().setFocus()` 不在 `core:webview:default` 内；缺了 responder 链接不上，键盘进不了页面）
- 原生：`convert_to_panel`（NonactivatingPanel：拿 key 不激活 NSApp）+ `NSStatusWindowLevel+1` + `FullScreenAuxiliary|Transient|CanJoinAllSpaces`；**光标屏全帧**；全屏透明窗不铺 Mica（整屏 BehindWindow 模糊代价高），布局条/切换器均为实底 panel-fill + shadow-overlay（不再压暗整屏，也不透桌面）；`animate_panel` alpha 淡入淡出 0.15s。一个窗口承载两个独立面板，省一套 NSWindow + WKWebView/WebContent
- show 前主窗可见则 `hide_main`（其 restore 把焦点还给原 app）；`PREV_PID` 为本模块独立静态（不碰主窗 `PREV_FRONT_PID` 唯一源）。主窗可见时当前窗口不在列表内，切换面板初始选中取首项（见「交互」）
- 焦点丢失即取消：`on_window_event(Focused(false))` → 淡出且不归还焦点；show 后 500ms 宽限期内延迟复核（`isKeyWindow`），避免 `hide_main` 的异步焦点归还被误判为「用户切走」，同时不放过宽限期内真实的快速切走。布局面板与切换面板共用该判定；布局面板自身另有「移出命中区 / 触发后 500ms 未进入」自动收起
- 快捷键钩子无条件注册（`setup`），键位注册 / 覆盖重注册由框架统一负责（`useAppLifecycle`，`isEnabled` 随切换面板开关跳过）+ 扩展 `setup` 内 watch 切换面板开关翻转注册 / 注销（等配置回填后再做首次注册）

### 聚焦序列（`platform::focus::focus_window`，AltTab 同款）

公开 API 组合（`NSRunningApplication.activate` + `kAXRaiseAction`）自 macOS 14 起跨 app 不保证拿到 key，且无法指定目标窗口 / 跨 Space 切换，故：

1. 已最小化先 AX `AXMinimized=false`
2. SkyLight `_SLPSSetFrontProcessWithOptions(psn, wid, kCPSUserGenerated)`：前置进程 + 仅抬升该窗口（跨 Space 自动切换）+ `SLPSPostEventRecordTo` 合成窗口外 mouse-down/up 使其成为 key（`platform/skylight.rs::set_front_window`）
3. AX `kAXRaiseAction` 在 app 自身窗口栈内置顶；SLS 被拒时回退 `activate_app_by_pid`

全部为目标进程 / WindowServer IPC，在 `spawn_blocking` 执行；面板淡出与聚焦并行。
