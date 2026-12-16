# Voidnix 设计系统

浅色 / 深色双轨（`runtime/theme.ts` 写 `<html data-theme="dark|light">`，`auto` 跟随系统；原生 NSWindow appearance 经 `set_window_appearance` 同步驱动 WKWebView prefers-color-scheme）。**视觉已定型**：调参结果以当前界面为准；改规范/代码优先**复用 token**，禁止堆零散相近值。

参数源：`src/styles/theme.css`（`:root` 基元 + 面类）· `uno.config.ts`（组合）· 业务 scoped 只编排，不发明新色/阴影数。

**禁止**：业务裸 hex 当结构色、`black/*` / `white/*` 硬边硬底、状态语义写 `red-500` / `green-500`、业务侧再 `color-mix(accent …)` 浅染。

**例外**：功能遮罩 `mask-smoke`；标注调色板；文件类型/收藏等**内容辨识色**（palette）；图片预览叠加标识（image 序号徽标，主题无关的内容叠色）。

**自解释优先**：避免不必要的次级标签、说明及描述性文本、辅助文案，让布局、视觉层级、间距和主操作自己完成解释（说明性文字仅出现在操作无法自明处，如错误原因、权限用途）。

## 基元（先改这里）

- `--cool` / `--cool-deep`：冷相填充与 chip 描边
- `--shadow-ink`：elevation 中性墨
- `--ease-out` / `--ease-in` / `--ease-inout`（内容平移类，如列表视口跟随滚动） / `--ease-spring` · `--duration-fastest`（100，退场/微交互）/ `--duration-fast`（150）/ `--duration-normal`（200）/ `--duration-slow`（300，进度型）
- `--space`（12 = 全局 p-3）· `--space-soft`（6px 10px，step/notice）

## 分层

- **soft-surface**：容器（搜索栏 / 浮层 / 大输入底材）— 白边 + fill + blur/saturate **单轨 1.35**
- **soft-card**：抬升卡 = soft-surface + `radius-panel` + `--shadow-card`（助手消息 / system-status）
- **soft-chip**：控件 — 实白 + 1px 冷灰 solid border，无 elevation；focus 改边框色 `--focus-ring-color`
- **ext-tag**：搜索栏扩展名（悬停 × 关闭扩展；子视图内点击回该扩展一级界面）
- **ui-active**：列表选中色块（无边、无阴影、无 blur）；按钮选中（`soft-chip.ui-active`）以透明 1px 边占位保持盒模型恒定——防切换时内容盒 ±2px、同行按钮平移跳动。BaseList 行与 BaseDropdownItems 下拉行的色块由组件内脱流滑块承载（同 `--ui-active-fill`，选中切换 translateY 滑动，见 docs/extensions.md「选中滑层（BaseList）」）
- **ui-btn-***：BaseButton variant 面类（primary 实心主钮 / ghost 透明 / danger 淡红底 + 红字 + 红边，hover 加深边色、active 加深底与边）。**禁用态**统一走 `disabled` prop（内容色降透明；主钮例外：与加载态同面，60% accent 透明底 + 88% 白字，避免实心蓝底上白字混灰）。**加载态**统一走 `loading` prop：前置 `i-ri-loader-4-line animate-spin` spinner（`text-sm`，与 icon 槽同大——loading ↔ idle 切换零尺寸跳变优先于环径视觉；与文字的间距同 icon 槽统一 `gap-2`）+ 禁交互（同 disabled），主钮加载面与禁用同面（`.ui-btn-primary.ui-disabled, .ui-btn-primary.ui-loading`），loading 仅由组件追加 spinner / aria-busy，不再单独改面色；文案可随进度切换（homebrew 更新按钮只报完成计数范式）；处理任务的完成落位由面板标题完成文案（「处理完成」等）+ 满进度条承担（见处理态），不占用按钮；禁止业务侧手写 spinner icon 三元（`loading ? 'i-ri-loader-4-line…' : …`）。**图标尺寸单源**：icon/spinner 统一 `text-sm`（14px 配 12px 字的光学配对，与 BaseSelect 箭头同惯例）；覆盖须走 `!text-xs`（!important 确定胜出；裸尺寸类与组件类同 specificity，胜负取决于 UnoCSS 生成顺序，禁用）。**尺寸变体** `size="inline"`（`ui-btn-inline` shortcut）：表单内联图标钮（输入框行内眼睛钮等）随文字行高、贴边内距、muted 色，禁止业务侧手写 `!h-auto !px-1 …` 覆盖串。**无障碍**：icon-only 且传 `title` 时组件自动透传为 `aria-label`，icon-only 按钮必须传 `title`
- **dialog-\***：弹窗近实白（非 soft-surface）；标题/底栏为浮层 + 透明渐变，内容可滚入；高度随内容形态切换平滑重排（JS FLIP + `transition: height`）
- **fill-ctrl**：实底填充（kbd 等底材，非卡片壳）；进度轨用 `fill-active`（见处理态）

### elevation（仅三档 + 两特化）

- `--shadow-bar`：搜索栏 / 输入岛
- `--shadow-panel`：下拉 / 动作浮层
- `--shadow-dialog`：弹窗
- `--shadow-card`：微环 + 近无偏移柔和扩散（助手卡 / system-status，衬边界不抬升）
- `--shadow-float` / `-hover` / `-active`：浮钮 3 层同结构（可插值）

### accent 浅染（markdown 等）

- `--accent-wash` / `--accent-line` / `--accent-line-soft` / `--accent-wash-grad`
- `--focus-ring-color`：控件/大输入聚焦边色（按钮 `:focus-visible`；`BaseInput` 等 `ui-input` 用 `:focus-within`）

## 色

深色模式：`:root[data-theme="dark"]` 覆盖（浅色值仍为 `:root` 默认）。与浅色同 token 体系：文本反相、fill 档改白色基底、阴影 ink→纯黑并提对比（第一层用白环衬边界）、语义色略提亮（soft 档 12% → 16%）、accent 浅染提高饱和。accent `#3d82f0` 与 mist 冷相双轨不变。

### 基础与派生

- canvas = surface `#f8f8f9`
- accent `#3d82f0`（theme + uno 字面同值）
- mist / bubble / 文本阶 / fill-4…18（mist 与 fill 档派生 `--cool`；文本阶为冷相字面阶，bubble 为 accent 浅染）
- border / divider / smoke / dialog-\*

### 语义色

- danger / warning / success + soft（soft 浅色 12% / 深色 16%）

### 特化

- 窗壳 mica + 雾；获焦 `.mica-fog-run`
- Agent aurora：`--agent-aurora-warm*`

## 字体 / 圆角 / 间距

- `--font-sans` = mono 优先 + cjk；代码显式 `--font-mono`
- 圆角：ctrl 6 / panel 10 / window 16
- 容器 `p-3`（=`--space`）；Dialog `p-4`；元素间距 gap 全值→场景见 AGENTS.md「元素间距」（3/2/1.5/1/0.5）

## 遮罩

- `chrome-fade` 顶（冷相两点）· `chrome-fade-bottom` 底（多段无冷蓝）· `mask-smoke`

## 去 web 化全局策略（指针 / 选择 / 输入 / 动效）

单一真相在 `theme.css`（默认值落 `html`，经继承铺开）+ `platform/input.rs`（进程级输入行为）：

- **指针**：箭头为默认；I-beam 只属于可编辑控件（`input` / `textarea`）与可选内容（`.markdown-body`）；手型只属于链接（导航语义，markdown 链接经拦截走系统浏览器）；功能指针（grab / resize / crosshair / move / `not-allowed`）按需以原子类或行内样式就近声明
- **文本选择**：UI chrome 一律禁拖选（列表 / 按钮 / 标签 / 工具栏，原生应用同款——拖选高亮是最强的「网页感」来源）；放行三处——可编辑控件、`.markdown-body`（agent 回复 / 弹窗 markdown / notes 预览正文）、agent 步骤输出 `.agent-step-out`（命令输出 / answer / reasoning——无复制按钮的产出读面，拖选即唯一复制路径）；markdown 内部例外：`md-li-mark` / `md-code-lang` / `md-code-bar` 就近禁选
- **选中高亮**：`::selection` → `--selection-fill`（accent 洗染，深浅两轨，仅可选区可见，文字色不变）
- **输入控件**：全仓 input / textarea 统一声明 `spellcheck / autocomplete / autocapitalize / autocorrect` 全关——命令、算式、密码不被系统改写；进程级自动改写（智能引号 / 破折号 / 文本替换 / 拼写改正）由 Rust 启动期写 app 域 `NSAutomatic*` defaults 关断（`platform/input.rs::disable_automatic_text_rewrites`，须先于首个 webview 创建）
- **动效弱化**：`prefers-reduced-motion` 全局瞬时化（0.01ms 保留事件触发），单一规则覆盖进出场 / 选中跟随 / 雾团 / spinner
- **图像不可拖**：全局 `img { -webkit-user-drag: none }`（列表图标 / 预览图 / markdown 图统一，散点 `draggable="false"` 已收编）
- **链接路由**：markdown 链接全局拦截走系统浏览器（`utils/links.ts` 文档级监听、`main.ts` 安装，仅 http/https；弹窗 / 动作面板 / agent / notes 预览共用，消费者不自拦——`renderMarkdown` 输出统一带 `target=_blank`，wry 对新窗口请求默认拒绝，不拦即哑点击）
- **就近覆盖**：放行与例外一律在具体元素声明（类 / 行内样式优先级天然更高，`ui-disabled` 的 `cursor-not-allowed` 不受影响）；业务模板禁止再写装饰性 `cursor-pointer`——可点 ≠ 手型，可点性由 hover / 选中态视觉承载

## 组件

- 原子组件 `@/components/ui/`；BaseButton default = `ui-ctrl` + `soft-chip`（danger 与 default 同面），其余 variant 走 `.ui-btn-*` 面类（见分层）
- `ui-field`：大输入；`BaseInput panel`：soft-surface 白边（非 field）
- 图标井 `fill-mist`；仪表盘卡 `soft-card`（`fill-ctrl` 仅作 kbd / 预览 / 计数等实底底材）
- `BaseListItem` 行：两行标题间距 `gap-1`（4px）；图标井经 `list-icon-well` 令牌定为 42×42（行高基准：单行标题与两行栈均以此定高、图标列跨行一致，尺寸独立于文字尺度，勿由文字栈反推）；行尾默认按内容收放并靠右对齐，可编辑字段（archive 归档名称输入框）由消费方自定固定宽度（480）；根恒顶对齐（多行行图标与首行文字平齐），文字栈垂直居中由标题列 `self-stretch` + `justify-center` 单一承担（列矮于行时撑满居中、列即行高时空转——列不拉伸则居中永不生效，无副标题行标题靠上的根因）；标题走 prop 时单行截断，走 slot 时包装层不截断（换行/截断由内容自管，见 `BaseListItem` 模板注释），副标题槽为 flex 行契约（分段值/行内操作在此排布）
- 设置列表行内输入控件（`BaseSettingsList` custom 槽）：行回车聚焦行内 `[data-settings-control]` 控件；输入框内回车只失焦（`BaseInput` 默认 `preventDefault → stopPropagation → blur`，`BaseList` 在表单控件聚焦时让出 Enter），不得在行内输入框绑 `@keydown.enter` 触发行级动作——提交归模态弹窗自己消费；失焦后再按行回车重新聚焦输入框
- `BaseListItem` 行高过渡（`useHeightTransition`，全部列表统一）：根为过渡壳、原布局整体下沉为 measure 层——内容自然高度变化（副标题形态切换 / 用量数据到达等）时壳以 `.height-animating`（`--duration-normal` + `--ease-inout`，动画期才挂：height 过渡 + `overflow: hidden` 裁切壳内溢出）平滑到新高度，下方行随流位移不瞬时跳位；收尾摘类归 auto（显式高度不滞留）。机制要点：RO 观察 measure 层自然高度而非壳自身（壳显式高度动画期间逐帧变化，观察自身会 retarget 追逐自己不收敛）；挂载首帧只记录基准不动画（新行出现不生长）；动画中内容再变平滑 retarget；收尾只听 `transitionend` + JS 定时兜底——**不能监听 `transitioncancel`**（retarget 时引擎对被中断的旧过渡派发 cancel，误听会在重定目标当帧清显式高度致跳变；冻结场景 end 缺席由定时器释放，WKWebView 隐藏期 JS 定时器不受渲染时钟冻结影响）。动效弱化（reduced-motion）经全局 0.01ms 规则自动瞬时化
- 搜索栏拆层 `search-bar` / `search-bar-surface` / `search-bar-content`
- 动作面板：`dropdown-panel` + `fixed bottom-3 right-3`（toast 已迁原生 NSPanel 浮窗，不再走 web 层——详见 AGENTS.md「toast 提示」节）
- `ActionMenuHint`：快捷键键帽，渲染于 BaseList 选中滑层（`.selection-hint`）内随焦点行平滑移动——运动由滑层 transform 承载，切换项零显隐（absolute、`right` 12px、flex 垂直居中，canvas 实底 + divider 细边，底部透明模糊遮罩 backdrop blur + mask 渐变、上下撑满行高、`pointer-events: none`）；显隐只表达「焦点行有无动作」的数据语义（actionHint 谓词），翻转时淡入淡出（无位移无缩放），opacity 落在 scrim/key 子元素自身（祖先 opacity 隔断 backdrop 采样致遮罩突现），退场完成后容器延迟交还 visibility，稳态未显示时整树跳过绘制；经 BaseList `actionHint` prop 供给（boolean / item 谓词），未传零渲染

### 错误提示

按「错误影响的区域」分三类载体，禁止各写一套：

- **原位错误**（弹窗 / 面板 / 对话流等容器内）：`BaseErrorNotice`（`@/components/ui`）——`danger-soft` 面 + 警告图标 + `wrap-anywhere` 说明；需保留后端原文时走 `detail`（mono 10px、任意断行、限高滚动）。已知类型优先给本地化、可行动的一句话，不直接铺 Rust / reqwest 英文串。
- **整页失败**（加载失败 / 权限拒绝等占满内容区的空态）：`BaseEmptyState` + `tone="danger"`（居中、限宽 30rem、任意断行；描述保持 muted 作补充）。
- **瞬时反馈**（操作失败但视图可继续）：原生 toast（`showToast` / `appStore.showStatus`，NSPanel 自身按宽度 word-wrap）。

铁律：后端错误串常含长 URL / 路径，任何承载文案的容器都不得让不可断 token 溢出——行内文案用 `wrap-anywhere`（`overflow-wrap: anywhere`，参与 min-content 收缩）；列表行按既有 `truncate` 截断；设置行错误原文经 `SettingItem.subtitleTitle`（透传 `BaseListItem`）暴露全文，其余行内片段自挂 `title`。禁止依赖外层 `overflow: hidden` 裁切。短表单校验（如「两次密码不一致」）保持 `text-xs text-danger` 行内红字，不上通知块。

列表行级错误（搜索结果行、设置/用量行）不套错误块：结果行保持 `ResultItem` 行形态与 `truncate`，错误结果行以 `data.tone="danger"` 声明语义（仅副标题小字 danger，标题与图标保持行常规色），用量副标题用 danger 语义片段；需要全文时按行约定挂 `title`，不改变行的选中/回车语义。

### 列表上方面板

扩展视图在列表上方承载状态 / 队列信息时，统一用 `soft-card` 卡：`<section m="x-3" mb-3 p-3 class="soft-card">`
（视图根不设水平内距；`BaseList` / `BaseSettingsList` 自带 `px-3`，内容左缘同为 24px）。`soft-card` 已含
`radius-panel`，不再手写圆角。

- 只读状态面板（proxy 流量 / ai-gateway 拓扑）不放操作；可编辑面板（video / image / archive 已选清单）只放次要操作
  （清空 / 追加 / 移除），主操作（开始 / 取消）仍归列表行；列表行未选时「选择」做主操作入口，面板出现后选择归于
  面板的「清空 / 添加」。面板内操作保持可 Tab 到达。面板头部有操作按钮时固定 `min-h-7`，操作隐藏时不塌高度。
- 清单类面板限高、只滚行区（如 `max-h-48` + `overflow-y-auto hide-scrollbar`），头部固定——长清单不把下方表单顶出首屏。
- 面板默认随页面内容滚动，不做 sticky；有内容才出现，不加进出场过渡（auto 高度窗口的高度变化由
  `useExtensionHeight` 系统动画承担）。
- **媒体预览是另一种面**（image / screenshot OCR）：`border border-divider radius-panel` + `fill-ctrl`
  （或棋盘格），整块媒体画布，不套 `soft-card`。

## 元信息行（多值副标题）

列表行副标题 / 行内多值元信息的唯一规范形式是「值 + 统一圆点」：点号由统一机制生成（`BaseMeta` / `joinMeta`），业务不手写、不用外边距凑间距。

- **富内容**（分段语义色 / 图标 / 可点击 / `title`）：用 `BaseMeta`（`@/components/ui/BaseMeta.vue`）。**直系子元素 = 值片段**，分隔点由 `.meta-line`（theme.css）在片段之间生成：`·`、muted、两侧各一个空格宽（与应用字体栈下字符串 `' · '` 等宽）。条件值用 `v-if` 省略，不会残留前导 / 连续点。按钮、复制入口等非值交互件放行外；图标 / 仪表等复合值作为值时包一层值元素（分隔点不能直接挂在图标标签或仪表条上）。
- **纯字符串**：用 `joinMeta([...])`（`@/utils/format`，自动过滤空段）或常量 `META_SEP`；与 `BaseMeta` 视觉完全一致，两种写法可混用。
- **禁止**：手写 `·`、`mx` / `ml` 间距、`opacity-50` 点号、用 `gap` 模拟点号间距。行内纯文本流需要整行 `truncate` 时，分隔符用 `META_SEP` 文本节点（与 `BaseMeta` 视觉一致）。
- 截断由消费方按语义指定（`truncate` / `min-w-0`，如 homebrew 描述、proxy 失败标记），组件不猜末段；非值元素不得放进 `BaseMeta`。
- 说明句 / 图示标签（如 AI 网关链路节点）/ 原生菜单 / Canvas 气泡不属于列表元信息，不套用本规范。

## 处理态（文件行 + 已选清单）

扩展主处理任务统一为「文件行 + 已选清单」——共同要求：主操作首屏可达、进度离开按钮、处理期间表单整体失活。
表单首组「通用」两项固定为 `模式` 行在前、文件行在后；文件行标题 = 当前模式（image
`移除背景` / `拼接长图`，video `压缩体积` / `转换格式` / `提取音频`，archive `解压` / `压缩`），
已选清单由列表上方 `soft-card` 面板承载，主操作与处理中进度都落在文件行尾（文件行本身即主操作入口）：

- **文件行副标题承载行状态**（video `核心版本：FFmpeg x.x.x`；image 移除背景展示
  `移除背景引擎：…`、拼接不足两张提示 `至少需要两张图片`；archive 无副标题），
  **不换成文件元数据**——文件名 / 元数据归面板行（固定列宽、跨行纵向对齐）。
- **行尾随状态收放**：未选 = 仅「选择文件」（行即入口）；已选 = 主操作（开始 / 复制 + 保存，未就绪禁用）——
  image 拼接不足两张不渲染操作，「复制 / 保存」凑够两张才出现；追加选择归面板「添加」；处理中 = 进度组
  （可取消时 + 取消；image 不可取消且无分母，用 `BaseProgress` 不定进度）。进度仍属整个视图、**不得写进副标题**。
- **处理态任务名移到面板标题** + muted 阶段后缀（video / image / archive 批量 `i/n`；image 另接
  `正在抠图…` / Bria 三段）；完成收尾 = 面板标题完成文案（video / image「处理完成」、
  archive「压缩完成」/「解压完成」）+ 行尾满进度 600ms
  （有失败不闪，直接复位空闲态）。
- **面板只放次要操作**（清空 / 追加 / 移除 / 排序 / 当前张点选），主操作留在列表行；面板操作保持可 Tab
  到达；处理期间行操作锁定（清单是任务输入基准），以同宽占位防列跳动。
- **模式切换复用清单**：video / image 的模式适用于同一输入，可直接切换；archive 两模式输入形态不同——
  压缩 → 解压要求清单内全为压缩包（不满足时 toast 拒绝并留在压缩），解压 → 压缩恒合法。
- 见 [archive.md](extensions/archive.md)、[video.md](extensions/video.md)、[image.md](extensions/image.md)。

### 输出目录行

video / image / archive 统一表现（同一套文案与控件，不按模式另起标题）：

- 标题「输出目录」；副标题 = 自定义目录路径（家目录缩写 `~`），未设置时「与源文件相同」。
- 行尾 = 自定义目录时「同目录」（恢复默认，清空自定义值）+「选择」（打开目录面板）。
- 处理期间两个按钮禁用；行回车与「选择」同动作。

### 共用收尾

- **不定进度**：后端无分母（bsdtar 解压、Vision 推理、Bria 三段）时进度值传 `null`，
  30% 宽填充 1.4s 循环（`prefers-reduced-motion` 停用），**绝不伪造百分比**（0 亦按不定进度处理）。
- **完成收尾**：满进度 + 完成文案停留 600ms，再执行扩展自身收尾
  （toast / 结果操作按钮 / 揭晓并关窗）。
- **失败**：处理态复位空闲态 + toast，不落常驻错误行（错误详情不塞列表）。

### 进度载体全景

条状进度统一用 `BaseProgress`（`tone`：accent / success / warning / danger；`size`：md 6px / sm 2px；
`value: null` = 不定进度）；需要百分比时统一套 `BaseProgressGroup`，按载体选 `layout`：

- `inline`（默认，行尾）：固定 10rem 轨道 + 右侧**恒定**百分比槽位，垂直居中；无分母期空占，
  数字出现 / 位数变化整组宽度不变（右邻按钮与左侧标题不跳）。
- `compact`（紧凑行内，如 homebrew 逐包）：112px 固定槽——左侧百分比 32px **恒占** + 条余宽
  74px；无分母期槽位留空、条宽不变（数字出现不推挤行内容）。
- `stacked`（两端对齐，如弹窗）：条吃满整行；说明行在条下方——左「已下载 / 总量大小」
  （如 `1.2/2.4 MB`；总量未知时只显示已下载量）、右百分比。两者都未到时该行不渲染
  （有其一即渲染，不留空行），出现时弹窗高度由内容动画吸收。

禁止业务侧手写「条 + `v-if` 百分比」造成布局跳动。按「谁拥有这个操作」分工，不得越界：

| 场景                                        | 载体                                                                                                                                        | 消费者                                            |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------- |
| 可取消处理（批量 / 单任务，可能有分母）     | 文件行尾：`BaseProgressGroup`（条 + 百分比槽位）+ 取消（清单在面板）                                                                        | video、archive                                    |
| 独立窗口内操作（剪辑台导出）                | 窗口状态栏：`BaseProgressGroup`（条 + 百分比槽位）+ 阶段文案 + 取消                                                                         | video 剪辑窗口                                    |
| image 批量（无分母 / 不可取消）             | 图片文件行尾：`BaseProgress` 不定进度（已选清单在面板）                                                                                     | image                                             |
| 控件拥有的长操作（依赖下载 / 包管理器命令） | 触发按钮内文案（百分比 / 已收大小 / 步骤）；homebrew 升级逐包进度例外归包行行尾 `BaseProgressGroup`（`layout="compact"`）、按钮只报完成计数 | video FFmpeg、proxy 核心、homebrew 服务与更新包行 |
| 弹窗内全局操作（检查更新 / 下载安装）       | 弹窗内 `BaseProgressGroup`（`layout="stacked"`：条满宽，说明行在条下）                                                                      | UpdateDialog                                      |
| 数据仪表（占用 / 配额，不是任务）           | `BaseProgress` 按阈值切 tone（系统占用）；阈值色仪表条 + 30d `SparkLine`（模型配额，透明描边卡）                                            | system-status、ai-providers                       |
| 无分母加载（搜索 / OCR / 握手）             | `BaseButton` loading / `BaseEmptyState` spinner                                                                                             | 全局                                              |

- **文件行**：处理任务可批量、多阶段、可取消，需要同时表达「在做什么 / 到哪 / 怎么停」，且处理期间
  表单整体失活——进度属于整个视图，必须离开按钮；**不得**写成某行副标题纯文本（旧 video
  `进度 2/5 · 45%`：信息与载体脱钩、无取消入口）。进度放在文件行尾（不在副标题），
  任务名移到清单面板标题。
- **按钮内**：操作由触发按钮拥有——依赖下载（单一产物、字节可量化、无取消）写百分比
  （`min-w-*` + `tabular-nums` 防宽度抖动；无 Content-Length 时回退已收大小
  `formatBytes`，不伪造百分比）；包管理器命令无分母、无取消，按钮内写步骤文案
  （homebrew services）。homebrew 一键升级是例外：每个包有真实列表行、下载可并行，逐包进度
  归包行行尾条（在途跑马、完成即撤条回正常位），按钮只显示完成数/总数计数、非升级步骤回落步骤名——
  包名依次滚动进按钮会把并行进度误报成串行。
- **数据仪表**：不是任务进度——系统占用按阈值切语义色（阈值见 `usageTone`）；模型配额是
  透明描边卡内的阈值色 `BaseProgress` 仪表条（5h / 7d 窗口）+ 30d `SparkLine`，不套取消 / 完成语义。
  仪表数值与标签同档排印（统一 12px：数值 600 + 阈值色，`%` 紧贴数字、词型单位
  自然词距，货币符号与数字同款；`tabular-nums` 防位跳）。
- **禁止手写轨道 / 填充**：`UpdateDialog` 与 system-status 已统一到 `BaseProgress`（各自的
  `.progress-track` 样式已删除）；新增进度场景只组合 `BaseProgress`，不复制条形样式。

## Agent

- 用户 bubble（`--color-bubble` accent 浅染 + `--accent-line-soft` 描边）· 助手 `soft-card` · step/notice `--space-soft` + mist/语义 soft
- 输入岛 `ui-field` + `--shadow-bar` · 浮钮 soft-surface + `--shadow-float*` + aurora
- 消息入场动画 `fill-mode: backwards`（禁 `both`：结束帧 transform 驻留 = 每块常驻合成层/IOSurface）

## 速查

- 主窗 `mica-shell` · 搜索栏 `acrylic-bar` · 控件 chip · 大输入 `ui-field`
- 选中 `ui-active` · 主钮 `ui-btn-primary` · 浮层 `dropdown-panel` · 条状进度/仪表 `BaseProgress`（tone/size）
- 弹窗 `.dialog-to` · 抬升卡 `soft-card` · 进度/分隔 `fill-active` / `border-divider`
