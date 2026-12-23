# Voidnix 官网

官网是独立的 Astro 静态站点，依赖和构建目录与应用分开。开发和检查需要 Bun 和 Node.js。

```bash
cd site
bun install --frozen-lockfile
bun run dev
```

中文与英文首页分别位于 `/` 和 `/en/`，独立演示页位于 `/demo` 和 `/en/demo`。先用 `bun run check` 检查类型，再用 `bun run build` 生成 `dist/`，用 `bun run preview` 预览构建结果。部署配置见 [vercel.json](vercel.json)。

## 内容与外观

- [页面字典](src/i18n/translations.ts) 以中文定义结构，英文保持同构。组件通过 `getDict(lang)` 读取文案。演示字幕和交互示例集中在[演示字典](src/i18n/demo.ts)。
- [主题初始化](src/components/ThemeInit.astro) 在首帧前解析系统、浅色或深色偏好。[设计变量](src/styles/tokens.css) 管理颜色、间距、圆角和动效。样式变更后核对两种语言和明暗外观。
- [版本入口](src/components/Hero.astro) 默认显示「查看版本」并指向 GitHub Releases。最新发布包含 `Voidnix-<版本>-darwin-aarch64-native.dmg` 时才显示下载按钮并直链该文件。变更包名时同步核对[发布流程](../docs/release.md)。

## 交互演示

[舞台](src/components/DemoStage.astro) 用 HTML 和 CSS 绘制搜索、剪贴板、Agent、截屏、窗口管理和访达工具。页面运行时直接渲染各帧。

- [播放器和导出脚本共用的时间轴](src/components/demo/demo-utils.ts) 定义画布尺寸、帧率、分段和快捷键，自动计算起始帧和总帧数。[渲染器](src/components/demo/demo-scenes.ts) 根据段号和帧号绘制，换段时重置舞台。拖动进度、回放与逐帧导出应得到相同画面。
- [播放器](src/components/demo/demo-player.ts) 支持分段、连播、暂停和拖动。系统开启减少动态效果时显示静态搜索画面。`?capture=1` 下由 `window.__renderFrame(frame)` 驱动渲染。
- [导出脚本](scripts/capture-demo.mjs) 直接读取同一时间轴。调整段序或时长时，核对两种语言的分段按钮和字幕，检查每段首尾与循环切换时是否有残影。

## 生成素材

以下命令在 `site/` 内运行，需 Node.js 和 Playwright Chromium。首次使用运行 `bunx playwright install chromium`。

- `bun run generate:og` 按[分享图源稿](scripts/og-source.html)生成中英文分享图。修改[引导键盘](../extensions/settings/swift/Keyboard.swift)的几何或默认键位时，同步调整[键盘生成器](scripts/gen-og-keyboard.mjs)。一并检查并提交 `scripts/og-keyboard.svg`、`public/og-image.png` 和 `public/og-image-en.png`。
- `bun run generate:demo` 可选，需 FFmpeg 和空闲的 `4399` 端口。导出的 `public/demo.mp4` 与 `public/demo.webm` 仅供分享，无需入库。
