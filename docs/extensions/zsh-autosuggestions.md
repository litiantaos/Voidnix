# zsh-autosuggestions

纯 zsh 核心 + stateless rebuild kernel（`extensions/zsh-autosuggestions/native/src/`）。无 SQLite、无 daemon、无 IPC、无 socket、无 launchd。binary 仅做"读 .zsh_history + signals.log → 算 frecency → 写 sourceable zsh cache"，全部 hot path 在 zsh 内存中。

## 数据流

zsh 启动 → `source index.zsh`（零解析，版本校验；耗时随规模线性——真实语料数 ms 级，上限规格全局 5000 + 32×100 目录约 50ms，其中目录段增量约 3ms，Apple Silicon 实测）→ 按键纯内存前缀匹配（当前目录及祖先目录专属列表优先，不足再扫全局 sorted 数组，前 N 命中即停）→ preexec 捕获命令 + 执行时 PWD → precmd 钩子 `print >> signals.log`（零 spawn，每条命令一行）+ stale 检测（`$HISTFILE` 或 `signals.log` 比 cache 新）触发后台 `zsh-as rebuild`。三个路径完全解耦。

> **命名约定**：zsh 内部函数/变量统一 `_zsh_autosuggestions_*`（函数）与 `_ZSH_AUTOSUGGESTIONS_*`（全局变量）；`ZSH_AS_DIR` 是 .zshrc 注入的**环境变量契约**（外部接口），init.zsh 据此 derive `ZSH_AS_BIN/CACHE/SIGNALS`（内部保留短名）；widget 名 `zsh-as-*`（保留）。

## binary 命令（3 个）

- `init`（输出 zsh 集成脚本，无模板替换，`include_str!` 嵌入）
- `rebuild`（读 .zsh_history + signals.log → 先 rotate+compact signals → 写 index.zsh，atomic rename；`--half-life-days` / `--fail-penalty` 覆盖默认参数，zsh 侧经 `ZSH_AS_HALF_LIFE_DAYS` / `ZSH_AS_FAIL_PENALTY` 环境变量传入；`--limit` 为 cache 条数上限，默认 5000）
- `stats`（诊断，参数覆盖同 rebuild；未检测到 extended_history 时提示——通常是历史文件仍为旧格式，新会话已由 init 自动 `setopt EXTENDED_HISTORY`）

## 保留算法

frecency（`(count+1)^0.7 * exp(-dt/half_life)` + K=10 归一，半衰期默认 7d 可配）+ 前缀匹配（`${(b)buf}` 转义 glob 元字符）+ 失败率惩罚（`sqrt(fail_rate.clamp(1.0)) × fail_penalty`，默认 0.8；clamp 防止 fail_count 逾越 history count 导致 score 钳 0；fail 判定豁免信号致死退出码 129..=159——SIGINT/SIGHUP/SIGTERM 等外部终止不是命令失败，dev server 这类长驻命令每次都以 Ctrl+C 结束，计入 fail 会把最高频命令的 per-dir fail_rate 推满、直接改写目录排序）+ 接受率加权（`0.7 + 0.3 × accept_rate`，accept_rate=1.0 不衰减）。

**目录优先建议**：同一 frecency 公式、同参数按目录独立运行。rebuild 将 signals.log 按 pwd 聚合成 per-dir `CommandStat`（count/last_used/fail/accept；**目录维度以 signals 执行记录为准，不要求已入 history**——默认 zsh 配置 history 退出才落盘，会话内命令可即时建议，`SAVEHIST` 截断的老命令不丢），每目录算分取前 100 条、目录按总执行次数取前 32 个写入 cache。zsh 匹配时**空 buffer（新提示符）仅在 PWD 有专属目录段时建议其 top-1**，无段不回落祖先/全局——空提示符建议无前缀约束，兜底只会显示其他项目的命令（跨项目污染），无建议是中性态（对齐原版「空 buffer 不打扰」）；**非空输入**从 PWD 逐级上溯目录索引，各级命中按近→远合并（子目录继承项目根的常用命令；根 `/` 不参与——命中即等价全局，无目录语义），命中则先扫合并目录列表（非空前缀目录命中在前、全局补足在后、`(re)` 精确下标去重），未命中或不足 CYCLE_N 回落全局。目录归属取 preexec 时刻 PWD（命令在哪个目录敲的就归哪个目录，`cd` 归发起目录）。目录段数据靠 signals 逐条积累（history 无 pwd 维度无法回填）：首次在某目录执行命令后即形成该目录段，此后该目录空提示符开始出建议。

## 文件布局

`~/Library/Application Support/<bundle-id>/extensions/zsh-autosuggestions/`：

- `index.zsh` —— sourceable zsh（v2）：`typeset -ga _zsh_autosuggestions_sorted`（全局按 score 降序）+ `typeset -gA _zsh_autosuggestions_dir_index`（pwd → 段名，**字面量整体赋值**——zsh 5.9 下标赋值 `m['k']=v` 会把引号字符存进 key）+ 每目录 `typeset -ga _zsh_autosuggestions_dir_dN` 数组 + `typeset -gi _ZSH_AUTOSUGGESTIONS_IDX_VERSION`（zsh 端 source 后校验 `==2`，不匹配则视为格式错误且版本归零使 match fail-closed）
- `signals.log` —— append-only TSV：`<ts>\t<exit>\t<state>\t<pwd>\t<cmd>`（5 字段；ts=precmd 时刻 EPOCHSECONDS；state：0=无 suggestion 互动，1=accepted，2=rejected；pwd=preexec 时刻 $PWD，须为不含控制字符的绝对路径；采集规则见「信号采集」）。rebuild 入口 rotate+compact：>1MB 或含无效行（含旧 3 字段格式）时保留最后 10000 有效行 atomic 写回，10000 行滚动窗口天然淘汰冷目录
- `bin/zsh-autosuggestions` —— binary（版本号比对复制，见「分发」）
- `bin.version` —— 已部署 binary 版本号（在扩展数据根目录，binary 在其下 `bin/` 子目录；缺失视为 0）
- `config.json` —— 开关 UI 状态落盘（`defineConfig` 的 `enabled` 字段，View.vue toggle 显式 invoke 更新）；启用判据是 `.zshrc` marker 行（`is_zshrc_enabled()` 经 `shell_rc::has_marker`），无独立标志文件

源码目录 `extensions/zsh-autosuggestions/` 另含 `config.ts` / `locales.ts`（文案）/ `View.vue`。

## history 解析

zsh extended_history 格式 `: <ts>:<dur>;<cmd>`。`init.zsh` 启动时自动 `setopt EXTENDED_HISTORY`（启用扩展即写带时间戳的 history；关闭扩展后不再注入）。非 extended 库（无 ts，常见于开启前的旧文件）fallback 用文件 mtime（续行被当作独立命令，已知限制）。多行命令（for/heredoc）折叠为单行（`\n` → 空格）。含控制字符（`< 0x20` 或 `0x7f`）的命令不入 cache（行结构完整性 + 终端安全）。

## cache reload

zsh precmd 用 `zstat +mtime` 检测 cache 变化，变化才重新 source（source 前重置 `_ZSH_AUTOSUGGESTIONS_IDX_VERSION=0`、按旧索引值清上一代目录段数组并清空目录索引——旧 cache 已缩减的目录与段数组不得存活过 reload；source 后校验 `==2`，不匹配版本归零使 match 拒绝服务直到 rebuild 完成）。冷启动 cache 不存在或版本不匹配时同步 rebuild（<5MB history，~150ms）或异步 rebuild（>5MB，避免阻塞启动）。rebuild 节流 5 秒避免高频回车 fork bomb。stale 判据含 `signals.log`（每条命令都 append，目录频次靠它更新；默认 zsh 配置 history 退出才落盘，不看 signals 目录建议会滞后整个会话）。

## 信号采集（signals.log）

`_zsh_autosuggestions_suggest` 显示 suggestion 时置 `_ZSH_AUTOSUGGESTIONS_LAST_SUGGESTED=1`（空 suggestion 置 0）；`_zsh_autosuggestions_accept` / `_zsh_autosuggestions_execute` 置 `_ZSH_AUTOSUGGESTIONS_LAST_ACCEPTED=1`。preexec 捕获命令文本与执行时 `$PWD`；precmd 推导 state（suggested→2，accepted 覆盖→1），每条执行过的命令都 append 一行 5 字段 TSV（cmd 经 `[[:cntrl:]]` strip 与 Rust `is_safe` 对齐；pwd 非绝对路径或含控制字符整行跳过；空白前缀命令跳过对齐 HIST_IGNORE_SPACE 隐私语义；histfile 不可读时跳过——唯一消费方 rebuild 以可读 history 为前提，防明文 log 无消费方无限增长），写后清零。zsh 调用 `precmd_functions` 链中每个钩子前都恢复链前 `$?`（lastval），本钩子位于链中任意位置（含 oh-my-zsh 等框架钩子之后）都能捕获真实退出码。精确区分"显示但拒绝"vs"未显示 suggestion"；同一行同时服务全局反馈聚合（fail/accept/reject，不消费 pwd）与目录频次聚合。

## 分发

binary 是独立 `[[bin]]` target（`Cargo.toml` 声明，path 指向 `native/src/main.rs`）。**Tauri 不自动打包额外 `[[bin]]`**，需手动编译 + 嵌入：

- **dev**：`package.json` 的 `tauri:dev` 前置 `build:zsh-bin`（`cargo build --manifest-path extensions/zsh-autosuggestions/native/Cargo.toml`），产物在 `extensions/zsh-autosuggestions/native/target/debug/zsh-autosuggestions`。
- **release**：`deploy.sh` 调 `bun run tauri build`（内部 `prebuild:zsh` 先 `cargo build --release --manifest-path extensions/zsh-autosuggestions/native/Cargo.toml`，`CARGO_TARGET_DIR` 指向 `src-tauri/target`），binary 经 `tauri.conf.json` 的 `bundle.resources` 自动嵌入 `Voidnix.app/Contents/Resources/zsh-autosuggestions`。

`source_bin()` 双路径定位（P3-8 同步）：

1. dev：从编译期 `CARGO_MANIFEST_DIR` 推导项目根，取独立 crate 的 `extensions/zsh-autosuggestions/native/target/debug/zsh-autosuggestions`（与 Voidnix 的 target 隔离）
2. 兜底 `current_exe().parent().parent().join("Resources")`（release = `.app/Contents/Resources/`）

**版本号部署**：

- **比较逻辑**：`install_bin` 比较 `bin.version` 与编译期常量 `BIN_VERSION`（`mod.rs`），相等且目标 binary 非空才跳过复制（0 字节占位强制重复制）；缺失视为 0（位置见「文件布局」）
- **必须 bump**：每改 binary 内容（`native/src/*.rs` 或 `include_str!` 嵌入的 `init.zsh`）必须 bump `BIN_VERSION`——开发期迭代亦然。同一版本号只在首次部署时复制产物，共用版本号会导致改动不部署
- **手动生效**：手动改 init.zsh 后立即生效可重启 `tauri:dev`，或手动复制 `extensions/zsh-autosuggestions/native/target/debug/zsh-autosuggestions` + 写 `bin.version`（`build:zsh-bin` 未设 `CARGO_TARGET_DIR`，debug 产物在独立 crate 的 target；`src-tauri/target/` 下仅 `prebuild:zsh` 的 release binary）

`setup` 并幂等刷新 .zshrc 行。

**.zshrc 注入**走框架 `runtime/shell_rc`（统一 marker 规范见 [shell-rc.md](../shell-rc.md)）：

- **scope/marker**：scope=`zsh-autosuggestions`，marker `# voidnix zsh-autosuggestions` + body `export ZSH_AS_DIR=…; eval "$(… init)"`
- **子路径**：bin/cache/signals 由 init.zsh 从 `ZSH_AS_DIR` derive
- **关闭扩展**：`remove_block` + 清理 `index.zsh` / `signals.log` / `.zshrc.voidnix-bak`（保留 binary）

`View.vue` toggle **显式 invoke** `set_zsh_autosuggestions_enabled`，成功才更新 `config.enabled`，失败 `showStatus` 提示（避免 config 与 `.zshrc` marker 判据不一致）。

## history 路径解析

zsh 端 `_zsh_autosuggestions_histfile` 统一解析 rebuild 目标 history：优先 `$HISTFILE`；`.historynew`（macOS Terminal session 副本）或 `$HISTFILE` 未设置时回落 `~/.zsh_history`。cold start 与 precmd stale 检测共用。

## 并发

`SETUP_LOCK` 串行化 `setup` / `set_zsh_autosuggestions_enabled` 路径，poison 时也恢复。

## Ctrl+C 拦截

### 问题

Ctrl+C（SIGINT）不走任何 ZLE widget，POSTDISPLAY 会残留在重绘的新行；且 POSTDISPLAY 是 ZLE 特殊变量，TRAPINT（非 widget 上下文）中只读无法修改。

### 解决方案

- **进入 ZLE**：`zle-line-init` 时 `stty intr undef` 让 `^C` 作为普通按键进入 ZLE
- **Ctrl+C widget**：绑定 `zsh-as-ctrl-c`（清空 POSTDISPLAY/高亮/状态 + `zle .send-break` 中断当前行）
- **恢复 SIGINT**：`zle-line-finish` / `zshexit` 恢复 `stty intr '^C'`，保证命令执行期间 `^C` 走 SIGINT

### 回车同理（line_submit）

回车（`accept-line`）走 line_submit action（`ZSH_AS_LINE_SUBMIT_WIDGETS`，含 accept-line / accept-and-hold / accept-line-and-down-history）。

- **问题**：清空 POSTDISPLAY 变量不等于擦除屏幕字符——accept-line 直接换行会让建议灰字滞留
- **解决**：line_submit 在调用 original widget 前若原 POSTDISPLAY 非空则 `zle -R` 强制重绘擦除残留
- **作用域**：仅作用于换行类 widget，回车后立即进入新 ZLE 周期，重绘无副作用；不影响 modify 通用路径的 suggestion 渲染
- **效果**：「不接受建议直接回车」与「Ctrl+C」屏幕表现一致
