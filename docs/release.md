# 构建与发布

在项目根目录操作。应用支持 macOS 26 及以上版本。构建使用 [指定版本的 Xcode](../.xcode-version) 及其自带的 Swift 和 macOS SDK、Rust stable（含 rustfmt 和 Clippy）、Python 3 和 Bun。本地访达、截屏和视频回放使用 FFmpeg 生成样例，更新测试和打包使用 Minisign。

```bash
brew install ffmpeg minisign
bun install --frozen-lockfile
```

## 开发与验收

[构建脚本](../scripts/native.sh) 统一生成扩展清单、资源和 UniFFI 绑定。各模式共用部分产物，同一工作目录内串行构建。输出位于 `.native/`。

脚本优先选用 `/Applications/Xcode_<版本>.app`，否则检查 `DEVELOPER_DIR` 或系统当前选中的 Xcode，不切换系统默认版本。

本地先运行 `bun run check:build`，两种构建都通过后再运行 `bun run precommit`。每次提交前须通过完整门禁。功能、界面交互、性能和打包演练在本地验收。

推送到 `main` 或发起 PR 时，[CI](../.github/workflows/ci.yml) 从干净检出安装锁定依赖，依次运行 `bun run check:build` 和 `bun run test:core`。正式签名、打包和发布由版本标签触发。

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

运行回放时保持显示器唤醒，确保 AppKit 动画能按帧推进。全量日志和快照保存在 `.native/acceptance.*/`，失败时按日志文件名重跑对应分组。实机另行验证快捷键冲突、输入法、跨屏焦点、系统授权和外部服务。

## 打包演练

首次打包前安装磁盘映像工具，再运行演练。

```bash
python3 -m pip --isolated install --only-binary=:all: --target .native/dmg-tools -r scripts/native-package-requirements.txt
bash scripts/native.sh test-package
```

[打包脚本](../scripts/native-package.py) 使用 `candidate` 构建的候选应用和 `verify` 构建的验证宿主。演练使用独立标识、临时签名和一次性更新密钥，仅供本地验证。未经正式签名的候选包不能打开生产数据目录。

- 检查应用标识、签名、可执行文件架构、[最低系统版本](../src/app/macos/Info.plist)、加固运行时、动态依赖和[授权范围](../src/app/macos/Native.entitlements)。
- 通过本机回环地址下载更新归档，验证签名与解压结果。只读挂载磁盘映像，检查背景、窗口和 Applications 链接后卸载。

## 正式签名与安装

[package.json](../package.json) 提供 `X.Y.Z` 版本号，[assets/release.json](../assets/release.json) 定义应用标识与磁盘映像布局。`bun run package` 从进程环境读取签名配置，生成并校验正式包。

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

更新只替换应用包。正式数据位于 `~/Library/Application Support/com.litiantao.voidnix/`，启动时检查目录所有权和 `.native-data` 格式标记。备份时先退出应用，保留整个目录，包括隐藏文件、剪贴板 SQLite 数据库、配套日志与图片原件。
