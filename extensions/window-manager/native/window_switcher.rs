// Window switcher：Option+Tab 唤出屏幕居中的覆盖面板，按最近使用（MRU）平铺展示所有窗口
// （含其它 Space / 已最小化）的缩略图，点击或回车切到目标窗口。AltTab / Windows Alt+Tab
// 语义：首项当前窗口、次项上一窗口，不按 app 分组，不占屏、不限数量。
//
// 本模块同时是单窗口 overlay 宿主：布局面板（顶部悬停）与切换面板共用同一个
// `window-switcher` NSWindow/WebView，但显隐独立——布局面板只经顶部悬停唤出、
// 移出即收起；切换面板只经快捷键唤出、屏幕居中呈现。两个面板互斥呈现。
//
// Rust 负责：
//   - 窗口枚举：CGWindowList 取 wid / 尺寸 / 在屏态（在屏窗口按 OnScreenOnly 真 z 序，
//     离屏窗口取自 All 列表追加其后）+ WindowServer 批量事实取 ordered-in / minimized /
//     app-hidden / fullscreen / parent / title
//     → MRU 平铺（聚焦窗口置顶，在屏窗口按 z 序 ≈ 最近使用，离屏窗口在后）
//   - 缩略图：CGSHWCaptureWindowList 全尺寸采集（台前调度堆叠的窗口也是原始分辨率）
//     → Rust 缩放编码 JPEG data URL 经 window.eval 投递；被收起 / 最小化的窗口没有可采的
//     全尺寸表面，复用前台激活时后台缓存的在屏帧
//   - 覆盖窗口：光标屏全屏 NonactivatingPanel，alpha 淡入淡出，不 orderOut（二次 show 可靠）
//   - 聚焦：platform::focus::focus_window（SkyLight 前置 + AX raise）
//
// 面板 UI 由 Vue 渲染（windows/SnapPanel.vue / windows/SwitcherPanel.vue），数据经 window.eval 注入：
//   __switcher_show（全量快照）/ __switcher_thumb（单张缩略图）/ __switcher_next（同键再按 = 下一项）

#[cfg(target_os = "macos")]
mod imp {
    use crate::platform::skylight::{
        query_windows, space_window_ids, stage_app_ids, visible_space_window_ids, WindowFacts,
    };
    use base64::Engine;
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::number::CFNumber;
    use core_foundation::string::CFString;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{
        NSApplicationActivationPolicy, NSEvent, NSImage, NSRunningApplication, NSScreen,
        NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior, NSWorkspace,
    };
    use objc2_foundation::{MainThreadMarker, NSInteger, NSPoint, NSRect, NSSize};
    use serde::Serialize;
    use std::cell::RefCell;
    use std::collections::{HashMap, HashSet};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
    use std::sync::{LazyLock, Mutex};
    use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

    use crate::platform::ax::focused_window_id;
    use crate::platform::window_list::{copy_all_windows, copy_on_screen_windows, dict_lookup};
    use crate::runtime::lock_or_recover;

    pub const LABEL: &str = "window-switcher";
    /// 缩略图输出像素上限（`platform::image::scaled_jpeg_cover_top` 顶部裁剪后缩进此尺寸）。
    /// 前端 5 列瓦片在 1600px 面板内约 302 CSS px 宽，2x 屏需要 ~605 物理像素；
    /// 640×400 覆盖并留余量，避免 440×275 被上采样导致文字发糊。
    const THUMB_MAX_W: usize = 640;
    const THUMB_MAX_H: usize = 400;
    /// 覆盖窗口淡入淡出时长
    const ANIM_SECS: f64 = 0.18;
    /// 面板打开期间的实时刷新间隔；每轮最多重采 `THUMB_REFRESH_BATCH` 张在屏窗口轮转，
    /// 避免窗口多时整轮重采持续占满 WindowServer（面板关闭即停）
    const THUMB_REFRESH_MS: u64 = 1000;
    const THUMB_REFRESH_BATCH: usize = 6;
    /// 后台采集首采延迟：台前调度切换舞台的转场时长（转场中的窗口交出缩放中的残帧）
    const STAGE_TRANSITION_MS: u64 = 800;
    /// 后台采集重试：每轮重枚举目标窗口，仍有未采到即隔 `BG_RETRY_MS` 再采
    const BG_CAPTURE_ATTEMPTS: u32 = 3;
    const BG_RETRY_MS: u64 = 500;
    /// 面板 show 后忽略 resignKey 的宽限期：hide_main 的焦点归还（异步激活）可能晚于
    /// 面板 makeKey 落地，避免刚呈现就被自身的焦点迁移事件关掉
    const FOCUS_HIDE_GRACE_MS: u64 = 500;
    /// 窗口最小边长（px）：过滤退化的辅助窗口（与 find_topmost_window_pid 同阈值）
    const MIN_WIN_EDGE: f64 = 40.0;
    /// 首次创建 WKWebView 时等待页面加载的上限（冷启动一次性成本）
    const PAGE_READY_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

    static APP: Mutex<Option<AppHandle>> = Mutex::new(None);
    /// 切换面板当前可见（布局面板的可见性在 window_snap 的 STATE）
    static VISIBLE: AtomicBool = AtomicBool::new(false);
    /// 切换面板 show 在途（ensure_window + 等页面 + 枚举 + 主线程呈现）：防冷启动连按起多个
    /// show 流程；期间的按键记入 [`PENDING_NEXT`]，呈现后前进一项
    static SHOWING: AtomicBool = AtomicBool::new(false);
    /// 布局面板 show 在途（同样会 ensure_window，不能与切换面板 flow 并发建窗）
    static LAYOUT_SHOWING: AtomicBool = AtomicBool::new(false);
    static PENDING_NEXT: AtomicBool = AtomicBool::new(false);
    /// 面板 show 时刻（resignKey 宽限判定）
    static SHOWN_AT: LazyLock<Mutex<Option<std::time::Instant>>> =
        LazyLock::new(|| Mutex::new(None));
    /// 面板唤出时的原前台 app：取消（Esc / 点空白）时归还焦点
    static PREV_PID: AtomicI32 = AtomicI32::new(0);
    static PAGE_READY: AtomicBool = AtomicBool::new(false);
    /// show 代次：hide / 再次 show 自增，在途缩略图只向最新一次 show 投递
    static SHOW_GEN: AtomicU64 = AtomicU64::new(0);
    /// 缩略图缓存 wid → data URL：被收起 / 最小化的窗口没有可采的全尺寸表面，
    /// 复用在屏时最近一次缩略图（show 全量采集 + 前台激活后台采集两条路径写入）
    static THUMBS: LazyLock<Mutex<HashMap<u32, String>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    /// 后台采集单飞：一次只跑一个采集任务，快速切换 app 不堆叠 WindowServer IPC
    static BG_CAPTURING: AtomicBool = AtomicBool::new(false);
    /// 上一轮后台采集看到的在屏窗口：本轮新上屏的窗口优先补帧（台前调度舞台整组
    /// 回屏时即使已有旧缓存也刷新）
    static ON_SCREEN_SEEN: LazyLock<Mutex<HashSet<u32>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    /// 使用序台账 wid → 最近使用时刻。MRU 是事件历史而非快照可推导属性：z 序在
    /// 在屏时被 app 激活整组抬升污染（A1→B1→A2 的 z 序是 A2、A1、B1），离屏窗口
    /// （其它 Space / 最小化 / 收起 / app 隐藏）连 z 序都没有。盖章点三处：激活
    /// 观察者（前台 app 的 AX 聚焦窗）/ 切换器提交目标 / show 时的聚焦窗。台账为空
    /// （冷启动）时排序精确退化为纯枚举序 = 现状行为。show 时裁剪到 live 窗口集。
    static RECENCY: LazyLock<Mutex<HashMap<u32, std::time::Instant>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));
    thread_local! {
        /// Option 松开监听（仅主线程安装 / 移除；Cmd+Tab 式松手提交）
        static OPTION_MONITOR: RefCell<Option<crate::platform::input::OptionReleaseMonitors>> =
            const { RefCell::new(None) };
    }
    /// app 身份：显示名 + 64×64 PNG data URL 图标
    type AppIdentity = (String, Option<String>);
    static ICONS: LazyLock<Mutex<HashMap<i32, AppIdentity>>> =
        LazyLock::new(|| Mutex::new(HashMap::new()));

    // ── 数据模型 ──────────────────────────────────────────────────────────────

    /// 枚举得到的窗口：只留展示与定序所需字段（`focused` 供 [`order_windows`] 置顶）。
    #[derive(Debug, Clone, PartialEq)]
    pub struct RawWindow {
        pub wid: u32,
        pub pid: i32,
        pub title: String,
        pub focused: bool,
    }

    #[derive(Serialize)]
    struct SwitcherWindow {
        id: u32,
        /// 所属 app：聚焦命令回传 + 前端按 pid 在 `SwitcherData.apps` 取名称 / 图标
        pid: i32,
        title: String,
        /// 缓存缩略图（有则首帧即有图，后台/实时采集到达后覆盖）
        thumb: Option<String>,
    }

    /// app 身份表（每 app 一条，图标 data URL 不随窗口数重复下发）
    #[derive(Serialize)]
    struct SwitcherApp {
        pid: i32,
        app: String,
        icon: Option<String>,
    }

    #[derive(Serialize)]
    struct SwitcherData {
        /// MRU 平铺序：聚焦窗口置顶，在屏窗口按真 z 序（≈ 最近使用，见 [`order_windows`]），离屏窗口
        /// （其它 Space / 最小化 / 隐藏 / 台前调度收起）追加在后
        windows: Vec<SwitcherWindow>,
        apps: Vec<SwitcherApp>,
        /// 是否已有屏幕录制权限（无则无实时缩略图，前端显示提示）
        thumbnails: bool,
        /// 初始选中平铺下标（主窗隐藏——从别的 app 唤出——且前台 app 有窗口入列 → 1，
        /// 否则 0；由 Rust 判定）
        #[serde(rename = "initialIndex")]
        initial_index: usize,
    }

    // ── 枚举 ────────────────────────────────────────────────────────────────

    /// CG 层过滤：普通层级（layer 0）、非本进程、非透明、非退化尺寸。
    fn is_candidate(layer: f64, pid: i32, self_pid: i32, alpha: f64, w: f64, h: f64) -> bool {
        layer == 0.0
            && pid > 0
            && pid != self_pid
            && alpha >= 0.05
            && w >= MIN_WIN_EDGE
            && h >= MIN_WIN_EDGE
    }

    struct CgWindow {
        wid: u32,
        pid: i32,
        name: String,
        on_screen: bool,
    }

    /// 系统台前调度代理：其 layer-0 条带缩略窗在屏且真实存在，但不是切换目标
    ///（AltTab 同款显式排除）。
    const WINDOW_MANAGER_BUNDLE: &str = "com.apple.WindowManager";

    /// 进程准入：排除 XPC / 扩展进程（openAndSavePanelService、输入法游标服务、
    /// Quick Look…在 CGWindowList 里也有 layer-0 窗口）、prohibited 后台进程、
    /// 系统 WindowManager。返回 (是否准入, bundle id)。
    fn app_admission(pid: i32) -> (bool, Option<String>) {
        // XPC / 扩展进程（SafariPlatformSupport.Helper、输入法游标服务等）全部是 Prohibited
        // 或无 NSRunningApplication，下面两道即排除；不要再加 GetProcessInformation 判
        // 'XPC!'——该 API 对部分进程直接 SIGSEGV（见 platform::process）
        let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) else {
            return (false, None);
        };
        let bundle = app.bundleIdentifier().map(|b| b.to_string());
        let admitted = app.activationPolicy() != NSApplicationActivationPolicy::Prohibited
            && bundle.as_deref() != Some(WINDOW_MANAGER_BUNDLE);
        (admitted, bundle)
    }

    /// 窗口级准入（WindowServer 事实 × Space 归属 × 台前调度舞台）。
    ///
    /// 1. alpha / parent 硬过滤（透明、sheet / popover 子表面）。
    /// 2. ordered-in / 最小化 / app 隐藏任一成立 → 真实。
    /// 3. 其余（ordered-out、未最小化、未隐藏）按 Space 归属：
    ///    - 挂在**当前可见 Space**（各显示器 `Current Space`）→ orderOut / `show:false`
    ///      幽灵（关闭窗口、Chrome 地址栏下拉、菜单栏 app 的辅助窗），切换必然落空；
    ///    - 只属于其它 Space → 跨 Space 的真实窗口，保留；
    ///    - 不属于任何 Space → 台前调度收起（有 WindowServer 标题）放行，否则幽灵。
    ///
    /// 对应 AltTab `PhantomWindowDetector` 的「ordered-out on a visible Space = phantom」
    /// 判据；不依赖 AX——AX 对收起 / 其它 Space 的 app 常为空，反而无法区分。
    fn is_real_window(
        facts: &WindowFacts,
        in_space: bool,
        in_visible_space: bool,
        staged: bool,
    ) -> bool {
        if facts.alpha <= 0.0 || facts.parent != 0 {
            return false;
        }
        if facts.ordered_in || facts.minimized || facts.app_hidden {
            return true;
        }
        if in_visible_space {
            return false;
        }
        if in_space {
            return true;
        }
        staged && !facts.title.is_empty()
    }

    /// 台前调度舞台 app 标识形如 `bundleId-UUID`，按 bundle 前缀匹配。
    fn in_stage_set(bundle: Option<&str>, stage_ids: &HashSet<String>) -> bool {
        bundle.is_some_and(|b| stage_ids.iter().any(|id| id.starts_with(&format!("{b}-"))))
    }

    /// CGWindowList（OnScreenOnly / All）→ 候选窗口，前台到后台序。
    ///
    /// 在屏窗口以 **`OnScreenOnly` 列表**为准——**`All` 列表的次序不是 z 序**（实测前台
    /// app 的窗口排在全部在屏窗口之后），离屏窗口（其它 Space / 最小化 / app 隐藏 /
    /// 台前调度收起）只在 `All` 里有，追加在在屏窗口之后（其相对次序不可靠，只保证全部
    /// 入列）。两次 IPC 都是 WindowServer 内存读取，亚毫秒。
    fn cg_windows() -> Vec<CgWindow> {
        fn parse(list: &CFArray<CFDictionary<*const c_void, *const c_void>>) -> Vec<CgWindow> {
            let key = |k: &'static str| CFString::from_static_string(k);
            let num = |dict: &CFDictionary<*const c_void, *const c_void>,
                       k: &'static str|
             -> Option<f64> {
                dict_lookup(dict, &key(k))
                    .and_then(|v| v.downcast::<CFNumber>())
                    .and_then(|n| n.to_f64())
            };
            let self_pid = std::process::id() as i32;
            let mut out = Vec::new();
            for i in 0..list.len() {
                let Some(dict) = list.get(i) else { continue };
                let Some(wid) = num(&dict, "kCGWindowNumber").map(|v| v as u32) else {
                    continue;
                };
                let pid = num(&dict, "kCGWindowOwnerPID").unwrap_or(0.0) as i32;
                let (w, h) = dict_lookup(&dict, &key("kCGWindowBounds"))
                    .and_then(|b| b.downcast::<CFDictionary<*const c_void, *const c_void>>())
                    .map(|b| {
                        (
                            num(&b, "Width").unwrap_or(0.0),
                            num(&b, "Height").unwrap_or(0.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                if !is_candidate(
                    num(&dict, "kCGWindowLayer").unwrap_or(-1.0),
                    pid,
                    self_pid,
                    num(&dict, "kCGWindowAlpha").unwrap_or(1.0),
                    w,
                    h,
                ) {
                    continue;
                }
                out.push(CgWindow {
                    wid,
                    pid,
                    name: dict_lookup(&dict, &key("kCGWindowName"))
                        .and_then(|v| v.downcast::<CFString>())
                        .map(|s| s.to_string())
                        .unwrap_or_default(),
                    on_screen: dict_lookup(&dict, &key("kCGWindowIsOnscreen"))
                        .and_then(|v| v.downcast::<CFBoolean>())
                        .is_some_and(|b| b == CFBoolean::true_value()),
                });
            }
            out
        }
        match (copy_all_windows(), copy_on_screen_windows()) {
            (Some(all), Some(on_screen)) => merge_z_order(parse(&on_screen), parse(&all)),
            // OnScreenOnly 极少见地返回空：退回 All 序，功能不中断
            (Some(all), None) => parse(&all),
            (None, _) => Vec::new(),
        }
    }

    /// 在屏候选（真 z 序）在前，`All` 独有的离屏候选按 `All` 序追加在后；wid 去重。
    fn merge_z_order(on_screen: Vec<CgWindow>, all: Vec<CgWindow>) -> Vec<CgWindow> {
        let mut seen: HashSet<u32> = HashSet::new();
        let mut out: Vec<CgWindow> = on_screen
            .into_iter()
            .filter(|c| seen.insert(c.wid))
            .collect();
        out.extend(all.into_iter().filter(|c| seen.insert(c.wid)));
        out
    }

    /// 进程准入结果缓存（每 pid 一次）：bundle id + 是否在台前调度舞台集合。
    struct AppCtx {
        staged: bool,
    }

    fn app_ctx<'a>(
        pid: i32,
        apps: &'a mut HashMap<i32, Option<AppCtx>>,
        stage_ids: &HashSet<String>,
    ) -> Option<&'a AppCtx> {
        apps.entry(pid)
            .or_insert_with(|| {
                let (admitted, bundle) = app_admission(pid);
                admitted.then(|| AppCtx {
                    staged: in_stage_set(bundle.as_deref(), stage_ids),
                })
            })
            .as_ref()
    }

    /// 合并 CG 顺序、WindowServer 事实与 Space / 舞台归属（见 `is_real_window`）。
    /// 标题取 WindowServer（跨 Space / 收起窗口都有，不经 app），回退 CG 名。
    /// 非主线程调用：WindowServer 批量 IPC；AX 仅用于前台 app 的聚焦窗口。
    fn enumerate(front_pid: Option<i32>) -> Vec<RawWindow> {
        let stage_ids = stage_app_ids();
        let mut apps: HashMap<i32, Option<AppCtx>> = HashMap::new();
        let cgs: Vec<CgWindow> = cg_windows()
            .into_iter()
            .filter(|c| app_ctx(c.pid, &mut apps, &stage_ids).is_some())
            .collect();
        let facts: HashMap<u32, WindowFacts> =
            query_windows(&cgs.iter().map(|c| c.wid).collect::<Vec<_>>())
                .into_iter()
                .map(|f| (f.wid, f))
                .collect();
        let spaces = space_window_ids();
        let visible_spaces = visible_space_window_ids();
        let focused_wid = front_pid.and_then(focused_window_id);

        cgs.into_iter()
            .filter_map(|cg| {
                let facts = facts.get(&cg.wid)?;
                let staged = app_ctx(cg.pid, &mut apps, &stage_ids)?.staged;
                let in_space = spaces.contains(&cg.wid);
                let in_visible_space = visible_spaces.contains(&cg.wid);
                if !is_real_window(facts, in_space, in_visible_space, staged) {
                    return None;
                }
                Some(RawWindow {
                    wid: cg.wid,
                    pid: cg.pid,
                    title: if facts.title.is_empty() {
                        cg.name
                    } else {
                        facts.title.clone()
                    },
                    focused: focused_wid == Some(cg.wid),
                })
            })
            .collect()
    }

    /// 盖章（只前进不倒退）：两个盖章点并发乱序完成时以较新时刻为准。
    fn stamp_recency(wid: u32, at: std::time::Instant) {
        lock_or_recover(&RECENCY)
            .entry(wid)
            .and_modify(|t| *t = (*t).max(at))
            .or_insert(at);
    }

    /// MRU 平铺定序：聚焦窗置顶 → 台账有章的窗口按时间降序 → 无章窗口保持枚举序
    /// （在屏 z 序 / 离屏追加尾）。冷启动台账为空时整体退化为纯枚举序（现状行为）。
    /// 同 app 的未盖章窗口**继承该 app 最新盖章时间**（锚点，本列表内推导）：同 app
    /// 窗内换窗无激活事件、z 序即逐窗序，锚点让「A 激活后窗内换到 A2」的 A2 仍压
    /// A1（等值内稳定排序保持 z 序）。**前台 app 的未盖章窗口不继承**——继承会把
    /// 前台兄弟窗整组抬到真上一窗（常在别的 app / 离屏）之前，击穿「次项 = 上一
    /// 窗口」；未盖章 = 台账未知 = 排尾。**不按 app 分组**——分组会把跨 app 的近期
    /// 序打散（真实近期序 A1→C1→A2→B1 在分组下呈现为 A 卡[A1, A2] | C 卡 | B 卡）。
    /// 聚焦窗口置顶是稳定排序：z 序首项可能是另一 app 的非激活浮窗（layer 0、不夺
    /// 前台），当前窗口在列表内时平铺首项须是它、次项才是上一窗口（Cmd+Tab 语义）；
    /// 不在列表内（从主界面唤出 / 无聚焦信息）时首项已是「上一窗口」，初始选中由
    /// [`initial_flat_index`] 判定。残余误差（接受，不修）：前台 app 窗内换窗后立即
    /// 唤出且期间无任何激活——被换下的窗口排尾，下次激活自愈；同 app 窗内换窗的
    /// 完整逐窗追踪需 AX 聚焦窗观察者（AltTab 方案，未做）。
    pub fn order_windows(
        mut raw: Vec<RawWindow>,
        recency: &HashMap<u32, std::time::Instant>,
        front_pid: Option<i32>,
    ) -> Vec<RawWindow> {
        // app 锚点：本次列表中该 app 窗口的最新盖章时间（app 最近一次激活的近似，
        // 在列表内推导而非独立 pid 台账——进程退出后的 pid 复用不会误锚新 app）
        let mut anchors: HashMap<i32, std::time::Instant> = HashMap::new();
        for w in &raw {
            if let Some(t) = recency.get(&w.wid) {
                anchors
                    .entry(w.pid)
                    .and_modify(|prev| {
                        if *prev < *t {
                            *prev = *t;
                        }
                    })
                    .or_insert(*t);
            }
        }
        // 有效时间：本窗盖章 > 继承 app 锚点（前台 app 例外）> 无（排尾）
        let effective = |w: &RawWindow| {
            recency.get(&w.wid).copied().or_else(|| {
                if front_pid == Some(w.pid) {
                    None
                } else {
                    anchors.get(&w.pid).copied()
                }
            })
        };
        raw.sort_by_key(|w| {
            (
                std::cmp::Reverse(w.focused),
                std::cmp::Reverse(effective(w)),
            )
        });
        raw
    }

    /// 初始选中平铺下标：拾取「上一窗口」的前提是当前窗口也在列表里（首项即它）。
    /// 当前窗口不在列表内——从主界面唤出（主窗是 NonactivatingPanel，自身被排除）
    /// 或前台 app 无窗口入列——时首项已是上一窗口，从 0 开始。只有一项时恒选 0。
    /// AX 聚焦信息不可得时无法区分「首项是否当前窗口」，沿用 z 序首项即当前窗口的
    /// 假设（前台 app 有窗口入列即选次项）。
    pub fn initial_flat_index(
        total: usize,
        main_was_visible: bool,
        front_app_listed: bool,
    ) -> usize {
        if !main_was_visible && front_app_listed && total > 1 {
            1
        } else {
            0
        }
    }

    // ── app 身份（主线程）───────────────────────────────────────────────────

    /// NSImage → 指定边长的 PNG data URL（drawInRect 等比缩放，lockFocus 走 AppKit）。
    fn nsimage_to_png_data_url(image: &NSImage, size: f64) -> Option<String> {
        use objc2::AnyThread;
        use objc2_app_kit::{
            NSBitmapImageFileType, NSBitmapImageRep, NSCompositingOperation, NSGraphicsContext,
            NSImageInterpolation,
        };
        use objc2_foundation::{NSDictionary, NSString};
        // lockFocus 需主线程：非主线程直接放弃（返回 None，前端回退无图标）
        let _mtm = MainThreadMarker::new()?;
        let canvas = NSImage::initWithSize(NSImage::alloc(), NSSize::new(size, size));
        #[allow(deprecated)]
        canvas.lockFocus();
        if let Some(ctx) = NSGraphicsContext::currentContext() {
            ctx.setImageInterpolation(NSImageInterpolation::High);
        }
        image.drawInRect_fromRect_operation_fraction(
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size, size)),
            NSRect::new(NSPoint::new(0.0, 0.0), image.size()),
            NSCompositingOperation::Copy,
            1.0,
        );
        #[allow(deprecated)]
        canvas.unlockFocus();
        let tiff = canvas.TIFFRepresentation()?;
        let rep = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
        let props = NSDictionary::<NSString, objc2::runtime::AnyObject>::new();
        // SAFETY: rep / props 为合法对象，方法仅做编码不改变可变状态
        let png =
            unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) };
        Some(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png?.to_vec())
        ))
    }

    fn app_identity(pid: i32) -> AppIdentity {
        if let Some(cached) = lock_or_recover(&ICONS).get(&pid) {
            return cached.clone();
        }
        let identity = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .map(|app| {
                (
                    app.localizedName()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| pid.to_string()),
                    app.icon()
                        .and_then(|icon| nsimage_to_png_data_url(&icon, 64.0)),
                )
            })
            .unwrap_or((pid.to_string(), None));
        lock_or_recover(&ICONS).insert(pid, identity.clone());
        identity
    }

    // ── 缩略图采集 ──────────────────────────────────────────────────────────

    /// 采集单窗口全尺寸帧 → 缩放编码 → data URL。不可用帧返回 None（见
    /// `image::scaled_jpeg_cover_top`：窗口已关闭 / 全透明 / 纯白；台前调度收起的窗口只剩
    /// 「全尺寸画布上一小块快照」）——这类帧不入缓存，以保留在屏时的好帧。
    /// 非主线程调用（同步 WindowServer IPC）。
    fn capture_thumbnail(wid: u32) -> Option<String> {
        let image = crate::platform::skylight::capture_window(wid)?;
        let bytes = crate::platform::image::scaled_jpeg_cover_top(
            image.as_CFTypeRef() as *mut c_void,
            THUMB_MAX_W,
            THUMB_MAX_H,
            // 0.9 保文字边缘：2x 瓦片下 0.8 的 JPEG 压缩损失叠加缩放会明显发虚
            0.9,
        )?;
        Some(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        ))
    }

    /// 采集并入缓存，返回是否采到有效帧（= 该窗口有可采表面）；面板仍可见且仍是 `gen`
    /// 这次 show 时同步投递到面板（采集期间面板已关闭：帧仍有效——窗口当时在屏——只缓存
    /// 不投递）。非主线程调用。
    fn cache_thumbnail(app: &AppHandle, wid: u32, gen: u64) -> bool {
        let Some(url) = capture_thumbnail(wid) else {
            return false;
        };
        lock_or_recover(&THUMBS).insert(wid, url.clone());
        if SHOW_GEN.load(Ordering::SeqCst) != gen || !VISIBLE.load(Ordering::SeqCst) {
            return true;
        }
        let app = app.clone();
        let app_deliver = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(window) = app_deliver.get_webview_window(LABEL) {
                let payload = serde_json::to_string(&serde_json::json!({ "id": wid, "data": url }))
                    .unwrap_or_default();
                let _ = window.eval(format!(
                    "window.dispatchEvent(new CustomEvent('__switcher_thumb',{{detail:{payload}}}))"
                ));
            }
        });
        true
    }

    /// show 后台线程内顺序采集：同步 IPC ~25–80ms/窗，逐张投递；串行天然限流，不冲击
    /// WindowServer / replayd。无录屏权限不采集（前端按 thumbnails=false 显示提示）。
    /// 面板中途关闭 / 代次变化即停（剩余窗口不再采集，避免白跑）。返回采到有效帧的
    /// wid（有可采表面的窗口：在屏 / 其它 Space）。
    fn capture_thumbnails(app: &AppHandle, wids: Vec<u32>, gen: u64) -> Vec<u32> {
        if !crate::platform::permission::check_screen_recording() {
            return Vec::new();
        }
        let mut capturable = Vec::new();
        for wid in wids {
            if !VISIBLE.load(Ordering::SeqCst) || SHOW_GEN.load(Ordering::SeqCst) != gen {
                break;
            }
            if cache_thumbnail(app, wid, gen) {
                capturable.push(wid);
            }
        }
        capturable
    }

    /// 面板打开期间实时刷新：每 `THUMB_REFRESH_MS` 重采在屏的、首轮采到有效帧的窗口，
    /// 每轮最多 `THUMB_REFRESH_BATCH` 张轮转——窗口多时不致整轮重采持续占满
    /// WindowServer。其它 Space / 已收起的窗口没有实时意义（再次采集也拿不到新帧），
    /// 只刷在屏者。面板关闭（VISIBLE 落下 / 代次变化）即退出；仍在 show 的阻塞线程内，
    /// 无定时器机制。
    fn refresh_while_visible(app: &AppHandle, capturable: HashSet<u32>, gen: u64) {
        if capturable.is_empty() {
            return;
        }
        let mut cursor = 0usize;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(THUMB_REFRESH_MS));
            if !VISIBLE.load(Ordering::SeqCst) || SHOW_GEN.load(Ordering::SeqCst) != gen {
                return;
            }
            let on_screen: Vec<u32> = cg_windows()
                .into_iter()
                .filter(|c| c.on_screen && capturable.contains(&c.wid))
                .map(|c| c.wid)
                .collect();
            if on_screen.is_empty() {
                continue;
            }
            for _ in 0..THUMB_REFRESH_BATCH.min(on_screen.len()) {
                if !VISIBLE.load(Ordering::SeqCst) || SHOW_GEN.load(Ordering::SeqCst) != gen {
                    return;
                }
                cache_thumbnail(app, on_screen[cursor % on_screen.len()], gen);
                cursor = cursor.wrapping_add(1);
            }
        }
    }

    // ── 后台缓存 ────────────────────────────────────────────────────────────

    /// 观察者 token 由通知中心持有（常驻不移除）；block 必须保活到进程结束
    struct StandingBlock(#[allow(dead_code)] block2::RcBlock<dyn Fn(*mut AnyObject)>);
    unsafe impl Send for StandingBlock {}
    unsafe impl Sync for StandingBlock {}
    static FRONTMOST_BLOCK: Mutex<Option<StandingBlock>> = Mutex::new(None);

    extern "C" {
        static NSWorkspaceDidActivateApplicationNotification: *mut AnyObject;
    }

    /// 后台采集单飞守卫：正常返回 / panic 都释放 `BG_CAPTURING`（panic 展开时 Drop 仍执行）
    struct BgCaptureGuard;
    impl Drop for BgCaptureGuard {
        fn drop(&mut self) {
            BG_CAPTURING.store(false, Ordering::SeqCst);
        }
    }

    /// 本次后台采集的目标集：前台 app 的在屏窗口（本次激活需要最新帧）+ 上一轮不在屏的
    /// 新窗口（台前调度舞台整组回屏，即使已有旧缓存也刷新）+ 尚无缓存的窗口。其余在屏
    /// 窗口已有可用帧，不重复采集——稳态下每次激活只采前台 app 的少量窗口。
    fn background_targets(
        on_screen: &[CgWindow],
        front_pid: Option<i32>,
        cached: &HashSet<u32>,
        previously_on_screen: &HashSet<u32>,
    ) -> Vec<u32> {
        on_screen
            .iter()
            .filter(|w| {
                w.on_screen
                    && (Some(w.pid) == front_pid
                        || !previously_on_screen.contains(&w.wid)
                        || !cached.contains(&w.wid))
            })
            .map(|w| w.wid)
            .collect()
    }

    /// 阻塞线程：等台前调度转场结束 → 采目标集 → 仍有未采到的目标再重试。
    /// 激活通知在转场开始时触发，同组堆叠窗口稍后才在屏，转场中的窗口交出缩放残帧
    /// （AltTab 的 partial frame 问题）。每轮重新枚举，目标集随窗口变化收敛。
    fn background_capture_task(app: &AppHandle) {
        std::thread::sleep(std::time::Duration::from_millis(STAGE_TRANSITION_MS));
        if VISIBLE.load(Ordering::SeqCst) {
            return;
        }
        let front_pid = crate::platform::focus::current_frontmost_pid();
        let on_screen: Vec<CgWindow> = cg_windows()
            .into_iter()
            .filter(|c| c.on_screen && app_admission(c.pid).0)
            .collect();
        let cached: HashSet<u32> = lock_or_recover(&THUMBS).keys().copied().collect();
        let mut pending = {
            let mut seen = lock_or_recover(&ON_SCREEN_SEEN);
            let targets = background_targets(&on_screen, front_pid, &cached, &seen);
            *seen = on_screen.iter().map(|c| c.wid).collect();
            targets
        };
        // 只重试上一轮失败的目标：成功的不重采；新出现的窗口留给下一次激活（避免转场期
        // 无界扩张）。3 轮后放弃，无缓存的窗口退回 app 图标
        let gen = SHOW_GEN.load(Ordering::SeqCst);
        for attempt in 0..BG_CAPTURE_ATTEMPTS {
            if pending.is_empty() {
                return;
            }
            let mut failed = Vec::new();
            for wid in pending {
                if VISIBLE.load(Ordering::SeqCst) {
                    return;
                }
                if !cache_thumbnail(app, wid, gen) {
                    failed.push(wid);
                }
            }
            if failed.is_empty() || attempt + 1 == BG_CAPTURE_ATTEMPTS {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(BG_RETRY_MS));
            pending = failed;
        }
    }

    /// 前台 app 激活 → 后台补缓存 + 使用序盖章。被台前调度收起 / 最小化的窗口没有可采的全尺寸表面
    /// （系统只留一份带透视的缩小条带快照），切换器只能复用在屏帧——此观察器保证每个
    /// 上过舞台的窗口都有清晰缩略图；同时给前台 app 的 AX 聚焦窗盖 `RECENCY` 使用序
    /// 章（定序见 [`order_windows`]），盖章先于且独立于下方采集门控。采集目标集见
    /// [`background_targets`]，单飞（[`BgCaptureGuard`]）防快速切换 app 时堆叠
    /// WindowServer IPC。首次唤出时注册一次，常驻。
    pub fn register_background_capture() {
        let mut guard = lock_or_recover(&FRONTMOST_BLOCK);
        if guard.is_some() {
            return;
        }
        let block: block2::RcBlock<dyn Fn(*mut AnyObject)> = block2::RcBlock::new(|_| {
            // 激活即盖章使用序（与下方采集门控无关：面板打开中 / 无录屏权限都照盖，
            // 排序不依赖缩略图权限）。时间取通知到达时刻——盖章任务乱序完成也不互相
            // 倒挂。通知在发送线程回调；盖章与采集都走阻塞线程，不占回调线程。
            let stamped_at = std::time::Instant::now();
            tauri::async_runtime::spawn_blocking(move || {
                // 前台 pid 到任务执行时再查（回调到 spawn 之间 frontmost 可能又
                // 变，毫秒级误差下次激活自愈）
                if let Some(pid) = crate::platform::focus::current_frontmost_pid() {
                    if let Some(wid) = focused_window_id(pid) {
                        stamp_recency(wid, stamped_at);
                    }
                }
            });
            // 采集门控照旧：面板打开中不后台补帧，无录屏权限不采集
            if VISIBLE.load(Ordering::SeqCst)
                || !crate::platform::permission::check_screen_recording()
            {
                return;
            }
            let Some(app) = lock_or_recover(&APP).clone() else {
                return;
            };
            if BG_CAPTURING.swap(true, Ordering::SeqCst) {
                return;
            }
            // guard 随闭包移动：任务未执行即被丢弃时也能复位单飞标志
            let guard = BgCaptureGuard;
            tauri::async_runtime::spawn_blocking(move || {
                let _guard = guard;
                background_capture_task(&app);
            });
        });
        unsafe {
            let ws = NSWorkspace::sharedWorkspace();
            let center: *mut AnyObject = objc2::msg_send![&ws, notificationCenter];
            let observer: *mut AnyObject = objc2::msg_send![
                center,
                addObserverForName: NSWorkspaceDidActivateApplicationNotification,
                object: core::ptr::null_mut::<AnyObject>(),
                queue: core::ptr::null_mut::<AnyObject>(),
                usingBlock: &*block
            ];
            if !observer.is_null() {
                *guard = Some(StandingBlock(block));
            }
        }
    }

    // ── 覆盖窗口 ─────────────────────────────────────────────────────────────

    /// 仅创建窗口（不含材质配置）。可在任意非主线程调用：build 内部 dispatch 到主线程，
    /// **禁止**在 run_on_main_thread 同步闭包内调用（dispatch + 等待与主线程死锁）。
    fn build_window(app: &AppHandle) -> bool {
        PAGE_READY.store(false, Ordering::SeqCst);
        WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("window-switcher.html".into()))
            .title("")
            .inner_size(1200.0, 800.0)
            .resizable(false)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .visible(false)
            .on_page_load(|_webview, payload| {
                if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                    PAGE_READY.store(true, Ordering::SeqCst);
                }
            })
            .build()
            .is_ok()
    }

    /// 原生层配置（主线程）：NonactivatingPanel + 状态栏层级 + 跨 Space / 全屏 Space 可见。
    fn configure_window(app: &AppHandle) {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        // 焦点丢失即取消（点击另一块屏上的 app / 系统弹窗抢焦点）：覆盖层只铺光标屏，
        // 不挂这条会出现面板留在原屏、键盘已归别处的半挂状态。窗口事件在主线程回调。
        let app_for_focus = app.clone();
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Focused(false)) {
                on_focus_lost(&app_for_focus);
            }
        });
        let Ok(raw) = window.ns_window() else { return };
        let raw = raw.cast::<NSWindow>();
        let Some(ns_window) = (unsafe { raw.as_ref() }) else {
            return;
        };
        // 全屏透明窗口不铺 Mica（整屏 BehindWindow 模糊代价高），视觉全由 CSS 承担；
        // 无原生阴影（覆盖整屏）。
        crate::platform::window::apply_cached_appearance(&window);
        // ns_window 经 as_ref Some 分支非空校验；convert_to_panel 内部自管 null 检查。
        crate::platform::panel::convert_to_panel(raw.cast());
        ns_window.setLevel(NSStatusWindowLevel + 1);
        ns_window.setCollectionBehavior(
            NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Transient
                | NSWindowCollectionBehavior::CanJoinAllSpaces,
        );
        ns_window.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
        ns_window.setIgnoresMouseEvents(true);
        ns_window.setAlphaValue(0.0);
        ns_window.setHasShadow(false);
        ns_window.orderFrontRegardless();
    }

    /// 主线程预建单窗口 overlay（布局面板启用时 setup 调用，避免首次 hover 冷启动）。
    pub fn prepare_window(app: &AppHandle) {
        if ensure_window(app) {
            let app_for_main = app.clone();
            let _ = app.run_on_main_thread(move || configure_window(&app_for_main));
        }
    }

    fn ensure_window(app: &AppHandle) -> bool {
        use tauri::Manager;
        if app.get_webview_window(LABEL).is_some() {
            return true;
        }
        if !build_window(app) {
            return false;
        }
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let app_clone = app.clone();
        let _ = app
            .run_on_main_thread(move || {
                configure_window(&app_clone);
                let _ = tx.send(());
            })
            .map_err(|e| e.to_string());
        rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok()
    }

    /// 冷启动：等页面 Finished（Vue 挂载前 eval 会落在 about:blank 被丢弃）。
    fn wait_page_ready() {
        let deadline = std::time::Instant::now() + PAGE_READY_WAIT;
        while !PAGE_READY.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    /// 光标所在屏全帧（Cocoa）；找不到时退主屏。
    fn cursor_screen_frame() -> Option<NSRect> {
        let mtm = MainThreadMarker::new()?;
        let loc = NSEvent::mouseLocation();
        NSScreen::screens(mtm)
            .iter()
            .map(|s| s.frame())
            .find(|f| {
                loc.x >= f.origin.x
                    && loc.x < f.origin.x + f.size.width
                    && loc.y >= f.origin.y
                    && loc.y < f.origin.y + f.size.height
            })
            .or_else(|| NSScreen::mainScreen(mtm).map(|s| s.frame()))
    }

    // ── show / hide ─────────────────────────────────────────────────────────

    /// 主线程：呈现前统一避让主窗、记录原前台 PID。返回主窗是否原本可见。
    ///
    /// 布局面板与切换面板共用这一条前置链：主窗可见时先隐藏（其 restore 把焦点还给
    /// 原 app），并把「当前窗口不在列表内」传给切换器的初始选中判定。
    fn prepare_show(app: &AppHandle) -> bool {
        let main_was_visible = crate::runtime::shortcut::is_window_visible();
        let prev = if main_was_visible {
            // 先读主窗记录的原前台：hide_main 的 restore_captured 会消费它
            let prev = crate::platform::focus::captured_pid();
            crate::runtime::window::hide_main(app);
            // 对齐 hide_window 命令路径：所有 Rust 端直调 hide_main 的路径一律补
            // WebContent 内存水位检查（超 350M 触发 navigate 重载）；面板是高频
            // 唤起入口，恰是最不应漏检的路径
            crate::runtime::window::maybe_reload_webview(app);
            prev
        } else {
            // 布局命令据此定位要操作的窗口
            crate::platform::focus::capture_frontmost();
            crate::platform::focus::captured_pid()
        };
        // 激活是异步的：hide_main 后 frontmost 可能瞬时仍是 Voidnix 自身，用主窗记录的
        // 原 pid 兜底
        PREV_PID.store(
            crate::platform::focus::current_frontmost_pid().unwrap_or(prev),
            Ordering::SeqCst,
        );
        main_was_visible
    }

    /// 主线程：光标屏全帧呈现 + 取 key。
    ///
    /// 已在可见态（布局条 → 切换面板这类同窗面板切换）时只复用窗口与 key，
    /// 不再从 alpha=0 重播淡入（否则会闪一下空窗）。
    fn present_overlay(window: &tauri::WebviewWindow) -> bool {
        use objc2_app_kit::NSWindowAnimationBehavior;
        let Ok(raw_ptr) = window.ns_window() else {
            return false;
        };
        let raw_ptr = raw_ptr.cast::<NSWindow>();
        let Some(ns_window) = (unsafe { raw_ptr.as_ref() }) else {
            return false;
        };
        let frame = cursor_screen_frame()
            .unwrap_or_else(|| NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));
        ns_window.setAnimationBehavior(NSWindowAnimationBehavior::None);
        ns_window.setFrame_display(frame, true);
        // Space 迁移须在 claim key 之前；跨屏后二次绑定（部分 macOS 一次不够）
        let window_number: NSInteger = ns_window.windowNumber();
        let _ = crate::platform::skylight::move_window_to_active_space(window_number as i64);
        let _ = crate::platform::skylight::move_window_to_active_space(window_number as i64);
        // 先恢复事件捕获再露脸（窗口服务器视觉与 hit-test 更新异步步趋）
        crate::platform::window::capture_mouse_events(ns_window);
        let already_visible = ns_window.alphaValue() > 0.05;
        if !already_visible {
            ns_window.setAlphaValue(0.0);
        }
        ns_window.orderFrontRegardless();
        // NonactivatingPanel：取得键盘焦点但不激活 NSApp，原前台 app 保持 frontmost
        ns_window.makeKeyWindow();
        if already_visible {
            ns_window.setAlphaValue(1.0);
        } else {
            crate::platform::window::animate_panel(ns_window, Some(1.0), frame, ANIM_SECS, true);
        }
        true
    }

    /// 布局面板 show 单飞守卫：清除 `LAYOUT_SHOWING`（panic 也复位）。
    struct LayoutShowGuard;
    impl Drop for LayoutShowGuard {
        fn drop(&mut self) {
            LAYOUT_SHOWING.store(false, Ordering::SeqCst);
        }
    }

    /// 顶部悬停唤出布局面板：只呈现顶部布局条，不枚举窗口、不组装切换器数据。
    pub fn show_layout_panel(app: &AppHandle) {
        if !crate::extensions::window_manager::window_snap::is_enabled()
            || VISIBLE.load(Ordering::SeqCst)
            || LAYOUT_SHOWING.swap(true, Ordering::SeqCst)
        {
            return;
        }
        *lock_or_recover(&APP) = Some(app.clone());
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _guard = LayoutShowGuard;
            if !ensure_window(&app) {
                return;
            }
            wait_page_ready();
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let app_clone = app.clone();
            if app
                .run_on_main_thread(move || {
                    if !VISIBLE.load(Ordering::SeqCst)
                        && crate::extensions::window_manager::window_snap::is_enabled()
                    {
                        show_layout_impl(&app_clone);
                    }
                    let _ = tx.send(());
                })
                .is_err()
            {
                return;
            }
            let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
        });
    }

    /// 主线程：呈现布局面板（窗口呈现 + 注入布局条数据；切换器数据不注入）。
    fn show_layout_impl(app: &AppHandle) {
        let _ = prepare_show(app);
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        if !present_overlay(&window) {
            return;
        }
        SHOW_GEN.fetch_add(1, Ordering::SeqCst);
        *lock_or_recover(&SHOWN_AT) = Some(std::time::Instant::now());
        crate::extensions::window_manager::window_snap::inject_show(app);
    }

    /// 收起布局面板（内部转主线程）。`restore_focus` 为 false 时不抢回焦点——
    /// 面板失去 key 是因为用户/系统已把焦点交给别处。
    pub fn hide_layout_panel(app: &AppHandle, restore_focus: bool) {
        let app_clone = app.clone();
        let _ = app.run_on_main_thread(move || hide_layout_impl(&app_clone, restore_focus));
    }

    /// 主线程：布局面板离场。切换面板若存在则窗口复用，不淡出整窗。
    fn hide_layout_impl(app: &AppHandle, restore_focus: bool) {
        // 先清逻辑可见态：resignKeyWindow 会派生 Focused(false)，不清会让焦点回调
        // 再次进入本条路径（双重淡出 / 双重焦点归还）
        crate::extensions::window_manager::window_snap::clear_visible();
        crate::extensions::window_manager::window_snap::inject_prehide(app);
        let hide_gen = SHOW_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        *lock_or_recover(&SHOWN_AT) = None;
        let keep_window = VISIBLE.load(Ordering::SeqCst);
        if !keep_window {
            if let Some(window) = app.get_webview_window(LABEL) {
                if let Ok(raw) = window.ns_window() {
                    let raw = raw.cast::<NSWindow>();
                    if let Some(ns_window) = unsafe { raw.as_ref() } {
                        ns_window.setIgnoresMouseEvents(true);
                        ns_window.resignKeyWindow();
                        let frame = ns_window.frame();
                        crate::platform::window::animate_panel(
                            ns_window,
                            Some(0.0),
                            frame,
                            ANIM_SECS,
                            false,
                        );
                    }
                }
            }
        }
        // 先让 NSWindow 的 alpha 淡出带走布局条，淡出结束后再派发 hide 复位 Vue 状态。
        // SHOW_GEN 守卫：淡出期间用户再次唤起（布局或切换）时，迟到的 hide 不得杀掉新面板。
        let app_hide = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs_f64(ANIM_SECS + 0.03));
            let app_inner = app_hide.clone();
            let _ = app_hide.run_on_main_thread(move || {
                if SHOW_GEN.load(Ordering::SeqCst) != hide_gen {
                    return;
                }
                crate::extensions::window_manager::window_snap::inject_hide(&app_inner);
            });
        });
        if restore_focus && !keep_window {
            let pid = PREV_PID.load(Ordering::SeqCst);
            let app_restore = app.clone();
            // 焦点归还等淡出结束，避免中途激活原 app 让离场卡顿。
            // 代次守卫：淡出期间再次唤起（快速移出又移回）时不得把焦点从新面板抢走。
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs_f64(ANIM_SECS));
                let _ = app_restore.run_on_main_thread(move || {
                    if SHOW_GEN.load(Ordering::SeqCst) == hide_gen {
                        restore_prev(pid);
                    }
                });
            });
        }
    }

    /// 切换面板当前是否可见（布局面板触发时互斥判定）。
    pub fn is_switcher_visible() -> bool {
        VISIBLE.load(Ordering::SeqCst)
    }

    /// 收起切换面板（开关关闭时调用；未显示则 no-op）。
    pub fn dismiss_switcher(app: &AppHandle) {
        if VISIBLE.load(Ordering::SeqCst) {
            hide_impl(app, true);
        }
    }

    /// 主线程：组装快照 → 光标屏全屏呈现 → 注入数据。返回待采集缩略图的 wid 列表。
    fn show_impl(
        app: &AppHandle,
        raw: Vec<RawWindow>,
        front_pid: Option<i32>,
        hold: bool,
    ) -> Vec<u32> {
        // 无可切换窗口：不呈现 overlay（否则会留下一层看不见却吞鼠标/键盘的全屏透明窗）。
        // 主窗避让、布局条收起等副作用一律不做，快捷键等价 no-op。
        if raw.is_empty() {
            return Vec::new();
        }
        // 布局面板与切换面板互斥呈现：静默收起布局条（窗口复用，不淡出）。
        // 无论布局面板当前是否可见都派发一次 hide，清掉「离场动画被新 show 打断」
        // 留下的 exiting 残留态，避免不可见的布局条继续占位。
        crate::extensions::window_manager::window_snap::inject_hide(app);
        // 主窗可见时当前窗口是 Voidnix 自身（不在切换器列表里）：先隐藏并还原焦点，
        // 同时把「当前窗口不在列表内」传给初始选中判定——不能把首项当当前窗口而选次项。
        let main_was_visible = prepare_show(app);

        // 使用序盖章与裁剪：show 时给聚焦窗补章（前台 app 窗内换窗无激活事件，show
        // 是它的唯一捕获点），台账随 live 窗口集裁剪（关闭的窗口不占位）再快照定序。
        // live 集在 raw 移动前算好，与 THUMBS 裁剪共用（ordered 是 raw 的排列）
        let live: HashSet<u32> = raw.iter().map(|w| w.wid).collect();
        {
            let mut recency = lock_or_recover(&RECENCY);
            if let Some(focused) = raw.iter().find(|w| w.focused) {
                recency.insert(focused.wid, std::time::Instant::now());
            }
            recency.retain(|k, _| live.contains(k));
        }
        let ordered = order_windows(raw, &lock_or_recover(&RECENCY), front_pid);
        let total = ordered.len();
        let front_app_listed = front_pid.is_some_and(|pid| ordered.iter().any(|w| w.pid == pid));
        let initial_index = initial_flat_index(total, main_was_visible, front_app_listed);

        // 缓存只保留本次仍在的窗口（关闭的窗口不累积）。
        lock_or_recover(&THUMBS).retain(|k, _| live.contains(k));

        let Some(window) = app.get_webview_window(LABEL) else {
            return Vec::new();
        };
        if !present_overlay(&window) {
            return Vec::new();
        }

        SHOW_GEN.fetch_add(1, Ordering::SeqCst);
        // 先记 show 时刻再置 VISIBLE：焦点丢失的宽限期判定依赖它
        *lock_or_recover(&SHOWN_AT) = Some(std::time::Instant::now());
        VISIBLE.store(true, Ordering::SeqCst);
        // 只持锁做缓存查找：app 图标编码走 AppKit 主线程，不应延长 THUMBS 锁持有。
        let windows: Vec<SwitcherWindow> = {
            let thumbs = lock_or_recover(&THUMBS);
            ordered
                .into_iter()
                .map(|w| SwitcherWindow {
                    id: w.wid,
                    pid: w.pid,
                    title: w.title,
                    thumb: thumbs.get(&w.wid).cloned(),
                })
                .collect()
        };
        // app 身份表按首次出现去重：图标每 app 编码一次，瓦片按 pid 取用
        let mut seen: HashSet<i32> = HashSet::new();
        let apps: Vec<SwitcherApp> = windows
            .iter()
            .filter(|w| seen.insert(w.pid))
            .map(|w| {
                let (app, icon) = app_identity(w.pid);
                SwitcherApp {
                    pid: w.pid,
                    app,
                    icon,
                }
            })
            .collect();
        let data = SwitcherData {
            windows,
            apps,
            thumbnails: crate::platform::permission::check_screen_recording(),
            initial_index,
        };
        let json = serde_json::to_string(&data).unwrap_or_default();
        let _ = window.eval(format!(
            "window.__switcherData = {json}; window.dispatchEvent(new CustomEvent('__switcher_show'));"
        ));
        let wids: Vec<u32> = data.windows.iter().map(|w| w.id).collect();
        // Cmd+Tab 语义：按住 Option 期间面板常驻；松开 Option 提交当前选中。
        // 若面板呈现前已松开（快速点按），直接提交，不等一个永远不会来的 flagsChanged。
        if hold {
            if crate::platform::input::option_is_down() {
                install_option_monitor(app);
                if !crate::platform::input::option_is_down() {
                    commit_current(app);
                }
            } else {
                commit_current(app);
            }
        }
        wids
    }

    /// show 单飞守卫：清除 `SHOWING`（panic 也复位）。由 `on_shortcut` 置位，
    /// 呈现完成（或失败）后释放，期间的连按转存到 `PENDING_NEXT`。
    struct ShowGuard;
    impl Drop for ShowGuard {
        fn drop(&mut self) {
            SHOWING.store(false, Ordering::SeqCst);
        }
    }

    fn dispatch_next(app: &AppHandle) {
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.eval("window.dispatchEvent(new Event('__switcher_next'))");
        }
    }

    /// 安装全局 Option 松开监听（主线程；已存在则先移除）。
    fn install_option_monitor(app: &AppHandle) {
        remove_option_monitor();
        let app = app.clone();
        let monitors = crate::platform::input::on_option_release(move || {
            let app_for_main = app.clone();
            let _ = app.run_on_main_thread(move || commit_current(&app_for_main));
        });
        OPTION_MONITOR.with(|slot| *slot.borrow_mut() = Some(monitors));
    }

    /// 移除 Option 松开监听（主线程；无监听时 no-op）。
    fn remove_option_monitor() {
        OPTION_MONITOR.with(|slot| {
            if let Some(monitors) = slot.borrow_mut().take() {
                crate::platform::input::remove_option_release(&monitors);
            }
        });
    }

    /// 松手提交：交给前端按当前选中项走 switch_to_window（与点击同一条路径）。
    /// 前端负责隐藏与聚焦；这里只移除监听并派发一次性事件。
    fn commit_current(app: &AppHandle) {
        remove_option_monitor();
        if !VISIBLE.load(Ordering::SeqCst) {
            return;
        }
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.eval("window.dispatchEvent(new Event('__switcher_commit'))");
        }
    }

    /// 后台线程：确保窗口就绪 → 枚举 → 主线程呈现 → 异步采集缩略图。
    fn show_flow(app: AppHandle, front_pid: Option<i32>, hold: bool) {
        let show_guard = ShowGuard;
        if !ensure_window(&app) {
            return;
        }
        wait_page_ready();
        let raw = enumerate(front_pid);
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u32>>();
        let app_clone = app.clone();
        if app
            .run_on_main_thread(move || {
                let _ = tx.send(show_impl(&app_clone, raw, front_pid, hold));
            })
            .is_err()
        {
            PENDING_NEXT.store(false, Ordering::SeqCst);
            return;
        }
        let Ok(wids) = rx.recv_timeout(std::time::Duration::from_secs(10)) else {
            PENDING_NEXT.store(false, Ordering::SeqCst);
            return;
        };
        drop(show_guard);
        // 呈现前到达的连按在此补一步；呈现失败（窗口丢失）则丢弃，不污染下次唤出
        if VISIBLE.load(Ordering::SeqCst) && PENDING_NEXT.swap(false, Ordering::SeqCst) {
            dispatch_next(&app);
        } else {
            PENDING_NEXT.store(false, Ordering::SeqCst);
        }
        // 代次在 show_impl 自增之后读取：采集期间再次 show 的帧不向旧代次投递
        let gen = SHOW_GEN.load(Ordering::SeqCst);
        let capturable = capture_thumbnails(&app, wids, gen);
        refresh_while_visible(&app, capturable.into_iter().collect(), gen);
    }

    /// 面板失去 key（点击另一块屏上的 app / 系统弹窗抢焦点）：淡出但不归还焦点——
    /// 用户已把焦点交给别处。宽限期内先延迟复核：hide_main 的焦点归还是异步激活，可能
    /// 晚于面板 makeKey 落地；宽限期结束时仍未重新成为 key 才按真实失焦取消。
    /// 布局面板与切换面板共用同一 overlay 窗口，同样适用（布局面板被抢焦点 = 用户已离开）。
    fn on_focus_lost(app: &AppHandle) {
        let switcher_visible = VISIBLE.load(Ordering::SeqCst);
        let layout_visible = crate::extensions::window_manager::window_snap::is_visible();
        if !switcher_visible && !layout_visible {
            return;
        }
        let shown = *lock_or_recover(&SHOWN_AT);
        if shown
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(FOCUS_HIDE_GRACE_MS))
        {
            defer_focus_check(app);
            return;
        }
        // 事件与窗口 key 状态可能瞬时错位：仍为 key 则忽略，避免误关可用面板
        if !switcher_is_key(app) {
            hide_current_panel(app, false);
        }
    }

    /// 收起当前可见的面板（切换面板优先——两者互斥，防御性判定）。
    pub fn hide_current_panel(app: &AppHandle, restore_focus: bool) {
        if VISIBLE.load(Ordering::SeqCst) {
            hide_impl(app, restore_focus);
        } else if crate::extensions::window_manager::window_snap::is_visible() {
            if restore_focus {
                crate::extensions::window_manager::window_snap::hide_panel(app);
            } else {
                hide_layout_impl(app, false);
            }
        }
    }

    /// 面板当前是否为 key window（主线程调用）。
    fn switcher_is_key(app: &AppHandle) -> bool {
        let Some(window) = app.get_webview_window(LABEL) else {
            return false;
        };
        let Ok(ptr) = window.ns_window() else {
            return false;
        };
        let raw = ptr.cast::<NSWindow>();
        // SAFETY: ns_window 返回本窗 NSWindow 句柄；isKeyWindow 是只读查询
        unsafe { raw.as_ref() }.is_some_and(|w| w.isKeyWindow())
    }

    /// 宽限期内收到 resignKey：等宽限期结束再确认。期间重新成为 key（异步焦点迁移
    /// 收敛 / 用户点回面板）则保留；仍不是 key 说明确实切走了，取消。
    fn defer_focus_check(app: &AppHandle) {
        // 代次绑定本次 show：宽限期内 hide → 再次 show 时旧复核不得作用于新面板
        let gen = SHOW_GEN.load(Ordering::SeqCst);
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(FOCUS_HIDE_GRACE_MS));
            let app_inner = app.clone();
            let _ = app.run_on_main_thread(move || {
                if SHOW_GEN.load(Ordering::SeqCst) != gen {
                    return;
                }
                let any_visible = VISIBLE.load(Ordering::SeqCst)
                    || crate::extensions::window_manager::window_snap::is_visible();
                if !any_visible || switcher_is_key(&app_inner) {
                    return;
                }
                hide_current_panel(&app_inner, false);
            });
        });
    }

    /// 主线程：淡出 + 让出 key；`restore_focus` 时把焦点还给唤出前的 app。
    fn hide_impl(app: &AppHandle, restore_focus: bool) {
        if !VISIBLE.swap(false, Ordering::SeqCst) {
            return;
        }
        let hide_gen = SHOW_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        *lock_or_recover(&SHOWN_AT) = None;
        remove_option_monitor();
        // 离场前奏：先让 Vue 面板自身收缩/淡出，紧接着 NSWindow alpha 淡出。
        // 等 alpha 结束后才派发 __switcher_hide 复位状态。
        if let Some(window) = app.get_webview_window(LABEL) {
            let _ = window.eval("window.dispatchEvent(new CustomEvent('__switcher_prehide'));");
        }
        // 布局面板若仍可见（两面板互斥，防御性保留）则窗口复用，不淡出整窗
        let keep_window = crate::extensions::window_manager::window_snap::is_visible();
        if !keep_window {
            if let Some(window) = app.get_webview_window(LABEL) {
                if let Ok(raw) = window.ns_window() {
                    let raw = raw.cast::<NSWindow>();
                    if let Some(ns_window) = unsafe { raw.as_ref() } {
                        ns_window.setIgnoresMouseEvents(true);
                        ns_window.resignKeyWindow();
                        let frame = ns_window.frame();
                        crate::platform::window::animate_panel(
                            ns_window,
                            Some(0.0),
                            frame,
                            ANIM_SECS,
                            false,
                        );
                    }
                }
            }
        }
        // 让 NSWindow 的 alpha 淡出先把面板带走；淡出结束后再派发 __switcher_hide
        // 复位 Vue 状态。否则组件先 v-show=false，窗口虽在 alpha 动画，用户看到的只是
        // 空窗淡出（=没有过渡）。SHOW_GEN 守卫：淡出期间用户再次唤出时，迟到的 hide
        // 不得杀掉新面板。
        let app_hide = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs_f64(ANIM_SECS + 0.03));
            let app_inner = app_hide.clone();
            let _ = app_hide.run_on_main_thread(move || {
                if SHOW_GEN.load(Ordering::SeqCst) != hide_gen {
                    return;
                }
                if let Some(window) = app_inner.get_webview_window(LABEL) {
                    let _ =
                        window.eval("window.dispatchEvent(new CustomEvent('__switcher_hide'));");
                }
            });
        });
        if restore_focus && !keep_window {
            let pid = PREV_PID.load(Ordering::SeqCst);
            let app_restore = app.clone();
            // 焦点归还等淡出结束，避免中途激活原 app 让离场卡顿。
            // 代次守卫：淡出期间再次唤起时不得把焦点从新面板抢走。
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs_f64(ANIM_SECS));
                let _ = app_restore.run_on_main_thread(move || {
                    if SHOW_GEN.load(Ordering::SeqCst) == hide_gen {
                        restore_prev(pid);
                    }
                });
            });
        }
    }

    /// deactivate 让系统重评 key window，再激活原 app 完整归还 first responder。
    /// 原前台 app 已被第三方接管（用户切到其它 app / 系统弹窗）则不抢回。
    fn restore_prev(pid: i32) {
        if pid <= 0 {
            return;
        }
        if let Some(front) = crate::platform::focus::current_frontmost_pid() {
            if front != pid {
                return;
            }
        }
        crate::platform::focus::deactivate_app();
        crate::platform::focus::activate_app_by_pid(pid);
    }

    // ── 入口（快捷键钩子 / 命令）────────────────────────────────────────────

    /// 快捷键钩子（主线程）：已开 → 下一项；未开 → 后台线程走 show 流程。
    /// show 在途（冷启动 / 枚举慢）的连按只记一步 pending，呈现后补前进，不再起第二个
    /// show 流程（竞态会重复建窗 / 重复注入导致选中抖动）。
    pub fn on_shortcut(app: &AppHandle) {
        // 首次使用才注册后台采集：未唤出过面板的用户零成本
        register_background_capture();
        if VISIBLE.load(Ordering::SeqCst) {
            if app.get_webview_window(LABEL).is_some() {
                dispatch_next(app);
                return;
            }
            // 窗口已消失（webview 异常销毁）：复位状态走重建，避免快捷键永久只发空事件
            VISIBLE.store(false, Ordering::SeqCst);
        }
        if SHOWING.swap(true, Ordering::SeqCst) {
            PENDING_NEXT.store(true, Ordering::SeqCst);
            return;
        }
        *lock_or_recover(&APP) = Some(app.clone());
        let front_pid = crate::platform::focus::current_frontmost_pid();
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || show_flow(app, front_pid, true));
    }

    /// 面板取消（Esc / 点空白）：淡出并把焦点还给唤出前的 app。
    pub async fn hide(app: tauri::AppHandle, restore_focus: bool) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let app_clone = app.clone();
        app.run_on_main_thread(move || {
            hide_impl(&app_clone, restore_focus);
            let _ = tx.send(());
        })
        .map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// 切到目标窗口：面板淡出（不归还焦点）+ 后台执行聚焦序列。
    pub async fn switch_to(app: tauri::AppHandle, pid: i32, wid: u32) -> Result<(), String> {
        hide(app, false).await?;
        let stamped_at = std::time::Instant::now();
        tauri::async_runtime::spawn_blocking(move || {
            // 提交即盖章使用序：目标窗正是用户「刚用」的窗口（时刻取 spawn 前，
            // 不与并发的激活盖章倒挂）。聚焦序列激活目标 app 后激活观察者也会补章，
            // 此处显式盖章覆盖观察者未注册（首次使用）与 SLS 被拒回退路径
            stamp_recency(wid, stamped_at);
            crate::platform::focus::focus_window(pid, wid);
        });
        Ok(())
    }

    pub fn register_shortcut_hook() {
        crate::runtime::shortcut::register_shortcut_hook(
            "window-switcher",
            Box::new(|app, _ctx| {
                on_shortcut(app);
                true
            }),
        );
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn win(wid: u32, pid: i32, focused: bool) -> RawWindow {
            RawWindow {
                wid,
                pid,
                title: String::new(),
                focused,
            }
        }

        #[test]
        fn candidate_filters_layer_self_alpha_and_size() {
            assert!(is_candidate(0.0, 100, 1, 1.0, 800.0, 600.0));
            // 浮层（非 0 层）/ 本进程 / 透明 / 退化尺寸均排除
            assert!(!is_candidate(25.0, 100, 1, 1.0, 800.0, 600.0));
            assert!(!is_candidate(0.0, 7, 7, 1.0, 800.0, 600.0));
            assert!(!is_candidate(0.0, 0, 1, 1.0, 800.0, 600.0));
            assert!(!is_candidate(0.0, 100, 1, 0.01, 800.0, 600.0));
            assert!(!is_candidate(0.0, 100, 1, 1.0, 39.0, 600.0));
        }

        fn facts(
            ordered_in: bool,
            minimized: bool,
            hidden: bool,
            alpha: f32,
            parent: u32,
            title: &str,
        ) -> WindowFacts {
            WindowFacts {
                wid: 1,
                pid: 1,
                ordered_in,
                minimized,
                app_hidden: hidden,
                fullscreen: false,
                parent,
                alpha,
                title: title.to_string(),
            }
        }

        #[test]
        fn ghosts_are_ordered_out_on_visible_space() {
            // 在屏 / 最小化 / app 隐藏 → 真实
            assert!(is_real_window(
                &facts(true, false, false, 1.0, 0, ""),
                false,
                false,
                false
            ));
            assert!(is_real_window(
                &facts(false, true, false, 1.0, 0, ""),
                false,
                false,
                false
            ));
            assert!(is_real_window(
                &facts(false, false, true, 1.0, 0, ""),
                false,
                false,
                false
            ));
            // 最小化 / app 隐藏即便挂在当前可见 Space 也保留（点击可恢复）
            assert!(is_real_window(
                &facts(false, true, false, 1.0, 0, ""),
                true,
                true,
                false
            ));
            assert!(is_real_window(
                &facts(false, false, true, 1.0, 0, ""),
                true,
                true,
                false
            ));

            // 当前可见 Space 上的 orderOut / show:false 幽灵（关闭窗、Chrome 下拉、
            // 菜单栏 app 辅助窗）→ 排除；即使 app 在台前调度舞台集合、窗口有标题
            assert!(!is_real_window(
                &facts(false, false, false, 1.0, 0, "微信"),
                true,
                true,
                false
            ));
            assert!(!is_real_window(
                &facts(false, false, false, 1.0, 0, "微信"),
                true,
                true,
                true
            ));

            // 只属于其它 Space 的真实窗口 → 保留（跨 Space 切换目标）
            assert!(is_real_window(
                &facts(false, false, false, 1.0, 0, ""),
                true,
                false,
                false
            ));

            // 不属于任何 Space：台前调度收起（app 在舞台集合 + 有标题）放行，否则幽灵
            assert!(is_real_window(
                &facts(false, false, false, 1.0, 0, "登录 · 智办"),
                false,
                false,
                true
            ));
            assert!(!is_real_window(
                &facts(false, false, false, 1.0, 0, ""),
                false,
                false,
                true
            ));

            // alpha=0 / 附着子表面（sheet / popover）恒排除，即便在屏
            assert!(!is_real_window(
                &facts(true, false, false, 0.0, 0, ""),
                false,
                false,
                false
            ));
            assert!(!is_real_window(
                &facts(true, false, false, 1.0, 4422, ""),
                false,
                false,
                false
            ));
        }

        #[test]
        fn stage_ids_match_by_bundle_prefix() {
            let ids: HashSet<String> =
                ["com.apple.Safari-E87A4F65-C306-46B8-8BCB-66841CC39A7D".to_string()]
                    .into_iter()
                    .collect();
            assert!(in_stage_set(Some("com.apple.Safari"), &ids));
            assert!(!in_stage_set(Some("com.apple.Safar"), &ids));
            assert!(!in_stage_set(None, &ids));
        }

        #[test]
        fn dead_pid_is_not_admitted() {
            assert!(!app_admission(i32::MAX).0);
        }

        #[test]
        fn windows_keep_z_order_across_apps() {
            // 冷启动（台账为空）：跨 app 交错保持 z 序——这是按 app 分组会丢掉的
            // 「真实近期序」，也是台账空时的精确退化路径
            let raw = vec![win(1, 10, false), win(2, 20, false), win(3, 10, false)];
            let ordered = order_windows(raw, &HashMap::new(), None);
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![1, 2, 3]
            );
        }

        #[test]
        fn focused_window_leads_regardless_of_z_order() {
            // 另一 app 的非激活浮窗可能压在聚焦窗口之上：聚焦窗口仍置顶，其余保持 z 序
            let raw = vec![win(1, 10, false), win(2, 20, true), win(3, 20, false)];
            let ordered = order_windows(raw, &HashMap::new(), None);
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![2, 1, 3]
            );
        }

        /// 便捷构造台账：`(wid, 距 base 的毫秒数)`，毫秒越小越新
        fn ledger(
            base: std::time::Instant,
            pairs: &[(u32, u64)],
        ) -> HashMap<u32, std::time::Instant> {
            pairs
                .iter()
                .map(|&(wid, ms)| (wid, base - std::time::Duration::from_millis(ms)))
                .collect()
        }

        #[test]
        fn stamped_windows_sort_by_recency_across_app_groups() {
            // A1(t1)→B1(t2)→A2(t3)：z 序被 app 整组抬升交出 A2、A1、B1，台账按窗
            // 盖章交出真实使用序 A2、B1、A1——「次项 = 上一窗口」不再落到同 app 的
            // 旧窗口上
            let base = std::time::Instant::now();
            let rec = ledger(base, &[(1, 300), (2, 200), (3, 100)]);
            // 输入 = z 序（A2 激活后 A 组整组抬到 B 之上）
            let raw = vec![win(3, 10, true), win(1, 10, false), win(2, 20, false)];
            let ordered = order_windows(raw, &rec, Some(10));
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![3, 2, 1]
            );
        }

        #[test]
        fn off_screen_previous_window_returns_to_second_place() {
            // 跨 Space / 最小化 / 收起：上一窗口离屏（枚举尾），但有章 → 回到次项；
            // 前台 app 的未盖章兄弟窗不继承锚点（未知 = 排尾），不得挤到上一窗之前
            let base = std::time::Instant::now();
            let rec = ledger(base, &[(10, 200), (30, 100)]);
            // 输入 = z 序：Code 聚焦 + Code 兄弟 +（离屏追加）Safari 上一窗 + 未盖章杂窗
            let raw = vec![
                win(10, 40, true),
                win(11, 40, false),
                win(30, 50, false),
                win(99, 60, false),
            ];
            let ordered = order_windows(raw, &rec, Some(40));
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![10, 30, 11, 99]
            );
        }

        #[test]
        fn unstamped_sibling_inherits_app_anchor_and_keeps_z() {
            // 非 app 激活的窗内换窗（A1 盖章后换到 A2，无激活事件）：A2 继承 A 的锚点
            // （= A1 的章），等值内稳定排序保持 z 序（A2 在上）——仍压 A1
            let base = std::time::Instant::now();
            let rec = ledger(base, &[(2, 200), (1, 300)]);
            let raw = vec![
                win(2, 20, true),  // B1 聚焦（t2）
                win(4, 10, false), // A2 未盖章（z 在 A1 上）
                win(1, 10, false), // A1 有章（t1）
            ];
            let ordered = order_windows(raw, &rec, Some(20));
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![2, 4, 1]
            );
        }

        #[test]
        fn front_app_unstamped_windows_go_to_tail() {
            // 前台 app 未盖章（无锚点可继承）→ 排尾，位置在所有有章窗口之后
            let base = std::time::Instant::now();
            let rec = ledger(base, &[(5, 100)]);
            let raw = vec![win(5, 30, true), win(6, 30, false), win(7, 30, false)];
            let ordered = order_windows(raw, &rec, Some(30));
            assert_eq!(
                ordered.iter().map(|w| w.wid).collect::<Vec<_>>(),
                vec![5, 6, 7]
            );
        }

        #[test]
        fn on_screen_true_z_order_leads_and_off_screen_appends() {
            // OnScreenOnly 列表 = 真 z 序（前台 → 后台）；All 列表次序不可靠且含离屏窗口，
            // 只补离屏项并按 wid 去重
            let on_screen = vec![cg(2, 20, true), cg(1, 10, true)];
            let all = vec![
                cg(1, 10, true),
                cg(3, 30, false),
                cg(2, 20, true),
                cg(4, 10, false),
            ];
            let merged = merge_z_order(on_screen, all);
            assert_eq!(
                merged.iter().map(|c| c.wid).collect::<Vec<_>>(),
                vec![2, 1, 3, 4]
            );
            assert!(merged.iter().all(|c| c.on_screen == (c.wid <= 2)));
        }

        #[test]
        fn initial_index_skips_to_previous_window_only_when_current_is_listed() {
            // 当前窗口在列表内（主窗未显示 + 前台 app 有窗口入列）→ 次项 = 上一窗口
            assert_eq!(initial_flat_index(3, false, true), 1);
            // 从主界面唤出（当前窗口是主窗自身，不在列表）→ 首项已是上一窗口
            assert_eq!(initial_flat_index(3, true, true), 0);
            // 前台 app 无窗口入列 → 首项已是上一窗口
            assert_eq!(initial_flat_index(3, false, false), 0);
            // 只有一项时没有「上一窗口」
            assert_eq!(initial_flat_index(1, false, true), 0);
            assert_eq!(initial_flat_index(0, false, false), 0);
        }

        fn cg(wid: u32, pid: i32, on_screen: bool) -> CgWindow {
            CgWindow {
                wid,
                pid,
                name: String::new(),
                on_screen,
            }
        }

        #[test]
        fn background_targets_cover_front_new_and_uncached_only() {
            let windows = vec![
                cg(1, 10, true),  // 前台 app，旧缓存 → 刷新
                cg(2, 10, true),  // 前台 app，旧缓存 → 刷新
                cg(3, 20, true),  // 其它 app，已缓存且在屏过 → 跳过
                cg(4, 21, true),  // 其它 app，无缓存 → 补帧
                cg(5, 22, true),  // 其它 app，本轮新上屏 → 刷新（即使有缓存）
                cg(6, 23, false), // 不在屏 → 跳过
            ];
            let cached: HashSet<u32> = [1, 2, 3, 5].into_iter().collect();
            let seen: HashSet<u32> = [1, 2, 3, 4].into_iter().collect();
            assert_eq!(
                background_targets(&windows, Some(10), &cached, &seen),
                vec![1, 2, 4, 5]
            );
            // 前台自身不可得（Voidnix 为前台）时只补新上屏 / 无缓存窗口
            assert_eq!(
                background_targets(&windows, None, &cached, &seen),
                vec![4, 5]
            );
        }
    }
}

/// 预建单窗口 overlay（任一面板启用时 setup 调用）。
pub fn prepare_window(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    imp::prepare_window(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// 顶部悬停唤出布局面板（由 window_snap 的鼠标触发调用）。
pub fn show_layout_panel(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    imp::show_layout_panel(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

/// 收起布局面板（点布局 / 开关关闭 / 鼠标离开面板）。
pub fn hide_layout_panel(app: &tauri::AppHandle, restore_focus: bool) {
    #[cfg(target_os = "macos")]
    imp::hide_layout_panel(app, restore_focus);
    #[cfg(not(target_os = "macos"))]
    let _ = (app, restore_focus);
}

/// 切换面板当前是否可见（布局面板触发时互斥判定）。
pub fn is_switcher_visible() -> bool {
    #[cfg(target_os = "macos")]
    {
        imp::is_switcher_visible()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// 收起切换面板（开关关闭时调用；未显示则 no-op）。
pub fn dismiss_switcher(app: &tauri::AppHandle) {
    #[cfg(target_os = "macos")]
    imp::dismiss_switcher(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(target_os = "macos")]
pub fn register_shortcut_hook() {
    imp::register_shortcut_hook();
}

/// 面板取消（点空白 / Esc）：收起当前呈现的面板并把焦点还给唤出前的 app。
#[tauri::command]
pub async fn hide_window_panels(app: tauri::AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let app_clone = app.clone();
        app.run_on_main_thread(move || {
            imp::hide_current_panel(&app_clone, true);
            let _ = tx.send(());
        })
        .map_err(|e| e.to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(10))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("仅支持 macOS".to_string())
    }
}

/// 关闭指定窗口（切换器瓦片关闭按钮）：AXCloseButton + AXPress；不改焦点 / 不隐藏面板。
#[tauri::command]
pub async fn close_window(_app: tauri::AppHandle, pid: i32, wid: u32) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        tauri::async_runtime::spawn_blocking(move || crate::platform::ax::close_window(pid, wid))
            .await
            .map_err(|e| e.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid);
        Err("仅支持 macOS".to_string())
    }
}

/// 切到目标窗口：面板淡出（不归还焦点）+ 后台执行聚焦序列。
#[tauri::command]
pub async fn switch_to_window(app: tauri::AppHandle, pid: i32, wid: u32) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        imp::switch_to(app, pid, wid).await
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, pid, wid);
        Err("仅支持 macOS".to_string())
    }
}
