# archive（压缩 / 解压）

zip / 7z 压缩（系统垃圾 / 隐藏文件过滤、AES-256 密码）+ 多格式解压（RAR 含加密档、ISO 镜像）（包内预览、取消、Zip-Slip 防护）。

## 能力与入口

- **入口**：访达多选文件/文件夹 → `⌥F` →「压缩 / 解压」行（CustomEvent `archive-pending-input-path` 同页同步投递，全归档选区 → 解压模式、其余 → 压缩模式）；扩展内为单表单（同 video / image）：空态 `通用` 组 = 模式行（解压 / 压缩，默认解压）+ 文件行（**标题 = 当前模式，无副标题**；右侧「选择文件」）——解压 = 单选压缩包 / 压缩 = 多选文件与文件夹（同一 NSOpenPanel 混合可选、目录整树入包）。选完文件后清单进列表上方 `soft-card` 面板、参数组就地展开，列表焦点落在文件行（回车即主操作），行尾未选「选择文件」/ 已选「开始」，追加与清空归面板、处理中进度 + 取消归文件行尾；重新进入扩展即新会话（`fresh` 清空未处理清单，模式保留；处理中保留进度上下文）。模式行可就地切换：压缩 → 解压要求单个压缩包（否则 toast 拒绝并留在压缩），两模式复用同一份已选清单
- **压缩**（文件行 + 已选清单，见 [design.md](../design.md)「处理态」）：`通用` 模式行 + 文件行（**标题 = 压缩，无副标题**；行尾未选「选择文件」，已选「开始」，处理中 `BaseProgressGroup`（6px 条 + 固定百分比槽位，无分母走不定进度）+「取消」，完成闪满进度 600ms 后揭晓并关窗）；已选清单在 `soft-card` 面板（标题「已选文件」+ 数量 + 逐项「移除文件」+「清空」/「添加」；行区限高滚动，追加滚到新增行、替换回顶，处理中锁行操作）；`参数` 格式 ZIP/**7Z**（7z 走 sevenz-rust crate，LZMA2；**RAR 创建不可支持**——编码器专有，开源生态仅能解压；曾支持 TAR.GZ 已下线）+ 级别预设三档（最快=1 / 标准=6 / 最小=9，zip 映射 Deflated level / 7z 映射 LZMA2 preset，选择记忆到 config）+ 密码（AES-256，默认格式 ZIP；经弹窗两次输入设置——密码行回车亦可打开，不一致报错、均留空确定即清除，行尾按钮显「已设置/未加密」，不落盘）、`输出` 输出目录行（与 video / image 完全同构：标题「输出目录」+ 路径 /「与源文件相同」+「同目录」/「选择」；默认**源文件同目录**，会话级不落盘）+ 归档名称（行尾输入框占满剩余宽度；回车即压缩；自动名跟随来源 / 格式，用户改写后不再覆盖）、`过滤` 开关（系统垃圾 + 隐藏文件，**均不落盘**——每次新输入重置默认：垃圾过滤开 / 隐藏过滤关）；空态（无来源）只显示 `通用` 两行；失败统一 toast 并保留清单可重试；单文件根级直存（不包一层目录）、符号链接按链接条目保留（7z 无链接语义、按目标内容直存）；输出防覆盖（`名 2.zip` 递增）；过滤剔除——系统垃圾（`.DS_Store` / `__MACOSX/` / `._*` / `.Spotlight-V100` / `.fseventsd` / `.Trashes` / `.TemporaryItems` / `Thumbs.db` / `desktop.ini`）与隐藏条目（点开头组件，含 `.git`；默认关），`native/junk.rs` 纯函数
- **加密（AES-256）**：zip 写入 `with_aes_encryption`（目录条目不加密——Finder/bsdtar 兼容差），解压/预览走 `by_index_decrypt`；RAR 加密档（-p 内容加密无密码可列 / -hp 档头加密列表失败退化为已加密+空条目）经 unrar crate 解密，错密码在 unrar 层报 CRC 类错误、经前置加密探测统一映射「密码错误」；7z 写入 sevenz-rust `AesEncoderOptions`（**档头不加密**——条目名无密码可见，与 zip 语义一致），解压/预览同 crate 解密（bsdtar 无 `--passphrase` 传不了密码，故 7z 读路径全部走 sevenz-rust 原生而非 bsdtar）；密码缺失/错误分别报「需要密码」/「密码错误」（7z 空密码解密产垃圾流报 Corrupted，前置探测 AES coder 显式拦截映射文案）；密码只在请求体单次传递**不落盘**
- **解压**（同范式，三组：通用 / 输出 / 高级）：`通用` 模式行 + 文件行（**标题 = 解压，无副标题**；行尾未选「选择文件」/ 已选「开始」；处理中进度 + 取消同压缩）；包元信息（格式 / 条目数 / 大小 / 截断）展示在已选清单面板行（另有「清空」/「选择文件」替换单包）；`输出` 输出目录行（与 video / image 同构；默认**压缩包同目录**，副标题按共用文案显示「与源文件相同」，会话级不落盘）；「查看压缩包」= 流水线之外的跳转入口，收在 `高级` 组末位（回车进入 `entries` 二级界面）；加密包不在表单内展示密码输入行——点击「开始」弹窗输入密码（确定即直接解压，密码不落盘仅会话内复用；密码错误清空会话密码，下次解压重新弹窗）；zip / tar.gz / 7z / **rar（unrar crate：RarLab unRAR C++ 源码静态编译，支持 RAR3/RAR5 加密档解密；创建侧因 unRAR 许可禁止仍不可行）** 走 crate 直读；tar.bz2 / tar.xz / tar.zst / 裸 tar / **iso（iso9660 镜像；魔数 `CD001` 在 0x8001 偏移，format::detect 二次探测）** 走系统 bsdtar（Apple 定制 bsdtar 无 `--passphrase`，故 RAR 从 bsdtar 切至 unrar）；恒解压到 `<目标目录>/<压缩包名>/`（冲突递增），多顶层条目不喷洒用户目录；进度/取消/完成收尾同压缩（zip / tar.gz 走 crate 路径产出百分比；7z / rar 虽同为 crate 路径但无进度事件，与 bsdtar 一样无分母 → 不定进度条）
- **文件树二级界面**（`TreeView.vue`，subview `entries`）：扁平条目构建目录树（排序：目录在前、字典序；首层默认展开），紧凑单行（镜像 proxy 连接列表 p-3 text-xs 范式，目录行尾显直接子项数）；↑↓ 移动、→/回车展开、← 收起、文件行**回车开/关预览**（唯一通道；覆盖层与 clipboard 预览同结构——纯内容居中无信息栏，跟随高亮刷新，加密包带共享密码）；**顶部搜索栏可输入过滤**（命中节点平铺；disableSearchInput 扩展在 subview 中放开 readonly——MainView 通用规则，进入自动聚焦、离开清词）；条目多经 max-h + 内部滚动封顶

## 架构

```
native/
├── format.rs   # magic bytes 探测（PK\x03\x04 / Rar! / 7z¼¯' / gzip/xz/bz2/zstd 头 / ISO@0x8001）+ 扩展名兜底
├── junk.rs     # 垃圾过滤表（纯函数）
├── inspect.rs  # 列表：zip 随机访问 / tar.gz 顺序扫描 / bsdtar `tar -tf` 纯文件名（cap 5000）
├── preview.rs  # 单条目 ≤2MB 流读 + NUL 嗅探二进制 + 图片扩展名识别
├── extract.rs  # crate 路径逐 entry（Slip 校验 + 进度）与 bsdtar 路径（-- 操作数 + 可 kill）
├── compress.rs # walkdir 收集 → 过滤（垃圾/隐藏） → zip/7z 写出
├── sevenz.rs   # 7z 读路径（列表/解压/单条目读取 + AES 解密；写入在 compress.rs）
├── rar.rs      # RAR 读路径（unrar crate：加密档解密 + 密码文案映射；testdata/ 为官方 fixtures）
├── bsdtar.rs   # /usr/bin/tar 进程封装（.output() / 断管限流读 / try_wait 轮询取消）
├── job.rs      # 单飞任务槽 + CancellationToken + Channel 单投递
└── mod.rs      # 命令：archive_inspect / archive_preview / archive_extract / archive_compress / archive_cancel
```

## 安全边界

- **Zip-Slip**：zip / tar crate 路径统一用自实现 `sanitize_rel`（拒 ParentDir / RootDir / 绝对路径）判定；zip 9 起 `enclosed_name()` 只剥离绝对路径前缀而非拒绝，不再作为安全门。符号链接目标必须为包内相对路径（绝对或 `..` 一律拒）。恶意条目不中断任务，`skippedUnsafe` 计数回传 UI 提示（列表层以原始名展示逃逸条目）
- **bsdtar 选项注入**：条目名一律经 `--` 操作数传递（`-` 开头的恶意条目名不可能被解析为 tar 选项）；libarchive 自身默认拒绝绝对路径与 `..` 逃逸
- **bsdtar 名称转义**：不设 `LC_ALL=C`（C locale 会把中文文件名转义为 `\345...` 八进制），列表层剥 `./` 前缀归一
- **TCC**：输出目录默认源文件/压缩包同目录，另选恒经 `pick_directory`（用户选择即授权）；压缩输出路径在 Rust 侧防覆盖递增，不覆盖既有文件
- **spawn 纪律**：bsdtar 一次性任务 `.output()` 收尾；流式读满上限 / 取消时先断管或 kill 子进程，再 `wait()` 回收

## 取消与事件

完成收尾（窗口可见时）会先收起 `entries` 子视图再关窗——否则条目数据清空后的陈旧屏会被最近使用恢复成空条目树；后台完成保留现场（隐藏窗口上回焦搜索框有自我激活风险）。

`archive_extract` / `archive_compress` 共用单飞任务槽（`job::begin/end/cancel`，join 错误也 `end` 防 BUSY 泄漏）；crate 路径逐 entry 检查 CancellationToken，bsdtar 解压 `try_wait` 轮询并 kill 子进程（bsdtar 无分母不产出 progress）。事件经本次 invoke 的 Channel 单投递；任务状态随视图会话（KeepAlive）保留，不跨视图重挂载 / 页面重载恢复。

## 配置

`level`（压缩等级，主表单选择即记忆）。压缩 / 解压目录**均不落盘**——默认源文件 / 压缩包同目录，会话内可另选可重置。格式与过滤开关**不落盘**——每次新输入重置默认（zip / 垃圾过滤开 / 隐藏过滤关）；参数不随「添加」清单项重置。

## 测试

- Rust 内联：magic bytes 探测、垃圾过滤、**恶意 zip 往返**（`../evil`、绝对路径、逃逸符号链接全部拦截且不影响正常条目）、选择性解压子树、zip 压缩往返（垃圾过滤生效 + 单文件根条目名 + 符号链接保留）、bsdtar tar.xz 真实往返（中文+空格名 + 取消）、大条目流读不死锁、7z 明文/加密往返（加密无密码可列条目 + 错密码拒解 + 正确密码可解）
- 前端：`logic.test.ts`（归档扩展名识别 / 命名 / 输出扩展名规范化 / 字节格式化 / 父目录解析）
