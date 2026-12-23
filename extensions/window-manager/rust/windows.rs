use crate::platform::ax::focused_window_id;
use crate::platform::skylight::{query_windows, spaces, Spaces, WindowFacts};
use crate::platform::window_list::{
    copy_all_windows, copy_on_screen_windows, dict_lookup, window_id,
};
use core_foundation::array::CFArray;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication};
use std::collections::{HashMap, HashSet};
/// 窗口切换器的缩略图像素上限。先按目标宽高比从顶部居中裁剪，再缩小。
const THUMB_MAX_W: usize = 640;
const THUMB_MAX_H: usize = 400;
/// 窗口最小边长（px）：过滤退化的辅助窗口（与 find_topmost_window_pid 同阈值）
const MIN_WIN_EDGE: f64 = 40.0;
/// 枚举得到的窗口：只留展示与定序所需字段（`focused` 供 [`order_windows`] 置顶）。
#[derive(uniffi::Record, Debug, Clone, PartialEq)]
pub struct RawWindow {
    pub wid: u32,
    pub pid: i32,
    pub title: String,
    pub focused: bool,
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

pub(super) struct CgWindow {
    pub(super) wid: u32,
    pub(super) pid: i32,
    name: String,
    pub(super) on_screen: bool,
}

/// 系统台前调度代理：其 layer-0 条带缩略窗在屏且真实存在，但不是切换目标
///（AltTab 同款显式排除）。
const WINDOW_MANAGER_BUNDLE: &str = "com.apple.WindowManager";

/// 进程准入：排除 XPC / 扩展进程（openAndSavePanelService、输入法游标服务、
/// Quick Look…在 CGWindowList 里也有 layer-0 窗口）、prohibited 后台进程、
/// 系统 WindowManager。返回 (是否准入, bundle id)。
pub(super) fn app_admission(pid: i32) -> (bool, Option<String>) {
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
pub(super) fn cg_windows() -> Vec<CgWindow> {
    fn parse(list: &CFArray<CFDictionary>) -> Vec<CgWindow> {
        let key = |k: &'static str| CFString::from_static_string(k);
        let num = |dict: &CFDictionary, k: &'static str| -> Option<f64> {
            dict_lookup(dict, &key(k))
                .and_then(|v| v.downcast::<CFNumber>())
                .and_then(|n| n.to_f64())
        };
        let self_pid = std::process::id() as i32;
        let mut out = Vec::new();
        for i in 0..list.len() {
            let Some(dict) = list.get(i) else { continue };
            let Some(wid) = window_id(&dict) else {
                continue;
            };
            let pid = num(&dict, "kCGWindowOwnerPID").unwrap_or(0.0) as i32;
            let (w, h) = dict_lookup(&dict, &key("kCGWindowBounds"))
                .and_then(|b| b.downcast::<CFDictionary>())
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
        // 其中一份列表不可用时，保留另一份能确认的窗口。
        (Some(list), None) | (None, Some(list)) => parse(&list),
        (None, None) => Vec::new(),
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

/// 进程准入和台前调度归属每个 pid 只查一次。AX 仅用于判断前台应用的焦点。
pub(super) fn enumerate(front_pid: Option<i32>) -> Vec<RawWindow> {
    let spaces = spaces().unwrap_or_default();
    let mut apps = HashMap::new();
    let candidates: Vec<_> = cg_windows()
        .into_iter()
        .filter_map(|cg| {
            let staged = *apps.entry(cg.pid).or_insert_with(|| {
                let (admitted, bundle) = app_admission(cg.pid);
                admitted.then(|| in_stage_set(bundle.as_deref(), &spaces.staged_apps))
            });
            Some((cg, staged?))
        })
        .collect();
    let ids: Vec<_> = candidates.iter().map(|(cg, _)| cg.wid).collect();
    let facts = query_windows(&ids);
    let focused = front_pid.and_then(focused_window_id);
    switcher_rows(candidates, facts, &spaces, focused)
}

fn switcher_rows(
    candidates: Vec<(CgWindow, bool)>,
    mut facts: Option<HashMap<u32, WindowFacts>>,
    spaces: &Spaces,
    focused: Option<u32>,
) -> Vec<RawWindow> {
    candidates
        .into_iter()
        .filter_map(|(cg, staged)| {
            // 快照中缺席的窗口可能已经关闭。只有快照本身不可用时才回退到 CG 在屏列表。
            let title = match &mut facts {
                Some(rows) => {
                    let row = rows.remove(&cg.wid)?;
                    if !is_real_window(
                        &row,
                        spaces.all.contains(&cg.wid),
                        spaces.visible.contains(&cg.wid),
                        staged,
                    ) {
                        return None;
                    }
                    if row.title.is_empty() {
                        cg.name
                    } else {
                        row.title
                    }
                }
                None if cg.on_screen => cg.name,
                None => return None,
            };
            Some(RawWindow {
                wid: cg.wid,
                pid: cg.pid,
                title,
                focused: focused == Some(cg.wid),
            })
        })
        .collect()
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
pub fn initial_flat_index(total: usize, main_was_visible: bool, front_app_listed: bool) -> usize {
    if !main_was_visible && front_app_listed && total > 1 {
        1
    } else {
        0
    }
}

/// 本次后台采集的目标集：前台 app 的在屏窗口（本次激活需要最新帧）+ 上一轮不在屏的
/// 新窗口（台前调度舞台整组回屏，即使已有旧缓存也刷新）+ 尚无缓存的窗口。其余在屏
/// 窗口已有可用帧，不重复采集——稳态下每次激活只采前台 app 的少量窗口。
pub(super) fn background_targets(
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

pub(super) fn thumbnail(wid: u32) -> Option<Vec<u8>> {
    let image = crate::platform::skylight::capture_window(wid)?;
    crate::platform::image::scaled_jpeg_cover_top(&image, THUMB_MAX_W, THUMB_MAX_H, 0.9)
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
            ordered_in,
            minimized,
            app_hidden: hidden,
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
    fn ledger(base: std::time::Instant, pairs: &[(u32, u64)]) -> HashMap<u32, std::time::Instant> {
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

    #[test]
    fn missing_snapshot_uses_only_visible_candidates_but_empty_result_stays_empty() {
        let candidates = || {
            let mut finder = cg(1, 20, true);
            finder.name = "Finder".into();
            vec![
                (finder, true),
                (cg(2, 20, false), true),
                (cg(3, 20, true), false),
            ]
        };
        let spaces = Spaces::default();
        let rows = switcher_rows(candidates(), None, &spaces, Some(3));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Finder");
        assert_eq!(rows[1], win(3, 20, true));
        assert!(switcher_rows(candidates(), Some(HashMap::new()), &spaces, None).is_empty());

        let snapshot = HashMap::from([
            (1, facts(true, false, false, 1.0, 0, "")),
            (2, facts(false, true, false, 1.0, 0, "Minimized")),
        ]);
        let rows = switcher_rows(candidates(), Some(snapshot), &spaces, None);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Finder");
        assert_eq!(rows[1].title, "Minimized");
        assert!(rows.iter().all(|row| !row.focused));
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
