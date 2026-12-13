# proxy

Clash 风格代理扩展（统一 TUN 模式）。运行时按需下载 mihomo（Clash.Meta）核心，扩展负责 **root 进程托管 + 订阅解析 + mihomo controller 转发 + 热重载 active/idle 切换**。TUN 由虚拟网卡接管全部 IP 流量（含命令行/Docker/原生应用），是完整的全局代理。

## 架构

```
前端（Vue）
  View.vue / useProxyPanel.ts / logic.ts / config.ts   主视图
  subscriptions.ts                                     拉取/自动更新/激活摘要
  views/SubscriptionsView.vue + useSubscriptions.ts    订阅二级界面
  Actions.vue + views/ 三诊断视图（连接/规则/日志）      搜索栏入口

Rust（native/）
  mod.rs          命令入口
  lifecycle.rs    状态机（启停/热重载/健康监测/启动复用）
  menu.rs         菜单栏贡献
  core.rs         binary 写盘 + 版本
  subscription.rs 拉取+归一化+合并 Clash YAML
  subconv.rs      通用格式订阅→Clash YAML 转译
  controller.rs   ──reqwest──→ mihomo API
  tun.rs          osascript 提权 root
  stream.rs       traffic/connections/logs WS
```

主视图三组：**代理**（开启/模式）· **订阅**（入口行 → `subscriptions` 二级界面）· **节点**（列表/切换/测速/分组）。

**端口与协议**：

- mihomo 监听 **`mixed-port`**（HTTP+SOCKS5 共用）
- mihomo 监听 **`external-controller`**（RESTful API，bearer secret 鉴权）
- 订阅侧不解析协议语义：Clash YAML 的 proxies 按 name 去重拼接、proxy-groups/rules 取首个非空段（框架级改写：测速组 `url` 统一覆盖、rules 最前前置多媒体直连规则，见「合并规则」与「测速 URL 强制覆盖」）；通用格式订阅（分享链接列表/整体 base64，vless/hysteria2/vmess/trojan/ss 五种 scheme，含 ws/grpc 传输、reality、alpn、自签放行、hy2 obfs/带宽）经 **`subconv.rs`** 机械转译为 `proxies:` 条目（字段映射不含协议逻辑、重名追加序号去重），产出仍走同一合并管线

**UI 结构**：主界面三个分组（代理/订阅/节点）+ 订阅二级界面 + 设置子视图（搜索栏齿轮，`subviews.config.height='auto'` 自适应高度，菜单栏常显开关 + 订阅自动更新开关/间隔 + 重启内核/停止内核（daemon 已装才展示）+ 完全卸载入口）：

- **代理分组**：含开启/规则模式两项；代理开启时视图顶部为**实时流量面板**（`soft-card` 容器对齐 ai-gateway 拓扑图：↓ 下载 / ↑ 上传两列，`/traffic` WS 每秒推送、`tabular-nums` 防抖；每列一条 60s 速率曲线——SVG 迷你折线 + 淡面积，窗口内峰值归一化、右对齐滚动，样本不足两点显示 0 横线占位，起线后 0 段垫在窗口左侧与真实曲线相接、随窗口填满自然退出）；开启项副标题只保留核心版本、健康异常与更新提示。开关为主操作，有核心新版时出现带框图标按钮「下载更新」（icon-only，title 提示）——核心已下载时回车/点击行的默认动作恒为开关连接（未下载时默认动作为「下载核心」）
- **订阅分组**：单行入口——标题为当前激活订阅（空配置回退「未命名订阅」），副标题为节点数与**到期日期**（取自订阅响应头 `subscription-userinfo` 的 `expire` 字段，未提供则省略；自动更新失败追加红色标记），行尾「管理」按钮进入 **`subscriptions` 二级界面**（整行回车/双击同入口；不再把全部订阅平铺在主列表），过滤词不进二级界面（节点搜索语义不同）
- **订阅二级界面**（`views/SubscriptionsView.vue`，subview `subscriptions`，搜索栏 placeholder「搜索订阅」）：顶部独立「通用」组（「添加订阅」动作行，无图标；与其他行一样可键盘选中回车）+ 订阅列表一组；搜索过滤订阅名称/链接（添加行按标题过滤），Esc 返回主视图。多订阅时仅激活订阅生效（点击有节点的订阅行切换激活，accent 强调当前激活项；空订阅点击进编辑）。订阅行的更新/编辑收敛到**右键 / Cmd+Enter 动作面板**（`useActionPanel`，与 ai-providers 同范式；更新项按现有 URL 重新拉取，与弹窗保存共用 `proxy_update_subscription`，无 URL 或任一更新进行中禁用；更新中行尾显示 spinner（面板触发后即关闭，进行中反馈由行承载）；激活订阅更新后节点列表整体替换并清测速缓存，非激活订阅仅回填元数据），新建订阅拉取成功自动激活。另有可配置间隔的后台自动更新（见「订阅拉取与热重载」）；激活切换/激活订阅更新经 config 与 `proxy-subscription-updated` / `proxy-active-subscription-changed` 事件通知主视图，主视图重新激活时统一重载节点列表（停用期间只置脏，不后台请求）
- **节点分组**：列表/切换/测速；多 selector 分组订阅时节点组首项出现分组切换器。节点行副标题展示传输层详情「协议 · 网络 · 插件 · TLS/UDP」（`proxy_node_details` 命令在 `spawn_blocking` 中读激活订阅 YAML 逐节点提取 `type/network/plugin/tls/udp`，按 mtime+长度做单条缓存避免多事件路径重复解析，`None` 字段不序列化（不产生 null），缺省省略、无详情整行省略；订阅未拉取/解析失败返回空 map 静默降级，副标题是增强信息不构成错误）。详情与节点列表同生命周期：挂载、切换激活订阅、订阅内容更新、外部置位开启时重拉；节点选择刷新 `g.now` 不重拉（YAML 未变）
- **最近使用副标题**：主视图上报「当前订阅 · 已开启/已关闭」，订阅界面上报「N 个订阅 · 当前订阅名」，连接/规则界面上报活动连接数/规则数；设置与日志无稳定内容摘要（标题已含「代理 · 设置/日志」，不额外造摘要）

**搜索过滤**：主搜索栏统一过滤当前视图——主界面按名过滤节点与订阅入口，订阅二级界面过滤订阅名称/链接，诊断子视图过滤连接/规则/日志（切视图清空查询）。

**诊断入口**（搜索栏右侧，toggle 切换）：连接/规则/日志三个子视图：

- 分别接 mihomo **`/connections`**（实时连接列表）、**`/rules`**（分流规则只读列表）、**`/logs`**（实时日志，环形缓冲 500 行，全级别推送由搜索过滤）
- 三个子视图均用 BaseList

**菜单栏**：贡献段由设置项 `menubarVisible` 控制常显（默认关）——开启时段内恒有「打开扩展」+（核心有新版时）「更新内核（vX）」提示项 + 连接状态 CheckItem（勾选态反映连接、可点切换）+「订阅：<名>」子菜单（有节点的订阅 ≥2 时）+「节点：<名>」子菜单（已连接时）；其余控制全部在扩展视图。

## mihomo binary 下载（运行时按需）

**不编译期嵌入**（避免 Voidnix 二进制膨胀 + 可热更新），改为运行时按需下载。代价：首次使用需联网。

### 下载流程

**`core::ensure_bin`**：binary 已存在即复用（不校验版本，避免无谓重下），否则下载。

**并发保护**：并发触发时（双击/开代理 spawn），用 **tokio Mutex + double-check** 串行化——仅一个真正下载、其余抢锁后复用，防多流写同一 `mihomo.gz` 损坏致 sha256 失败、binary 无法产出。

**`download_core_async`** 仅组装 BinaryFetch spec，下载走共享管线 **`runtime/binary_fetch`**（与 video 共用：多 URL 回退 + sha256 校验 + gunzip + chmod + 可取消；内部每次新建 `http::fresh_stream_client` 避免复用旧连接池与启动时系统代理快照，便于中途挂代理后取消重试立即生效）：

- **无整体超时**（建连 30s、单次读 120s 无字节判死连接）——慢网络下 15MB gz 下载耗时不可控，全局 `HTTP_CLIENT` 的 120s 整体超时含 body 读取会中途掐断流
- 国内镜像 **`gh-proxy.com`** 前缀（镜像仅代理转发，sha256 保证内容一致）

**进度事件**：逐 chunk 推送 **`proxy-core-progress`** 事件，payload `{ received, total }`。前端按钮文案三态：

- **下载中**：未收首字节（按钮显示「下载中」）
- **N%**：有 Content-Length 且未收齐
- **解压中**：字节收齐后 Rust 再 emit 一次 `total=Some(received)` 完成信号（覆盖 sha256+gunzip 后处理阶段）
- 镜像回源 chunked（`total=None`，实测 gh-proxy 透传 content-length 不触发）时诚实回退显示已收 MB 数（如 `12.3MB`）

### 校验与解压

下载完成后：**sha256 校验**（sha2）→ **`gunzip` 解压** → **chmod 0o755**。

### 版本源与升级

**`fetch_latest_asset`** 直连 `api.github.com/repos/MetaCubeX/mihomo/releases/latest`，单次调用拿：

- **`tag_name`**（版本）
- **`assets[*].digest`**（内嵌 sha256，无需独立 digest 文件）

asset 名精确串等 **`mihomo-darwin-{arch}-{tag}.gz`**，排除 go120/go122/go124 变体。

**API 不可达时**：`fallback_asset` 用常量（`MIHOMO_VERSION` + `SHA256_ARM64`/`SHA256_AMD64`）拼装，首次下载仍可用（仅无法获取新版）——gh-proxy 仅代理 release 下载、不转发 API。

**已知版本风险**：v1.19.34 未包含 macOS TUN DIRECT UDP 自环修复（[mihomo #3511](https://github.com/MetaCubeX/mihomo/pull/3511)，2026-11-23 合入 main、尚未发版）——fake-ip + `GEOIP,CN,DIRECT` 下极小概率单条 DIRECT UDP 流回包自循环、打满一个 CPU 核；v1.19.35 发布后优先升级。

**升级入口**：

0. **启动静默检查**：setup 延后 3s 检查（已下载核心才查），有新版即写入 `ProxyState.core_update` 并在菜单栏代理段追加「更新内核（vX）」项（点击打开扩展走更新按钮）——更新入口在主视图开启项里，不主动提示等于没有；`menubarVisible` 关闭时无菜单项（设计上随段显隐）
1. 进视图时 **`proxy_check_update`** 后台拉 latest 比对本地 `mihomo.version`（同步写菜单状态，UI 与菜单同一真相源）
2. 有新版时副标题显示「核心版本：mihomo vX」+「有新核心 vZ，点击下载更新」，无论代理开启还是关闭均出现「下载更新」带框图标按钮（开关为主操作，回车默认开关连接）
3. 点击触发 **`proxy_update_core`**：不断代理先经 `update_bin` 流式下载到临时文件 `mihomo.new`（代理开启时 GitHub 直连优先、gh-proxy 镜像兜底；关闭时镜像优先、直连兜底）→ sha256 校验 + 解压 + chmod → 原子 `rename` 覆盖 `mihomo` 并更新 `mihomo.version` → LaunchDaemon 已安装时复用 `lifecycle::restart_core`（单次提权 `launchctl kickstart -k` 拉起新核心并恢复代理，未安装则零提权）
4. 中途下载失败：仅清理临时文件，旧核心与当前代理不受影响

### 下载状态

下载状态真相源在 Rust：

- **`DOWNLOADING`** 原子标记下载中，`core_status` 据此返回
- 前端 `isDownloading` = `coreStatus.downloading`（computed）
- 进入视图（`onActivated`）会拉一次权威 `proxy_core_status` 对账（`downloadCore` / `updateCore` 成败与 `proxy-core-ready` 事件也各自刷新）：KeepAlive 命中靠 ref 保留乐观值，LRU 驱逐重挂载读模块级启动快照（preloaded），据此反映下载中/已下载/未下载

**进度数值不持久化**（低频一次性操作）——退出重进时若仍在下载，按钮显示「下载中」，收到下一个 `proxy-core-progress` 事件即恢复具体百分比。

**就绪信号**：gunzip/chmod/version 全部就绪后 Rust emit **`proxy-core-ready`**，前端事件驱动 `loadCoreStatus` 刷新——不依赖 `invoke(proxyEnsureCore)` 的 resolve 时序（sha256/gunzip 同步阻塞可能延迟 IPC 响应，曾导致前端乐观标记的 `downloading=true` 不被刷新、UI 卡在「解压中」）。

**下载与启用解耦**：`downloadCore` 不自动 `toggleEnabled`，核心就绪后用户手动开启。

### Geo 数据库

**`ensure_geo_files`**：mihomo 加载含 GEOIP/GEOSITE 规则的 config 时需 **`geoip.metadb`** + **`geosite.dat`**，缺失触发同步下载（直连 GitHub 国内不可达 → EOF → config 加载失败/控制器不启动 → 开代理超时）。

`install_launchdaemon` 前置 `ensure_geo_files` 经 gh-proxy 镜像预下载——已存在跳过，失败不阻塞（mihomo 经 `geox-url` 自行重试）。

## 运行模式（统一 TUN）

mihomo 以 root 经 **launchd LaunchDaemon 托管**（`/Library/LaunchDaemons/<bundle-id>.mihomo.plist`）常驻——TUN 需 root 创建虚拟网卡 + auto-route，接管全部 IP 流量。首次开启代理时 `tun::install_launchdaemon` 经 `osascript ... with administrator privileges` 提权**一次**安装 plist 并 bootstrap 启动；之后 RunAtLoad 开机自启 + KeepAlive 崩溃自愈，Voidnix 全程经 controller API 热重载 active/idle config 控制，**日常零提权**。

**dev 变体无常驻语义**：常驻（app 退出不影响代理 + 开机自启）是 prod 的设计意图，dev 是开发构建不应留系统副作用——dev 退出（`runtime/exit.rs` 退出钩子，setup 内按 identifier `.dev` 后缀注册；不用 `cfg!(debug_assertions)`——`tauri build --debug` 产物是 debug 断言开 + 正式版 identifier，按 cfg 会误得 dev 卸载语义破坏 prod 常驻契约）时若 plist 已装则提权 bootout + 删 plist（弹一次密码框，可取消；取消则残留由下次启动 reconnect 复用、下次退出再清）。钩子在主线程同步执行，外套 60s 超时防提权弹框无人值守钉死退出（超时放行退出，残留同取消路径）。tauri dev 改码重载走 SIGKILL 不触发 Exit 钩子，开发迭代不受弹框打扰。

### 首次启用确认 + 完全卸载（系统侵入面告知）

TUN 是全部扩展中最重的系统侵入面（系统目录 LaunchDaemon + root 常驻进程 + 接管全部流量），用户必须在安装前知情：

- **首次启用确认**：前端 `toggleEnabled` 在 config 未记录确认（`config.tunConfirmed`）时先弹确认对话框，明确告知——需要管理员密码（仅首次安装一次）、安装什么（`/Library/LaunchDaemons/…mihomo.plist`，mihomo 以 root 常驻：开机自启 + 崩溃自愈）、流量走向（TUN 虚拟网卡接管全部 IP 流量，关闭即恢复直通）、卸载入口（代理设置子视图「完全卸载」）。确认即持久化置位，**只弹一次**——不按 daemon 安装态判断（更新核心/完全卸载会移除 daemon，首次安装提权取消则 daemon 从未装上，已确认用户会被重复打扰；重装时的系统密码弹窗仍提供感知）
- **完全卸载**（`proxy_uninstall` 命令，设置子视图 danger 项，核心已下载**或 daemon 已装**、且未在下载中才展示；「在菜单栏中显示」开关恒在——显示偏好与核心状态无关，子视图不再有空态）：`stop_core` 停代理（热重载 idle 释放 TUN + 停监测/流）→ 作废乐观释放重试（`release_gen` 自增，bootout 后 controller 必不可达，防陈旧重试误报）→ `uninstall_launchdaemon` 提权 bootout + 删 plist → 清空 enabled/tun_active/run_params → `remove_runtime_files` 删全部运行文件（binary/版本/geo/日志/启动配置/临时 plist/cache.db）。**订阅与端口配置保留**（config.json + subs/，用户数据，重装无需重配）；卸载后回到未下载状态，重装走下载入口。子视图自管核心状态（激活时拉权威值），主视图经 `proxy-enabled` 事件同步 enabled、`onActivated` 对账核心状态并清残留节点

### LaunchDaemon plist

plist 的 `ProgramArguments` 指向 mihomo binary（绝对路径）+ `-d` 数据目录；mihomo 以 root 跑、读数据目录的 `config.yaml`。`KeepAlive=true`（进程退出即重启）+ `ThrottleInterval=30`（限制崩溃重启频率，降低极端情况下拉起刷日志）。plist 须 `chown root:wheel` + `chmod 644`，否则 launchd 拒绝加载。label 按 bundle identifier 区分 dev/prod。

### TUN 独占与进程清理（install 时一次性）

**TUN 是系统独占资源**（虚拟网卡 + 路由 `1.0.0.0/8` 等），两个 mihomo 实例不能同时占 TUN（`add route: file exists`）。`install_launchdaemon` 安装时**只清理自己的 mihomo**（按 binary 完整路径匹配，含 bundle-id 数据目录），不杀别的实例——dev/prod 端口隔离互不占用，可同时常驻。与第三方工具的冲突由三层诊断处理（见下）。

**dev/prod 端口隔离**：dev 构建默认 `7891/9091`，prod 默认 `7890/9090`（`import.meta.env.DEV` 偏移 +1）。两个 mihomo 可同时常驻（idle/idle 或 idle/active）互不干扰。

**dev/prod TUN 让渡**：TUN 独占意味着同一时刻仅一个变体能 active。对端变体残留 active 占 TUN 时（典型：dev 开着代理退出 app——mihomo 由 launchd 继续托管保持 active，对端 UI 已不在无从关闭），本端开代理不按第三方报错，而是**优雅让渡**：由 bundle identifier 推导对端数据目录（差 `.dev` 后缀），读对端 `config.json` 的 controller 端口 + secret（端口按对端视角归一化），`GET /configs` 确认对端 `tun.enable=true` 后 PUT 其磁盘上的恒 idle `config.yaml` 热重载——TUN 随之拆除，全程免提权、只读访问对端目录。让渡后轮询 auto-route 路由撤除（最多 3s）再激活本端。对端 idle 常驻（`tun.enable=false`）说明占用者是第三方工具、对端进程未跑、或对端不可控（凭证缺失/secret 不匹配）时，维持原报错路径（提示打开对端版本关闭代理）。对端 app 若在跑，让渡成功即发布 **macOS 分布式通知**（`platform/distributed.rs`，NSDistributedNotificationCenter 原生跨进程总线，发布者 object = 变体 bundle id、观察者按 object 过滤自收排除）——对端毫秒级收到推送、验证运行 config 后即时重置 UI 并提示重开（半路由无法判归属——接管后路由仍在只是换了主人）；未收到通知的脱节路径由健康监测 30s 不变式对账兜底（见下）。

**端口归一化（三层防御）**：config.json 可能残留对端变体默认端口（历史污染 / 手动复制 / `defineConfig` 异步 backfill 覆盖），需在多个层面修正：

- **Rust 权威层**（`core::correct_variant_ports`）：`set_proxy_enabled` 命令入口 + `read_run_params`（reconnect 直读 config.json）处用 `cfg!(debug_assertions)` 静默修正——`cfg!` 与 Tauri bundle identifier 在常规 `tauri dev` / `tauri build` 工作流中一致（debug 构建自动追加 `.dev`；`tauri build --debug` 是例外，见 dev 退出钩子说明），是变体判定的权威源
- **前端结构层**（`config.ts` 模块级 watch）：app 启动即注册（非 composable 内延后），`flush: 'sync'` 确保 `defineConfig` backfill 回填错误端口时在同一同步栈内即时修正，消除 backfill 到修正之间的窗口
- **磁盘层**：前端 normalizer 修正后经 defineConfig 300ms 防抖持久化，后续 config.json 自动修正

**idle 不占 TUN**：Voidnix mihomo 常驻 idle 时 TUN 空闲，不影响切到其他代理软件，仅开代理（active）时独占；但 idle 仍占 mixed-port/controller 端口，端口相同会与其他代理工具冲突（见下）。

### 冲突处理（三层）

与 Clash Verge / Mihomo Party / ClashX 等其他代理工具共存时，端口（7890/9090 行业默认）与 TUN（系统独占）会冲突。三层处理把「静默强杀别人 + 笼统失败」变为「探测识别 + 明确反馈 + 用户决策」：

**第一层 · 端口预探测**（install 前，免提权）：`port_occupant` 经 `lsof -iTCP:<port> -sTCP:LISTEN` 查 mixed-port/controller 占用者。被**别的程序**占 → 直接报错（`7890 端口被 mihomo（PID 1234）占用，请先关闭它或在设置中修改 Voidnix 端口`），不进 osascript 不强杀。

**第二层 · fatal 回收 + 循环抑制**（install 脚本内，同一提权 session）：bootstrap 后 `curl` 轮询验 controller /version（secret 匹配，0.2s 间隔 ×10，首次成功即 break）——mihomo 绑定端口失败时**不退出**（降级运行无监听），`pgrep` 误判成功；controller API 健康检查才能识别降级实例。检测到不可用则在**同一提权 session** 内 `bootout` + 删 plist——从根源消除 KeepAlive 反复拉起刷日志，一次提权完成「装 + 验证 + 失败回收」。`ThrottleInterval=30` 与 KeepAlive 配合进一步降低极端情况下拉起频率。条件 kill（有匹配 pid 才 sleep 1）+ curl 轮询替代固定 sleep，首次安装从 ~4s 降至 ~1s。install 返回前再从 Voidnix 进程 `wait_ready` 复验 controller（curl 在 osascript root shell，与 Voidnix 的 reqwest 不同执行上下文；mihomo 刚 bootstrap 后 providers/geo 初始化有短暂抖动窗口，root shell curl 命中不代表本进程首次连接必达，wait_ready 用同一 CONTROLLER client 确认连接就绪为紧随的 reload 铺路）。

**第三层 · 启动失败诊断**（install 脚本报 fatal 或 wait_ready 超时后，免提权）：`diagnose_launch_failure` 读 `mihomo.log` 尾部识别已知错误模式（`address already in use` / TUN `file exists`）+ 再跑一次 `lsof` 查端口占用者，拼成可操作提示（`TUN 网卡或路由被其他代理工具占用`），而非笼统的「启动失败」。

**热重载路径 TUN 冲突防护**（三层）：(1) **路由预检**（`tun_route_conflict`，start_core 前置）：`netstat -rn` 检测 TUN auto-route 路由——老版半路由 `0/1` + `128/1` 与新版路由树分解 `1` + `2/7` + … + `128.0/1`（避开 0.0.0.0/8）两代风格均识别，存在则先尝试 dev/prod 让渡（见上），让渡不成（第三方占用）直接拒绝。(2) **同步 TUN 验证**（`verify_tun_active`，热重载后 200ms）：mihomo PUT /configs 返回 204 不代表 TUN 创建成功（别的工具占路由时静默失败），读 mihomo.log 新增行检测 TUN/route error。start_core 和 proxy_reconnect 均**同步调用**（失败时即时回滚 idle config 清理 mihomo 状态，避免遗留 broken active config 致 controller 无响应、后续重开走 osascript 重装）。(3) 预检漏过 + verify 也漏过时，健康监测 30s 探针兜底。用户侧纪律：勿同时开两个 TUN 代理工具（Voidnix 自家 dev/prod 变体间除外，自动让渡）。

### 进程管理

mihomo 生命周期由 launchd 托管（KeepAlive 保活），无裸进程 spawn/kill。binary 升级/卸载走 **`tun::uninstall_launchdaemon`**（提权 bootout + 删 plist）。

**手动内核操作**（设置子视图「系统」组，daemon 已装才展示）：

- **重启内核**（`proxy_restart_core` → `lifecycle::restart_core`）：提权 `launchctl kickstart -k` 原子 kill + 立即拉起（绕过 ThrottleInterval；kickstart 失败回退 bootstrap 拉起已装 plist）——核心假死/controller 失联时的硬重启，与 `proxy_reconnect`（免提权热重载软重启）相对。**可取消提权不预先变更状态**：kickstart 前不 emit/不停流/不动 enabled，用户取消密码框即原状返回（进程未动）；停流移到 kickstart 成功后（连接随进程死，仅清注册残留）。入口作废健康监测与 stop 释放重试（弹框+wait_ready+reload 长窗口防旧监测 tick reset 打掉 enabled / 陈旧重试误释放），取消路径 ensure_monitor 恢复、成功路径由共用启用尾部 `enable_active` 重建。重启后 mihomo 加载启动配置（恒 idle）；之前 enabled 则先做 start_core 同款 TUN 路由预检/让渡（重启死窗口期间对端变体可能抢占 auto-route）再热重载 active 恢复（`enable_active`：verify 窗口守卫 + 热重载 + 同步 TUN 验证失败回滚 idle + run_params 落栈 + enabled 置位 + 监测）；失败路径 `reset_state` 复位且 **tun_active 如实反映进程死活**（kickstart 后进程常驻跑 idle，谎报 false 会让更新核心跳过卸载静默不生效）。idle 重启路径把 `read_run_params` 回退参数回写 run_params（否则 controller 凭证/订阅切换此后全部 no-op）。恢复后 emit `proxy-enabled:true` 驱动前端刷新节点列表与流量流
- **停止内核**（`proxy_stop_core`）：提权 bootout + 删 plist（进程退出、开机自启移除），核心文件与订阅配置保留（区别于「完全卸载」删全部运行文件；区别于「关闭代理」热重载 idle 进程常驻）。下次开代理走 install 路径重新安装（再提权一次）。**停止意图先行**：提权前作废乐观释放重试（`release_gen` 自增）+ 作废健康监测 + 停流（弹框可 >60s，窗口内监测 tick reset_dead_state 会把状态打掉；用户随后取消弹框时 mihomo 实际仍在跑 active config 而 UI 已全显示关）；取消提权时 ensure_monitor 恢复看护、enabled 未动原状返回。成功后先清 `run_params` 再 `reset_stopped_state` 复位（清 enabled/tun_active + 停监测/流 + emit false + 刷新菜单，与 `reset_dead_state` 共用基元、不发错误通知）

**active config（`config-active.yaml`）** 含 **`tun`**（system stack + dns-hijack + auto-route）+ **`dns`**（fake-ip）段；`config.yaml` 是 mihomo 启动配置，恒 idle、永不含 TUN 段。stack 选 system（非 gvisor）：走 macOS 原生 utun + 内核 TCP 栈，gvisor 用户态栈在连接风暴 + 批量超时失败时会泄漏 dial goroutine 进入 busy-loop（睡眠唤醒后数十 App 重连触发，CPU 卡 100% 不自愈），system 将连接管理交还内核从根上消除该泄漏。

### osascript 期间双抑制

**`elevate::run_admin_shell`** 调用期间双抑制：

- **`click_monitor::suppress`**：暂停 click-outside（SecurityAgent 授权框在主窗口外，用户点击输密码/确认会被判为 click-outside 触发 hideWindow）
- **置位 `focus::OSASCRIPT_RUNNING`**：授权完成 SecurityAgent 关闭后 shell 命令仍跑 2-3s，frontmost 已还给原 app 但 is_app_active 仍返 true 抑制 blur hide
- 收尾在主线程 make_key 恢复 panel 焦点 + 清 flag

### launchd 常驻 + 热重载 active/idle（日常零提权）

osascript 每次提权都弹系统密码框。launchd 托管把提权收敛到「**首次安装 plist 一次**」，之后进程永驻、开关走热重载：

- **首次开代理**：`start_core` **TUN 路由预检**（对端变体占用则让渡接管，第三方则直接拒绝）→ `ensure_root_mihomo` 检测 plist 未装 → `install_launchdaemon`（提权 1 次：端口预探测 + 只杀自己的旧 mihomo + 装 plist + bootstrap，mihomo 启动跑 idle config）→ 热重载 active config → **同步 TUN 验证**（失败时回滚 idle config）
- **关代理**：`stop_core` 先写 **idle config.yaml** 到磁盘（即使 controller 卡住，mihomo 重启后自动加载 idle），再短超时（3s）单次热重载。成功则 TUN 即时释放；失败 + mihomo 在跑时**乐观返回成功**（UI 即时显示关闭），后台异步重试释放 TUN（全部失败才 toast）；失败 + mihomo 已死则视为已关闭。**进程保留**（launchd 继续托管），可 `proxy_reconnect` 重试
- **再开代理 / 开机后首次**：`ensure_root_mihomo` 命中「plist 已装」→ controller 可达则直接复用，不可达则等 launchd 拉起（KeepAlive）→ 热重载 active config，**免提权**

**效果**：密码从「每次开关 / 开机后首次都要弹」→「首次安装 1 次，之后日常开关 0 次」（仅重启/停止内核、更新内核、完全卸载等手动系统操作再提权）。

**代价**：mihomo 进程永久常驻（idle ~50MB，不代理流量，用户无感；idle 不占 TUN，与其他代理软件共存）。

### app 启动复用

app 启动时 **`reconnect_root_mihomo`** 检测 launchd 托管的 mihomo（按 binary 路径 ps 查）：

- 先 **`GET /version`** 验 secret——匹配后 **`GET /configs`** 按运行 config 的 `tun.enable` 分流：
  - **active**（app 退出前开着、launchd 保活至今）→ **恢复 `enabled` + `run_params` + 重启健康监测 + emit `proxy-enabled:true`** 同步前端/菜单，并异步拉取当前节点名填充菜单节点快照（与开启路径对齐，best-effort）——常驻设计的意图是 app 退出不影响代理，重启 app 静默切直连等于无提示的流量裸奔（mode 以运行 config 为权威）。前端挂载时再查一次 `is_proxy_enabled` 兜底（reconnect 在 Rust setup 异步跑，可能晚于模块预加载，emit 时面板未挂载会丢失）
  - **idle** → 热重载 idle 幂等复位直通，成功才标记 `tun_active` + 设 `run_params`（子视图诊断只需 controller 可达，不依赖代理开启）
- secret 不匹配（401 = 不可控，如旧 osascript 残留）**不提权清理**（避免 app 启动弹窗），下次开代理时 `install_launchdaemon` 会清理本端路径的 mihomo 实例并接管

### `ensure_root_mihomo` 三分支信任

**`ensure_root_mihomo`** 确保可信的 mihomo 在跑，按优先级：

1. **controller 可达 + secret 匹配** → 复用（reconnect 成功 / 本 session 已开），置 `tun_active`，免提权
2. **plist 已装但 controller 不可达**（开机后/崩溃重启中）→ `wait_ready` 等 launchd 拉起（KeepAlive），免提权；等不到（plist 损坏/加载失败）回退 3
3. **plist 未装** → `install_launchdaemon` 提权一次（清理本端路径的 mihomo 实例 + 装 plist + bootstrap）

mihomo 输出重定向到 **mihomo.log**（启动失败可查日志）。

> 历史上有过 user 模式（系统代理）+ TUN 模式双选；因 user 模式仅覆盖遵守系统代理的应用（命令行/Docker/部分原生应用不走代理）非完整代理，已移除，统一为 TUN。早期 TUN 经 osascript 每次提权 spawn/kill 裸进程，密码框频繁；现改为 launchd 托管，提权收敛到首次安装一次。

## 健康监测 + 自动热重载恢复

root mihomo 常驻但进程可能因出站失效/接口抖动/异常退出而「假死」——内存状态（enabled/tun_active）与实际脱节：UI 仍显示已开启，用户靠测速才发现全超时；历史上关闭重开还因热重载失败需两次提权重启进程，launchd 托管后虽免提权，仍需手动操作且中断代理。

### 监测机制

`start_core` 成功后 spawn 健康监测 task（**`ensure_monitor`**，幂等），**单频 30s 循环两职**：

- **不变式对账**：读运行 config 的 `tun.enable`，`enabled=true` 但 tun.enable=false = 状态脱节（核心崩溃后 KeepAlive 重启进 idle / 外部持 secret 改动配置 / 让渡未及通知），流量实际直通——复位 + 通用提示。controller/测速探针对此无感（idle config 仍含全部节点），半路由也无感（接管后路由仍在只是换了主人），读运行 config 才能识别
- **出站探针**（`probe_health` = controller GET /version 可达 + 当前主 selector 节点 delay test 出站可达），**连续 2 轮异常**（容忍单次抖动）才动作
- **代际退出**（`monitor_gen` 计数）：stop/reset 自增代际使在跑 task 失配即退、`ensure_monitor` 按「当前代际已有 task」幂等跳过——共享 bool 标志下旧 task 醒来会读到新 task 置位的 true 而「复活」（stop 后 30s 内重开 → 双 monitor 并存，重复探针/恢复/toast）

**脱节检测的事件化分层**：能拿到事件源的直接推送——让渡经 macOS 分布式通知即时对账（精确文案「被另一版本接管」）；stop 后台释放重试与重开的竞态在源头消灭（`release_gen` 代际，start_core 入口自增使挂起重试自弃）；其余无事件源的路径（核心重启/外部改动）由上述 30s 对账兜底（通用文案「TUN 未生效」）。无常驻高频轮询。

### 恢复动作

- **进程已退出**（`!root_mihomo_running`）或 controller 不可达 → **`reset_dead_state`**：复位 enabled/tun_active 两标志 + `invalidate_monitor`（监测代际失效）+ `StreamRegistry::cancel_all` 停流 + emit `proxy-enabled:false` + emit `proxy-status{kind:error}`（前端状态栏提醒 + 开启项红色提示）+ menubar refresh（更新勾选态、撤下节点子菜单）。**不自动提权重启**（避免突兀弹密码框），由用户手动重新开启
- **进程在 + controller 在 但出站死** → **免提权热重载 active config**（`reload_config_yaml`，PUT /configs 让 mihomo 重建 TUN 栈/连接池/接口绑定，对症「重启就好」）；热重载失败 emit `proxy-status{kind:error}` 通知，下轮重试
- **状态脱节 / 被对端变体接管**（enabled 但运行 config `tun.enable=false`）→ `reset_dead_state`——本端 mihomo 已被热重载 idle 或核心重启回退 idle，流量实际直通。让渡路径经分布式通知即时发现（文案「TUN 已被另一版本 Voidnix 接管」），其余路径由 30s 对账发现（文案「代理已断开（TUN 未生效）」）

### 手动重连

用户亦可手动触发 **`proxy_reconnect`**（免提权软重启，UI 开启项「重连」按钮）：进程在 + controller 可达时一键热重载 active config——launchd 托管下关闭重开虽免提权，但热重启更快且不中断代理。进程已退出则报错提示需关闭重开（重开走 `ensure_root_mihomo`，必要时重新安装提权）。

`stop_core` 经 `invalidate_monitor` 停监测（用户主动关闭无需监测）。

## 订阅合并（subscription.rs）

### 单激活模型

同一时刻仅一个订阅生效——前端 `config.activeSubscriptionId` 标记激活订阅，`build_run_config` 仅读取 `subs/<active_sub_id>.yaml` 参与合并，未激活订阅的 YAML 仅缓存待激活。节点列表只呈现激活订阅的节点，避免多订阅节点/分组混杂。

激活订阅 id 经显式命令（`set_proxy_enabled` / `proxy_set_active_subscription` / `proxy_remove_subscription`）传入 Rust 的 `RunParams.active_sub_id`，**不读 config.json**（reconnect/restart 的 `read_run_params` 回退读盘是例外）——规避前端持久化 300ms 防抖窗口内 Rust 读到旧值的竞态。前端 normalizer watch 保证 `activeSubscriptionId` 始终指向有效 id（失效回退首项）。

### 合并规则

**`merge_yaml(texts, params)`**（纯函数）：

- 多文本 **proxies** 按 name 去重拼接（单激活模型下通常仅 1 份，去重作单订阅内重名防御）
- **proxy-groups / rules** 取首个非空文本，否则自动生成（groups 为 `节点选择` select + `自动选择` url-test；rules 为 default_rules——`GEOSITE,private` + 六段私有 IP-CIDR 直连 + `GEOSITE,cn` 先于 `GEOIP,CN` + `MATCH,节点选择` 兜底，见源码注释口径）
- **rules 统一前置多媒体直连**：订阅自带 rules 与 default_rules 最终都在序列最前插入 5 条腾讯多媒体 `DOMAIN-SUFFIX,DIRECT`（qq.com.cn/qpic.cn/qlogo.cn/wechat.com/servicewechat.com），防纯 IP 访问被 MATCH 兜底送代理

订阅自带顶层字段被丢弃（仅取 proxies/groups/rules）。

### 全局性能开关（恒注入）

框架恒注入以下全局性能开关（订阅自带顶层字段被丢弃，故这些开关必须由框架注入而非依赖订阅）：

- **`unified-delay: true`**：测速扣除 DNS+TCP+TLS+协议握手耗时，只留 HTTP RTT，对齐 Clash Verge Rev / Mihomo Party 等默认——缺失此项致 ANYTLS 等 TLS 协议握手 300-600ms 被计入延迟，数值偏高一个数量级
- **`tcp-concurrent`**：多 IP 节点并发建连取最快
- **`keep-alive-interval: 30`**：连接保活，降重复握手与测速波动

### 测速 URL 强制覆盖

订阅自带的测速型分组（`url-test` / `fallback` / `load-balance`）的 **`url`** 一律覆盖为 `https://cp.cloudflare.com/generate_204`：

- mihomo 自警告 HTTP 测速 URL 会被机场/ISP 劫持（"hijacking test addresses, using HTTP may result in failed tests"），实测致测速失败/数值偏高 3-4 倍
- HTTPS 不被劫持
- cp.cloudflare.com 国内 DNS 解析得真实 Cloudflare IP 不污染，海外 anycast 延迟最低

interval/tolerance/lazy 等其他字段保留订阅原值。

### DNS 配置

- **nameserver**：国内直连（223.5.5.5/119.29.29.29，fake-ip 查询 + DIRECT 流量真实解析均走此，国内 DNS 对常见海外域名如 apple.com 返回正确 IP）
- **`proxy-server-nameserver`**：节点域名专用，保证 TUN 排除路由可靠添加防回环
- **不配 fallback/fallback-filter**：海外 DoH 在 TUN 下经代理，DIRECT 海外域名解析会串行等待 fallback（实测 apple.com couldn't find ip），是 active 比 idle 测速慢一个数量级的根因；被污染域名走代理远程解析，不依赖本地 DNS
- **不开启 fake-ip 持久化**：`store-fake-ip` 属 `profile` 段（放 `dns` 下会被 yaml 非严格解析静默忽略）；开启后 pool 的 `Size` 失效（无上限记录全部映射）并逐域名写 cache.db，而 `fake-ip-ttl` 默认 1s、核心重启后应用会快速重解析，收益低于成本，故显式不注入

config 含 **`geox-url`**（geoip/geosite 镜像 URL，国内直连 GitHub 不可达致 mihomo 下载 EOF）。

订阅内容存 **`subs/<id>.yaml`**（Clash YAML 原文或通用格式转译产物，均为合法 YAML），`build_run_config` 启动时读取合并。

### 订阅拉取与热重载

- 订阅拉取走 **`http::client()`**（SSRF 校验 + Clash UA `clash.meta/v1.19.27` 优先要 YAML），同时解析响应头 **`subscription-userinfo`** 的 `expire` 字段（unix 秒，Clash 生态通用的订阅到期约定）回填前端 `expiresAt`（缺失 = 订阅方未提供，展示省略）。拉取后先做 **HTML 错误页识别**（正文以 `<!doctype html` / `<html` 起首 → 明确报「订阅返回网页内容，链接可能已失效、需要登录或拒绝当前 UA」，不再落进笼统的「格式不识别」）；再经 **`normalize_subscription`** 归一化：YAML 有节点原样通过；通用格式（base64/链接列表）转 YAML；都失败明确报错——杜绝通用格式被 YAML 解析器当纯量吞掉产出「0 节点」假成功。转换结果落盘 `subs/<id>.yaml`，后续合并无特殊分支。**转换统计可观测**：`convert_to_yaml` 返回 `{yaml, skipped}`，`SubUpdateResult` 透出 `skipped`，前端 toast 在 `skipped>0` 时显示「已更新 N 个节点（跳过 M 行不支持的协议）」——部分成功不再静默丢弃
- 更新入口两个（编辑弹窗保存 / 订阅行右键·Cmd+Enter 动作面板「更新」项），共用 `proxy_update_subscription` 命令（返回 `{count, expire, skipped}`）；面板更新单飞（任一更新中更新项禁用）
- **自动更新**（前端模块级，`subscriptions.ts`）：设置项 `autoUpdateEnabled`（开关）+ `autoUpdateIntervalHours`（间隔档位 1/6/12/24/72 小时，设置页 select）；配置回填后立即检查 + 每小时复查（复查频率与间隔解耦，间隔由阈值表达），`updatedAt` 超过间隔（或从未拉取成功）且配置了 URL 的订阅串行静默拉取（失败除 console 外落订阅元数据 `lastError`：订阅行显示红色「自动更新失败」、悬停可见原因，成功拉取即清除——后台静默路径的失效必须可发现，每小时复查自愈离线场景；核心未运行时 Rust 侧 reload 为安全空操作）。设置变化即时生效（watch 触发按新阈值复查）；关闭开关后循环内逐轮短路止血。手动/自动并发无协调——命令幂等，最坏重复拉取一次
- 订阅被更新后 Rust emit **`proxy-subscription-updated`(id)**（不区分激活/非激活，前端按当前激活 id 过滤）：激活订阅更新后清乐观选中与测速缓存并重载节点列表；二级界面操作期间主视图已停用，事件只置脏不后台请求，回到主视图 `onActivated` 统一重载（一次请求）
- 切换激活订阅 / 增删订阅触发 **`reload_running_config`**（按 enabled/idle 自适应重载）：重建运行配置（enabled → `config-active.yaml`，idle → `config.yaml`）后 `PUT /configs {path}` 让 mihomo 原生热重载（root 进程常驻，免重启免再提权）。激活订阅切换即整体替换节点列表（清空乐观选中与测速缓存）。热重载完成后 Rust emit **`proxy-active-subscription-changed`(id)**：前端 config watch 的立即 `loadProxies` 与 reload 并发、GET 可能先于新配置生效返回旧节点，前端在该事件后再拉一次节点列表与详情（删非激活订阅且 `run_params` 已知时激活项未变，不 emit）

## mihomo controller 转发（controller.rs）

独立 reqwest 客户端（不经 `http::client()` 的 SSRF 防护——controller 固定 127.0.0.1 本地回环）。路径段经 **`urlencoding::encode`**（支持 emoji 分组名）。

**REST 端点**：

- `GET /proxies`（节点列表）
- `PUT /proxies/{group}`（选节点）
- `GET /proxies/{name}/delay`（单节点测速；流式批量测速 `proxy_test_group_delay_stream` 与健康探针 `probe_health` 均复用此端点，替代批量端点 `/group/{group}/delay`——后者需等全组结算一次返回，被死节点拖累；批量测速同时在飞请求上限 10，对齐 mihomo healthcheck 并发度，防大订阅瞬间打出数百出站握手）
- `PATCH /configs`（切模式）
- `PUT /configs {path}`（热重载配置，**最多尝试 3 次、间隔 300ms**——install 路径 mihomo 刚 bootstrap 首次连接撞初始化抖动窗口时自愈；HTTP 错误码不重试）
- `GET /rules`（分流规则只读快照）

## 连接 / 流量 / 规则 / 日志（诊断，stream.rs）

mihomo controller 的 WS 流式端点（`/traffic` `/connections` `/logs`）经 Rust 桥接 + **`tauri::ipc::Channel<T>`** 推前端（与 agent Channel 同范式）；`/rules` 走 controller REST。

### 流生命周期

**`StreamRegistry`**（仿 agent `SessionRegistry`，`CancellationToken` 注册中心）管理流生命周期：

- 前端按需开（进视图传 Channel）、离开调 `proxy_stop_stream`
- `stop_core` / `reset_dead_state` 调 **`cancel_all`** 兜底（关代理/进程退出时停所有 WS，免 idle 残留空转）
- WS 鉴权用 **`?token={secret}`** query（mihomo 支持，bearer 不适用于 WS Upgrade）
- 三条流均本地回环，连接失败静默退出（前端可见时才开，无感重开）

前端子视图经 KeepAlive 缓存（activate/deactivate 而非重挂载），流生命周期绑 `onActivated`/`onDeactivated`：切走即停 WS、切回即重开（避免不可见时空转）。

### 四类诊断数据

- **流量**（`/traffic`，每秒 `{ up, down }` bytes/s）：主界面视图顶部实时流量面板展示（数值 + 60s 速率曲线），代理开关驱动（前端开/停）
- **连接**（`/connections?interval=500`，完整快照含 connections 数组 + 累计总量）：子视图实时列表，搜索 host/进程/IP
- **规则**（`/rules`，`{ rules: [{ type, payload, proxy }] }`）：子视图只读列表，支持规则/策略搜索
- **日志**（`/logs`，`{ type, payload }`，WS `level=debug` 拉取 mihomo 产出的全部级别；config `log-level=info` 故实际为 info+）：子视图实时流，前端上限 500 行超出头部丢弃，按 type 着色（error red / warning yellow / debug muted），搜索过滤 payload，贴底自动滚（用户上滚查历史时不打断）

## 聚合菜单栏贡献（menu.rs）

向框架统一菜单栏托盘（`runtime/menubar.rs`，`public/bar_icon.png` 模板图）贡献——极简 + 唯一（菜单只承载连接开关与订阅/节点快切，配置类控制仍在扩展视图）。显隐由设置项 `menubarVisible`（config 子视图「在菜单栏中显示」开关）控制：watch 经 **`set_proxy_menubar_visible`** 同步 Rust `ProxyState.menubar_visible`，开启即常显（不随连接状态显隐），关闭时 `build` 返回空、贡献段从菜单消失——替代原「已连接才显示」逻辑（托盘图标常驻，见框架菜单栏节）。`setup` 内 **`menubar::register`** 声明 `build`/`on_event`，状态变更后 **`menubar::refresh`** 重建。

**贡献项**：

- **打开扩展**（Item，点击打开代理视图）
- **更新内核（vX）**（Item，仅核心有新版时出现；数据源 `ProxyState.core_update`，由启动静默检查与视图内 `proxy_check_update` 写入，点击打开代理视图走更新按钮——更新含提权停内核，不从菜单直接发起）
- **订阅：<当前订阅名>**（Submenu，仅**有节点的**订阅 ≥2 时出现）：数据源 `ProxyState.menu_state`——前端 config watch（`index.ts`，回填完成后首同步）经 **`proxy_sync_menu_state`** 推送 `{id,name,proxyCount}` + 激活 id，菜单读内存，不再直读 config.json（落盘有 300ms 防抖，切换订阅后直读会展示旧激活项；启动早期前端未同步时回退读盘）。仅渲染 `proxyCount>0` 的订阅——订阅行对空订阅的回车语义是打开编辑，菜单不提供绕过该守卫的激活入口；激活项被过滤（空草稿）时标签回退「订阅」、无勾选。点击**经事件回前端执行**（`proxy-menubar-set-active-sub`，`index.ts` 模块级常驻监听）——config 单一真相源在前端：reactive deep-watch 全量落盘，Rust 直写 config.json 会被前端下次落盘静默覆盖且前端 watch 不触发；前端经 `subscriptions.ts::activateSubscription`（与订阅二级界面共用，校验存在性/非空/已激活）写 config + 调 `proxy_set_active_subscription`，useProxyPanel 的 watch 据此失效并在热重载完成事件后重载节点列表
- **节点：<当前节点名>**（Submenu，仅已连接时出现）：数据源 `ProxyState.node_menu` 快照（主分组名 + 节点列表 + 当前选中，`refresh_proxy_menu` 拉 `/proxies` 经 `parse_node_menu` 填充），CheckItem 勾选态 = 快照 `now`。点击**Rust 直接 `controller::select_proxy`**（节点选择是 mihomo 运行态，不经前端 config；持久化由内核 `store-selected` cache.db 承担）→ 刷新菜单快照 → emit `proxy-node-selected` 通知前端（useProxyPanel 乐观标记 + 重拉节点列表；面板未打开时无监听，打开时 onMounted 全量拉取，无陈旧窗口）。节点项 id 用「代次:索引」（`proxy_node:<generation>:<i>`）——`refresh_proxy_menu` 每次替换快照自增代次；框架只跳过 NSMenu 重建、不阻止后台刷新替换快照，点击时校验代次与当前快照一致，菜单打开期间快照被自动更新等替换后旧菜单项点击被丢弃而非选错节点。emit `proxy-node-selected` 的 payload 为**节点名字符串**（前端 `listen<string>`）
- **连接状态**（CheckItem，位于两个子菜单**之上**——开关是主操作。勾选态反映 enabled，点击切换连接；未连接为「开启代理」、已连接为「已连接」。当前节点不单列状态行，由节点子菜单标签「节点：<名>」承载）

点击切换的两条路径：

- **断开**（已连接时点）：`stop_core` 热重载 idle 断开代理，emit `proxy-enabled:false` 同步视图 + refresh 更新勾选态与 label
- **连接**（未连接时点）：门槛校验（`tun_confirmed` 已确认首启告知 + `core_status().downloaded` 核心就绪 + `read_run_params` 可构造参数）通过则 `start_core` 直连（与 `set_proxy_enabled` 开启路径对齐：start → refresh → emit → 拉节点名），任一不满足回退 `open_extension` 打开扩展走完整流程（下载按钮/告知弹窗/secret 生成都在前端视图，菜单不绕过知情确认）（点击后 macOS 按系统惯例关闭整树菜单，macOS 原生 item 无「保持打开」机制）

「节点」子菜单标签（当前节点名）与列表由 **`refresh_proxy_menu`** 异步拉 `controller::get_proxies` → `parse_node_menu`（取主 selector 的 `now` + `all`）填充缓存（`ProxyState.node_menu`）；`set_proxy_enabled` / `proxy_select_proxy` / `proxy_update_subscription` / `proxy_remove_subscription` / `proxy_set_active_subscription` 五个命令入口在调用后 spawn 刷新（`reload_running_config` 本身不触发）。菜单栏贡献段隐藏时 `refresh_proxy_menu` 直接跳过（无消费者，不拉 `/proxies` 不重建），`set_proxy_menubar_visible` 开启时补一次刷新。订阅子菜单数据常态不在磁盘读取路径上（仅前端首同步前回退读盘）：前端 config 变化经 `proxy_sync_menu_state` 实时同步并触发 `menubar::refresh`。其余控制（模式切换/测速）仍在扩展视图。

## 命令（25 个）

- **启停**：`set_proxy_enabled`（总入口，传 `active_sub_id` 指定激活订阅；机制见「运行模式」）/ `is_proxy_enabled` / `set_proxy_menubar_visible`（菜单栏贡献段常显开关，config watch 同步）/ `proxy_restart_core`（提权硬重启，见「进程管理」）/ `proxy_stop_core`（停止内核 + 移除 daemon 托管，见「进程管理」）/ `proxy_uninstall`（完全卸载，见「首次启用确认 + 完全卸载」）
- **核心**：`proxy_core_status` / `proxy_ensure_core`（版本查询 / 运行时按需下载）
- **升级**：`proxy_check_update` / `proxy_update_core`（比对 latest / 停代理 + 删旧 + 重下 + 恢复）
- **订阅**：`proxy_update_subscription`（拉取 + 解析到期 + 热重载 + emit `proxy-subscription-updated`，返回 `{count, expire, skipped}`）/ `proxy_remove_subscription`（删 + 切新激活 + 热重载，传 `new_active_sub_id`）/ `proxy_set_active_subscription`（切激活 + 热重载，完成后 emit `proxy-active-subscription-changed`）/ `proxy_sync_menu_state`（前端 config watch 推送订阅快照 + 激活 id 到 `ProxyState.menu_state`，见菜单栏节）
- **节点与测速**：`proxy_get_proxies` / `proxy_node_details`（读订阅 YAML 逐节点提取传输层详情，见节点分组节）/ `proxy_select_proxy` / `proxy_test_group_delay_stream`（流式并发单节点测速，见 controller 节）
- **模式**：`proxy_set_mode`（controller 转发；切模式后回写 run_params 防重启回退，未变跳过 + emit 同步前端）
- **重连**：`proxy_reconnect`（免提权热重载软重启，见「手动重连」）
- **诊断流**：`proxy_traffic_stream` / `proxy_connections_stream` / `proxy_logs_stream`（开 WS 流经 Channel 推前端；无 controller 凭证时静默返回不 spawn，核心已退出但凭证仍在时由 WS 连接失败静默退出，前端显示对应空态）
- **诊断控制**：`proxy_stop_stream`（StreamRegistry 停指定流）/ `proxy_get_rules`（只读规则快照，未运行返回空）

## 文件布局

`~/Library/Application Support/<bundle-id>/extensions/proxy/`：

- **`config.json`** —— 扩展配置（mode/mixedPort/controllerPort/secret/subscriptions/activeSubscriptionId/tunConfirmed/menubarVisible/autoUpdateEnabled/autoUpdateIntervalHours）
- **`mihomo`** —— 运行时下载的核心 binary
- **`mihomo.version`** —— 已下载 binary 版本号（check_update 比对依据；update_core 删除触发重下）
- **`config.yaml`** —— mihomo 启动配置（**恒 idle**，永不含 TUN 段——崩溃后 launchd 重启只加载 idle，避免循环崩溃）
- **`config-active.yaml`** —— active 运行配置（含 TUN 段），仅经 PUT /configs 热重载加载，不作为启动配置
- **`subs/<id>.yaml`** —— 各订阅 Clash YAML（原文，或通用格式经 `subconv` 转译后的产物）
- **`mihomo.log`** —— mihomo 运行日志（launchd 接管 stdout/stderr 写入，启动失败可查）。info 级别每连接一行且 launchd 只追加，**超 5MB 截断**（健康监测每 30s 轮巡 + stop_core；O_APPEND 继续写新 EOF，免重启）。截断前置条件是日志属主为当前用户——launchd 以 root 创建的 644 文件用户不可写，截断会静默失败（实测膨胀至 256MB），install/restart 提权脚本内 `chown` 修复属主。verify 窗口（快照 offset → verify_tun_active）期间监测跳过截断（`log_verify_window`）；诊断读日志走 **64KB 尾读窗口**（`read_log_tail`，快照后日志被截断时从头读窗口内新增行，不返回空）
- **`cache.db`** —— mihomo profile 缓存（`store-selected` 节点选择持久化；完全卸载时一并删除）
- **`mihomo-daemon.plist`** —— LaunchDaemon plist 临时副本（install 时生成，提权 cat 到 `/Library/LaunchDaemons/`）
- **`geoip.metadb` / `geosite.dat`** —— Geo 数据库（首次使用经 gh-proxy 镜像预下载，mihomo 加载含 GEOIP/GEOSITE 规则的 config 时需此文件）
