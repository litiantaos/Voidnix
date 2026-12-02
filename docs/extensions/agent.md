# Agent 扩展

AI 助手扩展，整合对话、网络搜索、命令执行。

## 三层架构

```
┌──────────────────────────────────────────────────┐
│  Agent Loop（engine/loop_runner.rs）              │
│  loop { call_llm → parse tool_calls →            │
│         执行 → scrub_secret → 回灌 role:tool →    │
│         下一轮 }，max_turns 由 config 注入         │
├──────────────────────────────────────────────────┤
│  Tool Registry（engine/tool_registry.rs）         │
│  AgentTool trait: name/schema/call               │
├──────────────────┬───────────────────────────────┤
│  web_search      │  run_command                   │
│  (Tavily API)    │  (审批门 + 断路器 + 资源约束)  │
└──────────────────┴───────────────────────────────┘
```

Engine 代码在 `extensions/agent/native/engine/`（从框架层下沉，扩展自管）。

## 通信协议

`agent_run` 接收 `Channel<AgentEvent>`，立即返回 `session_id`，后台 spawn task 跑 loop。
loop 结束（含 error）时 `SessionRegistry::unregister` 清会话；用户 abort 走 `cancel`（token + abort handle）。

事件流（`AgentEvent` 枚举）：

- `TextDelta { text }`：LLM 文本增量
- `ReasoningDelta { text }`：LLM 思考模式增量（`reasoning_content`，行为见「思考模式」节；属前端 `CONTENT_EVENTS` 内容事件）
- `ToolCallStart { id, name }`：工具调用开始
- `ToolCallArgs { id, args }`：完整参数（JSON）
- `ApprovalRequest { id }`：工具执行前等待用户审批（仅审批开启且工具声明需审批时发，如 run_command；前端放行/拒绝经 `agent_approve` 命令回填）
- `ToolResult { id, ok, output }`：工具结果（已净化；`run_command` 非 0 退出 `ok=false`，output 仍为命令输出，过长时按上限截断）
- `ToolTurnsExhausted { rounds }`：工具轮次预算耗尽（收尾轮开始前发；前端渲染为中性状态行，随后是无工具收尾回答与 `Completed`）
- `Completed`：本轮结束
- `Error { message }`：错误终止（前端写入当前 assistant 气泡，保留已流出的 partial 文本；含服务端错误负载上抛——GLM 内容审查 1301 等中断会显示真实原因；以及 SSE 无信号断流——无 `[DONE]` 无 `finish_reason` 时截断输出以错误收尾而非静默完成）

前端手写类型 `src/types/agent.ts`，经 `invoke(CMD.agentRun / CMD.agentAbort / CMD.agentApprove)` 调用。
文件粘贴另经 `CMD.agentClipboardFilePaths`（同步命令，读 NSPasteboard file URL）取路径，见「文件粘贴 → 路径引用」。

`handleEvent` 写入规则：

- **内容写入**：按 `assistantId` 写气泡
- **delta/tool 接受窗口**：仅 `streaming` 时接受（abort/完成/错误 finalize 后拒绝晚到内容）
- **status / sessionId 守卫**：仅当事件仍属当前 run（闭包 `runSessionId`）时才改，避免晚到 completed/error 踩踏新一轮

## Agent 工具

### web_search

Tavily 搜索（专为 AI 设计，返回含 `answer` 字段的结构化 JSON）。

- API：`POST api.tavily.com/search`，Bearer auth
- 免费额度：1000 次/月，无需信用卡
- 未配 API Key 时工具返回错误，引导用户去设置

### run_command

命令无白名单/黑名单拦截。默认（`requireApproval: true`）执行前经人工审批：loop 在执行点前发 `ApprovalRequest { id }` 并 await `SessionRegistry` 上的 per-call oneshot，前端回填决策（`agent_approve`）；abort / 会话移除时 sender drop 即拒绝。拒绝结果回灌 LLM 并告知不要原样重试。设置关闭「命令执行审批」即免审批直接执行（Rust 端默认 true，不信任前端漏传）；免审批时默认 system prompt 仍约束写类命令先征得用户同意（prompt 层软约束，见 System Prompt）。放行后仅以下机制兜底：

1. shell 元字符注入免疫：`tokio::process::Command` 不经 shell
2. 断路器（`rm -rf /` / `rm -rf ~` 等灾难性全局操作拦截，不可放宽）
3. `env_clear()` + 白名单 env（防父进程 API key 进子进程）
4. cwd `canonicalize`
5. `pre_exec` 设 rlimit（CPU / 内存 / 文件描述符上限由 config 配置）
6. `tokio::time::timeout` + `kill_on_drop(true)`（超时由 config 配置）
7. 输出边读边截断 + `scrub_secret` gitleaks 打码（最后一道兜底）

### System Prompt

`config.systemPrompt` 即 system message 本体（不再区分「默认 harness + 用户追加」）。

- 默认值在 `config.ts` 的 `defineConfig` 内（描述 agent 角色、工具规则、安全约束、输出风格），用户可全量改写。
- 默认安全约束含命令分类规则：写类操作（改文件、装卸软件、结束进程、改系统设置、git commit/push 等改变本机或远端状态）执行前须先以文本向用户展示完整命令并征得明确同意，只读操作直接执行——免审批模式下这是执行前的最后一道防线（prompt 层软约束，非机制强制）。
- 注入在 `agent_run` spawn 的后台 task（`run_loop_inner`）内：首条已是 `system` 则不重复注入，否则插到 `messages[0]`（空串跳过）；Rust 端不内置默认提示词。

## 配置

agent 配置通过 `defineConfig` 自管，持久化至 `extensions/agent/config.json`：

```typescript
// extensions/agent/config.ts
defineConfig(AGENT_CONFIG_PATH, {
  systemPrompt: '你是全能的 AI Agent…',
  searchProvider: { type: 'tavily', apiKey: '' },
  // 资源上限默认值（maxCpuSeconds/maxMemoryMb/maxOpenFiles/executionTimeout/maxOutputBytes/maxTurns）
  // BOUNDS 仅 CI 镜像 policy.rs，无 Settings UI；运行时 Rust clamp
  requireApproval: true, // run_command 执行前需人工审批（设置「命令执行审批」开关；关闭即免审批）
  messages: [], // 对话消息（随会话持久化，见「会话恢复」）
  sessionId: '', // 进行中 run 的 sessionId（重载恢复 abort 孤儿用）
})
```

### 工具调用轮次上限

`maxTurns` 约束一次 run 的工具调用轮数：一轮 = 一次返回 `tool_calls` 的 LLM 响应（同一轮可含多个调用；收尾的回答轮不计）。默认 50，floor 1 / cap 100（权威在 `policy.rs`，`agent_run` 入口强制 clamp）。

**预算耗尽不按错误终止**：这一批新的 `tool_calls` 直接丢弃（不执行、不落历史），先发 `ToolTurnsExhausted`（前端渲染为中性状态行，同时隔开已流出的前言文本），再追加一条仅本次请求可见的收尾指令、`tools = None` 请求一轮，让模型基于已有结果直接作答，随后正常 `Completed`。历史保留，回复「继续」即开新 run、预算重置。

上下文裁剪上限 100 条消息（`trim.rs`）≈ 50 轮工具调用，故 50 已贴着有效上下文地平线——继续加轮数只是延长花费，不是扩大能力。无 Settings UI：改 `extensions/agent/config.json` 的 `maxTurns` 后重启生效（dev/prod 数据目录各自独立）；改默认值须同步 `config.ts` 与 `policy.rs`（`check:agent-bounds` 校验）。

回归测试：`loop_runner.rs` 内联集成测试（本地 SSE 脚本服务端 + 假工具 + `tauri::test` mock runtime）覆盖预算边界——工具执行次数=预算、超预算调用既不执行也不进事件/历史、收尾请求不带 `tools` 且末条为收尾指令、状态行先于收尾回答、收尾无文本回 `Error`、未耗尽时无状态行正常 `Completed`。

### 凭证选用

- **凭证中枢**：AI 凭证条目上收至框架级中枢（`@/runtime/ai-providers`），本扩展**自选** Key×模型
- **选用串**：`providerModelKey` = `providerId::keyId::model`（旧式两段 `providerId::model` 读时规范为三段）
- **多 Key 文案**：选项/触发文案为 `模型 · 备注`
- **UI/解析**：走 `effectiveProviderModelKey`（读时过滤悬空 + 规范 keyId，热路径不写回）
- **默认值**：无显式选用时默认首个可用提供商（endpoint + 非空 key + 模型齐备，读时推导不写回）
- **发起对话**：`resolveAgentCredentials()` 按有效选用解析，中枢无可用提供商则提示配置
- **冷 prune**：启动 `pruneAgentSelection` 写回（悬空清空 / 两段补 keyId）
- **迁移**：旧 `activeProviderModelKey` 一次性迁入
- 详见 [ai-providers.md](./ai-providers.md)

## 对话 UI

### 流式渲染（增量分块）

长回答的流式 markdown 若每行完成都全量 re-parse + `innerHTML` 整替，是 O(n²) 的 DOM 拆建 churn（WebContent footprint 随输出长度近线性爬升、收尾整树重建产生数百 MB 峰值）。改用**顶层分块增量渲染**：

- **分块**（`splitStreamBlocks`）：块边界 = fence 外的空行；宽松列表（空行分隔的同类列表项）与多段引用经延续判定保持一块（序号不断、语义完整）
- **不变式**：流式文本只追加不回改——已完成块的文本恒定，按块缓存 markdown HTML（组件级 `Map`），流式每个增量只 parse 末块 + 只写末块 DOM
- **收尾零尖峰**：收尾分块与流式期前缀完全一致（缓存命中），仅补渲染末块；不再全量 `renderMarkdown(全文)` 整树重建
- **容器**：每块一个 `display:contents` 容器（`.md-solid` / `.md-full`），子块直接参与 `markdown-body` 的 gap 布局，与单容器渲染同构
- **拖尾**：最后未完成行仍是纯文本 `.md-tail`（渐隐 mask + 末端轻模糊 + 新行下移淡入），不进 markdown；样式本体在 `agent-step.css`，思考正文（AgentReasoningPart）共用

### 贴底滚动

- **自动滚底条件**：仅列表距底 < 24px 时 streaming 增量自动滚底
- **上翻不打断**：用户上翻阅读时不自动滚底
- **发送强制贴底**：发送新消息时强制贴底
- **布局 watch**：用轻量签名（条数 + streaming 长度）+ rAF 合并滚底，流式阶段不插值高度
- **卸载恢复**：消息 DOM 在 KeepAlive deactivate 时卸载（释放 WebKit 内存），onDeactivated 记录 scrollTop + 是否贴底，onActivated 重挂载后恢复——贴底仍贴底（含隐藏期间新增消息），阅读中回到原偏移

### 悬浮输入岛

- **布局**：`agent-footer` absolute 贴底（左右/底 12），不占 flex 流
- **消息区**：铺满并可滚入 footer 下方
- **底部预留**：滚动区末尾 spacer 元素（高度 `--agent-footer-reserve`，由 ResizeObserver 跟踪 footer 实际高度动态驱动）+ `chrome-fade-bottom`。必须用真实元素而非容器 `padding-bottom`：WebKit 滚轮路由只认内容溢出，padding 产生的 scrollHeight 超出在内容未超 padding box 时滚轮不生效（消息被输入岛遮挡但未超窗时滚不动）
- **恒定间距**：末条消息距输入岛恒为 `--space`（gap 提供）
- **渐隐贴合**：渐隐精确贴合 footer 区域
- **同步增长**：textarea 自动撑高时三者（spacer / 渐隐 / textarea）同步增长
- **聚焦**：`onMounted` / `onActivated` / 窗口获焦（`window-focused`）三入口补聚焦——窗口隐藏（未 key）时跳过（聚焦可编辑元素会触发 WebKit 抢前台，由获焦事件补齐）；窗口内再进入（最近使用 / 工具列表 / 扩展切换）无获焦事件，KeepAlive 重激活也无 mount，由 `onActivated` 与 `onMounted` 一并补齐（同 notes / translate）。子视图 / 模态弹窗期间不抢焦

### 斜杠命令（输入区）

- **触发**：输入末尾的 `/` token（`/(\S*)$`），且 `/` 位于输入开头或空白之后——`帮我看看 /mod` 同样唤起；词中 `/`（路径、除号）与 token 后带空白不触发。菜单浮在输入岛上方，宽度与输入岛一致
- **命令 = 顶栏三项**：`/new` 新会话、`/model` 切换模型、`/history` 历史消息。关键字中英双写（`/新建`、`/模型`、`/历史` 同样命中）；英文按单词前缀匹配，中文走 `scoreFields` 的拼音/首字母（`/moxing`、`/mx`、`/xh`，与全局搜索同一套 pinyin-pro 规则）。候选按得分降序，短查询（`/h`、`/ls`）不会把破坏性的「新会话」误排到默认选中位
- **英文名**：中文界面下选项名后常显英文名（`新会话 · New chat`）；当前语言已是英文时不重复
- **执行**：复用搜索栏 Accessory 的同一动作——View 只发意图（`modelMenuTick` / `historyMenuTick`），UI 仍归 Actions，输入区不另造语义。命令只消费自身 token，前面的草稿保留
- **键盘**：↑↓ 移动、Enter 执行、Esc 收起（保留文本，继续输入重新打开）。输入区对命令键 `preventDefault` + `stopPropagation`：BaseTextarea 见 `defaultPrevented` 不再发 submit（草稿不会被命令回车误发送），Esc 也不冒泡到 `useResultNavigation` 误退出扩展
- **无历史消息**：`/history` 给 toast 提示，不打开空浮层；选中历史消息跳转后焦点回归输入框（与选模型同一回归契约）

### 文件粘贴 → 路径引用

- Finder 复制的文件在 paste 事件里只有 `File` 对象（无真实路径），textarea 默认会丢弃文件粘贴
- 输入区拦截文件粘贴（`Files` type 或 `files` 非空），经 `agent_clipboard_file_paths`（Rust 读 NSPasteboard 的 file URL → 绝对路径）取路径并插入光标处：每条用反引号框住、空格分隔、末尾补一个空格（多选按粘贴板顺序）；插入点前一个字符非空白时再补一个前导空格（输入框开头不加，已有空白不重复）。读取失败回退事件里的 `text/plain`（原样插入，不加空格）
- 纯文本粘贴不拦截，保留原生行为
- 反引号路径即消息里的文件引用文本，模型可据此用 `run_command` 读取，无需另造附件协议

### 思考模式

`AgentPart.type = 'reasoning'`：

- **来源**：LLM 思考模式输出（`reasoning_content`，DeepSeek-R1 / 智谱 GLM / Kimi 等）流式累积成 reasoning part
- **展示**：贴底末三行（sparkling 图标 + 「思考」标签 + secondary 文本；`agent-step-clamp` flex 列 justify-end，流式增量实时跟随末尾输出而非冻结在前三行）；流式拖尾复用回复正文 `.md-tail`（末行渐隐 + 轻模糊 + 新行下移淡入，`streamView` 拆已定行/末行），完成后回落单一纯文本；pre-wrap 保留真实换行
- **不回灌 LLM**：`toLlmMessages` 只取 text，reasoning 仅 UI 可见
- **多轮分段**：每轮独立成段（reasoningDelta 累积到最后一个 reasoning part 或新建）

### 工具结果

- **web_search 成功**：展示 answer 摘要（贴底末三行，同 reasoning clamp）
- **web_search 失败**：展示 `output` 错误串
- **run_command 等**：展示 `output` 原文

### 命令审批

- 审批开启（默认）时 run_command 执行前，工具步骤转 `awaitApproval` 态：步骤行保持原布局（标签 shimmer + 三点等待），同时弹全局 `showConfirm` 确认弹窗（App.vue Teleport，BaseDialog confirm 模式）：标题「确认执行命令」+ 命令明细，聚焦放行钮
- 键盘：Enter 放行 / Esc·遮罩·取消钮拒绝（BaseDialog confirm 模式自带）；切换扩展由 `setActiveExtension` 按拒绝收束
- 放行乐观转执行中（命令极快时 ToolResult 先到由 guard 防回退）；拒绝由 Rust `ToolResult(ok=false)` 收尾——步骤标 failed、输出含拒绝说明，结果回灌 LLM 并告知不要原样重试
- 决策经 `agent_approve` 回填 `SessionRegistry` 上的 per-call oneshot（仅精确 true 视为送达，默认拒绝）；abort / 会话移除时 sender drop 即拒绝，等待审批的工具随中止标 failed；中止/完成清空等待项时同步收掉残留弹窗（不回填）

### 状态 notice

`AgentPart.type = 'notice'`，不进 LLM：

- **error**：气泡 danger 底 + toast
- **aborted**：muted「已停止」（用户中止 / 重载恢复收尾共用）
- **副作用**：中止/错误时进行中工具标 `failed`

### 会话恢复（跨 WebContent 重载）

`hide_window` 后 WebContent footprint 超 350M 阈值时框架会 navigate 重载整个 WKWebView（释放 tile backing），JS 模块单例全部清零——对话状态必须落盘才能存活：

- **重载守卫**：run 进行中时扩展在 Rust setup 注册的重载守卫（`window::register_reload_guard` → `SessionRegistry::has_active`）否决重载，框架延迟到 run 结束——隐藏窗口不打断输出
- **视图恢复**：激活扩展经 app store 写入 sessionStorage（同浏览会话跨导航存活），重载后首个 show 帧回到隐藏前视图；应用冷启动是新会话不恢复
- **持久化**：`messages` / `sessionId` 经 `toRef` 直接落在扩展 config（`defineConfig` 深度 watch 自动防抖落盘）；storage 层防抖带 2s 强制落盘上限，流式增量持续重置防抖也不会饿死写盘
- **恢复**：boot 回填 config 后 `restorePersistedSession` 收尾——运行中 run 的 Channel 已断（事件永久丢失），残留 streaming 消息写入 aborted notice 终结，并 `agent_abort` Rust 侧孤儿 run（run 已结束则 no-op；Rust 端 `SessionRegistry` 不随 webview 重载重建）
- **应用重启冷启动**走同一路径，语义一致；「新会话」清空落盘数据

### 未配置

- 空态用统一 `BaseSetupState`（`components/ui/`），「去配置」直达 ai-providers 扩展（`setActiveExtension('ai-providers', 'agent')`——带 from，ai-providers 内 Esc 返回 agent）

### 悬浮操作

- **锚点**：输入框上方零宽中线锚点，距输入框间距与消息区一致（`--space`）
- **滚底按钮显隐**：滚底非贴底即显
- **中止按钮显隐**：仅输出中显示
- **双钮布局**：两钮 absolute；solo = `translate -50%` 居中；pair = 分居中线两侧（半槽 4px）
- **单→双回正**：中止消失后滚底按钮 `translate` 200ms 滑回正中
- **滚底点击**：smooth；streaming/发送时瞬时贴底
- **中止样式**：aurora
- **进出场**：200/150ms
- **中止调用**：走 `agentAbort`
- **阴影**：3 层插值 hover 抬升

### 输入

- placeholder 固定「聊点什么…」（不随生成态切换）

### 历史跳转

- **入口**：搜索栏 accessory 内历史按钮（`Actions.vue`，`i-ri-chat-history-line`，置于新会话钮左侧）
- **浮层**：点击弹 `dropdown-panel` 浮层（`useFloating` `bottom-end` + Teleport body），列出本会话所有 user 消息（折叠空白 + 截断 60 字 + 空消息回退序号）
- **跳转**：点击列表项 → 关浮层 → `document.querySelector('[data-msg-id="<id>"]')` `scrollIntoView({ behavior: 'smooth', block: 'start' })`（View.vue 的 user 行带 `data-msg-id`）
- **滚动联动**：跳转触发滚动 → View.vue `onScroll` 自然更新 `stickToBottom=false`，无需跨组件协调
- **渲染条件**：有 user 消息时才渲染（无 disabled 态）
- **注销**：模块切换 accessory unmount 时监听器随 `onUnmounted` 注销

## 文件结构

```
extensions/agent/
├── index.ts               # 注册
├── locales.ts             # 扩展文案（i18n 注册）
├── config.ts              # defineConfig + 选用 helpers
├── agent.ts               # useAgentChat composable（前端状态机）
├── view-logic.ts          # View 纯函数（streamView / splitStreamBlocks / showToolBody 等）
├── logic.ts               # 纯逻辑（消息序列化等，便于测试）
├── View.vue               # 布局 + 贴底滚动 + 悬浮操作 + notice
├── AgentTextPart.vue      # 流式/完成 markdown 文本 part
├── AgentReasoningPart.vue # 思考模式 part（贴底末三行 + md-tail 拖尾，不回灌 LLM）
├── AgentToolStep.vue      # 工具步骤行 + output
├── agent-step.css         # 流式共用样式（step 思考/工具步骤 + md-tail 拖尾，回复正文共用）
├── Settings.vue           # Provider + Agent 配置
├── Actions.vue            # 模型切换 + 历史跳转 + 新会话 + 设置
└── native/
    ├── mod.rs             # agent_run / agent_abort / agent_approve + Extension impl
    ├── policy.rs          # 资源上限 floor/cap 权威源（6 项 clamp）
    ├── engine/            # agent 引擎（从框架层下沉）
    │   ├── mod.rs         # AgentEvent 枚举
    │   ├── loop_runner.rs # 主循环（max_turns/system_prompt 由 LoopInput 注入；run_command 审批门）
    │   ├── cancellation.rs # SessionRegistry（CancellationToken + per-call 审批 oneshot）
    │   ├── trim.rs        # 历史消息裁剪
    │   ├── secret_scrub.rs # gitleaks 正则打码
    │   └── tool_registry.rs # AgentTool trait + ToolRegistry
    └── tools/
        ├── web_search.rs
        └── run_command.rs
```

## 测试

- Rust 单元测试：`cargo test --lib`（含 run_command 断路器测试 + policy 资源 clamp 测试 + SessionRegistry 审批 oneshot 测试 + LLM security 测试 + SSE 断流回归（本地 mock server 回放事件）+ SSE 多字节切割回归（TCP 分段 mock 把中文字符切成两半，事件级解码须无损））
- 前端测试：`bun run test`（含审批事件流转 / respondApproval 回填 / abort 收尾用例）
