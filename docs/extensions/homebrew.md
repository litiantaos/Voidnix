# homebrew（包管理）

可视化 Homebrew 面板：已安装包列表、可升级检测、一键更新升级、服务启停、包详情（依赖 / 被依赖）与卸载。纯查询 + 流式执行，无配置持久化。

## 交互

- 主视图（`mainView`）：Homebrew 状态行（版本 / formula 数 / cask 数 / 可升级数）+ 包列表。有更新的包独立成「可更新」组**置顶**（紧跟状态行，与「N 更新」摘要呼应；formula/cask 混排保持原相对序），其后服务行（启停 / 重启），其余包 formula 在前、cask 在后各按名称排序。搜索框实时过滤包名，可更新包同样置顶
- 进入视图即拉状态（KeepAlive 缓存下重进走 `onActivated` 重新拉取）；api 元数据陈旧（>24h）时后台 `brew update` 刷新，「更新」按钮位先以旋转禁用态显示「刷新列表」，完成后自动重拉刷新可升级数
- 子视图 `detail`（`subviews.detail`，标题「包详情」）：目标包摘要 + 依赖 + 被依赖，依赖 / 被依赖项可回车递归进入详情
- 一键更新：状态行右侧「更新」按钮 → 流式执行 `update → upgrade → cleanup → autoremove`，完成后刷新状态（运行态保持至重拉落盘才清，按钮旋转态直达终态、不先闪「更新」再消失）；主视图首项（状态行）回车/双击亦触发（有更新且非运行中时）。运行中按钮位（旋转禁用态）只报进度信息，优先级为：**下载字节聚合百分比**（已完成条目累计字节 + 已知总量在途条目之和，**单调不回跳**——大包完成撤条目后字节并入累计；步骤切换清残留与累计（聚合归属当前步骤）；无在途条目时回落，下载在途时取代一切文案——update 步拉元数据 / upgrade 步拉瓶都适用）→ 升级步骤**完成数/总数**计数（计数口径 = 列表内过期包中已见 🍺 者，总数取列表过期数；状态行「N 项可更新」按未完成数递减）→ 步骤名（刷新列表 / 清理中 / 清理依赖）。逐包进度归**包行行尾条**：在途项行尾 `BaseProgressGroup`（`layout="compact"`：112px 槽，左侧百分比槽位恒占、无宽度跳变）——brew TTY 下载行解析出已知总量时为**确定进度条 + 百分比数字**（`40%` + 条），未知总量（在途未报尺寸 / 校验中 / pour 阶段）跑马（槽位留空）；下载完成（`✔︎` 行）撤百分比回跑马（字节并入聚合累计），🍺 完成即撤条、脱离置顶组以目标版本回当前组正常位，行尾槽不改行高——brew 下载可并行（新版下载队列多包同时在途），包名依次进按钮会误报为串行，故按钮不见包名。逐包状态由双通道驱动（行解析集合 + progress 事件映射，均存归一化短名与列表行匹配）：在途来源为 `==> Fetching downloads for: a, b and c` 汇总表头（全量点亮）、`✔︎ Bottle|Cask|Formula <name> (<ver>)` 下载队列完成行（`Bottle Manifest` 同形取包名、Resource/Patch 不取；仅下载完成仍属在途）、旧式 `==> Downloading`（ghcr blobs URL 段）/`==> Pouring`/`==> Upgrading [Cask]`/`==> Installing Cask` 行（tap 全限定名归一化短名、「N outdated packages:」表头数字首 token 不误判）；完成来源为 `🍺` 行取包名——旧式 formula `🍺 <name> <old> -> <new>`、cask `🍺 <name> was successfully upgraded!` 首 token 即包名，新式 formula `🍺 /opt/homebrew/Cellar/<name>/<ver>: ...` 取路径段。run 结束（成功重拉 / 失败）与 `brew-run-done` 均清零集合与进度映射；重挂载恢复态无逐包数据源（`brew_run_state` 只带 step），按钮回落步骤名、行尾条待后续事件重新积累，不伪造计数。后台元数据刷新同位显示「刷新列表」。终端原文不展示，无独立进度卡；服务启停瞬时完成不占位
- 服务行回车/双击：进入包详情（服务即已安装包，版本/描述从包列表按名回填，不在列表则 formula 兜底）；启停/重启走行内按钮
- 卸载：详情页右侧「卸载」→ `showConfirm` 展示被依赖数 + 孤立依赖自动清理提示 → 流式执行 `uninstall → autoremove`；详情页首项回车直接进入卸载确认

## 命令

- `brew_status`（`CMD.brewStatus`）：版本号 + 全部已安装包（formula / cask，含当前版本、最新版本、描述）+ `has_update` + `refreshing`（后台元数据刷新在途）
- `brew_services`（`CMD.brewServices`）：服务列表（name + status）
- `brew_info`（`CMD.brewInfo`，`name`）：包详情（desc + 依赖 + 被依赖，均含版本与描述）
- `brew_run_state`（`CMD.brewRunState`）：查询当前 `brew_run` 运行态（`{ operation, step } | null`），不调 brew，零开销
- `brew_run`（`CMD.brewRun`，`operation` / `target?` / `onEvent`）：流式执行 brew 子命令，事件经 `Channel<BrewEvent>` 回传——`step`（步骤切换）/ `line`（换行落定的输出行）/ `progress`（下载行结构化进度 `{ name, percent, fetched, total, phase }`，扩展字段仅此 kind 携带）/ `done` / `error`

`brew_run` 的 `operation` 取值：`update_upgrade` / `uninstall` / `autoremove` / `services_start` / `services_stop` / `services_restart`。内部按 operation 展开为有序步骤（如 `update_upgrade` = 四步），逐步流式执行，任一步失败即终止。

## 实现要点

- **brew 路径探测**：硬探测 `/opt/homebrew/bin/brew`（Apple Silicon）→ `/usr/local/bin/brew`（Intel），不依赖 GUI 进程 PATH（GUI 启动的进程 PATH 可能不含 brew bin 目录）
- **PATH 补全**：`ensure_brew_path` 在调用前将 Homebrew bin/sbin 及系统路径拼入 PATH，保证 brew 子命令（如 `brew update` 触发的 git）能找到依赖工具
- **禁止隐式自动更新**：所有 brew 命令经 `brew_command` 助手统一注入 `HOMEBREW_NO_AUTO_UPDATE=1`，消除 brew 隐式联网拉取元数据的等待（实测首次加载从 ~40s 降至 ~1s）；用户点「更新」时 `brew update` 仍是显式全量更新
- **后台元数据刷新**：`NO_AUTO_UPDATE` 的代价是 `brew outdated` 只对比本地 api 缓存，元数据陈旧时查不到新版本。`brew_status` 检测 api 元数据 mtime 超 24h（brew 自身 auto-update 同款节律与判定源；brew 6 起 `internal/packages.<arch>.jws.json`，brew 4/5 为根目录 `formula.jws.json`，取最新值）时后台 spawn `brew update`（120s 超时 + `kill_on_drop`），快路径立即返回缓存态 + `refreshing: true`。刷新复用 `RunGuard` 占用 `BREW_RUNNING`（`brew_run_state` 可查、`brew_run` 拒并发），Drop 时 emit `brew-run-done` 驱动前端重拉——零新增事件；mtime 天然随任何来源的 `brew update`（含终端、一键更新）刷新，24h 判定无需自维护时间戳。失败重试受进程内 10min 冷却约束——否则完成事件的重拉再调 `brew_status` 时 mtime 未变（上次 update 失败），将形成 spawn → 失败 → 重拉 → 再 spawn 的无限环（实测 `brew update` 即使 `Already up-to-date` 也触碰 api 文件 mtime，成功路径天然被 24h 节流覆盖）
- **并发采集**：`brew_status` 用 `tokio::join!` 并发拉取版本号、全部已安装包（`brew info --json=v2 --installed` 一次取 formulae+casks 的名称/描述/已安装版本）、过期检测，共 3 次 brew 进程
- **过期检测**：`brew outdated --json=v2` → name → (installed, current) 映射，组装时填充 `new_version`（空 = 已是最新）。不用 `brew info` 的版本对比替代——revision 后缀（如 `1.5.4_1`）会导致误报
- **已安装版本**：`parse_installed` 从 `brew info --json=v2 --installed` 解析——formulae 读 `installed[0].version`（数组），casks 读 `installed`（字符串）
- **流式执行（PTY 优先）**：`run_brew_step` 优先经 `Pty`（`openpty` 120×40 + 子进程注入 `TERM=xterm-256color`）执行——brew 的 `DownloadQueue` 只在 TTY 上渲染下载进度块（spinner + `#` 条 + 字节数，20fps 原地重绘；管道捕获只有 `✔︎` 完成行，无任何百分比），且 **pty winsize 为 0×0 时 brew 判 `Tty.height=0` 抑制进度行**（openpty 默认即 0×0，故必须显式传非零尺寸——Homebrew 官方 GUI brewui 的 `PseudoTerminal` 同款取值与注释）。从端 `tcsetattr` 清 OPOST（防 ONLCR 把 `\n` 改写 `\r\n` 混入捕获行）与 ECHO 家族；主端由 `spawn_blocking` 的 reader 循环 poll 200ms 读取，字节经无界 mpsc 转消费任务。父进程持有从端直到排空完成（Darwin 在最后一个从端关闭时丢弃队列未读字节），故 reader 的结束条件是「子进程已退出（`exited` 原子标志）+ 200ms 静默」或读 EOF/EIO，而非等待 EOF；子进程 `wait` 落定后置位 `exited`，错误路径由函数返回时的 drop 语义覆盖（kill_on_drop 回收子进程、reader 静默或 EIO 退出）。pty 分配失败（设备池耗尽等）回退管道路径（`run_brew_step_piped`，仅完成行、无百分比，语义同旧实现）
- **终端行重组**：`TerminalAssembler` 按 brew TTY 下载块的输出契约实现行级终端语义（brewui `TerminalLineAssembler` 的语义子集，SGR/OSC 一律剥离只取纯文本）：单行块 `\r{行}ESC[K` + `ESC[0G` 逐帧原地重绘永不换行；多行块行间 `\n`、末行无换行、帧尾 `ESC[<n>F` 回卷到块首（块中 `\n` 是步降而非提交）；完成行（✔︎/✘）多行块里**覆写块内既有行、永不落定**——补发 line 事件维持前端完成行解析（单行块路径已由换行提交天然覆盖，同 chunk 去重）。已提交行保留 64 行窗口可被回卷覆写（serial 记账 dirty 触碰集）；UTF-8 跨 chunk 切断经 `take_decodable` 只解码完整前缀、尾巴留待下个 chunk；流结束经 `flush()` 落定无换行的尾行（「流结束本身就是行的终止」）。reader 的 `read` 被信号打断（EINTR）重读不截断剩余输出。产出：换行落定的行（`line` 事件，前端既有解析输入）+ 本 chunk 触碰行文本（进度提取输入，含首次绘制——进度条第一帧即有事件）
- **下载进度解析**：`parse_progress_row` 从剥离 ANSI 的行文本提取 `{name, percent, fetched, total, phase}`——行形 `{✔|✘|⠋} {message}{pad}{#bar}{pad}{phase}{pad}{fetched}/{total}`，尺寸 `%5.1f%2s`（单位 B/KB/MB/GB，1000 进制；总量未知 `-------`→ percent None 不定进度）；`Bottle/Cask/Formula <name> (ver)` 提取包名（tap 全限定名前端归一化），`Bottle Manifest` 是 20-30KB 元数据快闪下载、按设计跳过（进度对包行是噪声，且与同名 Bottle 行互踩 tracker 缓存导致逐帧透传），其余对象（`JSON API …`）name 取消息原文（不匹配列表行、只汇入按钮聚合）。`ProgressTracker` 以 name 为键做变化检测节流：整数百分比 / 阶段 / 总量变化才发事件（brew 20fps 重绘、字节数每帧变，UI 不需要逐帧）。事件次序：同 chunk 内 progress 先于 line（完成行终帧置 100%、随后 ✔︎ line 撤条目，先置后撤不残留）
- **加载态不顶掉缓存**：主/详情视图的 spinner 仅在无数据时接管渲染（`loading && !status/info`）——KeepAlive 重激活的重拉在途期间保留已缓存列表（列表↔详情往返不闪 spinner）；两视图 `loading` 初值 true（onActivated 的 IPC 往返前首帧即 loading，不闪空白/「无匹配」空态，非 Tauri 环境回落 false），目标变化（递归进入依赖）时立即弃旧 info 防「新标题旧列表」错位
- **kill_on_drop**：子进程带 `kill_on_drop(true)`，Channel 断开或任务取消时自动回收
- **运行态持久化**：`BREW_RUNNING`（`LazyLock<Mutex<Option<BrewRunState>>>`）跨组件生命周期持久化。`brew_run` 经 RAII guard（`RunGuard`）占位 + 逐步 `set_step`，Drop 时自动清空 + emit `brew-run-done` 事件。guard 拒绝并发调用（返回错误「已有 Homebrew 操作正在运行」）。前端 `onActivated` 先查 `brew_run_state`：有残留操作则恢复运行态（按钮旋转禁用 + 显示当前步骤，逐包行尾条不跨实例恢复）并照常拉数据渲染列表——`brew_status` 三条只读命令与运行中 brew 操作并发安全，完成经 `brew-run-done` 统一重拉；无则正常加载。查询响应与完成事件的到达竞态（两条投递通道无顺序保证）经 `doneSeen` 标记丢弃过期 Some，防恢复已结束的操作态卡死运行态。状态拉取带 seq 竞态守卫（恢复态拉取与完成重拉并发时仅最新一轮落盘）

## 子视图数据传递

详情页目标（name / kind / version / desc）经 `sessionStorage['homebrew:detail']` 从主视图传入。DetailView `onActivated` 读取并清空搜索框，回车递归进入依赖项时覆写同一 key 后重新 `fetchInfo`。

## 文件

```
extensions/homebrew/
├── index.ts          # defineExtension（mainView + subviews.detail）
├── View.vue          # 状态行 + 服务行 + 包列表（过滤 + 执行分派 + 下载进度百分比）
├── DetailView.vue    # 包详情（依赖 / 被依赖 / 卸载）
├── locales.ts        # 扩展文案注册（import side-effect 进 i18n）
└── native/mod.rs     # brew_status / brew_services / brew_info / brew_run_state / brew_run + JSON 解析 + PTY 流式执行（TerminalAssembler + 进度解析）+ RunGuard
```

## 已知限制

- 无配置持久化（纯查询 + 执行，无 `config.ts`）
- 卸载依赖 `brew info` / `brew uses` 判断，formula 与 cask 的依赖关系粒度以 brew 自身输出为准
- 服务管理仅 start / stop / restart 三态，不展示日志
- 进度解析耦合 brew 下载队列的终端渲染格式（行形 / 阶段名 / 尺寸单位均为 brew 7 经验事实而非契约）：brew 改版后 progress 事件静默消失、UI 回落跑马 + 计数（优雅降级不坏）
- update 步尾部（元数据下载完成后、upgrade 步切换前）按钮短暂停留 100%——`JSON API` 条目名不匹配 ✔︎ 行解析、不被逐个撤除，待 step 事件统一清零；秒级窗口、方向诚实，不值得为它加机制
- tap 全限定名包的「无尺寸首帧」（`⠋ Formula user/tap/pkg (1.0)`）经尺寸切分的 `rfind('/')` 误判被拒——该包跑马点亮延迟到尺寸段出现（`Fetching downloads for:` 表头已先行点亮全部在途包，实际无感知）
- 后台元数据刷新（`spawn_metadata_refresh`）静默执行无进度显示（设计如此：无 Channel 消费方，按钮位显示「刷新列表」旋转态）
