# 构建与发布

在项目根目录操作。应用支持 macOS 26 及以上版本。构建使用 [指定版本的 Xcode](../.xcode-version) 及其自带的 Swift 和 macOS SDK、Rust stable（含 rustfmt 和 Clippy）、Python 3 和 Bun。本地访达、截屏和视频回放使用 FFmpeg 生成样例，更新测试和打包使用 Minisign。

```bash
brew install ffmpeg minisign
bun install --frozen-lockfile
```

## 开发与验收

首次检出、清空 `.native/` 或增删扩展后，先运行 `bun run check:build`。[构建脚本](../scripts/native.sh) 扫描扩展目录，生成 SwiftPM 和图标打包共用的 `.native/modules.json`，并准备资源与 UniFFI 绑定。各模式共用部分产物，同一工作目录内串行构建。

单独查看目标时用 `swift package --manifest-cache none dump-package`。扩展清单变化时 `Package.swift` 本身可能没变，SwiftPM 默认缓存可能仍列出旧目标。

官网独立部署。更新 `assets/icon.png` 时同步替换 `site/public/app-icon.png`，核心测试和完整验收都会比对两份文件。

本地构建、安装和发布共用同一份 [Xcode 选择脚本](../scripts/native-xcode.sh)。优先选用 `/Applications/Xcode_<版本>.app`，否则沿用 `DEVELOPER_DIR` 或系统当前选中的 Xcode。构建前核对版本，打包沿用该路径，不切换系统默认版本。

本地先运行 `bun run check:build`，两种构建都通过后再运行 `bun run precommit`。每次提交前须通过完整门禁。功能、界面交互、性能和打包演练在本地验收。

推送到 `main` 或发起 PR 时，[CI](../.github/workflows/ci.yml) 从干净检出安装锁定依赖，依次运行 `bun run check:build` 和 `bun run test:core`，再在 [site](../site/README.md) 目录独立安装锁定依赖、检查类型并构建官网。正式签名、打包和发布由版本标签触发。

| 命令 | 用途 |
| --- | --- |
| `bun run dev` | 构建并启动预览，使用独立数据目录，默认不注册全局快捷键 |
| `bun run build` | 只构建预览应用 |
| `bun run check:build` | 打印工具链版本，编译生产候选和验证应用，覆盖所有扩展及随包工具 |
| `bun run test:core` | 检查 Swift 与 Rust 格式、Clippy，运行 Rust 单测和 zsh 集成测试 |
| `bun run precommit` | 执行全部基础检查，再串行回放功能、视觉、动效、交互与长时负载 |
| `bash scripts/native.sh test-host` | 复核宿主、存储、菜单与实例锁 |
| `bash scripts/native.sh test-surface` | 使用隔离索引在屏幕外回放窗口交互 |
| `bash scripts/native.sh test-visual` | 按中英文和明暗外观生成快照，检查布局、裁切和对齐 |
| `bash scripts/native.sh test-update` | 在独立目录演练更新与失败恢复 |
| `bash scripts/native.sh test-window` | 在可独占桌面时验证真实窗口与焦点 |

[应用验收](../src/app/macos/Verify)与宿主共用可执行目标，[Runner.swift](../src/app/macos/Verify/Runner.swift) 按命令分派回放。扩展的验收入口统一放在各自的 `swift/Verify.swift` 中。验收代码用 `#if VERIFY` 隔离，图标打包会跳过 `Verify/` 和 `Verify.swift`。

运行回放时保持显示器唤醒，确保 AppKit 动画能按帧推进。全量日志和快照保存在 `.native/acceptance.*/`，失败时按日志文件名重跑对应分组。实机另行验证快捷键冲突、输入法、跨屏焦点、系统授权和外部服务。

对照界面时，在相同机器、系统、时区和显示缩放下使用两次验收的 `visual/` 目录。先核对每组 `frames.json` 的页面、控件、菜单、焦点和几何，再逐张核对同名 PNG。只有视觉回放会固定时间戳、随机标识和当天的剪贴板显示时刻。`clip-times.json` 记录样本的落库时间，日期随回放当天变化。把已核对的基线放在仓库外，发现差异时保留原件。

### 性能采样

[生产采样脚本](../scripts/voidnix-monitor.sh)随仓库使用，从 `assets/release.json` 读取正式标识。已安装监测的环境每 60 秒采样，仅在 `/Applications/Voidnix.app` 的主进程运行时记录。预览、候选和验证应用不计入。运行 `bash scripts/voidnix-analyze.sh 7` 可查看最近 7 天的已有日志。

- 主进程记录 `top` 的物理内存足迹（FP）、CPU、线程数和数据目录大小。僵尸数只统计直接子进程。
- 其他进程按 `ps` 的可执行路径归类，包括正式包内的 `VisionReader`、`Foreground`、`Updater`、`zsh-autosuggestions`，正式扩展目录中的程序和系统托管的 mihomo。单独记录常驻内存（RSS）、CPU 和虚拟内存大小（VSZ）。内存与目录大小以 MiB 表示。不要将 RSS、VSZ 和 FP 相加。
- 两次采样之间完成的任务和宿主退出后的更新可能不在日志中。用隔离回放的 `test-screenshot`、`test-image` 和 `test-update` 日志复核短任务。按 PID 对照进程起止时间（系统运行秒数）、耗时、退出码或信号和辅助进程的峰值。更新器由自身报告。OCR 和抠图另按约 5 毫秒间隔采集宿主和辅助进程的同轮 FP，仅用两者读数都有效的样本。采样峰值可能低于实际峰值。
- 终端建议程序的 `init` 只输出加载脚本。可用 `/usr/bin/time -l ".native/Native Verify.app/Contents/MacOS/zsh-autosuggestions" init >/dev/null` 单独测量，不向当前 shell 加载脚本。

## 打包演练

首次打包前安装磁盘映像工具，再运行演练。

```bash
python3 -m pip --isolated install --only-binary=:all: --target .native/dmg-tools -r scripts/native-package-requirements.txt
bash scripts/native.sh test-package
```

[打包脚本](../scripts/native-package.py) 使用 `candidate` 构建的候选应用和 `verify` 构建的验证宿主。演练使用独立标识、临时签名和一次性更新密钥，仅供本地验证。未经正式签名的候选包不能打开生产数据目录。

- 检查应用标识、签名、可执行文件架构、[最低系统版本](../src/app/macos/Info.plist)、加固运行时、动态依赖和[授权范围](../src/app/macos/Native.entitlements)。
- 通过本机回环地址下载更新归档，验证签名与解压结果。只读挂载磁盘映像，检查背景、窗口和 Applications 链接后卸载。

### 重新生成安装背景

只有调整 [DMG 布局](../assets/release.json) 或安装背景样式时才需要 Pillow。单独创建环境后，在项目根目录生成背景并核对图标与箭头位置。普通构建和打包直接使用已有 PNG。

```bash
python3 -m venv .native/dmg-background
.native/dmg-background/bin/python -m pip --isolated install --only-binary=:all: -r scripts/dmg-background-requirements.txt
PATH="$PWD/.native/dmg-background/bin:$PATH" bun run generate:dmg-bg
```

## 正式签名与安装

[package.json](../package.json) 提供 `X.Y.Z` 版本号，[assets/release.json](../assets/release.json) 定义正式应用标识与磁盘映像布局。构建时派生预览、候选、验证和更新演练标识。候选包使用正式入口与独立包标识，完成正式签名后才可访问正式数据。升级器和打包器各自核对标识。`bun run package` 从进程环境读取签名配置，生成并校验正式包。

| 环境变量 | 取值 |
| --- | --- |
| `APPLE_SIGNING_IDENTITY` | 钥匙串中的 Apple 签名身份，团队为 `NB22FJ9QD3` |
| `VOIDNIX_SIGNING_KEY` | 与[内置公钥](../assets/update.pub)配对的 Minisign 私钥文件全文的 Base64 编码 |
| `VOIDNIX_SIGNING_PASSWORD` | 私钥口令，无口令时可留空 |

通过 `bash scripts/native.sh package --notes <文件>` 附加 UTF-8 发布说明。默认跳过公证。使用 Developer ID Application 证书时可显式传入 `--notary-profile <钥匙串配置名>` 申请公证。

产物保存在 `.native/packages/release-<版本>-*/`。进入产物目录运行 `shasum -a 256 -c SHA256SUMS`。私下按构建 UUID 留存调试符号。

本机安装前退出应用。`./deploy.sh` 加载本地 `.env`（见[配置示例](../.env.example)），重新打包，检查进程、路径与签名，再安装到 `/Applications/Voidnix.app`。替换后校验失败会换回原包。

## 发布与恢复

仅在本地检查通过的提交上推送同版本的 `vX.Y.Z` 标签。[发布工作流](../.github/workflows/release.yml) 从 GitHub Secrets 读取上表变量及 `APPLE_CERTIFICATE`（Base64 编码的 p12 文件）和 `APPLE_CERTIFICATE_PASSWORD`。校验通过后，将 DMG、`.app.tar.gz`、`.sig`、`native.json` 和 `SHA256SUMS` 上传到草稿，再公开发布。

客户端从最新发布的 `native.json` 选择 `darwin-<架构>-native`，用内置公钥验证归档签名。更新器等待宿主退出，复核路径、版本、标识和团队后在同卷交换应用包。新进程确认初始化成功后才清理原包。确认前启动失败则回退并尝试重启。若新进程仍在运行却未确认，则保留两个包，先退出应用再核对两者的签名和版本。

更新只替换应用包。正式数据位于 `~/Library/Application Support/com.litiantao.voidnix/`，启动时检查目录所有权和 `.native-data` 格式标记。备份时先退出应用，保留整个目录，包括隐藏文件、SQLite 数据库、配套日志与图片原件。

AI 提供商、Tavily、有道和 Bria 凭据随首次成功读取迁入 macOS 钥匙串。单独恢复数据目录后，缺失的凭据需要重新填写。旧备份、迁移失败的配置和代理配置仍可能包含明文凭据。对整个备份加密，排障时不要直接发送数据目录。除各扩展的 `config.json` 外，还要留意以下文件。

- `extensions/proxy/` 的订阅缓存可能包含节点凭据。`config.yaml` 和 `config-active.yaml` 含有 mihomo 控制凭据，分别供独立进程启动和热重载使用。
- `extensions/ai-gateway/cc-backup.json` 可能含有 Claude Code 原有的认证字段。客户端目录中的 `~/.claude/settings.json.voidnix-bak` 也可能含有原始密钥，它在应用数据目录之外。

恢复数据时，剪贴板、文件搜索和计算器的 SQLite 主库及已有的 `-wal`、`-shm`、`-journal` 文件必须是当前用户拥有、无其他硬链接的普通文件。任一文件不符合要求，Voidnix 会拒绝打开对应数据库，保留原文件。
