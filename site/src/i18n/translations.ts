// 落地页双语字典。zh 为类型源，en 必须同构（TS 编译期校验完整性）。

export type Lang = 'zh' | 'en'

// ── 页面级文案 ──
const zh = {
  layout: {
    title: 'Voidnix - macOS 效率启动器',
    description: '原生 macOS 启动器，内置 26 个扩展。从搜索应用、翻译选区到截屏标注和窗口管理，按下快捷键就能开始。',
    htmlLang: 'zh-CN',
    ogLocale: 'zh_CN',
    demoTitle: 'Voidnix Demo',
    backToTop: '回到顶部',
    langLabel: 'EN',
    langHref: '/en/',
    themeAuto: '主题：跟随系统',
    themeLight: '主题：浅色',
    themeDark: '主题：深色',
  },
  hero: {
    titleLead: '想到就到，',
    titleAccent: '触手可及',
    slogan: '按下 Option + Space，打开应用、查找文件，或把刚复制的内容用在下一步。',
    releases: '查看版本',
    download: '下载原生版',
    meta: 'Apple Silicon · macOS 26+',
    installLink: '安装说明',
  },
  philosophy: {
    eyebrow: '设计哲学',
    title: '为 macOS 原生打造',
    lead: 'Swift 和 AppKit 处理窗口与输入，Rust 负责搜索、索引和后台任务。',
    items: [
      {
        icon: 'ri-stack-line',
        title: '一套操作习惯',
        desc: '方向键选择，回车执行，Esc 返回。搜索结果、历史记录和工具列表共用一套操作。',
      },
      {
        icon: 'ri-flashlight-line',
        title: '本地搜索优先',
        desc: '应用、文件和剪贴板先从本机查找。需要联网的结果随后补充，当前选择保持不变。',
      },
      {
        icon: 'ri-leaf-line',
        title: '跟随系统偏好',
        desc: '外观随系统切换，也可单独指定明暗主题。开启减少动态效果后，输入动效随之简化。',
      },
    ],
  },
  capabilities: {
    eyebrow: '核心能力',
    title: '六个常用场景',
    lead: '快捷键可自定义。窗口管理和终端建议按需开启。',
    items: [
      {
        id: 'search',
        icon: 'ri-search-line',
        title: '全局搜索',
        tag: 'Option + Space',
        desc: '输入拼音首字母找文件，或直接输入算式和金额。',
        bullets: ['最近访问', '拼音与全拼', '计算与汇率换算'],
      },
      {
        id: 'clipboard',
        icon: 'ri-clipboard-line',
        title: '剪贴板',
        tag: 'Option + C',
        desc: '搜索复制记录，按回车将内容粘贴回原来的应用。',
        bullets: ['文本、图片和文件', '收藏与编辑', '长图预览和钉图'],
      },
      {
        id: 'agent',
        icon: 'ri-robot-2-line',
        title: 'AI Agent',
        tag: 'Option + A',
        desc: '选择模型继续上次对话。执行终端命令前默认逐条确认。',
        bullets: ['会话历史', '联网搜索', '命令审批'],
      },
      {
        id: 'screenshot',
        icon: 'ri-screenshot-line',
        title: '截屏',
        tag: 'Option + S',
        desc: '框选后直接标注、复制或开始录制。',
        bullets: ['文字与二维码识别', '取色与钉图', '滚动长截图', '选区录屏'],
      },
      {
        id: 'window',
        icon: 'ri-layout-grid-line',
        title: '窗口管理',
        tag: '按需开启',
        desc: '分别开启布局和切换面板。指针移到屏幕顶部中央可选择布局。',
        bullets: ['自定义尺寸', '跨屏移动', 'Option + Tab 切换窗口'],
      },
      {
        id: 'terminal',
        icon: 'ri-terminal-box-line',
        title: '终端自动建议',
        tag: 'zsh',
        desc: '开启后新建 zsh 窗口，输入时从命令历史中查找建议。',
        bullets: ['→ 接受建议', 'Tab 切换备选', 'Ctrl + X 切换开关'],
      },
    ],
    // capabilities 微场景文案（search 场景的分组标题、agent 场景的对话等）
    scenes: {
      groupFile: '文件',
      agentUser: '列出 extensions 目录里的 Swift 入口',
      agentToolOut: '26 个 Swift 入口，其中 24 个配有 Rust 模块',
      agentAction: '复制路径',
      snapLabel: '右半屏',
    },
  },
  extensions: {
    eyebrow: '扩展矩阵',
    title: '{n} 个内置扩展',
    lead: '在主窗口输入 / 浏览工具，继续输入即可筛选。',
    clusters: [
      {
        title: '搜索与计算',
        items: [
          {
            id: 'search',
            name: '全局搜索',
            desc: '查找应用、文件、工具和剪贴板记录',
            icon: 'ri-search-line',
          },
          {
            id: 'calculator',
            name: '计算器',
            desc: '输入算式，回车复制，保留计算历史',
            icon: 'ri-calculator-line',
          },
          {
            id: 'currency',
            name: '汇率',
            desc: '按金额换算，查看各币种参考汇率',
            icon: 'ri-exchange-cny-line',
          },
          { id: 'time', name: '时间戳', desc: '日期与秒、毫秒时间戳互转', icon: 'ri-time-line' },
          { id: 'ip', name: 'IP 信息', desc: '查询公网地址、归属地和运营商', icon: 'ri-global-line' },
          { id: 'uuid', name: 'UUID', desc: '生成 UUID v4 和 NanoID', icon: 'ri-fingerprint-line' },
          { id: 'base64', name: 'Base64', desc: '文本编码与解码', icon: 'ri-code-s-slash-line' },
        ],
      },
      {
        title: '翻译与 AI',
        items: [
          {
            id: 'agent',
            name: 'AI Agent',
            desc: '保存对话、联网搜索并执行命令',
            icon: 'ri-robot-2-line',
          },
          {
            id: 'translate',
            name: '翻译',
            desc: '翻译选区，对比多个引擎并朗读结果',
            icon: 'ri-translate-2',
          },
          {
            id: 'ai-providers',
            name: 'AI 提供商',
            desc: '统一管理接口地址、密钥和模型',
            icon: 'ri-key-2-line',
          },
          {
            id: 'ai-gateway',
            name: 'AI 网关',
            desc: '本地模型路由、多协议转发与密钥轮换',
            icon: 'ri-shuffle-line',
          },
        ],
      },
      {
        title: '捕获与媒体',
        items: [
          {
            id: 'clipboard',
            name: '剪贴板',
            desc: '搜索、收藏和编辑记录，预览图片',
            icon: 'ri-clipboard-line',
          },
          {
            id: 'screenshot',
            name: '截屏',
            desc: '截屏标注、文字识别、滚动截屏和录屏',
            icon: 'ri-screenshot-line',
          },
          {
            id: 'video',
            name: '视频处理',
            desc: '压缩、转格式、提取音频与多片段剪辑',
            icon: 'ri-video-line',
          },
          {
            id: 'image',
            name: '图片处理',
            desc: '本地移除背景，横向或纵向拼接图片',
            icon: 'ri-image-edit-line',
          },
        ],
      },
      {
        title: '系统与效率',
        items: [
          {
            id: 'window-manager',
            name: '窗口管理',
            desc: '分屏布局、自定义尺寸、跨屏移动与窗口切换',
            icon: 'ri-layout-grid-line',
          },
          {
            id: 'finder-ext',
            name: '访达工具',
            desc: '拷贝路径、打开终端、新建文件或选择打开方式',
            icon: 'ri-folder-add-line',
          },
          {
            id: 'archive',
            name: '解压缩',
            desc: '创建 ZIP 和 7z，浏览和解压多种格式',
            icon: 'ri-file-zip-line',
          },
          {
            id: 'notes',
            name: '记事本',
            desc: '随手记录，自动保存，切换 Markdown 预览',
            icon: 'ri-sticky-note-line',
          },
          {
            id: 'system-status',
            name: '系统状态',
            desc: '查看 CPU、内存、磁盘、电池与网络状态',
            icon: 'ri-pulse-line',
          },
          {
            id: 'awake',
            name: '保持系统唤醒',
            desc: '合盖保持唤醒，分别设置开合盖时的屏幕行为',
            icon: 'ri-macbook-line',
          },
          {
            id: 'clean-mode',
            name: '清洁模式',
            desc: '黑屏并锁定输入，长按鼠标或触控板 2 秒退出',
            icon: 'ri-contrast-2-fill',
          },
          {
            id: 'zsh-autosuggestions',
            name: '终端自动建议',
            desc: '根据 zsh 历史记录提示命令',
            icon: 'ri-terminal-box-line',
          },
          { id: 'homebrew', name: 'Homebrew', desc: '批量升级、清理软件包和管理服务', icon: 'ri-cup-fill' },
          {
            id: 'proxy',
            name: '代理',
            desc: '管理 TUN 代理、订阅、节点与测速',
            icon: 'ri-signal-tower-line',
          },
          {
            id: 'settings',
            name: '设置',
            desc: '外观、语言、快捷键、登录启动和更新',
            icon: 'ri-settings-3-line',
          },
        ],
      },
    ],
  },
  install: {
    eyebrow: '安装说明',
    title: '安装与首次使用',
    lead: '适用于搭载 Apple Silicon、运行 macOS 26 或更高版本的 Mac。',
    items: [
      {
        icon: 'ri-download-2-line',
        title: '选择安装包',
        desc: '原生版发布后，请在 GitHub Releases 选择文件名以 -darwin-aarch64-native.dmg 结尾的镜像，将 Voidnix 拖入「应用程序」。',
      },
      {
        icon: 'ri-shield-check-line',
        title: '首次打开',
        desc: '若系统拦截未公证的构建，确认来源可信后，可在「系统设置 → 隐私与安全」中选择「仍要打开」。',
      },
      {
        icon: 'ri-lock-unlock-line',
        title: '按需授权',
        desc: '在初始引导中为窗口控制、文件搜索和截屏授权。需要时可从「设置」重新打开引导。',
      },
    ],
  },
}

type Dict = typeof zh

const en: Dict = {
  layout: {
    title: 'Voidnix - macOS Productivity Launcher',
    description:
      'A native macOS launcher with 26 built-in extensions. Find apps, translate selections, annotate screenshots, and arrange windows from the keyboard.',
    htmlLang: 'en',
    ogLocale: 'en_US',
    demoTitle: 'Voidnix Demo',
    backToTop: 'Back to top',
    langLabel: '中文',
    langHref: '/',
    themeAuto: 'Theme: Auto',
    themeLight: 'Theme: Light',
    themeDark: 'Theme: Dark',
  },
  hero: {
    titleLead: 'From thought',
    titleAccent: 'to action.',
    slogan:
      'Press Option + Space to launch an app, find a file, or reuse something you just copied.',
    releases: 'View releases',
    download: 'Download for Mac',
    meta: 'Apple Silicon · macOS 26+',
    installLink: 'Installation',
  },
  philosophy: {
    eyebrow: 'Design Philosophy',
    title: 'Built for macOS',
    lead: 'Swift and AppKit handle windows and input. Rust powers search, indexing, and background tasks.',
    items: [
      {
        icon: 'ri-stack-line',
        title: 'Familiar controls',
        desc: 'Use the arrow keys to select, Return to act, and Esc to go back across results, history, and tool lists.',
      },
      {
        icon: 'ri-flashlight-line',
        title: 'Local results first',
        desc: 'Apps, files, and clipboard items come from your Mac. Online results arrive separately without moving your selection.',
      },
      {
        icon: 'ri-leaf-line',
        title: 'System preferences',
        desc: 'Follow the system appearance or choose light or dark mode. Reduce Motion simplifies typing animations.',
      },
    ],
  },
  capabilities: {
    eyebrow: 'Core Capabilities',
    title: 'Six everyday tasks',
    lead: 'Customize your shortcuts. Enable window panels and terminal suggestions when you need them.',
    items: [
      {
        id: 'search',
        icon: 'ri-search-line',
        title: 'Global Search',
        tag: 'Option + Space',
        desc: 'Find files by pinyin initials, or type an expression or amount.',
        bullets: [
          'Recent pages',
          'Pinyin and initials',
          'Math and currency conversion',
        ],
      },
      {
        id: 'clipboard',
        icon: 'ri-clipboard-line',
        title: 'Clipboard',
        tag: 'Option + C',
        desc: 'Search your history and press Return to paste into the previous app.',
        bullets: [
          'Text, images, and files',
          'Favorites and text editing',
          'Scrollable previews and image pins',
        ],
      },
      {
        id: 'agent',
        icon: 'ri-robot-2-line',
        title: 'AI Agent',
        tag: 'Option + A',
        desc: 'Choose a model and resume a conversation. By default, each shell command requires your approval.',
        bullets: ['Chat history', 'Web search', 'Command approval'],
      },
      {
        id: 'screenshot',
        icon: 'ri-screenshot-line',
        title: 'Screenshot',
        tag: 'Option + S',
        desc: 'Select a region to annotate it, copy it, or start recording.',
        bullets: [
          'Text and QR recognition',
          'Color picker and image pins',
          'Scrolling capture',
          'Region recording',
        ],
      },
      {
        id: 'window',
        icon: 'ri-layout-grid-line',
        title: 'Window Manager',
        tag: 'Optional',
        desc: 'Enable the layout and switcher panels independently. Move the pointer to the top center of the screen to choose a layout.',
        bullets: ['Custom sizes', 'Move between displays', 'Switch with Option + Tab'],
      },
      {
        id: 'terminal',
        icon: 'ri-terminal-box-line',
        title: 'Terminal Autosuggestions',
        tag: 'zsh',
        desc: 'Enable suggestions and open a new zsh window to see matches from your history as you type.',
        bullets: ['→ to accept', 'Tab to cycle', 'Ctrl + X to toggle'],
      },
    ],
    scenes: {
      groupFile: 'Files',
      agentUser: 'List the Swift entry points in extensions',
      agentToolOut: '26 Swift entry points, 24 with Rust modules',
      agentAction: 'Copy path',
      snapLabel: 'Right half',
    },
  },
  extensions: {
    eyebrow: 'Extension Matrix',
    title: '{n} built-in extensions',
    lead: 'Type / in the launcher to browse tools. Keep typing to filter them.',
    clusters: [
      {
        title: 'Search & Compute',
        items: [
          {
            id: 'search',
            name: 'Global Search',
            desc: 'Find apps, files, tools, and clipboard entries',
            icon: 'ri-search-line',
          },
          {
            id: 'calculator',
            name: 'Calculator',
            desc: 'Evaluate expressions, copy results, and revisit calculations',
            icon: 'ri-calculator-line',
          },
          {
            id: 'currency',
            name: 'Currency',
            desc: 'Convert amounts and compare reference rates',
            icon: 'ri-exchange-cny-line',
          },
          { id: 'time', name: 'Timestamp', desc: 'Convert dates to and from Unix seconds or milliseconds', icon: 'ri-time-line' },
          {
            id: 'ip',
            name: 'IP Info',
            desc: 'Look up a public IP, location, and ISP',
            icon: 'ri-global-line',
          },
          {
            id: 'uuid',
            name: 'UUID',
            desc: 'Generate UUID v4 and NanoID values',
            icon: 'ri-fingerprint-line',
          },
          {
            id: 'base64',
            name: 'Base64',
            desc: 'Encode and decode text',
            icon: 'ri-code-s-slash-line',
          },
        ],
      },
      {
        title: 'Translation & AI',
        items: [
          {
            id: 'agent',
            name: 'AI Agent',
            desc: 'Save conversations, search the web, and run commands',
            icon: 'ri-robot-2-line',
          },
          {
            id: 'translate',
            name: 'Translate',
            desc: 'Translate selections, compare engines, and listen to results',
            icon: 'ri-translate-2',
          },
          {
            id: 'ai-providers',
            name: 'AI Providers',
            desc: 'Manage endpoints, keys, and models',
            icon: 'ri-key-2-line',
          },
          {
            id: 'ai-gateway',
            name: 'AI Gateway',
            desc: 'Route models locally across protocols and rotate keys',
            icon: 'ri-shuffle-line',
          },
        ],
      },
      {
        title: 'Capture & Media',
        items: [
          {
            id: 'clipboard',
            name: 'Clipboard',
            desc: 'Search, favorite, and edit entries or preview images',
            icon: 'ri-clipboard-line',
          },
          {
            id: 'screenshot',
            name: 'Screenshot',
            desc: 'Annotate captures, recognize text, scroll, and record',
            icon: 'ri-screenshot-line',
          },
          {
            id: 'video',
            name: 'Video Tools',
            desc: 'Compress, convert, extract audio, and edit clips',
            icon: 'ri-video-line',
          },
          {
            id: 'image',
            name: 'Image Tools',
            desc: 'Remove backgrounds locally or stitch images in either direction',
            icon: 'ri-image-edit-line',
          },
        ],
      },
      {
        title: 'System & Efficiency',
        items: [
          {
            id: 'window-manager',
            name: 'Window Manager',
            desc: 'Tile, resize, move, and switch windows across displays',
            icon: 'ri-layout-grid-line',
          },
          {
            id: 'finder-ext',
            name: 'Finder Tools',
            desc: 'Copy paths, open Terminal, create files, or choose an app',
            icon: 'ri-folder-add-line',
          },
          {
            id: 'archive',
            name: 'Archive',
            desc: 'Create ZIP and 7z archives, preview and extract other formats',
            icon: 'ri-file-zip-line',
          },
          {
            id: 'notes',
            name: 'Notes',
            desc: 'Jot down notes with autosave and Markdown preview',
            icon: 'ri-sticky-note-line',
          },
          {
            id: 'system-status',
            name: 'System Status',
            desc: 'Check CPU, memory, disk, battery, and network activity',
            icon: 'ri-pulse-line',
          },
          {
            id: 'awake',
            name: 'Keep Awake',
            desc: 'Stay awake with the lid closed and choose display behavior',
            icon: 'ri-macbook-line',
          },
          {
            id: 'clean-mode',
            name: 'Clean Mode',
            desc: 'Block input for cleaning. Hold the mouse or trackpad for 2 seconds to exit',
            icon: 'ri-contrast-2-fill',
          },
          {
            id: 'zsh-autosuggestions',
            name: 'Terminal Autosuggestions',
            desc: 'Suggest commands from your zsh history',
            icon: 'ri-terminal-box-line',
          },
          {
            id: 'homebrew',
            name: 'Homebrew',
            desc: 'Upgrade and clean up packages or manage services',
            icon: 'ri-cup-fill',
          },
          {
            id: 'proxy',
            name: 'Proxy',
            desc: 'Manage TUN, subscriptions, nodes, and latency tests',
            icon: 'ri-signal-tower-line',
          },
          {
            id: 'settings',
            name: 'Settings',
            desc: 'Set appearance, language, shortcuts, login, and updates',
            icon: 'ri-settings-3-line',
          },
        ],
      },
    ],
  },
  install: {
    eyebrow: 'Installation',
    title: 'Getting started',
    lead: 'For Macs with Apple Silicon running macOS 26 or later.',
    items: [
      {
        icon: 'ri-download-2-line',
        title: 'Choose the installer',
        desc: 'When a native release is available, choose the image ending in -darwin-aarch64-native.dmg on GitHub Releases. Drag Voidnix into Applications.',
      },
      {
        icon: 'ri-shield-check-line',
        title: 'First launch',
        desc: 'If macOS blocks an unnotarized build, verify the source before choosing Open Anyway in System Settings → Privacy & Security.',
      },
      {
        icon: 'ri-lock-unlock-line',
        title: 'Choose permissions',
        desc: 'Use the welcome guide for window control, protected folders, and screen capture. Reopen the guide from Settings at any time.',
      },
    ],
  },
}

const dicts: Record<Lang, Dict> = { zh, en }

export function getDict(lang: Lang): Dict {
  return dicts[lang]
}

export function getLangFromUrl(url: URL): Lang {
  return url.pathname.startsWith('/en') ? 'en' : 'zh'
}

export const totalExtensions = zh.extensions.clusters.reduce((n, c) => n + c.items.length, 0)
