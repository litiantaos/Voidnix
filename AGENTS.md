# Voidnix

macOS 效率启动器。Tauri 2 + Rust + Vue 3。统一扩展架构：

- **框架**（`src-tauri/src/runtime/` + `platform/`）：运行时核心 + macOS 原生桥，零业务语义
- **扩展**（`extensions/<name>/`）：全部一等公民，是否含 `native/` 子目录区分实现方式（Rust vs 纯 TS），不构成分类

## 原则

- 自开发自用，追求极致的结构清晰、代码统一、优雅、轻量、高性能、低占用
- 极简主义、强迫症、精神洁癖、第一性推导、一步到位，不考虑历史包袱与旧版兼容，拒绝心智负担
- **两层正交**：`runtime/`（平台无关的调度与生命周期核心）与 `platform/`（macOS 原语、无业务语义）严格分离——换 `platform` 实现即可跨平台，不混称「内核」
- **机制最少化**：新增机制（接口字段/扩展点/生命周期钩子）前先回答「现有机制能否覆盖」。优先扩展已有机制参数，而非新增并列机制
- **扩展自治**：扩展 = 元数据 + 能力供给 + 生命周期，声明供给什么能力框架按需消费（未供给即不支持，零默认值）；每个扩展目录是自治单元，零跨扩展 import、零框架业务泄漏

## 开发命令

```bash
bun install                  # 安装依赖
bun run dev                  # 仅启动 Vite dev server（前端独立调试，非 Tauri）
bun run tauri:dev            # 开发模式（build:zsh-bin → sync:extensions → check:drift → 启动）
bun run build                # 生产构建（check:drift → lint → typecheck → vite build）
./deploy.sh                  # 打包部署
bun run build:zsh-bin        # 单独编译 zsh-autosuggestions binary（产物 extensions/zsh-autosuggestions/native/target/debug/）
bun run lint                 # Prettier + ESLint（含 UnoCSS class 排序）
bun run lint:check           # 只读校验（CI 用，不写）
bun run typecheck            # vue-tsc 严格类型检查
bun run sync:extensions      # 同步扩展注册（扫描 → 生成 extensions.rs）
bun run check:drift          # 漂移校验聚合（extensions + commands + agent-bounds + wm-bounds + extension-orders + extension-subviews + open-commands）
bun run check:extensions     # CI 校验（extensions.rs 同步）
bun run check:commands       # CI 校验（Rust #[tauri::command] ↔ commands.ts 双向差集）
bun run check:agent-bounds   # CI 校验（agent 资源上限 policy.rs ↔ config.ts BOUNDS 双向一致）
bun run check:wm-bounds      # CI 校验（window-manager mod.rs ↔ config.ts BOUNDS 双向一致）
bun run check:extension-orders # CI 校验（非 hidden 扩展 meta.order 唯一）
bun run check:extension-subviews # CI 校验（每个 subview 的 title 非空、同扩展内唯一）
bun run check:open-commands   # CI 校验（Rust 侧禁止裸 Command::new("open")，必须经 open_command）
python3 scripts/smoke-test.py  # 全功能回归测试（含应用自测 + 系统冒烟）
bun run smoke-test             # 同上（package.json 别名）
```

Rust 端代码质量：

```bash
cargo fmt --manifest-path src-tauri/Cargo.toml --check    # 格式检查（CI 门禁）
cargo clippy --manifest-path src-tauri/Cargo.toml --lib -- -D warnings   # lint（CI 门禁）
# zsh binary 是独立 crate（与 Voidnix package 分离 + 独立 target 目录，避免 Voidnix 编译截断 binary）
cargo clippy --manifest-path extensions/zsh-autosuggestions/native/Cargo.toml --all-targets -- -D warnings
```

编译产物清理：`target/` 只增不减——依赖更新（rustc 升级 / `cargo update`）后旧 hash 产物永不删除（cargo 自动 GC 只清 incremental 旧会话、不碰 deps），deps 出现同 crate 多 hash 副本即堆积信号。依赖全量更新后或 target 明显膨胀（>15GB）时主动 `cargo clean --manifest-path src-tauri/Cargo.toml` 重建（1098 依赖全量约 1 分钟，改一行增量约 5s，重建代价远低于堆积代价）；zsh crate 独立 target 小，不随动。lib 仅 `rlib` 一种 crate-type（纯 macOS 桌面，staticlib/cdylib 是移动端模板遗留，勿加回）。

内部命令（tauri.conf.json 自动调用）：`bun run dev`（Vite）、`bun run prebuild:zsh && bun run build`（zsh binary release 构建 → check:drift → lint → typecheck → vite build）。

`bun run tauri:dev` 前置 `build:zsh-bin + sync:extensions + check:drift`，命令名/安全边界漂移在 dev 即暴露（风格校验由 CI `lint:check` 门禁，dev 不写盘）。

## 本地门禁

**每次 `git commit` 前必须先跑 `bun run precommit` 并全绿**，否则不得提交（AI agent 同样遵守，不得跳过）：

```bash
bun run precommit   # 提交前门禁（不含 e2e）：lint（写盘修复）→ cargo fmt（写盘，src-tauri + zsh crate）→ typecheck → cargo clippy（src-tauri lib + zsh crate --all-targets，-D warnings）→ check:drift → test → cargo test --lib → cargo test（zsh crate，含 init.zsh 真实 zsh 集成断言）
```

precommit 会自动修复格式（`prettier --write` + `cargo fmt`），跑完后 `git diff` 检查是否有非预期格式化，确认后一起提交。

e2e（`bun run test:e2e`，需起 Vite dev server + 浏览器）不在本地门禁，交 CI 兜底。

## CI 门禁

`.github/workflows/ci.yml` 在 push（main/refactor/v2）与任意 PR 触发，依次执行：

1. 前端 lint:check（Prettier + ESLint）
2. Rust `cargo fmt --check`
3. `bun run typecheck`（vue-tsc 严格）
4. Rust `cargo clippy --lib -- -D warnings`
5. 漂移校验：`check:extensions` / `check:commands` / `check:agent-bounds` / `check:wm-bounds` / `check:extension-orders` / `check:extension-subviews` / `check:open-commands`
6. 单测：`bun run test`（Vitest）+ `cargo test --lib` + `cargo test`（zsh crate）
7. E2E：`bun run test:e2e`（Playwright / Chromium 全量；生产运行时是 WKWebView，另以 `--browser=webkit` 复跑视觉契约 spec：update / progress-group）

## 测试体系

### 单元测试

Co-location：`*.test.ts` 同目录；Rust `#[cfg(test)]` 内联。

```bash
bun run test                       # 前端（Vitest + happy-dom，src/ + extensions/）
bun run test:watch                 # 前端监听
bun run test:e2e                   # E2E（Playwright）
cd src-tauri && cargo test --lib   # Rust
```

测试报告：`bun run test` 跑完经自定义 reporter 自动写 `.test-report.md`（gitignore）到项目根，含价值分层（回归/并发/边界/正向）与失败明细，可看可不看。

E2E 对 Vite dev server（CI 自动执行 `bunx playwright install` + `bun run test:e2e`）。原生窗口行为（快捷键/焦点/隐藏）仍需人工验证。

### 全功能回归冒烟测试

`scripts/smoke-test.py` — 全链路回归门禁，覆盖全部 26 扩展 + 框架行为 + 性能指标，防止"修 A 坏 B"连锁回归。仅用户明确要求时运行。

**三层架构**：

- **Layer 1（应用自测）**：`src/runtime/self-test.ts`，在真实 app 内部运行（环境变量 `VOIDNIX_SELF_TEST=1` 触发），直接调用 `searchEngine.search()` / `getAllExtensions()` / `invoke()` 等真实 API 做断言。覆盖：扩展注册完整性（26 扩展/id 无重复/order 唯一）、搜索引擎正确性（calculator 算式 / base64 解码 / keyword 入口 / 空查询 / 无结果）、扩展视图渲染冒烟（逐个激活 19 个 mainView，检查 console.error 无关键异常）、Tauri 命令可达性（无副作用探测调用）、窗口管理运行时启用（`setWindowManagerPanels` 双开关 disable→enable toggle，8s 超时检测 Mutex 重入死锁）、扩展功能正确性（clipboard 历史 / system-status / proxy / homebrew / video / awake / clean-mode 状态查询，ip / time / uuid / currency 即时答案；网络依赖项失败 skip 不 fail）、搜索延迟基线（代表性 query 耗时断言）。报告经 plugin-store 写到 `config/test-report.json`
- **Layer 2（系统冒烟）**：CGEvent 驱动真实 UI，验证窗口显隐 / 全局快捷键 / 窗口管理 overlay 全链路 / 搜索 UI / 扩展视图渲染。每步返回结构化 `TestResult`（pass/fail/skip），汇总为统一报告。逐阶段内存采样输出趋势（非仅终点）
- **Layer 3（性能压测，`--perf [N]`）**：N 轮全场景工作负载循环（全局搜索 / 工具列表 / 快捷键 / 扩展视图 / hide/show），每轮逐阶段采内存快照，输出多轮趋势表 + drift 分析，定位 compositing layer 累积与回收。工作负载顺序刻意安排：快捷键在扩展视图之前（快捷键含 hide_window，若此时 FP 已超 350M 阈值会触发 navigate 重载，重载期间 WKWebView 不可交互）。合并自原 `wk-mem-test.py`。**内存结论只看 release 模式**：dev 模式下 Vite HMR / UnoCSS 开发态样式注入使每次视图变更重建整页合成树，WebContent graphics 可虚高至 GB 级（实测 5 轮 1.6G），release 同负载零累积——`--dev --perf` 只用于功能/时序验证，内存数据无效

```bash
python3 scripts/smoke-test.py --self-test-only   # 仅 Layer 1（~30s，无需独占屏幕）
python3 scripts/smoke-test.py                     # 标准（Layer 1 + 2 + 逐阶段内存趋势）
python3 scripts/smoke-test.py --perf              # 标准 + 5 轮内存压测趋势
python3 scripts/smoke-test.py --dev               # dev 构建
python3 scripts/smoke-test.py --build             # 含 release 构建（同 deploy.sh 加载 .env 签名凭证，防 adhoc 退化）
python3 scripts/smoke-test.py --no-cgevent        # 跳过 Layer 2（CI/headless 友好）
```

**CGEvent 基础设施**（`scripts/voidnix_test_lib.py`，键盘映射/窗口检测/鼠标操作/内存测量）：修饰键仅通过 `CGEventSetFlags` 设在 event 上（flags-only），不发独立 modifier key-down/up 事件——IOHIDSystem 永远不记录 Option/Cmd 被按下，后续 `type_text` 的 flags=0 字符不可能被系统叠加 Option flag 误判为 Alt+key 触发随机扩展快捷键。Event source 用 `kCGEventSourceStateHIDSystemState`（模拟裸硬件输入，modifier 状态独立于 session 切换）。

**自测触发机制**：`runtime/test.rs::is_self_test_mode` 命令读 `VOIDNIX_SELF_TEST` 环境变量 + AtomicBool **一次性守卫**（`main.ts` 在扩展 setup 完成后检查，true 则动态 import `self-test.ts` 运行，动态 import 不进生产初始 chunk）。一次性守卫防止 WebContent 内存超 350M 触发 navigate 重载后 `main.ts` 重新执行导致自测**二次触发**——环境变量是进程级的不随页面重载消失，若无守卫二次触发的自测与外部 CGEvent 测试脚本并发争抢同一 Vue store / 窗口状态，导致第 2 轮起 UI 乱跳。

**内存基线持久化**：首次运行采集 footprint / graphics 后写入 `scripts/smoke-baselines.json`（提交到仓库，团队共享参考基线）。后续运行改用基线值 + drift 容忍度（footprint +25% / graphics +50%）对比，比硬编码绝对上限更灵敏地检测回归。drift 超容忍度时不更新基线（防 GC 抖动峰值固化）。报告 `scripts/smoke-test-report.md` gitignore，基线文件提交。

### Prod 资源监控（长期采样）

LaunchAgent 常驻方案，监控 release 构建主进程 + 扩展子进程的 RSS/CPU/线程/数据目录，用于长期跟踪内存与占用趋势、定位泄漏；主进程瞬时 CPU 超阈值时自动抓调用栈快照，定位高占用根因。**仅监控 prod（release）进程**，dev/debug 不采样。

**脚本**（`scripts/`）：

- `voidnix-monitor.sh` — 采样器：launchd 每 60s 调用，Voidnix 未运行时 <10ms 退出零开销，运行时用 `top` 采主进程 Physical footprint（含被内核压缩的内存页；`ps rss` 不含致严重低估——WKWebView WebContent 进程 ps 报 47M 实际 footprint 175M）+ WebKit XPC 子进程 footprint 合计（按启动时间关联主进程 ±10s 的 `com.apple.WebKit.*` 进程），扩展子进程识别用 `ps -A` 全表扫描（按可执行路径 `comm` 匹配 `com.litiantao.voidnix/extensions/<id>/`，按扩展分组；不依赖 PPID 链——root 子进程如 mihomo 由 launchd LaunchDaemon 托管 PPID=1；用 `comm` 而非 `command`，从根上排除 grep/osascript 等仅在参数里引用该路径的进程，也避免采样器自身 fork 的 shell 被误匹配）。主进程 CPU >80% 时用 `sample <pid> 2 -mayDie -file` 抓 2 秒调用栈快照（5 分钟冷却防刷屏），快照存 `stacks/cpu-<时间戳>.txt`、主日志追加 `# [stack]` 关联行。日志与快照自动保留 30 天
- `voidnix-monitor-install.sh install|uninstall` — 安装/卸载 LaunchAgent（`com.litiantao.voidnix.monitor`，登录后自动生效）
- `voidnix-analyze.sh [天数]` — 分析器：按天聚合主进程 footprint 区间/漂移/CPU 峰值/线程数/数据目录（漂移 >20MB 告警）、WebKit XPC 合计 footprint 区间/漂移（漂移 >50MB 告警 compositing layer 累积）、主进程名下僵尸子进程峰值（max ≥5 告警子进程回收泄漏），并按扩展聚合子进程采样数/RSS 区间/CPU 峰值

**日志**：`~/Library/Logs/Voidnix/monitor-YYYY-MM-DD.log`，主进程行（`time fp cpu threads data`）后跟 `& webkit fp_total`（WebKit XPC 合计，按启动时间关联）+ `@ ext/bin rss cpu vsz`（扩展子进程）+ `% zombie N`（主进程名下 Z 状态子进程数，仅非零记录）；抓栈触发时追加 `# [stack] time cpu= -> stacks/cpu-时间戳.txt`（注释行，analyze 跳过），快照存 `~/Library/Logs/Voidnix/stacks/`。执行 `bash scripts/voidnix-analyze.sh` 分析趋势，`python3 scripts/smoke-test.py --perf` 做内存累积压测（内存结论只看 release）。

**已定位并修复的问题**（防回归决策记录）：

- proxy/mihomo CPU 持续 100%——gvisor TUN 栈在睡眠唤醒后的连接风暴中泄漏 dial goroutine 进入 busy-loop，已将 TUN stack 切 system 栈彻底解决（见 [proxy.md](docs/extensions/proxy.md)）
- 主进程 CPU 100% 反馈环——blur → hideWindow → resignKeyWindow → 派生 blur 失控循环，已加 `hide_window` 的 `is_window_visible()` 幂等守卫断环
- WKWebView 内存累积——搜索 compositing layer tiles 随搜索累积（PURGE=N 不可回收），已加 `ContentView.clearCache` 在窗口隐藏时 toggle `content-visibility:hidden` 释放全子树 tile backing + WebContent 350M 阈值 navigate 重载兜底（见窗口节 hide 策略）
- 僵尸子进程耗尽用户进程配额——`sleep_displays_now` 裸 `spawn()` 丢弃 Child（注释误信「僵尸由系统回收」；std Child 被 drop 不回收，父进程存活期间退出的子进程恒为僵尸），awake 熄屏巡检在「合盖 + 无外接 + disablesleep 持有」停留期每 5s 补熄漏一个，整夜累积 2175 个僵尸（实测 `ps` 抓取）占满 ulimit -u（macOS 按用户共享，本机 2666），全用户 fork 失败致 Chrome / Claude Code / Voidnix 同崩；已改 `.status()` 同步等退出回收 + 消费点 `spawn_blocking`（对齐电池巡检范式）。spawn 纪律：std 派生必须以 `.output()` / `.status()` / 显式 `wait()` 之一收尾，禁止裸 spawn 丢弃 Child；tokio 派生须显式 wait 或 `kill_on_drop` 兜底（runtime `enable_all` 下 drop 的 Child 由孤儿回收器兜底）；监控侧 `% zombie` 行每分钟采样主进程名下 Z 状态子进程数（仅非零记录），analyze max ≥5 告警，防同类缺陷静默累积

- 应用启动静默失败（ZCode / WorkBuddy「按回车没反应」，仅 Spotlight / 启动台正常）——`open` 会把启动器自身环境原样透传给被启动应用；Voidnix 由带 `ELECTRON_RUN_AS_NODE=1` 的 shell / agent（本机为 DeepSeek Harness 的 shell）拉起时，所有 Electron 应用都退化成 Node 进程（进程启动、无窗口、0.1~1.8s 后退出码 0），且该继承取决于 Voidnix 的启动方式，表现为「偶尔、只某些应用」。已统一改 `platform::process::open_command()`（绝对路径 `/usr/bin/open` + `env_clear()`；LS 自行补齐 launchd 会话环境，与 Finder 一致），search / finder-ext 打开方式 / 权限设置全部接入；`launch_app` 把 `open` 非 0 退出码 + stderr 作为 Err 交前端 toast；前端外链 / 网络搜索统一走 `open_external` 命令（`runtime/open.rs`，同一 `open_path` 原语，scheme 白名单 `http` / `https` / `mailto`），并移除 `@tauri-apps/plugin-shell`（其 `open` 同样派生 `open`、不做环境隔离）。规则：Rust 侧派生 `open` 一律经此构造，禁止裸 `Command::new("open")`；`check:open-commands` 在 CI 强制执行。

## 发布管道与代码签名

正式版发布走 `.github/workflows/release.yml`（`git tag v*` 触发，`tauri-action` 打包；工作流内显式校验仅保留 `check:drift`——与 beforeBuildCommand 的 `bun run build` 首段重复，作凭证注入前的 fail-fast，漂移本身即构建失败、不会静默缺注册；其余独立校验步骤不再重复 main CI——tag 指向的 commit 与 main 同源、push 时 main CI 已全量覆盖，重跑纯属第二套编译耗时约 6 分钟，其中 lint/typecheck 仍随 `bun run build` 在构建内执行，真正不再门控 release 的是 fmt/clippy/单元测试/e2e；发布纪律为 tag 仅打在本地 precommit 全绿的 commit 上）。

**DMG 安装引导**：`bundle.macOS.dmg` 配背景图 `icons/dmg-background.png`（拖拽引导：accent 箭头 + 一句话，图标槽位由 Finder 渲染）。图由 `bun run generate:dmg-bg`（`scripts/gen-dmg-background.py`）生成，@2x 1320×800 + pHYs 144dpi（Finder 按内嵌 DPI 折算逻辑 660×400pt，retina 全分辨率）。实测几何（macOS 26）：660×400pt 窗口 = 32pt 标题栏 + 340pt 背景绘制区 + 28pt 隐藏状态栏白带，图标位置为内容区坐标的中心点，渐变须在 340pt 内淡出到纯白衔接白带；改布局须同步 tauri.conf.json dmg 段与生成脚本。背景与图标定位经 Finder AppleScript 写入 .DS_Store，tauri-bundler 检测到 CI 环境默认跳过该步骤（产物退化为白背景默认排列），release.yml 已设 `TAURI_BUNDLER_DMG_IGNORE_CI=true` 强制执行（取值须为 true，1 无效），勿删。

**签名一致性**：CI 与本地 `deploy.sh` 必须用同一 Apple 证书签名——adhoc 签名的 cdhash 每次编译都变，TCC 按其匹配系统权限会导致每次更新权限失效。

- CI 凭证走 GitHub secrets（签名 `APPLE_CERTIFICATE` / `APPLE_CERTIFICATE_PASSWORD` / `APPLE_SIGNING_IDENTITY` 同 `.env`，公证 `APPLE_ID` / `APPLE_PASSWORD`（app 专用密码）/ `APPLE_TEAM_ID`），两组各配齐才经前置步骤写入 `GITHUB_ENV`——GitHub 对未配置的 secrets 注入空字符串，tauri-bundler 以 `var_os` 判定会把空串当已配置致构建硬失败，缺省则 bundler 自动退回 adhoc/跳过公证（仅警告）；公证配齐时 tauri-bundler 在 build 阶段自动公证 + staple
- 本地 `deploy.sh` 同款：build 阶段 bundler 已自动公证，第 3 步先 `stapler validate` 通过即跳过手动 submit（防重复公证浪费配额），未 staple 才兜底 notarytool submit + staple
- 两端在打包后均断言 `TeamIdentifier=NB22FJ9QD3` 硬拦 adhoc（build 环境静默退化）；非 Developer ID Application 证书仅警告放行（Apple Development 开发证书 DR 稳定可部署，代价见下）。CI 的断言位于 tauri-action 之后，而该步骤内已建 Release 并上传产物——故以 draft 建 Release、断言通过后末步才转正式发布（非 draft 时断言失败 Release 已公开且立即成为 updater 的 latest，硬拦形同虚设；draft 重跑语义基于 tauri-action v0.6.x）；`stapler validate` 与 `deploy.sh` 同款按公证三件套齐备判定，仅凭 `APPLE_TEAM_ID` 会对未公证产物断言失败
- 当前无 Apple Developer Program 订阅：CI 与本地均未公证（签名走免费 Apple Development 证书，TeamIdentifier 稳定保 TCC 跨版本关联），CI 日志的 skipping notarization 警告是预期状态、非配置漂移；未公证走手动添加授权分流（见下条），订阅补配前无需为该警告处理（配齐公证组后自动恢复公证 + staple）

**TCC 权限与公证分流（macOS 15+）**：未公证应用经 API 请求写入的辅助功能/屏幕录制条目**无效**（开关打开也不生效），系统设置手动「+ 添加」的条目**有效**。授权入口按 `check_app_notarized`（stapler validate 本地检测 + 一次性缓存）分流：公证版先走 API 请求（一键允许）；手动档（未公证三权限，或完全磁盘——无 API 请求路径）跳过请求直达系统设置（`open_privacy_settings` **授权会话**）。授权会话时序、主窗避让、重启确认弹窗检测、前端钉住/linger、拖拽指引浮窗等实现细节见 [docs/permissions.md](docs/permissions.md)。dev 构建（adhoc）同属未公证档，TCC 恢复法：`tccutil reset Accessibility com.litiantao.voidnix.dev`（或 `ScreenCapture`）。完全磁盘与「文件与文件夹」权限不查公证，不受此影响。

**TCC「文件与文件夹」防弹窗纪律**：桌面/文稿/下载/图片/音乐/影片目录首次触碰（read_dir/FSEvents 监听）会触发系统询问弹窗——启动链路**零触碰**这些目录；全磁盘权限检测 open 系统 TCC 数据库（`/Library/Application Support/com.apple.TCC/TCC.db`，仅 FDA 可读、静默失败零弹窗），禁止用试读 `~/Desktop` 等方式探测（会弹窗，且「桌面文件夹」单独授权时误报 FDA）。search 文件索引对这些目录的扫描与监听按全磁盘权限门控，授权后 watcher 自愈补齐（见 [search.md](docs/extensions/search.md)）。

## 开发扩展

所有扩展同构（`extensions/<id>/index.ts` + 可选 `config.ts` + 可选 `native/`），详见 [docs/extensions.md](docs/extensions.md)。

含 native/（18）：clipboard、screenshot、video、awake、clean-mode、zsh-autosuggestions、window-manager、finder-ext、translate、agent、search、proxy、system-status、ai-providers、ai-gateway、image、homebrew、archive

纯 TS（8）：calculator、settings、ip、base64、time、uuid、currency、notes

复杂扩展文档：[zsh-autosuggestions](docs/extensions/zsh-autosuggestions.md)、[screenshot](docs/extensions/screenshot.md)、[search](docs/extensions/search.md)、[clipboard](docs/extensions/clipboard.md)、[translate](docs/extensions/translate.md)、[agent](docs/extensions/agent.md)、[ai-providers](docs/extensions/ai-providers.md)、[ai-gateway](docs/extensions/ai-gateway.md)、[clean-mode](docs/extensions/clean-mode.md)、[proxy](docs/extensions/proxy.md)、[video](docs/extensions/video.md)、[image](docs/extensions/image.md)、[archive](docs/extensions/archive.md)、[finder-ext](docs/extensions/finder-ext.md)、[window-manager](docs/extensions/window-manager.md)、[homebrew](docs/extensions/homebrew.md)、[awake](docs/extensions/awake.md)。

## 架构要点

### 前端 ↔ Rust 端通信

- 命令名常量集中 `src/commands.ts`（`CMD.xxx`），**禁止裸 `invoke('xxx')`**，统一走 `invoke<T>(CMD.xxx, {...})` + 手写类型（`types/` 与各扩展）
- CI 双向差集校验：`scripts/check-commands.ts` 对 Rust `#[tauri::command]` 名集合 ↔ `commands.ts` 常量
- 扩展 Command 与框架 Command 统一在 `configure_app!` 的 `generate_handler!` 全局注册（sync-extensions 扫描生成，前端裸名 invoke）
- 流式/事件用 `app.emit()` 或 `tauri::ipc::Channel<T>`（agent 用后者）
- 含动态 JSON 的 Command（如 agent_run 的 `Channel<AgentEvent>`）手写 TS 类型（`src/types/agent.ts`）

### 扩展接口

`Extension`（`src/runtime/types.ts`）= `meta` + **11 槽**（8 能力槽 + 3 行为槽，按需声明，均有真实消费者）+ `setup` 生命周期。槽位语义与消费者计数详见 [docs/extensions.md](docs/extensions.md)。

### 搜索引擎

`src/runtime/search-engine.ts`：流式增量召回（消除快结果等慢结果的 barrier）→ 一次预算 finalScore → keyword 合流 → dedupe → groupAndSort。每个扩展 `emit`/`resolve` 都同步触发增量重排，`onUpdate` 两级合批：首个 partial 经 `LIMITS.firstPaintHoldMs`（50ms）窗口延迟投递——跨帧错峰到达的快结果（同步缓存剪贴板/应用缓存 emit 在先、文件索引 IPC 晚 1-2 帧）合并为一次渲染，消除逐键输入「先出部分结果、后至结果插入列表顶部」的列表闪烁；窗口关闭后恢复 rAF 合帧即时流式（慢扩展增量补充）。全部扩展窗口内 resolve 时待投递被取消、结果经 return 值一次投递（快路径零额外延迟），应用缓存秒出、内存索引文件结果随打随出。逐键 partial 到达消费端后再经 stableMerge 追加合并（`useSearchInput`，与 rerunSearch 同语义）：跨过窗口的残余错峰（应用缓存冷重建等 >50ms）只做同组尾部追加不重排，final 才一次性落规范序。删除路径回退到本会话查过的 query 经会话级 LRU 结果缓存（`LIMITS.maxCachedQueries`）同步回显：零重搜零重排、同数组引用零重渲染；仅非空 query（默认列表刷新路径依赖重算）、扩展模式不缓存，窗口隐藏与 rerunSearch 刷新前清空（`clearResultCache`）。currency dynamic 对非货币 query 零网络早退（fetch 仅服务货币查询与扩展内参考列表），慢 provider 只剩真正的货币查询。

**两种模式共用 `search()`**：

- **全局模式**：并行调所有扩展 dynamic → finalScore 排序（`fuzzy + boost`）→ keyword 合流 → 分组排序
- **扩展模式**（`setActiveExtension` 切换）：只调激活扩展 dynamic，bypass groupAndSort 保留扩展返回序；同样受 timeout/abort 保护

**模式快照**：`search()` 入口捕获 `activeExtension`，await 期间切换不影响本次后处理。

**超时**：每扩展独立 child `AbortSignal`，超时只 abort 该扩展（不牵连其它），父 signal abort 时同步取消。

**过滤规则**：

- 空 query：默认列表按 `finalScore>0`（boost>0，主要是应用）；顶部由 `useSearchInput` 平铺最多 `LIMITS.maxRecentViews` 条最近屏（有可展示记录时，框架合成、`kind=recent`，data 携带恢复目标，id 前缀 `SEARCH.RECENT_ID`；标题=扩展名，子视图屏追加「· 子视图名」（`subviews[id].title`）区分同一扩展的多级界面；副标题=扩展上报的内容摘要，无摘要回退离开时的过滤词；无入口行/二级列表），尾部固定追加一行「输入 / 浏览全部工具」提示行（id=`SEARCH.TOOLS_HINT_ID`，回车经 `useResultNavigation` 分派打开 `/` 工具列表）
- 非空 query：查找型结果需 `fuzzy>0`，extension 类即时答案靠 `finalScore>0` 穿透

`SearchContext.extensionMode` 供扩展区分全局/扩展内场景（即时答案型与扩展内响应型的取舍、编码模式见 [docs/extensions.md](docs/extensions.md)「搜索集成」）。

### 搜索打分

`src/utils/fuzzy.ts::scoreFields()`（[pinyin-pro](https://github.com/zh-lx/pinyin-pro)，三开关锁死中文缩写/全拼/ü→v 语义），权重读 `runtime/constants.ts::SEARCH.WEIGHTS`。

- 扩展入口用 `scoreExtensionEntry()`（name/id/description + `keywordMatch` 双向），全局 keyword 与 `/` 工具列表共用
- **抑制规则**：dynamic 产出相关 tool 型结果（kind=extension，finalScore > 0）的扩展抑制其 keyword 入口（即时答案优先；clipboard 等 kind≠extension 不抑制）
- `kind` 枚举：`application | folder | file | extension | clipboard | web | recent`（recent 仅框架合成，扩展禁止产出）
- 组间序 `GROUP_ORDER`：`recent > application > extension > file > clipboard > web`（recent 只出现在默认列表）
- 组内限流：`LIMITS.maxGroupResults`（非 file）/ `maxFileResults`

### 窗口

`LSUIElement=true` + `ActivationPolicy::Accessory` 隐藏于 Dock。

**样式**：`platform/window.rs::apply_main_window_style`（setup 内一次性）= `apply_mica_material(ns, 16)` + `setHasShadow(true)` + `convert_to_panel`。即 Mica + contentView 圆角 16（`radius-window`）+ 原生阴影 + 冷雾 tint（见 [设计系统](docs/design.md)）。window-manager 单窗口 overlay 不铺原生 Mica：布局条与切换器均为实底 `panel-fill` + `shadow-overlay`；不再有独立 snap-panel 窗。appearance 跟随主题（`apply_window_appearance`：auto=None 跟随系统并驱动 WKWebView prefers-color-scheme，light/dark 强制覆盖）。**跨窗口**：`set_window_appearance` 是全局副作用命令（一次应用所有窗口），仅由 main 的 `theme.ts` 驱动；invisible 创建的子窗口（screenshot/window-switcher）由 Rust 经 `apply_cached_appearance` 设原生 appearance；pin 窗口 visible 创建不可设（setAppearance 在刚 build 的 WKWebView 上触发 prefers-color-scheme 重算死锁主线程），改由前端读 `get_cached_appearance` 命令拿 main 缓存值直接设 DOM data-theme。

**panel 转换**：`platform/panel::convert_to_panel` 置 `NSWindowStyleMaskNonactivatingPanel`（点击/makeKey 不自动激活）。

**show 策略**：

- 不 `activate_app`（保持原前台 active，避免聚焦视图/菜单栏突变；代价是 macOS 26 上偶发下层 hover 穿透——产品优先不打断）；截图 overlay 等独占场景才显式 `activate_app`
- hit-test 靠 `capture_mouse_events` + SkyLight event shape；`present_on_cursor_screen` 中 **先 `capture_mouse_events` 再 `setAlphaValue`**（避免窗口可见但仍 ignoresMouseEvents 的间隙导致滚动穿透），`orderFront` 后重设 event shape；`show_main` 末尾延迟 150ms 再刷新一次（兜底菜单栏关闭后窗口服务器 hit-test 滞后）
- `present_on_cursor_screen`：光标屏居中并写 `PLACEMENT_VIS`；`animate_frame` 在 `PLACEMENT_VIS` 内 clamp，位置（x/y）采用前端传入值（`useExtensionHeight` 顶边锚定模型为单一真相源），跨屏异常才复位居中
- **窗口拖动**：chrome 带（搜索栏周围空白间隙）设透明拖动层（z-5，搜索栏 z-10 之下），手动 `startDragging()` 替代 `data-tauri-drag-region`——后者 macOS 双击触发 `internal_toggle_maximize`，对 resizable:false 无标题栏窗口会直接填满全屏；拖动仅影响当前显示期间，每次 show 经 `present_on_cursor_screen` 自动复位
- **剪贴板填充**：主快捷键从隐藏唤起时派发 `window-invoked`（DOM 事件），`useSearchInput` 查剪贴板最新记录，文本类且 3 秒内则填充搜索框并 select——**仅主界面**（query 变化属内容切换重置）；整窗视图接管或扩展激活时跳过（扩展内 query 是列表过滤参数，填充会破坏浏览上下文，窗口显隐不得改变扩展内容状态）。主快捷键唤起会先把扩展屏重置回主界面（见下条），因此该路径填充照常生效
- **主快捷键唤起 = 搜索**：`useAppLifecycle` 的 `shortcut-pressed`（id=main、窗口隐藏）在 show 之前派发 `window-home`，`useSearchInput` 消费——扩展屏 → `resetHome()`（丢弃暂存现场，默认列表 + 首项）；已在主界面时不清已输入 query（唤起全选让直接输入覆盖）。模态弹窗打开（agent 审批等）、整窗视图接管期间不重置（`setActiveExtension` 会 `resolveConfirm(false)` 误拒审批）。**所有快捷键的 show 统一由前端 `showWindow()` 发起**（Rust shortcut callback 不再自动 show main）：视图切换时等双帧 paint 再 `invoke show_window`（避免合成上一帧旧视图），未切换（同一界面续显）直接 show 守住唤起延迟；扩展快捷键 / `open-extension` / `open-extension-subview` / 菜单栏扩展项仍直达目标视图。主快捷键另带 **Rust 200ms 兜底 show**：唤醒后 200ms 窗口仍隐藏且期间无任何新按键（WebContent 冻结 / navigate 重载导致前端监听缺席）则 Rust `show_main` 兜底——唯一常驻唤醒通道不得静默失效；`SHORTCUT_SEQ` 代次守卫防「唤起后 200ms 内再按主键隐藏」被兜底拽回
- **扩展标签（框架全局，零扩展参与）**：标签主体点击 = 回该扩展一级界面——`useSearchInput.handleTagBack` 在 `activeSubview` 非空时调 `closeSubview()`（收起子视图即 mainView，扩展保持打开；同扩展内换屏不写最近记录，也不触碰主界面现场）；已在一级界面时无动作。悬停 × 仍是关闭扩展（`handleTagClose`：清过滤词 / 退出），`@click.stop` 与标签点击分离。标签 `@mousedown.prevent` 让搜索栏 chrome 点击不夺焦；子视图收起后的回焦由 MainView 的 `activeSubview` watch 统一承担（与 ESC 同一收口）。
- **最近使用**：`stores/recents.ts` 按屏记录（`extId + subview + query`，sessionStorage 与 active-ext 同作用域、冷启动不恢复；去重后置顶、上限 `LIMITS.maxRecentViews`=3）。记录点在 `setActiveExtension` 离开一屏时（主键重置 / ESC / 标签关闭 / 快捷键切扩展 / open-extension 事件的唯一收口；query 在框架清空搜索框之前捕获，内容摘要由扩展可选上报——View 调 `useScreenSummary(getter)`，ContentView provide 当前屏身份、composable 挂载注册/卸载注销，离开时框架按 extId+subview 读取，单行 ≤80 字落库）。默认列表顶部 `recent` 组**直接平铺最近屏**（每行标题=扩展名，子视图屏追加「· 子视图名」（`subviews[id].title`）——同一扩展的主视图 / 多级子界面各自成行时靠标题区分，不能只靠副标题；副标题=扩展上报的内容摘要（agent 最近用户消息 / archive 包名+条目数 / OCR 首行 / finder·image·video 文件名 / translate、notes 首行 / proxy 当前订阅、订阅数、连接数、规则数），无摘要回退过滤词，均无为无副标题；`kind=recent` + data 带 extId/subview/query，id=`SEARCH.RECENT_ID:<extId>:<subview>`；陈旧/已卸载扩展不占位；无入口行、无二级列表、无浏览态），回车经 `resumeScreen` 恢复：`setActiveExtension(extId, null, 'resume')` + 同一 tick 还原过滤词 + 补开子视图（external）。**返回语义（两态现场）**：活动 `results/selectedIndex/query` 始终属于当前模式；主界面 → 扩展时，仅「用户从主界面选中一行进入」的入口（`activateExtension` / `resumeScreen`）在切模式前暂存主界面现场（结果列表 + 选中 + query），扩展 → 主界面时由退出函数（`exitExtension` / `goHome`）整体恢复——不重建列表、不复制 query、不依赖 watch 的批量时序；工具列表因此也自动恢复选中位置（原 `savedToolIndex` 删除）。非主界面路径（快捷键 / 程序化 subview / 事件）不暂存，退出即重置默认列表（兼防残留结果被紧接的回车执行，OcrEnterDispatch 回归）。主快捷键 fresh 唤起走独立 `resetHome()`（丢弃暂存现场 → 默认列表 + 首项）。**恢复是活屏**——KeepAlive 命中同一实例（`maxCachedViews` 覆盖最近 3 屏），不重新挂载、不触发扩展的新会话重置；`entryIntent`（`fresh` / `resume`，本次渲染周期后归 `none`）区分进入语义：image / video / archive / finder-ext / clipboard 只在 `fresh` 时执行清空 / 模式判定 / 进入重置（历史恢复与内部子视图往返一律保留现场），滚动的 save/restore 跟随同一意图（fresh 归顶 / resume 还原该屏离开时的位置）。冷启动（新会话，按设计不保留）、LRU 超限、WebContent 内存重载仍会丢掉实例（此时 query 仍可还原，视图重挂载）；agent 消息 DOM 在 deactivate 时仍卸载以释放 WebKit 内存，但按「贴底 / 阅读中」记录并在激活重挂载后恢复滚动位置
- **唤起全选时序**：`window-focused`/`window-invoked`（源自 `onFocusChanged`，即窗口 key 聚焦）先于 WebKit 页面焦点状态翻转到达，三重约束——页面获焦前 select 以非聚焦灰绘制（灰→蓝跳变）、获焦后对聚焦元素 select 触发系统选中动画、原生 focus 事件在无激活唤起下迟发/被 show 过程瞬时页面 blur 打断。两级加速 + 落位：`useAppLifecycle` 获焦分支派发 window-focused 后即调 `getCurrentWebview().setFocus()`（wry: `makeFirstResponder(webview)`，不 activate_app）主动接完 responder 链，页面焦点状态当帧翻转；`selectAllWhenPageFocused` 再以「原生 focus 事件 + rAF 轮询 hasFocus 状态」双通道探测、翻转即落位，落位一律经 `selectAllWithoutAnimation`（`blur` → 全选 → `focus` 同任务三步，选区变更落在元素未聚焦态不触发动画，下一帧直接聚焦蓝完整呈现）。清理只由 `window-hiding`（折叠残留选中 + 取消待定）/ 卸载 / 下次调用触发，瞬时页面 blur 不取消

**hide 策略**：

- 不 orderOut（仅 alpha=0 + ignoresMouse + 去阴影）——orderOut 后副屏二次 show 坐标对也不绘
- 主窗 Space 只 Add；collectionBehavior = `CanJoinAllSpaces|FullScreenAuxiliary`（勿并 MoveToActiveSpace）
- `hide_window` 命令入口幂等守卫 `is_window_visible()`——blur → hideWindow → resignKeyWindow → 派生 blur 反馈环在首轮 hide 后断开（原 auto 防抖 500ms 无法断环，窗口可见时间通常远超 500ms）
- `hide_main` 走 `restore_captured()` 交还 first responder（`PREV_FRONT_PID` 唯一源在 `platform/focus.rs`）
- **隐藏时释放 compositing layer**：`ContentView` 监听 `window-hiding` 事件 toggle `content-visibility:hidden` on contentRef——forced layout 释放全子树（结果列表 + 扩展视图）tile backing（IOSurface，PURGE=N 不可回收），DOM 保留（show 时 compositor 同步恢复 pending 变更不闪烁、状态冻结无缝继续）。滚动保留双保险：`contain-intrinsic-size:auto` 常驻声明而非仅 hidden 帧声明（last remembered size 只在「已声明 auto 值且正常渲染」的帧记录，仅 hidden 同帧声明则从未记录，forced layout 会使 scroll 容器 clamp scrollTop——唤起后滚动归顶根因）；`clearCache` 另在 flush 前后保存/回填 scrollTop 兜底引擎实现差异
- **隐藏后 CSS 动画冻结**：WKWebView 隐藏（alpha=0）期间渲染时钟冻结，CSS 动画停在隐藏帧、恢复可见后不推进（WebKit 已知行为，loading 图标静止）。`useAppLifecycle` focus 分支（窗口获焦，覆盖全部 show 路径）调 `utils/dom.ts::resumeInfiniteAnimations` 重启全部无限循环动画：inline `animation-name` 置 none → forced reflow → 还原，旧动画注销重建、时间轴归零重走；有限动画（进出场过渡）冻结在近终态、重启反而跳变，不处理
- **不卸载 KeepAlive、不清空 results**：窗口隐藏唤起是无缝继续——卸载/清空会清空扩展视图状态与列表 DOM。主快捷键由前端先重置回主界面再 show（见 show 策略），扩展快捷键直达目标视图。KeepAlive 状态保留语义见「扩展视图加载」节。`focusHandler` 后台刷新补增量：空 query 走 `loadDefaultResults`、非空 query 走 `rerunSearch` 静默重跑（不传 onUpdate，最终结果一次性应用，无增量 partial 中间态——partial 会把完整列表先换成较短中间态，致列表闪烁 + scrollTop 被收缩 clamp + 选中越界归零）。应用新结果经 `stableMerge` 稳定合并：内容取新结果、顺序以隐藏前列表为基（query 不变时排序已定，`increment_use_count` 的加权变化只在下次新搜索生效，唤起时零重排零跳位）；新条目插同组尾部、消失条目 final 时移除（partial 缺席视为未到达不收缩列表）；选中按条目身份（extId+id）跟随兜底移除错位。`loadDefaultResults` 后台刷新分支（获焦/图标就绪/缓存变更，非显式重置）同策略，显式重置路径（主快捷键 fresh / 清空输入 / 非主界面入口返回）仍规范序 + 归首项，且**同步落固定行**（最近屏 + 提示行）——默认列表异步到达前（IPC + 缓存扫描约 10-50ms）残留的上一会话结果（如剪贴板记录）仍占据列表且可被回车执行，退出 OCR 视图（ESC/goHome）后紧接的回车会把残留剪贴板记录直接粘贴出去（无 toast 即关窗），同步替换杜绝该窗口
- **WebContent 内存阈值重载**：窗口隐藏（`hide_window` 命令，及不经该命令的 Rust 端直调路径 `hide_and_paste`（粘贴与文本回退复制共用）/`pasteboard_paste_text`/`window_switcher::show_impl`（切换器唤出前隐藏主窗）同样对齐触发）后 detached OS thread（不占 tokio worker）异步查 `runtime/window.rs::webcontent_footprint`（`proc_pid_rusage` 读 WebContent XPC 的 physical footprint；**精确归属**——主线程经 `_webProcessIdentifier` SPI（respondsToSelector 门控）收集全部 webview 的 WebContent pid 逐 pid取 max，WebContent 进程级外部归属被 SIP 全封（rpid/audit_token/launchctl procinfo/KERN_PROCARGS2/文件映射均不可得），启动时间启发式会把其它 app 的 WebContent 吃进来（Safari 多标签等重量级存在误触发 hide 后重载）；SPI 不可用时保守回退 `webcontent_footprint_scan` 启动时间下限口径——误差方向单一，只误触发不漏检，且不设上限覆盖 navigate 重载/crash 恢复后创建的新进程（曾因上限窗口漏检 2.2G 进程）），超 350M 时 Rust 直接 `navigate("about:blank")` → 100ms → `navigate(原 URL)`——`reload()` 不释放 tile backing（IOSurface），必须先 blank 销毁旧 layer tree 再重建（等同 Safari 内存压力 tab 重建）。纯 Rust 闭环，无 command 注册、无前端事件。超阈值先等 3s 复测（agent 流式的易失性合成面峰值会自行回收）且窗口仍隐藏才重载（hide → show → 重载竞态守卫；高频使用期 hide→show 间隔常 <3.5s，重载被可见性守卫拦住属设计权衡——不打断用户，水位在低频期回收）；重载守卫（`window::register_reload_guard`，扩展 setup 注册，agent 消费——run 进行中否决重载直到 run 结束，隐藏不打断流式输出）+ hide 代次计数（多次 hide 的等待线程只有最新者执行重载）。navigate 重载后 `main.ts` 重新执行，自测的二次触发由 `test.rs` 的 AtomicBool 一次性守卫防御；重载清零全部 JS 模块单例，需跨重载存活的扩展状态须自行落盘（agent 会话：messages/sessionId 落扩展 config，boot 回填后恢复并 abort 孤儿 run，见 [agent.md](docs/extensions/agent.md)）；激活扩展由 app store 经 sessionStorage 恢复（同浏览会话跨导航存活，冷启动新会话不恢复），重载后回到隐藏前视图

**焦点管理**——`is_app_active()` 四道判定：

1. NSApp keyWindow 非空 → 焦点在我们
2. frontmost bundle 路径 `/System/` 开头（授权弹窗、keychain 对话框等）→ 交互流未中断
3. frontmost 为 Voidnix 自身（WKWebView 聚焦可编辑元素触发的自我激活瞬态）→ 交互流在自己身上，不触发 blur hide
4. `OSASCRIPT_RUNNING` 标志（osascript 授权后续 shell 命令执行期间 frontmost 已还给原 app 但仍抑制 blur hide）

焦点恢复细节：

- `restore_captured()` 还原前查 frontmost：第三方已接管（系统弹窗/用户切到其他 app）则不抢回
- 系统弹窗关闭后由 `platform/frontmost_watcher`（NSWorkspace 激活通知观察器，随 show/hide 生命周期 add/remove，回调转主线程执行）处理：
  - frontmost == 原前台 PID → `makeKeyWindow` 恢复
  - frontmost == Voidnix 自身 → 激活事务可能短暂夺走 panel key，`makeKeyWindow` 恢复（置于 is_app_active 守卫之前，自我激活时守卫恒真）
  - frontmost != 原前台 PID → 用户主动切换 → emit `frontmost-changed` → 前端 dismiss
- **WKWebView 可编辑元素聚焦会激活应用**：应用未激活时对 textarea 等执行 focus() 触发 `activateIgnoringOtherApps` 抢走前台（违背 show 不抢 active）；激活事务的 key 重评估偶发夺走 panel key → 派生 blur 藏窗（agent 快捷键直开后约 0.5~1.5s 自行隐藏的根因，曾误报为「点击输入框隐藏」）。三重防线：`is_app_active` 判定 3 拦截自伤 blur 的藏窗；watcher 自身激活分支恢复 key；disableSearchInput 扩展（agent/notes/translate）不在窗口隐藏时聚焦（mount 时 `document.hasFocus()` 为假跳过，`window-focused` 事件补聚焦；窗口内再进入（最近使用 / 工具列表 / 扩展切换）无获焦事件，KeepAlive 缓存命中时也无 mount——`onActivated` 与 `onMounted` 一并补聚焦；补聚焦不设 hasFocus 守卫——事件先于 WebKit 页面焦点状态翻转到达，查则快捷键唤起路径永久错过，事件语义即窗口已 key 聚焦安全）。配套 `capture_frontmost()` 遇 frontmost=自身时保留上次记录（不写 0），防 prev 失效误判

**窗口高度**——扩展声明 `windowHeight`（`number` 固定 / `'auto'` 自适应 / 未声明默认 520），子视图可经 `subviews[id].height` 覆盖：

- `useExtensionHeight`（MainView 全局唯一调用）读 `activeExtension` + `activeSubview` 解析模式
- 一次 invoke 触发 Rust `set_main_frame` → `animate_frame` 用 `NSAnimationContext` + `animator setFrame:display:animate:` 系统级动画（CoreAnimation 接管，非 JS rAF 逐帧）
- **adjust 可见性守卫**：`windowVisible`（focus/blur 驱动，初始 false）为 false 时 adjust 跳过 `set_main_frame`——不可见时提前改高度会让 WKWebView viewport 与 NSWindow frame 不匹配（present 后 footer 仍按旧 viewport 底部定位、悬在窗口中间）。守卫后 present 用上次稳定高度，show 后 focus 触发 adjust 渐进 animate 到目标高度（animator `display:YES` 逐帧驱动 NSView resize，WKWebView viewport 每帧跟随同步，footer 始终贴底）。focus 事件序列不可靠（瞬时页面 blur 打掉置位、二次补发迟至数秒甚至丢失），假阴性拦截时经 `is_main_window_visible`（Rust `WINDOW_VISIBLE` 权威状态）复核自愈——fixed/default 模式无 RO，切换后若无自愈则再无机制触发 adjust，高度/位置将停留在旧扩展的设定值（「切到默认高度界面回不去」的根因）。adjust 读 `outerSize` 实际高度，fixed/default 已等于目标则跳过 invoke（回填 `lastApplied`），消除多余 reflow
- **动画启动前双帧等待（paint 对齐）**：所有 adjust 统一经 `scheduleAdjust` 双 rAF 合帧后再执行——若在扩展切换首挂载的重布局完成前启动 animator 动画，NSWindow 逐帧变大而 WebContent 忙于首帧布局、viewport 跟不上动画帧（表现为内容高度明显滞后于窗口高度）；双 rAF 确保一帧完整 layout+paint 后才启动动画（重布局期间 rAF 自然推迟，窗口停留旧高度即 viewport 匹配的稳定态，与 show 路径「先呈现再渐进 animate」同语义）。窗口隐藏时渲染时钟冻结、rAF 停发，adjust 挂起到下次可见才执行（隐藏态本就跳过 set_main_frame，语义一致）
- **位置单一真相源在前端（顶边锚定模型，全 Cocoa 语义）**：`useExtensionHeight` 维护逻辑顶边 `targetTop`，fixed/default 保顶边（高度变化视觉连续）、auto 增高底边将出屏（含 40px 间距）则上移顶边、离开 auto 还原进入前顶边、用户拖动后以实际位置重锚（`onMoved` 丢弃逻辑坐标缓存，`set_main_frame` 后 400ms 内的位移为自身动画中间态、忽略——否则小幅拖动落在容差内被缓存拽回原位）；`animate_frame` 直接采用传入 x/y 并 clamp 进 `PLACEMENT_VIS`（底部 40px 间距优先于顶边），不自行按保顶边覆写。位置真值走 `get_main_frame` 命令（NSWindow frame + placement/visibleFrame，一次 IPC）——**禁止用 Tauri outerPosition/currentMonitor 推导主窗位置**：tao 将其转为 top-left 语义（y 向下、参照主屏物理高），与 NSWindow setFrame（Cocoa、y 向上底边）坐标系相反
- **动画后延迟重刷 event capture**：animator 扩高（顶边固定向下生长）后窗口服务器 hit-test 表可能停留在动画前矩形——新增的底部区域点击穿透到下层应用，激活对方触发 blur 藏窗（agent 快捷键直开后点击输入框隐藏窗口的根因）。`set_main_frame` 自 invoke 起 400ms（动画 0.26s + 余量）后经 `refresh_event_capture_if_visible` 重设 ignoresMouseEvents + event shape 对齐最终 frame
- `auto` 模式：ResizeObserver 监听 `contentRef`，窗口高 = `CHROME_HEIGHT`（搜索栏 + 间距）+ 内容高，clamp `[DEFAULT_HEIGHT, Rust 同源天花板]`
- **高度天花板权威源在 Rust**：`animate_frame` clamp 为 placement/光标屏 **visibleFrame × 0.9**（扣菜单栏/Dock，非整屏高），`get_window_max_height` 命令同源输出，前端 auto 的 maxH 直接读该命令（缓存进 monitor bounds，同源防 target 被 clamp 截短后逻辑值与实际脱钩）；内容封顶型扩展视图（如 screenshot OCR 输入框）据此推导内容上限，双端同源防「内容撑过 clamp 产生窗口级滚动」
- 屏几何（visibleFrame + auto 天花板）与窗口 frame 均走 `get_main_frame` 命令（Cocoa 语义单一源，替代 currentMonitor/outerPosition 的 top-left 坐标）

### 全局快捷键

`runtime/shortcut.rs`，快捷键 id 驱动（前端传 id + shortcut，Rust 自管注册表 + 录制模态 + 扩展钩子）。

- 默认 Option 基：`Option+Space` 呼出，`Option+C/S/T/A/F/N` + `Option+Tab` = 剪贴板 / 截屏 / 翻译 / Agent / 访达工具 / 记事本 / 窗口切换
- 键位唯一：每个 id 只注册一条键位；与其它 id 已注册键位重复时显式报错（避免注册表半更新）
- 可选 `isEnabled` 谓词：为 false 时框架启动注册与覆盖变更重注册均跳过（关闭的功能不吞全局按键）；开关翻转时的注册 / 注销由扩展自行负责，注册失败统一经 `runtime/shortcut.ts::registerGlobalShortcut` 落 `appStore.shortcutErrors`
- dev 构建（debug）注册时经 `cfg!(debug_assertions)` 自动叠加 `Shift`，与 prod（release）区分且可并存；叠加须经 `Shortcut::new` 重算 id（id 是 mods/key 派生值，只改 mods 会带旧 id 进注册表）
- dev/prod 数据目录按 bundle id 隔离，配置默认值一致
- **注册失败引导**：`useAppLifecycle` 等 `config/settings` 回填后一次性注册全部快捷键，失败项记入 `appStore.shortcutErrors`；启动即有失败时弹改键引导（markdown 列出失败键位，确认直达设置；设置页主快捷键行标红提示）。任何失败（含仅扩展快捷键冲突）都自动 show 窗口承载引导——扩展快捷键冲突同样静默失效，且隐藏窗口中的弹窗会被「切扩展按取消收束」路径吞掉；自测模式跳过（窗口由测试脚本驱动）

### 整窗视图（fullscreen 槽）

框架级「整窗接管」机制：`appStore.fullscreenView`（Component | null，`setFullscreenView` 写入，markRaw 防代理）。非 null 时 MainView 的 fullscreen-layer（absolute inset-0 z-20，v-if 直接挂卸、无进出场过渡）接管整个窗口；正常层（搜索栏 chrome + ContentView）整体 `v-show` 让位（`absolute inset-0 flex flex-col` 包裹复刻 mica-shell 布局，保留扩展 KeepAlive 缓存 / results，退出零重建；滚动位走 scrollKey watch 既有语义——主界面路径不变即保留，扩展往返按其规则归顶）。

**框架承担**：渲染层 + 顶部拖动带（视图无需处理窗口拖动）+ 键盘让位（`useResultNavigation` / MainView Tab 环 / BaseList `canNavigate` 遇 `fullscreenView` 整体 return，视图自治按键；槽清空即组件卸载，无残留监听）；视图以 `done` 事件请求完结。完结恢复目标 `appStore.fullscreenReturnExtId`（槽级框架状态）：供给方写入（如设置页重看引导），done 时框架消费并回该扩展（无则回主界面），槽被让位等路径清空时目标一并失效。

**模态弹窗键盘让位**（与 fullscreen 让位同族，判据 `utils/dom.ts::isModalDialogOpen`——DOM 探测 `[role="dialog"][aria-modal="true"]`，所有 BaseDialog 通用；ResultActionPanel 等 role=dialog 但无 aria-modal 的非模态浮层不算）：弹窗打开期间 `useResultNavigation`（回车不执行列表项）、`useSearchInput.focusHandler`（唤起不抢搜索框焦点、不启动全选轮询，数据刷新照旧）、`maybeFillFromClipboard`（不填充不抢焦）、`useActionPanel.onDocKey`（开着的动作面板不再 capture 拦截 Enter/Esc/方向键——stopPropagation 会让回车落到面板项而弹窗收不到键；面板保留不关，弹窗期间鼠标交互经外点关闭收束，`close` 亦不回焦搜索框防弹窗 @keydown 焦点出走死键）、clipboard 预览覆盖层 Esc（capture 相同理，弹窗开着时 Esc 归弹窗、预览保留）、WelcomeView 引导键盘（方向键冒泡会驱动图纸动画错乱；Enter/Esc 已由 BaseDialog stopPropagation 挡住）、MainView Tab 环整体让位——焦点与回车归弹窗。防「菜单栏检查更新唤起同时弹 UpdateDialog，唤起全选链路抢走焦点、回车落到搜索框执行列表项」与「剪贴板/提供商面板开着时弹检查更新弹窗，回车落到面板项」。弹窗自身键盘监听挂 **document 级**（BaseDialog onMounted add / onUnmounted remove，form 回车提交在焦点脱出弹窗子树时仍生效）：弹窗聚焦输入框触发 WKWebView 自我激活后，激活事务的 key 重评估偶发把焦点脱出弹窗子树（input 失焦到 body），事件不再冒泡经过弹窗容器，容器级 @keydown 会让 Enter/Esc 永久失灵（finder-ext 新建文件弹窗回车失焦后无法再触发的根因）。多弹窗叠加（扩展弹窗上弹检查更新等）时仅**最晚挂载**的弹窗消费键盘（`isTopmostDialog` 按 `[role="dialog"][aria-modal="true"]` 的 DOM 树序判定，Teleport 依次 append body）——document 级监听间 stopPropagation 无法互相阻断（同节点监听均会收到），不判定归属会让同一 Enter 双确认、底层表单被意外提交。

**供给方策略**：激活/退出条件由供给方经 watch 驱动（状态单向流动——条件变 → 槽值变）。首个消费者是首启引导（见下节）；后续更新引导 / 教程等整窗场景复用同槽。

### 首启引导

新用户第一分钟闭环（`settings.onboarded` 标记，确认前每次启动生效），整窗视图槽的首个供给方：

- **自动唤出**：未完成 onboarding 时启动自动 show 主窗口（新用户不知晓呼出快捷键）；自测门控读 `appStore.selfTestMode`——`is_self_test_mode` 是一次性命令，首次 invoke 已被 main.ts 消费，不可二次 invoke（配置回填等多轮 IPC 后必已置位）
- **激活策略**（MainView 策略 watch，机制与策略唯一粘合点）：`settingsReady && isTauri && !selfTestMode && !onboarded && !activeExtId` → 激活 `WelcomeView`——扩展激活自动让位，退出回主界面再现；纯浏览器预览不展示。`settingsReady` 是 `whenConfigReady('config/settings')` 落定标志：backfill 前 onboarded 仍是默认 false，策略据此静默（防老用户每次启动瞬时挂载引导再撤除）；selfTestMode 置位是独立异步链、不保证先于回填落定，自测 + 全新数据目录下可能瞬时激活后自愈（窗口隐藏由脚本驱动，零后果）。自测模式下整窗接管会让搜索输入不可聚焦、CGEvent 打字进不去，故一并跳过
- **完结**：按键导航（Enter / → 展开、展开态 Enter 完结、Esc 随时完结、← 收起，状态机见 [docs/welcome.md](docs/welcome.md)）经视图内 `requestDone`（双重守卫：一次性——重复按键不二次 emit；槽已让位不落盘不 emit——done 会被框架入口守卫忽略，先行落盘会让引导未经确认即永久跳过）自持落盘 `onboarded` 后 emit done → MainView `onFullscreenDone` 通用收尾（有 `fullscreenReturnExtId` 恢复目标则回该扩展，否则重载默认列表 + 搜索栏重现回焦输入框；入口守卫 `activeExtId`——槽被扩展让位后到达的 done 已过期，忽略防覆盖 results / 抢扩展焦点）→ onboarded 变化经策略 watch 自动清槽（完结语义归供给方，框架层零业务泄漏）
- **剪贴板自动填充**：fullscreen 期直接跳过（搜索栏仅 v-show 隐藏、元素仍在 DOM，readonly 守卫拦不住程序化填充，须查 `appStore.fullscreenView`）；`ResultActionPanel` canOpen 同查 fullscreenView（防 Cmd+Enter 在整窗视图上开面板）
- 设置页「初始引导」可重看（权限入口收敛于此——设置页不再有独立权限行，权限面板由引导承载）：置回 `onboarded=false` + 回主界面 + 写入 `fullscreenReturnExtId='settings'`，复用同一显示条件；引导 Esc/Enter 完结后回设置页（首启路径无恢复目标，回主界面）

视图实现（键盘图纸等距几何、投影展开动画、权限面板布局）详见 [docs/welcome.md](docs/welcome.md)。改键盘几何/默认键位须同步移植 `site/scripts/gen-og-keyboard.mjs`（OG 分享图生成，见官网节）。

### 菜单栏

`runtime/menubar.rs`，框架唯一托盘图标（`public/bar_icon.png` + `icon_templated` 深浅色自适应；图标不走 builder 通道——其固定 scale=1 转换会落到 tray-icon 0.27 的 22pt 封顶，经 inner tray 以预制 @2x 资产（36px/scale 2）注入保持历史 18pt 高度），左键弹聚合菜单；另供 `is_icon_visible` 可见性查询（常驻采样方据此挂起）。

**扩展贡献**：含 native/ 的扩展在 Rust `setup` 内 `menubar::register(MenuBarContribution{ title, order, build, on_event })`：

- `title`：分组标题（disabled 项渲染）
- `order`：段落排序键，默认与前端扩展 `meta.order` 同值（升序渲染；并行 setup 的 register 顺序不定，排序保证跨启动稳定）；例外 system-status 取 30 置顶（状态速览先于 proxy/awake 交互项）
- `build`：返回 `Vec<MenuEntry>` 快照（`Item`/`CheckItem`/`Submenu`/`Separator`）
- `on_event`：收点击 id 自行过滤
- 状态变更后调 `menubar::refresh(&app)` 触发重建

**渲染规则**：菜单首组恒为框架基础项「打开 Voidnix」（`show_main`）+「检查更新」（emit `check-update`，`useAppLifecycle` 接收：唤起窗口 + `updateStore.startCheck()`；update store 检测到新版本后经 `set_update_version` 命令同步，项文案切换为「更新到版本 x.x.x」，reset 还原），扩展段居中按需追加（每段前插 disabled 标题项，段间分隔线），尾部框架基础项「退出」（复用 `quit_app`）垫底。**菜单浏览期间跳过重建**（`platform/window.rs::is_menu_open` 探测本进程 NSMenu 窗口在屏）：`set_menu` 替换 NSMenu 会立即关闭打开中的下拉菜单（system-status 5s 采样周期 refresh 的必撞场景）；悬挂的重建由 500ms 延迟重试补齐（`RETRY_SCHEDULED` 单飞守卫防堆积，不依赖任何扩展的采样轮次）。

### 检查更新

`stores/update.ts` 统一：三入口（菜单栏 / 设置页 / 搜索栏角标）均走 `updateStore.startCheck()`——**立即弹 UpdateDialog、弹窗内检查**（不等网络返回），弹窗承载全状态机（检查中不定进度跑条 / 已是最新 / 失败重试 / 发现新版本下载安装进度）；已有结果或下载进行中仅重新弹窗呈现，不重复发起检查。静默检查（启动 3s + 获焦节流 `maybeCheckUpdate`）只置 `info` 出搜索栏角标，不弹窗。`check()` 发现新版本 / `reset()` 时同步菜单栏检查更新项文案（`set_update_version`：新版本号 → 「更新到版本 x.x.x」，null → 「检查更新」）。

**可见性**：图标常驻显示，设置开关 `menubarIconVisible`（settings.json，默认 true）控制——`useAppLifecycle` 配置回填后 watch 调 `set_menubar_visible` 同步（Rust `AtomicBool` 生效值，初始 false：设置值到位前任何 refresh 不建托盘，防配置关闭时启动闪现）；关闭后即使有扩展贡献也隐藏。

**实现范式**：镜像 `shortcut.rs`（`LazyLock<Mutex<Vec>>` + free function，`Arc<dyn Fn>` 锁外调用防 `on_event→refresh` 重入死锁）。Rust 侧能力（非 TS `Extension` 槽——菜单构建依赖 Rust State，纯 TS 扩展无此需求）。

**消费者**（4 个）：

- **awake**：按扩展分组，段标题「保持系统唤醒」；未开启时只显示「开启唤醒」CheckItem，开启后才追加开盖时屏幕二级菜单（跟随系统 / 零亮度）+ 合盖时屏幕二级菜单（睡眠 / 零亮度）（父项标签带当前档位，如「合盖时屏幕：睡眠」；设置项 `menubarToggleVisible` 控制是否常驻显示，勾选态分别反映 enabled / privacy / 当前策略；开启路径仅 daemon 首次安装经授权弹窗，之后零弹窗）
- **proxy**：设置项 `menubarVisible` 控制贡献段常显（替代「已连接才显示」）；段内「打开扩展」（核心有新版时追加「更新内核（vX）」）+ 连接状态 CheckItem（已连接 / 开启代理，勾选态反映连接、可点切换）+「订阅：<当前订阅名>」子菜单（有节点的订阅 ≥2 时）+「节点：<当前节点名>」子菜单（已连接且节点列表非空时，当前节点由标签承载）；未过首启流程时连接回退打开扩展（详见 [proxy.md](docs/extensions/proxy.md)）
- **screenshot**：录制中动态贡献段（order 110），标题「录屏」；仅 `Recording` / `Stopping` 阶段 build 返回一项——`停止录屏  mm:ss`（收尾态「正在保存录屏…」禁用），点击即 `record::stop`；录制期间 1s ticker 调 `refresh` 刷新计时（图标隐藏时跳过），开始/结束由 start 命令与 finish 回调各自重建
- **system-status**：下拉菜单「系统状态」段（order 30 置顶），单个可点击状态行「CPU x% · 内存 x% · x°C」（百分比两项带标识、温度靠单位自表意；温度缺失省段；点击 emit `open-extension` 打开扩展界面，与 proxy「打开扩展」同路径）；显隐由扩展设置页 `menubarVisible` 控制（config subview，搜索栏 Actions 齿轮进入，proxy/agent 同款；config watch 经 `set_system_status_menubar_visible` 同步 AtomicBool，初始 false 防启动闪现，关闭时采样一并挂起）；setup 内常驻采样任务（镜像 awake 电池巡检范式）：CPU/内存每 5s、温度每 30s（结果缓存，阻塞采集走 spawn_blocking），每轮写 `menu_line` 缓存并 `refresh` 重建菜单（build 读缓存零阻塞），图标隐藏时跳过采样

### Agent 引擎

`extensions/agent/native/engine/`：tool calling loop，服务 agent 扩展。prompt/max_turns/资源上限由扩展 config 注入（非框架硬编码）；模块分工、事件协议、对话 UI、跨 WebContent 重载的会话恢复详见 [agent.md](docs/extensions/agent.md)。

**命令执行安全边界**：默认逐条人工审批（防 prompt 注入引导执行恶意命令），无白/黑名单——审批门在 `loop_runner` 执行点前发 `ApprovalRequest` 并 await per-call oneshot，前端弹全局审批弹窗（Enter 放行 / Esc·取消拒绝，切扩展按拒绝收束），`agent_approve` 命令回填；abort / 会话移除即拒绝，拒绝结果回灌 LLM 告知不要原样重试。`policy.rs` 是资源上限 floor/cap 权威源，`agent_run` 入口强制 clamp（不信任前端传值）；`requireApproval` Rust 默认 true（漏传即审批开）；`run_command` 保留 `rm -rf /` 断路器兜底；免审批时 system prompt 仍约束写类命令先征得用户文本同意（prompt 层软防线，非机制强制）。TS 端 `BOUNDS` 仅 CI 镜像（无 Settings UI）；审批开关在扩展 Settings（`requireApproval`，默认开）。

### LLM 基础设施

`runtime/llm/`，agent + translate 扩展共享：

- `types.rs`：LlmMessage
- `client.rs`：StreamConfig / `stream_openai_request` + SSRF 防护 `validate_ai_request` + 消息截断 + 请求管道常量 + SSE 字节缓冲（网络分片边界可能切在多字节 UTF-8 序列中间，chunk 级 lossy 解码会把切开的字符替换成 U+FFFD 损坏字符——按 `\n\n` 事件边界分割后才解码，UTF-8 自同步保证事件不会在字符中间被切断）+ SSE 断流检测（服务端错误负载提取——GLM 内容审查 1301 等以裸 JSON 行下发，无 data: 前缀无终止空行，须从事件体 / EOF 残留 buffer 提取真实原因上抛；流 EOF 且无 `[DONE]` 无 `finish_reason` 才判 premature，不把截断输出当正常完成）
- `parser.rs`：tool_calls 解析

### AI 凭证中枢

`src/runtime/ai-providers.ts` → `config/ai-providers.json`：只存三种线协议端点（OpenAI Chat `chatEndpoint` / 可选 Responses / 可选 Anthropic Messages）+ 多 Key + 模型，**无「使用中」**——选用由消费者自管（agent `providerModelKey` / translate `selections` 各自持久化），有效性校验 + 读时 effective（不写回）+ 冷 prune；外部工具统一经 ai-gateway 接入，不投影环境变量（历史 ai.env 导出与 shell 钩子已移除，setup 幂等自清存量遗留，见 [ai-providers.md](docs/extensions/ai-providers.md)）。详见 [ai-providers.md](docs/extensions/ai-providers.md)。

### AI 网关

`extensions/ai-gateway/`：统一本地 AI 网关（单跳聚合，不做网关级联）——进程内 Anthropic Messages / OpenAI Responses / OpenAI Chat Completions 三协议直通反向代理（axum，release 8788 / dev 8789），按请求 `model` 路由到提供商端点 + 多 Key 轮换（401-408/429/5xx，失败 Key 冷却 60s 对齐 Retry-After，配额耗尽型文案冷却 30min，最后一 Key 瞬时失败原地重打 2 轮）+ 会话亲和（同会话粘同 Key 保上游 prompt cache，提交时机在流完整结束——流中途断开不粘坏 Key）。请求体归一吸收 CC 怪癖：剥 `[Nm]` 长上下文后缀、thinking disabled 注入、GLM effort 翻译、auto mode 分类器特判（形态判据为主：无工具 + 显式 disabled + 预算 ≤ 128，跨 CC 版本稳定；标签判据为辅，修复参考 magpie 的 thinkingOffUnlessAsked/fitAutoModeClassifier），归一在路由命中后才执行。响应侧流守护（`GuardStream`）：Anthropic 面哨兵判异常流（零内容/缺 stop/缺 message_stop）时向客户端注入协议原生 error 事件收尾（CC 感知失败可重试，不再把静默截断当正常完成）；上下文超长错误语义翻译（厂商文案命中即改写为协议标准错误，CC 识别触发自动 compact；已是标准语义的官方原生文案透传不重译）。任何工具把 base_url 指向网关即可接入；Claude Code 为首个接线消费者（`ccTakeover` 开关默认关，UI 层与网关开关联动——开接管自动启用网关、关网关连带还原接管；实际接管需网关绑定成功/任一失守即还原 settings.json 自有键，自有键含 `CLAUDE_CODE_AUTO_MODE_SERVER=0`——CC v2.1.278+ 走网关默认请求 auto mode 服务端分类器检查，应答 `safeguard_results` 只有 Anthropic 端点能返回，上游为第三方时永不 eligible、fallback 即弹计费变更提示（Enter 仅抑制 24h），设 0 关闭请求由本地分类器请求走网关归一兜底；dev/release 实例互斥——base_url 指向另一构建的活跃网关端口即拒绝 apply，防抢占互踩）。转发事件流（内存，cap 512，2xx 响应头即记、`[Nm]` 后缀归一、换表保留、重启清零不落盘）驱动扩展视图「活跃链路」拓扑：90s 窗口内活跃的「模型 · 提供商」与消费者（按协议面归并）生长为节点、事件驱动粒子沿提供商 → 网关 → 消费者流动。详见 [ai-gateway.md](docs/extensions/ai-gateway.md)。

### 国际化（i18n）

`runtime/i18n.ts`：零依赖自研轻量 i18n，基于 Vue 3 原生响应式（与 `theme.ts` 同范式）。两语言 zh-CN / en，无复数/日期格式化需求。

**核心机制**：模块级 `locale: Ref<Locale>` + `t(key, params?)` 函数。`t()` 内部读 `locale.value`，在模板/computed 中调用时自动建立响应式依赖——切换语言时所有 `t()` 调用点自动重渲染。

**API**：

- `t(key, params?)` — 翻译，回退 zh-CN → key 本身；`{param}` 占位符插值
- `resolveLocalized(text)` — 解析 `LocalizedText`（`string` 通用 / `Partial<Record<Locale, string>>` 按语言区分），回退 zh-CN → 首个可用值
- `registerMessages(msgs)` — 注册文案（合并），与 `defineExtension()` 同范式——import side-effect 注册
- `initI18n()` — main.ts 调用（与 `initTheme()` 同范式），从 settings 读取语言 + watch 驱动；子窗口读 localStorage + 监听 storage 事件

**文案组织**：

- **框架文案**：`src/locales/zh-CN.ts` + `en.ts`（搜索/设置/对话框/通用 toast/空态/更新弹窗等 ~120 条），`index.ts` 启动注册
- **扩展文案**：有文案的扩展目录 `locales.ts`，`index.ts` 顶部 `import './locales'` 注册（import side-effect，与扩展注册同范式）
- **扩展元数据**：`meta.name` / `meta.description` / `placeholder` 类型为 `LocalizedText`（纯 string 向后兼容）

**语言切换**：`settings.ts` 的 `language: Locale` 字段（默认 zh-CN），设置页 select 切换。切换即生效——所有 `t()` 调用点响应式重渲染。

**新增文案 key 约定**：框架级加到 `src/locales/`，扩展级加到自身 `locales.ts`。命名空间约定：`clipboard.empty`、`agent.placeholder` 等。复用 `common.*` 框架通用 key（cancel/confirm/copied/save/loading/noResults 等）。

### toast 提示

原生 NSPanel 独立浮窗（`platform/toast.rs` 原语 + `runtime/toast.rs::show_toast` 命令），独立于主窗 WebView——主窗隐藏不影响展示，反馈类动作得以**立即关窗**。前端 `composables/useToast.ts` 为 invoke 薄壳（仅导出 `showToast`，无页面内状态）。

- 按 `kind` 切 SF Symbol 图标/色：`success` checkmark.circle.fill + controlAccentColor / `error` exclamationmark.triangle.fill + systemRed（错误反馈必须传 `kind: 'error'`）
- 堆叠上限 3 条（超限淘汰最旧）、默认 2000ms 自动离场；**每行独立 NSPanel**，最新在顶水平居中向下生长（macOS 通知堆叠语义，旧行下移补位）；无 hover 交互（点击穿透）
- 锚定：所在屏（主窗 placement 屏优先、否则光标屏）visibleFrame **顶部中心**，行区顶下探 12px（HUD 位）。位置与主窗显隐/坐标无关——`toastAndHide` 的 show_toast 与 hide_window 两 invoke 到达序不保证（fetch IPC 并发），恒定锚定无竞态面；`toastAndHide` 侧另 await 顺序化双保险
- **toast 层级高于应用自有覆盖层**：截图 overlay / 钉图在 `NSStatusWindowLevel`(25)、窗口管理 overlay 在 26，toast 取 `NSStatusWindowLevel + 2`(27)——浮层内的动作反馈（如取色复制 `C`）在浮层淡出期间即可见，无需先等覆盖层关闭；更上层系统 UI（菜单、屏幕保护级覆盖层）仍在其上
- 进出场与堆叠补位动画统一复用 `platform/window.rs::animate_panel` 原语（NSWindow 级 window animator，window-manager overlay 进出场同源共用）：进场 250ms easeOut 淡入 + 自屏幕顶缘下滑 12pt；离场 180ms easeIn 淡出 + 下滑 12pt；旧行 window animator 平移补位。**view 层动画（NSView animator / CATransaction 隐式 / CABasicAnimation / NSTimer 逐帧 set+display）在此场景实测均不被渲染管线提交**，勿回退
- 到期调度：NSTimer 主 runloop 原生定时（fire → fade_out_row → 300ms 后 finish 销毁）；淘汰行 show 时即调度销毁收尾
- **Rust 端路径的失败反馈**（菜单栏/快捷键操作，主窗隐藏态）：Rust emit 事件 + 扩展入口（`extensions/<id>/index.ts`）模块级常驻 `listen` → showToast（勿放 View/composable 的 KeepAlive 生命周期内——面板未打开过则监听不存在）。现有：screenshot 快捷键截屏失败（`screenshot-capture-failed`，文案即 Err 含权限指引）、screenshot 录屏收尾期间再按截屏快捷键（`screenshot-recording-stopping`，信息型 toast 走 i18n——Rust 侧 toast 文案一律不硬编码语言）、awake 菜单开关/熄屏策略失败（`awake-menu-failed`，Rust 侧过滤「取消」类文案——用户主动取消授权静默）、proxy 状态事件（`proxy-status`，toast 通道在扩展入口、视图内 coreError 红字在 useProxyPanel 双通道分工）
- appearance 每次 show 读缓存一次性设置（瞬态不做监听）；行 panel 用后即销毁（close + Retained 回收，原生 NSPanel 无 WKWebView teardown 限制）
- 扩展通过 `copyAndHide`（`stores/app.ts`：写剪贴板 + showStatus 反馈 + **立即隐藏**主窗）自动获得「已复制」反馈；粘贴到前台 App 的路径（ai-providers 分字段粘贴经框架 `pasteboard_paste_text`）与 clipboard 历史粘贴**同源分流**（判定上提至 `runtime/pasteboard.rs::paste_target_is_input_area`，两路共用）——**明确非输入区才回退复制**（跳过 Cmd+V 模拟，toast「已复制」；粘贴路径 toast「已粘贴」）：已知非文本角色，或未知容器为空容器 / 子元素全为图标列表类（桌面）、**子元素含控件不算证据**（自绘引擎 AX 聚焦常落在标题栏按钮组）；其余无法判定（仅容器层 / 无聚焦元素 / AX 无响应）维持粘贴——Zed 等自绘编辑器优先自动粘贴（见 [clipboard.md](docs/extensions/clipboard.md)）——invoke resolve 时主窗已被 Rust `hide_main` 隐藏，webview 存活、外部 toast 照常展示
- `showStatus(msg, opts?)` 委托 `showToast`（调用点零改动）
- 搜索栏 placeholder：扩展模式显示搜索说明（`在 X 中搜索` 或扩展自声明 `placeholder`），全局模式保留搜索说明

### 浮层组件

- **`BaseDropdownItems`**（`components/ui/`）：通用行渲染器，4 行类型 `item | header | divider | meta`（`selectableIndices` 仅算 item，键盘导航天然跳过其余；meta = label:value 详情行不可选）；消费者传 `PanelItem[]` + `activeIndex`，emit `select/hover`；选中高亮为 BaseList 同款脱流滑层 `.selection-indicator`（行保留 `ui-active` 文本色、背景经 `.menu-focus-row` 让位滑块；行须 relative 定位——static 行文字在绘制序上先于一切 z-auto 定位元素，滑层会罩住文字；挂载 / items 替换 / 尺寸变化瞬时落位，activeIndex 变换经 translateY 滑动）；行带 `.menu-item` 类，测试选择器一律用它而非 `div`
- **`ResultActionPanel`**（`components/layout/`）：全局模式对 application/file/folder 结果的合并面板（上方详情 meta 行 + 下方动作 item 行——在 Finder 中显示 / 复制路径）；`Cmd+Enter` 与结果项右键双触发，经 `useActionPanel` 统一的 `toggleOpen`（已开则关），打开即默认选中首项可连续 Enter 触发
- **`ActionMenuHint`**（`components/ui/`）：Cmd+Enter 右键菜单快捷键键帽（`⌘` + corner-down-left 图标，flex gap 间隔），渲染于 BaseList 选中滑层（`.selection-hint`，DOM 尾部盖行尾内容之上）内、随滑层 translateY 平滑移动到焦点行——运动由滑层 transform 承载，切换项零显隐；底部伸出透明模糊遮罩（backdrop blur + mask 渐变，上下撑满行高）盖糊行尾内容，`pointer-events: none` 穿透；显隐经 `visible` prop（actionHint 谓词按焦点行求值）只表达「焦点行有无动作」的数据语义，翻转时淡入淡出（无位移无缩放），opacity 落在 scrim/key 子元素各自自身（祖先 opacity 形成 group opacity 隔断 scrim 的 backdrop 采样，遮罩会先不显、到位后突现——同玻璃控件自身 opacity 纪律），退场完成后容器延迟交还 `visibility`——稳态未显示时整树跳过绘制（scrim 的 backdrop blur 不参与合成）。**BaseList 内建能力**：经 `actionHint` prop 统一供给（boolean = 全部行；谓词 = 按 item 条件），消费方零模板适配——全局结果传与 `ResultActionPanel` canOpen 同条件的谓词（ContentView 持有），剪贴板与 ai-providers 传 true（ai-providers 曾因键帽盖 30d 卡摘除后恢复——键帽为悬浮层、scrim 渐变模糊行尾，内容不预留车道）；多选列表徽标锚定焦点行（Cmd+Enter 面板按焦点行打开）
- **`useActionPanel`**（`composables/`）KeepAlive 感知：宿主 deactivate（退出扩展回主界面）即关面板（Teleport 到 body 的内容不随宿主移除，open 残留会与主界面面板同屏双开）并让位文档级监听（deactivate 不触发 unmount，监听注销在 onBeforeUnmount——不守卫则 Cmd+Enter/Enter/外点关闭在其它界面上响应，抢按键抢焦点）；关闭不回焦搜索框（进入的扩展可能自带输入框），模态弹窗打开期间经 `close` 亦不回焦（防弹窗 @keydown 焦点出走死键）；模态弹窗打开期间键盘整体让位（见「模态弹窗键盘让位」）。非 KeepAlive 树内消费者（ResultActionPanel 在 MainView）不触发这对钩子，恒激活
- **Markdown 渲染**：`utils/markdown.ts`（`renderMarkdown`：marked + 自定义 renderer + DOMPurify）+ 全局 `styles/markdown.css`（`.markdown-body` 容器类），agent / ai-providers 等扩展共用

### 扩展视图加载（切换性能 + 内存）

- 扩展 View（mainView/subviews/searchBarAccessory）**静态 import** 进主 bundle（用户高频、固定集合，首次进入零卡顿）
- **独立窗口多入口**：screenshot / window-switcher / pin / clip 窗口各自有独立 HTML 入口（`screenshot.html` / `window-switcher.html` / `pin.html` / `clip.html`）+ 轻量 TS 入口（`src/entries/`），只加载自身组件 + vendor + 主题 CSS，**不加载**扩展注册表 / pinyin / markdown / 搜索引擎。每个 WebContent 进程 JS 从 ~700K 降至 ~86-142K
- **窗口按需创建**：screenshot 窗口由扩展 setup 创建（spawn_blocking 后台执行、不阻塞 bootstrap，`WebviewWindowBuilder`，WKWebView 预加载页面，快捷键触发即时响应）；window-manager 单窗口 overlay（`window-switcher`）在任一子面板启用（布局面板 `config.layoutEnabled` / 切换面板 `config.switcherEnabled`）时预建——启动配置启用走 setup、运行时开关翻转到启用走 `set_window_manager_panels` 内 spawn_blocking `prepare_window`（幂等：窗口已存在即跳过；worker 线程 `build` + 主线程 `configure_window`；**禁止**在 `run_on_main_thread` 同步闭包内 build），同一 NSWindow/WebView 承载两个**显隐独立**的面板；两个开关都关闭只停监听 + 隐藏，**不销毁窗口**——WKWebView teardown 抛 C++ foreign exception（非 ObjC NSException，`objc2::exception::catch` 无法拦截）；pin 窗口每次钉图创建、关闭时销毁
- **子窗口主题**：独立入口窗口用 `runtime/child-theme.ts::initChildTheme`（无 Pinia 依赖，读 `get_cached_appearance` + 监听 `appearance-changed`），不初始化扩展系统
- **vendor 分包 + pinyin 延迟加载**：`manualChunks` 拆 vendor(vue) / markdown(marked+dompurify) / pinyin 独立 chunk；pinyin-pro（拼音字典 289KB）改为首次 CJK 查询时 `import()` 异步加载，首屏零开销
- **KeepAlive 状态保留**（`ContentView` 用 `KeepAlive`，`max=LIMITS.maxCachedViews`（12）、LRU 驱逐——覆盖最近使用 3 屏 + 当前 + 主/子视图父级余量；缓存实例 DOM 在内部存储容器内、不参与合成）：已访问扩展切换走 activate/deactivate 而非重挂载；KeepAlive 常驻（`v-if` 下沉到动态组件上），经主界面往返（如设置页重看引导的进出）与窗口隐藏唤起一律保留视图状态（选中/滚动位），仅 LRU 超限驱逐时清缓存。最近使用恢复直接命中同一实例（见窗口节「最近使用」）。列表选中语义（fresh 激活归首项 / 挂起、resume、subview 往返与窗口唤起保留）由 BaseList 组件层统一承载，规范见 [docs/extensions.md](docs/extensions.md)「UI 规约补充」——归零仅作用于 KeepAlive 树内自管列表（v-if 空态切换的 View 须保持 BaseList 常挂防归零旁路），标准列表受控于 MainView 不参与；动态置顶列表（clipboard）按 View 语义覆盖「窗口唤起保留」为会话结束即归位（`window-hiding` + 粘贴成功双锚，瞬时归零用 BaseList `reset()` 契约），完整语义见 [docs/extensions/clipboard.md](docs/extensions/clipboard.md)

## UI 规范

浅色 / 深色双轨（默认跟随系统，设置中可切自动 / 浅色 / 深色）。完整约定见 [docs/design.md](docs/design.md)；数值真相 `theme.css`（`:root` 浅色默认 + `:root[data-theme="dark"]` 深色覆盖），组合 `uno.config.ts`。**视觉已定型，改实现/文档不得无意改观感。**

### 视觉速查（面类/颜色/材质/基元详情与参数见 [docs/design.md](docs/design.md)）

- 面类：容器 **soft-surface** · 抬升卡 **soft-card** · 控件 **soft-chip** · **ext-tag** · **ui-active** · **ui-btn-\***（BaseButton variant）· 弹窗 **dialog-\*** · 实底 **fill-ctrl**；玻璃只做壳，可点控件走 chip
- 颜色：canvas=surface / accent / 文本阶，fill 阶派生 `--cool`；语义 `danger|warning|success`（soft 浅色 12% / 深色 16%）。**禁止**裸 hex 结构色、`black/*`、状态用 red-500（例外清单见 design.md）
- 材质：Mica 主窗 16 / snap 10 + `mica-shell`；搜索栏 `acrylic-bar`（拆层）；浮层 `dropdown-panel`；soft-surface **saturate 单轨 1.35**；圆角 ctrl 6 · panel 10 · window 16
- 基元先行：改 `theme.css` 基元（`--cool` / `--shadow-ink` / ease·duration / `--space`），业务禁堆相近零散值；阴影仅 bar / panel / dialog / card / float\*；accent 浅染 `--accent-wash*` / `--accent-line*`
- 组件：只用 `@/components/ui/` 原子组件，**禁止手写底层标签**；默认控件 `ui-ctrl` + `soft-chip`、大输入 `ui-field`（`BaseInput panel` 仍 soft-surface 白边）；外框 / 填充 / 圆角一律 token

### 容器边距

- 全局统一 `p-3`（12px）：搜索栏 `inset-x-3 top-3`、列表 `p-x-3 pb-3`、扩展内容根、textarea、浮层 `bottom-3 right-3`、floating 避让、设置页 `flex-col-view`
- 搜索栏 top/height/gap 为 `constants.ts` 文件内常量（和为 `CHROME_HEIGHT`，与 MainView `top-3`/`h-13`/`p-3` 同步）
- **例外**：`BaseDialog` 内容区水平 `16px`，顶/底由浮层 chrome 预留
- **元素间距**（集中定义，按值从大到小）：
  - `gap-3`（区块）：纵向段落 / 表单段、列表项内部主分区、grid 列间
  - `gap-2`（同级控件 / 离散标签块）：按钮组（搜索栏 accessory / 分组标题操作项 / 弹窗底栏）、卡片标题行（icon+label）、数值行（number+unit）
  - `gap-1.5`（控件内 / 密集信息流 / 列表项间）：单控件内部子元素（icon+text）、flex-wrap 连续文本片段、`BaseList` 纵向列间距
  - `gap-1`：agent 步骤缩进（极密）
  - `gap-0.5`：刻度柱（微密）

### 元信息行（多值副标题）

- 多值副标题 / 行内 meta 唯一形式：`BaseMeta`（值 = 直系子元素，圆点由 `.meta-line` 统一生成）或 `joinMeta()` / `META_SEP`（纯字符串）。**禁止**手写 `·`、用 `mx` / `ml` 凑点号间距；按钮等非值交互件放在行外，图标值包一层值元素，末段截断由消费方按语义指定；说明句 / 图示标签 / 原生菜单不套用

### 弹窗

- `BaseDialog` Teleport 到 body；标题/底栏为绝对定位浮层 + 透明渐变，内容通铺可滚入
- 内容形态切换高度平滑重排（JS FLIP：CSS transition 感知不到 auto 高度的内容变化——height 声明恒 auto、computed 值不变，`interpolate-size` 也只解决显式声明切换。`ResizeObserver` 侦测自然高度变化 → 锁旧显示高（px）→ reflow → 写新自然高（px）由常驻 `transition: height` 插值 → 结束清回 auto 并重新观察；动画期间 unobserve 防自触发，settle 时内容又变则以过渡终点续动画。`.dialog-to` 显式 `box-sizing: border-box` 使写入值与 `getBoundingClientRect` 同量纲）
- KeepAlive 切扩展时 `onDeactivated` 以 `dismiss` 关窗（父级 `@cancel` 卸 v-if）；全局 `showConfirm` 由 `setActiveExtension` 按取消收束
- 控件 focus 只改边框色 `--focus-ring-color`（`BaseInput` 挂 `ui-input` 走 `:focus-within`，无 active 按下态；有 suffix 时 `pr-1`）

### 浮层范式

- 右下角浮层统一 `fixed bottom-3 right-3 z-50`（离边缘 12px）+ `dropdown-panel` + 同款进出场动画（`ease-out` 进 / `ease-in` 离）
- screenshot 标注选区 / clean-mode 为功能性覆盖层不加材质；工具条 / 色板走 `acrylic-bar`；贴图悬停条走 `mica-bar`；选区阶段快捷键提示 `mica-panel`

### 过渡动效

- **标准进出场**：动作面板 / 下拉 / 标注浮层等单元素走 `<Transition name="ui-popup">`（全局类在 `theme.css`，进 `--duration-fast` `--ease-out` / 退 `100ms` `--ease-in`，位移 8px + 缩放 .95）。`ui-popup` 用 `transform` 属性做动画，与 UnoCSS `translate-*`/`scale-*`（Wind4 落独立属性）正交叠加，带 `-translate-x-1/2` 居中定位也不冲突
- **方向变体**（如 `BaseSelect` 上下展开）直接用 `transition`（UnoCSS 默认 property 列表已含 `translate,scale,opacity,transform`，覆盖 Wind4 独立属性的 from/to）；**禁止** `transition-[a,b,c]` 方括号多值语法——Wind4 不生成该规则，类为空致无过渡瞬时跳变。单属性可用 `transition-[opacity]`
- **数值走基元**：自定义过渡的时长 / 曲线一律 `var(--duration-*)` / `var(--ease-*)`（`--duration-fastest` 100 / `--duration-fast` 150 / `--duration-normal` 200 / `--duration-slow` 300；UnoCSS 工具类用 `duration-[var(--duration-*)]` 方括号形式——圆括号变量简写 `duration-(--x)` 在 presetWind4 下不生成规则、静默失效），禁止裸 `0.2s` / `duration-300` / `cubic-bezier(...)`。布局伸缩等 CSS 无法表达的用 JS hooks（`BaseDialog` 内容高度 FLIP）
- **仅 GPU 合成属性**：过渡只用 `transform` / `opacity` / `translate` / `scale`（独立属性），禁用 `box-shadow` / `background-color` 等 paint 类属性（每帧重绘致顿）
- **入场动画 fill-mode 用 `backwards` 禁 `both`**：`both` 把结束帧 transform 永久驻留，「有 transform」即合成层，列表/消息级元素会每项常驻一个 IOSurface（agent 会话曾因此 +80MB/十条消息）；`backwards` 延迟期显起始帧、结束后零驻留，层随动画结束降级
- **玻璃材质 + opacity**：`opacity` 落在带 `backdrop-filter` 元素**自身**安全（毛玻璃先采样背景再整体降透明）；落在**祖先**则形成 group opacity 隔断背景采样、材质失效（进出场先透明后跳变）。故 `mica-bar`/`acrylic-bar` 等玻璃控件的淡入走自身 `opacity`，根层只走 `transform`（见 `PinWindow`）

### 写法

- 原生 HTML 元素用 Attributify 模式（`<div text="sm primary" p="3">`），Vue 组件 props 保持 `class`
- `animate` 等与 DOM 原生属性同名的禁用 Attributify，必须用 `class="animate-spin"`

## 目录结构

```
src-tauri/src/
├── lib.rs / main.rs    # 入口（lib.rs：自定义 tokio 运行时 4 worker + setup 内含启动埋点，debug 打印 [boot] 各阶段耗时 + <100ms 判定）
├── extensions.rs       # 自动生成（configure_app! + register_all 生命周期 + generate_handler! + mod 声明）
├── http.rs             # HTTP 客户端 + http_get 命令
├── runtime/            # 运行时核心（平台无关）
│   ├── autostart.rs   # 开机自启命令薄壳（SMAppService Login Item 注册/查询）
│   ├── window.rs       # 主窗口 show/hide
│   ├── shortcut.rs     # 快捷键 + 录制
│   ├── menubar.rs      # 聚合菜单栏托盘（框架唯一图标常驻 + 设置显隐开关 + 扩展贡献段注册）
│   ├── storage.rs      # TempHandle RAII + ext_data_dir + save_png_safely
│   ├── test.rs         # 自测模式判定（环境变量 VOIDNIX_SELF_TEST + AtomicBool 一次性守卫防 navigate 重载后二次触发）
│   ├── permission.rs   # 系统权限命令薄壳（请求按公证状态分流 + 授权会话 + 拖拽指引显隐，详见 docs/permissions.md；check_app_notarized / request_screen_recording_permission 为 async + spawn_blocking——同步命令在主线程执行，阻塞调用禁用同步命令）
│   ├── registry.rs     # Extension trait + ExtensionRegistry（concurrent bootstrap；单扩展 setup 失败隔离；阻塞 I/O 扩展自管 spawn_blocking）
│   ├── pasteboard.rs   # 框架命令薄壳（write_text / paste_text；原语在 platform/pasteboard）
│   ├── binary_fetch.rs # 外部 binary 下载管线（流式落盘 + sha256 + 多 URL 回退；proxy/video 共用）
│   ├── speech.rs       # 语音朗读命令（say CLI 封装；translate 消费）
│   ├── shell_rc.rs     # .zshrc 注入约定（# voidnix <scope> marker）
│   ├── toast.rs        # 原生 toast 编排（show_toast 命令：锚定输入 + 两段式移除定时）
│   └── llm/            # LLM 基础设施（types / client / parser）
└── platform/           # macOS 原生桥（零业务语义）
    ├── autostart.rs    # SMAppService（macOS 13+）注册主 app 为系统 Login Item（objc2 调用）
    ├── panel.rs        # NSPanel 转换
    ├── skylight.rs     # SkyLight 私有 API（Space 迁移 + 可见 Space 窗口归属 + 窗口事实批量快照 + 全尺寸采集 + 前台窗口前置）
    ├── focus.rs        # 焦点管理（PREV_FRONT_PID + is_app_active + restore_captured + focus_window 窗口级前置）
    ├── ax.rs           # AX 窗口原语（AXWindows / AXFocusedWindow / _AXUIElementGetWindow / raise / unminimize）
    ├── process.rs      # pid → PSN（ProcessServices；SLS 前置序列共用）
    ├── elevate.rs      # osascript 提权原语（do shell script 拼装 + 守卫执行器（click-outside/blur 抑制按并发计数进出）+ 取消/失败分类，proxy 与 awake 共用）
    ├── input.rs        # CGEvent 键盘注入（post_key + post_combo）
    ├── mem.rs          # 进程内存查询（proc_pid_rusage → WebContent physical footprint）
    ├── image.rs        # CGImage 等比缩放 + JPEG 编码（窗口切换器缩略图）
    ├── pasteboard.rs   # NSPasteboard 原语统一
    ├── selection.rs    # AX 选中文本提取 + poll_clipboard
    ├── click_monitor.rs
    ├── frontmost_watcher.rs  # NSWorkspace 激活观察器（系统弹窗后恢复焦点）
    ├── distributed.rs  # NSDistributedNotificationCenter 跨进程事件总线（proxy TUN 让渡即时对账）
    ├── perm_drag.rs    # 拖拽指引浮窗（独立 NSPanel 悬浮于设置窗口底部外侧，三个授权会话通用；图标即原生拖拽源）
    ├── permission.rs   # 系统权限原语 + 授权会话（详见 docs/permissions.md）
    ├── window_list.rs  # CGWindowList 共享封装（screenshot / window-manager / 授权会话避让共用；含全量枚举）
    ├── window.rs       # 主窗口原生操作（NSWindow + 圆角 + NSOpenPanel + appearance 缓存）
    ├── sleep.rs        # 睡眠域原语：睡眠守护 daemon 循环体 + LaunchDaemon plist 生成（flag/beat 驱动 pmset disablesleep，恢复路径现实态判定 + app 心跳过期自愈 + 持有期持续校验自愈 + LoopVersion 令牌版本化，awake 经 elevate 安装）、App Nap 豁免活动持有、显示空闲睡眠豁免（IOPMAssertion PreventUserIdleDisplaySleep，dim/零亮度远程保活）、零亮度恢复目标/兜底亮度常量（默认 50%）、合盖检测（AppleClamshellState）、外接屏判定、displaysleepnow、内置面板亮度读写（DisplayServices 私有 framework）、电池状态解析（awake 消费）
    ├── toast.rs        # 原生 toast 浮窗（每行独立 NSPanel 毛玻璃卡片，顶部中心锚定/布局纯函数 + window 级 animator 进出场 + NSTimer 到期调度；主窗隐藏不影响展示）
    └── path_guard.rs   # 统一路径校验
```

`http.rs` 细节：`HTTP_CLIENT` 整体 120s 超时；`STREAM_CLIENT` 无整体超时、仅建连 30s + 读间隙 120s（总时长不可控的长流共用：LLM 流式响应 + 大文件下载；读间隙超时兜底 stalled 连接）；`http_get` 命令含浏览器 UA 伪装 + SSRF 防护 + 重定向限制 + 共享 `parse_scheme_host`/`is_blocked_host` 原语（ip/currency 等纯 TS 扩展消费）。

```
src/
├── main.ts             # 入口（import.meta.glob eager 扫描扩展 + 注册文案 + 并行 setup）
├── entries/            # 子窗口独立入口（screenshot/window-switcher/pin/clip，只加载自身组件，不经扩展系统）
├── commands.ts         # 命令名常量（CMD.xxx，禁止裸 invoke）
├── locales/            # 框架级文案（zh-CN.ts + en.ts + index.ts 注册）
├── runtime/            # 前端运行时
│   ├── types.ts        # Extension / SearchProvider / SearchResult（11 槽：8 能力 + 3 行为）
│   ├── constants.ts    # 语义常量单一源（SEARCH.WEIGHTS / GROUP_ORDER / KEYWORD_EXTENSION_BOOST + LIMITS）
│   ├── i18n.ts         # 轻量 i18n（locale ref + t() + resolveLocalized() + registerMessages + initI18n）
│   ├── storage.ts      # defineConfig（reactive + watch 自动持久化 + race 保护 + 类型守卫 + 退出 flush）
│   ├── self-test.ts    # 应用自测模块（环境变量驱动，搜索/扩展/命令/视图冒烟断言）
│   ├── extension-registry.ts  # defineExtension + getAllExtensions + getExtension
│   ├── search-engine.ts       # dynamic 单通道 + keyword 合流 + dedupe + groupAndSort
│   ├── ai-providers.ts        # 统一 AI 提供商/Key 中枢（agent/translate 消费）
│   ├── theme.ts               # 主题运行时（appearance 持久化 + 系统外观跟随 + 原生窗口同步）
│   └── child-theme.ts         # 子窗口主题（无 Pinia 依赖，读缓存 + 监听事件）
├── components/
│   ├── ui/             # 原子组件（只用这些，禁止手写底层标签）
│   └── layout/         # MainView / ContentView / ResultItem（kind 分支内聚）/ ResultIcon / ResultActionPanel / WelcomeView
├── composables/
│   ├── useAppLifecycle.ts     # 主窗口生命周期（快捷键/失焦隐藏/扩展事件；主快捷键唤起派发 window-invoked）
│   ├── useSearchInput.ts      # 搜索编排（全局 searchEngine + 搜索型扩展 dynamic + web 搜索 + 默认结果 + 唤起剪贴板填充）
│   ├── useResultNavigation.ts # 结果键盘导航 + 执行分派 + Escape 统一退出
│   ├── useExtensionHeight.ts   # 主窗口高度统一管理
│   ├── useActionPanel.ts      # Cmd+Enter / 右键 动作浮层（toggleOpen 统一入口 + 键盘导航 + 外点关闭）
│   ├── useFloating.ts / useScrollPosition.ts / useTauriListener.ts / useToast.ts
│   └── events.ts / useInputControl.ts / useShortcutConfig.ts
├── stores/             # app / settings（仅框架级）/ system（权限+开机自启预查缓存）/ update
├── types/              # agent（手写 LLM/Agent 类型）+ settings（SettingItem 类型）
└── utils/
```

新增文件按所属目录归位，勿新建顶层分类。

## 官网（site/）

独立 Astro 子项目（单页落地页），中英双语（`/` 中文 / `/en/` 英文，URL 前缀路由），token 自动同步产品 `theme.css` 全量 `:root`。

- 首页 Hero 内嵌实时动画演示（`DemoStage.astro`，非视频——JS 驱动的拟物 macOS 桌面舞台，启动器窗口忠实复刻真实应用界面 780×520；首页与 `/demo` 预览页共用）
- OG 分享图背景为首启引导三维键盘图纸；`site/scripts/gen-og-keyboard.mjs` 逐函数移植 `WelcomeView.vue` 等距几何（见 [docs/welcome.md](docs/welcome.md)）生成 `og-keyboard.svg`，`cd site && bun run generate:og` 一键重生成——**改键盘几何/默认键位须同步移植**
- i18n 架构、开发、部署与 OG 重建详见 [site/README.md](site/README.md)；Demo 分段架构见 [site/demo.md](site/demo.md)

## 存储结构

扩展自管数据一律放各自 `extensions/<id>/`，无共享 `data/` 目录。

```
~/Library/Application Support/com.litiantao.voidnix/
├── config/settings.json              # 框架级配置（全局快捷键 + 外观/语言 + 菜单栏图标开关 + 首启 onboarded 标记，defineConfig 扁平 schema）
├── config/ai-providers.json          # 统一 AI 提供商/Key（agent/translate/外部工具共用）
└── extensions/
    ├── clipboard/{clipboard.db, clipboard.db-wal, config.json}   # SQLite WAL（写入达 200 触发 wal_checkpoint）+ 配置
    ├── calculator/config.json        # 计算器历史（history key，10 条上限）
    ├── notes/config.json             # 记事本内容（content key，自动暂存）
    ├── zsh-autosuggestions/{bin/, index.zsh, signals.log, bin.version, config.json}  # zsh 补全
    ├── ai-gateway/{gateway-state.json, cc-backup.json, config.json}  # AI 网关持久化快照（enabled+路由表，含 Key 0600）+ CC settings.json 还原快照
    ├── awake/{awake.flag, awake.beat, awake.daemon-beat, awake-daemon.plist, config.json}   # 睡眠守护 LaunchDaemon 的持有 flag + app 心跳 + daemon 存活标记 + plist 草稿（实际装于 /Library/LaunchDaemons/<bundle-id>.awake.plist）+ 配置
    ├── screenshot/config.json
    ├── system-status/config.json        # 菜单栏状态段显隐（menubarVisible）
    ├── window-manager/config.json
    ├── finder-ext/config.json          # 用 App 打开最近使用（recentApps，MRU 上限 3）
    ├── translate/config.json
    ├── agent/config.json             # 资源上限 + systemPrompt + 搜索 Provider + 会话消息/ sessionId（AI Key 见 ai-providers.json）
    ├── video/{ffmpeg,ffprobe,ffmpeg.version,config.json}  # 按需下载的静态 ffmpeg/ffprobe + 配置
    ├── image/config.json             # 默认工具 + 输出目录配置
    └── proxy/{mihomo, mihomo.log, mihomo-daemon.plist, geoip.metadb, geosite.dat, config.yaml, subs/, config.json}  # TUN 模式 launchd 托管（plist 装于 /Library/LaunchDaemons）
```

网关排障日志：`extensions/ai-gateway/gateway.log`（异常路径行式追加——路由失败行含 method+path、上游错误、网络错误、Key 耗尽、tail 尾部哨兵——Anthropic 面 2xx SSE 流字节过路探测，流终止时零内容或未收 stop_reason/message_stop 即记一行内容证据与 stop/end，点亮「200 但语义可疑」暗通道（预算被思考耗尽的空响应、裸 JSON 错误行静默断流此前零痕迹），epoch 毫秒时间戳，超 512KB 自旋转，新建即 0600；成功请求零日志记录（内存转发事件流经 status 暴露，驱动活跃链路可视化，不落盘），不含 Key 与请求体）。

icon 缓存纯内存（首次提取后按 bundle mtime 增量复用，零磁盘文件）。dev 镜像 `com.litiantao.voidnix.dev` 同构。

所有 config.json 均走 `defineConfig`（`src/runtime/storage.ts`，行为特性与使用规约见 [docs/extensions.md](docs/extensions.md)「扩展配置」）：reactive + watch 自动持久化（防抖 + 强制落盘上限）；不订阅 plugin-store `onChange`（回放无来源标识，会回灌旧快照覆盖新值）；所有 config 仅在 main 窗口持有，无跨窗口同步需求。schema 变更优先删磁盘 config.json；AI 中枢对旧 agent/translate 凭证字段做一次性 best-effort 导入（见 ai-providers）。

## 约定

- 开发环境基线：macOS 26（Apple Silicon，arm64），基于当前系统版本开发——优先采用现代 API，禁止为旧 macOS 写兼容分支或降级逻辑（私有 API / 私有 framework 直接用，不裹版本探测）
- 环境：`isTauri` 判断环境（常量，非函数），非 Tauri 跳过原生调用
- UnoCSS Attributify：不确定的工具类语法先用 context7 查 UnoCSS 文档确认，勿靠翻 dist 源码或试错猜语法
- TypeScript 严格模式：`noUnusedLocals` + `noUnusedParameters`
- 文件长度：单源码文件（Rust 含内联测试，自动生成文件不计）超 **1500 行必须拆分**——按正交关注点分模块、测试随函数走，拆分是纯搬运零行为变化（范式：ai-gateway `server.rs` → `normalize` + `guard`）；阈值锚定全仓内聚单元实测上限 ~1300（notes 编辑器、WelcomeView），阈值内的单一状态机长文件不强制拆，不为拆而拆
- Release：`strip=true`, `lto=true`, `codegen-units=1`, `panic=abort`，自定义 tokio 运行时 4 worker（默认按逻辑核心数）
- Git commit：`<type>(<scope>): <中文描述>`，描述力求最简，不写详情，不主动执行 git 操作；**提交前必须先跑 `bun run precommit` 且全绿**。描述标点一律全角（，、（）：「」），禁止半角 `,` `(` `)` 与中文混排；英文、数字、版本号保持半角，与中文之间留一个空格（例：`移除 autoreleased PNG 的手动 release，防截屏确认过度释放崩溃`）
- 语言：注释和回复用中文，禁止在任何地方使用 emoji
- 文档：不用表格，言简意赅，修改代码后必须同步更新 AGENTS.md 或对应 docs/ 文档中相关描述
