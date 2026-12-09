import { defineConfig, presetAttributify, presetIcons, presetWind4 } from 'unocss'
import { ACCENT_HEX } from './src/runtime/constants'

export default defineConfig({
  presets: [
    presetWind4(),
    presetAttributify(),
    presetIcons({
      warn: false,
      collections: {
        ri: () => import('@iconify-json/ri/icons.json').then((i) => i.default),
      },
    }),
  ],
  theme: {
    colors: {
      surface: { DEFAULT: 'var(--color-surface)' },
      canvas: { DEFAULT: 'var(--color-canvas)' },
      // 字面 hex：Wind4 对纯 CSS 变量做 color-mix 时，text/bg-accent 在 WK 下不可靠；
      // 单一 TS 源 = constants.ts ACCENT_HEX（与 theme.css --color-accent 双源同步）。
      // 实心底按钮优先 .ui-btn-primary。
      accent: { DEFAULT: ACCENT_HEX },
      mist: { DEFAULT: 'var(--color-mist)' },
      bubble: { DEFAULT: 'var(--color-bubble)' },
      primary: 'var(--color-text-primary)',
      secondary: 'var(--color-text-secondary)',
      muted: 'var(--color-text-muted)',
      // 语义色（业务优先用这些；文件类型图标等可用 palette 区分色，见 design.md）
      danger: {
        DEFAULT: 'var(--color-danger)',
        soft: 'var(--color-danger-soft)',
      },
      warning: {
        DEFAULT: 'var(--color-warning)',
        soft: 'var(--color-warning-soft)',
      },
      success: {
        DEFAULT: 'var(--color-success)',
        soft: 'var(--color-success-soft)',
      },
    },
    transitionTimingFunction: {
      out: 'cubic-bezier(0, 0, 0.2, 1)',
      in: 'cubic-bezier(0.4, 0, 1, 1)',
      spring: 'cubic-bezier(0.34, 1.56, 0.64, 1)',
    },
  },
  shortcuts: {
    'radius-ctrl': 'rounded-[var(--radius-ctrl)]',
    'radius-panel': 'rounded-[var(--radius-panel)]',
    'radius-window': 'rounded-[var(--radius-window)]',

    /*
     * 面：数值真相在 theme.css :root + 类规则。
     * soft-surface：Uno 展开 fill/border/blur（acrylic 组合用）；类名再挂 theme 时以 theme saturate 为准。
     * ui-active / mica-tint：仅占位扫描；soft-chip 完整面只在 theme.css（无 shortcut，
     * 禁选由全局策略承担，见 theme.css「指针与文本选择全局策略」）。
     */
    // blur/saturate 与 theme --soft-surface-* 同值（40 / 1.35）
    'soft-surface':
      'border border-solid border-[var(--soft-surface-border)] bg-[var(--soft-surface-fill)] shadow-none backdrop-blur-[40px] backdrop-saturate-135',
    // 抬升卡：soft-surface + radius-panel；阴影见 theme .soft-card
    'soft-card': 'soft-surface radius-panel',
    'ui-active': 'border-0 shadow-none',

    // 窗壳：纯白磨砂在 theme.css .mica-tint / .mica-shell
    'mica-tint': 'shadow-none',
    // box-shadow 由 theme.css .mica-shell 管（var(--mica-ring-shadow)，浅/深双轨）
    'mica-shell': 'radius-window overflow-hidden',
    'mica-panel': 'soft-surface radius-panel',
    'mica-bar': 'soft-surface radius-panel',

    // 搜索栏 / 浮层 = soft-surface + elevation 档
    'acrylic-bar': 'soft-surface radius-panel !shadow-[var(--shadow-bar)]',
    'acrylic-panel': 'soft-surface radius-panel !shadow-[var(--shadow-panel)]',
    'dropdown-panel': 'acrylic-panel p-1',

    'fill-ctrl': 'bg-[var(--color-fill-4)]',
    'fill-hover': 'bg-[var(--color-fill-5)]',
    'fill-active': 'bg-[var(--color-fill-8)]',
    'fill-strong': 'bg-[var(--color-fill-12)]',
    'fill-mist': 'bg-mist',
    'border-divider': 'border-[var(--color-divider)]',
    'border-soft': 'border-[var(--color-border)]',

    // ui-ctrl：壳（尺寸/字号）；面由 soft-chip 或 soft-surface / ui-field 另挂
    'ui-ctrl':
      'h-7 px-3 radius-ctrl outline-none text-xs font-medium text-primary transition-[background-color,box-shadow,border-color] duration-150 ease-out',
    // ui-btn-inline：BaseButton size=inline（表单内联图标钮）——! 覆盖 ui-ctrl 壳的
    // h-7/px-3/text-primary（裸类并存胜负取决于生成顺序，勿去 !）；shrink 由基类 flex-none 兜底
    'ui-btn-inline': '!h-auto !px-1 !text-muted',
    // 大输入：soft-surface + theme .ui-field 描边/聚焦
    'ui-field': 'radius-ctrl outline-none text-sm font-medium soft-surface text-primary',
    'ui-disabled': 'cursor-not-allowed',

    'flex-center': 'flex items-center justify-center',
    'flex-col-full': 'flex flex-col',
    'flex-col-view': 'flex flex-col',

    'form-label': 'text-xs text-muted font-medium',
    'form-field': 'flex flex-col gap-1.5',
    'input-base': 'outline-none bg-transparent flex-1 min-w-0',

    // 列表行图标井：42 方为行高基准（单行标题与两行栈均以此定高、图标列跨行一致），
    // 尺寸独立于文字尺度——改字号不联动改井宽（勿再由标题栈反推）
    'list-icon-well': 'h-10.5 w-10.5',

    // group-header：min-h-7 锚定控件高度，有无操作项行高一致（flex/gap-2 由容器兜底，slot 直平铺）
    'group-header': 'text-xs text-muted font-medium px-3 min-h-7 flex items-center gap-2',
    'overlay-abs': 'pointer-events-none absolute',
  },
  content: {
    // filesystem 预扫描：dev 启动时全量读取文件系统提取原子类，不依赖 Vite transform
    // 管道的按需触发（多入口加载顺序不确定 → 初始 tokens 可能不完整 → 样式错乱）。
    // dev 模式自带 chokidar watch 做增量 HMR。
    filesystem: ['src/**/*.{vue,ts}', 'extensions/**/*.{vue,ts}'],
    // pipeline.include 不可省——UnoCSS 的 pipeline filter 同时作用于 filesystem 提取
    // （extractFile 内 if(!filter(code,file)) return），默认正则不匹配 .ts，会导致
    // icons.ts 等 .ts 文件中的 i-ri-* / text-* 类被 filter 拒绝而丢失。
    pipeline: {
      include: [
        /\.(vue|svelte|[jt]sx|mdx?|astro|elm|php|phtml|html)($|\?)/,
        'src/**/*.ts',
        'extensions/**/*.ts',
      ],
    },
  },
})
