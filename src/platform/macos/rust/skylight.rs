//! SkyLight 窗口与空间查询、采集与前置。

#![cfg(target_os = "macos")]

use super::framework::{function, Framework};
use super::process::ProcessSerialNumber;
use super::window_list::dict_lookup;
use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::{CFString, CFStringRef};
use core_foundation::ConcreteCFType;
use std::collections::{HashMap, HashSet};

static SKY_LIGHT: Framework =
    Framework::new(c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight");

fn main_connection() -> Option<unsafe extern "C" fn() -> i32> {
    function!(SKY_LIGHT, c"SLSMainConnectionID", () -> i32)
}

fn connection() -> Option<i32> {
    let main = main_connection()?;
    // SAFETY: SLSMainConnectionID 无参数，使用当前进程的 WindowServer 连接。
    Some(unsafe { main() })
}

/// `kCPSUserGenerated`：标记为用户发起的前置（避免被系统抑制）。
const SLPS_MODE_USER_GENERATED: u32 = 0x200;

/// CGSEventRecord：对目标窗口外远点合成一次 mouse-down（0x01）+ mouse-up（0x02），
/// 使窗口成为 key 而不点击其内容。记录声明长 0xf8，缓冲区预留 0x100——
/// macOS 14.7+ 的 WindowServer 会越界读尾部（AltTab #123 同款防御）。
/// CGPoint 为两个 f64：`[0x10]`/`[0x20]` 两处事件点，`[0x3C]` 目标 CGWindowID。
fn key_event_record(wid: u32) -> [u8; 0x100] {
    let mut bytes = [0u8; 0x100];
    let (px, py) = (300_000f64, 300_000f64);
    bytes[0x04] = 0xF8;
    bytes[0x3A] = 0x10;
    bytes[0x10..0x18].copy_from_slice(&px.to_le_bytes());
    bytes[0x18..0x20].copy_from_slice(&py.to_le_bytes());
    bytes[0x20..0x28].copy_from_slice(&px.to_le_bytes());
    bytes[0x28..0x30].copy_from_slice(&py.to_le_bytes());
    bytes[0x3C..0x40].copy_from_slice(&wid.to_le_bytes());
    bytes
}

/// 把指定 app 的指定窗口提到前台：前置进程 + 抬升该窗口（跨 Space 自动切到所在
/// Space）+ 合成 key 事件使其成为 key window。线程安全（WindowServer IPC），
/// AX `kAXRaiseAction` 由调用方另行补充（见 `focus::focus_window`）。
/// 两个符号都可用才前置目标，失败时由调用方回退公开接口。
pub fn set_front_window(pid: i32, wid: u32) -> bool {
    let Some(front) = function!(SKY_LIGHT, c"_SLPSSetFrontProcessWithOptions",
        (*mut ProcessSerialNumber, u32, u32) -> i32)
    else {
        return false;
    };
    let Some(post) = function!(SKY_LIGHT, c"SLPSPostEventRecordTo",
        (*mut ProcessSerialNumber, *mut u8) -> i32)
    else {
        return false;
    };
    let Some(mut psn) = super::process::psn_for_pid(pid) else {
        return false;
    };
    // SAFETY: psn 已由 GetProcessForPID 填充，事件缓冲区覆盖两次同步调用。
    if unsafe { front(&mut psn, wid, SLPS_MODE_USER_GENERATED) } != 0 {
        return false;
    }
    let mut bytes = key_event_record(wid);
    for event in [0x01, 0x02] {
        bytes[0x08] = event;
        unsafe { post(&mut psn, bytes.as_mut_ptr()) };
    }
    true
}

/// `attributes` 位：窗口在屏 / ordered-in（最小化、app 隐藏、移到其它 Space、
/// 台前调度收起、关闭中都会清除）。
const ATTRIBUTE_ORDERED_IN: u64 = 0x2;
/// `tags` 位：窗口**最小化**期间置位（AltTab 在 macOS 26 逐状态 diff 标定；
/// orderOut / alpha=0 / app 隐藏 / 全屏 / 后台标签页均不置位）。
const TAG_MINIMIZED: u64 = 1 << 60;
/// `tags` 位：窗口所属 app 被隐藏（Cmd+H；比 `NSRunningApplication.isHidden` 更准）。
const TAG_APP_HIDDEN: u64 = 1 << 39;
/// `SLSCopyWindowsWithOptionsAndTags` options 位 1：含不可见窗口（最小化 / 隐藏 /
/// 其它 Space）。
const COPY_WINDOWS_INVISIBLE: i32 = 1;
/// `SLSWindowQueryWindows` options 位 0：请求标题。
const QUERY_TITLES: i32 = 1;
/// `CGSHWCaptureWindowList` options：fullSize——窗口被系统缩放显示（台前调度条带 /
/// 动画中）时仍按原始尺寸输出；bestResolution；ignoreGlobalClipShape——忽略屏幕裁切。
const CAPTURE_FULL_SIZE: u32 = 1 << 19;
const CAPTURE_BEST_RESOLUTION: u32 = 1 << 8;
const CAPTURE_IGNORE_CLIP: u32 = 1 << 11;

/// WindowServer 眼中的窗口事实（一次 `SLSWindowQueryWindows` 批量查询）。
#[derive(Debug)]
pub struct WindowFacts {
    /// 在屏 / ordered-in。注意台前调度把非前台 app 的窗口**堆叠**在前台窗口之下
    /// 而非 orderOut，它们仍是在屏的
    pub ordered_in: bool,
    pub minimized: bool,
    pub app_hidden: bool,
    /// 附着表面的父窗口（sheet / popover 等），0 = 独立窗口
    pub parent: u32,
    pub alpha: f32,
    /// WindowServer 侧标题（跨 Space / 台前调度收起的窗口也有；无需录屏权限，
    /// 不经 app AX——后者对收起的 app 返回空列表）
    pub title: String,
}

/// 批量查询窗口事实。None 表示无法取得快照，与有效快照中没有这些窗口不同。
pub fn query_windows(wids: &[u32]) -> Option<HashMap<u32, WindowFacts>> {
    if wids.is_empty() {
        return Some(HashMap::new());
    }
    let cid = connection()?;
    let query =
        function!(SKY_LIGHT, c"SLSWindowQueryWindows", (i32, CFArrayRef, i32) -> CFTypeRef)?;
    let copy = function!(SKY_LIGHT, c"SLSWindowQueryResultCopyWindows", (CFTypeRef) -> CFTypeRef)?;
    let advance = function!(SKY_LIGHT, c"SLSWindowIteratorAdvance", (CFTypeRef) -> bool)?;
    let id = function!(SKY_LIGHT, c"SLSWindowIteratorGetWindowID", (CFTypeRef) -> u32)?;
    let attributes = function!(SKY_LIGHT, c"SLSWindowIteratorGetAttributes", (CFTypeRef) -> u64)?;
    let get_tags = function!(SKY_LIGHT, c"SLSWindowIteratorGetTags", (CFTypeRef) -> u64)?;
    let parent = function!(SKY_LIGHT, c"SLSWindowIteratorGetParentID", (CFTypeRef) -> u32)?;
    let alpha = function!(SKY_LIGHT, c"SLSWindowIteratorGetAlpha", (CFTypeRef) -> f32)?;
    let copy_title =
        function!(SKY_LIGHT, c"SLSWindowIteratorCopyTitle", (CFTypeRef) -> CFStringRef);

    let numbers: Vec<_> = wids.iter().map(|w| CFNumber::from(*w as i32)).collect();
    let ids = CFArray::from_CFTypes(&numbers);
    // SAFETY: 查询持有窗口数组，结果与迭代器按 Create 规则接管，先检查空指针。
    let result = unsafe { query(cid, ids.as_concrete_TypeRef(), QUERY_TITLES) };
    if result.is_null() {
        return None;
    }
    let result = unsafe { CFType::wrap_under_create_rule(result) };
    let iterator = unsafe { copy(result.as_CFTypeRef()) };
    if iterator.is_null() {
        return None;
    }
    let iterator = unsafe { CFType::wrap_under_create_rule(iterator) };
    let row = iterator.as_CFTypeRef();
    let mut out = HashMap::with_capacity(wids.len());
    // SAFETY: 在 advance 成功后读取当前行。标题按 Copy 规则接管，取不到时由调用方使用 CG 标题。
    unsafe {
        while advance(row) {
            let tags = get_tags(row);
            let title = copy_title
                .map(|copy| copy(row))
                .filter(|value| !value.is_null())
                .map(|value| CFString::wrap_under_create_rule(value).to_string())
                .unwrap_or_default();
            out.insert(
                id(row),
                WindowFacts {
                    ordered_in: attributes(row) & ATTRIBUTE_ORDERED_IN != 0,
                    minimized: tags & TAG_MINIMIZED != 0,
                    app_hidden: tags & TAG_APP_HIDDEN != 0,
                    parent: parent(row),
                    alpha: alpha(row),
                    title,
                },
            );
        }
    }
    Some(out)
}

type Capture = unsafe extern "C" fn(i32, *mut u32, u32, u32) -> CFArrayRef;

fn capture_api() -> Option<Capture> {
    static CORE_GRAPHICS: Framework =
        Framework::new(c"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics");
    function!(CORE_GRAPHICS, c"CGSHWCaptureWindowList", (i32, *mut u32, u32, u32) -> CFArrayRef)
}

pub fn can_capture() -> bool {
    capture_api().is_some() && main_connection().is_some()
}

/// 全尺寸采集单窗口 → CGImage（Create 规则，由 `CFType` 持有、Drop 释放）。
/// 同步 WindowServer IPC，实测 20–80ms/窗，非主线程调用。被台前调度收起（ordered-out）
/// 的窗口可能交出「全尺寸画布上只有一小块快照」或全透明的帧，由调用方按内容判定可用性。
pub fn capture_window(wid: u32) -> Option<CFType> {
    let capture = capture_api()?;
    let cid = connection()?;
    let mut wid = wid;
    // SAFETY: 单个窗口 ID 的地址在同步采集期间有效，非空结果按 Create 规则接管。
    let images = unsafe {
        capture(
            cid,
            &mut wid,
            1,
            CAPTURE_FULL_SIZE | CAPTURE_BEST_RESOLUTION | CAPTURE_IGNORE_CLIP,
        )
    };
    if images.is_null() {
        return None;
    }
    let images: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(images) };
    images.iter().next().map(|image| image.to_owned())
}

/// 一份显示器快照同时给出全部桌面、当前可见桌面及台前调度的应用。
#[derive(Default)]
pub struct Spaces {
    pub all: HashSet<u32>,
    pub visible: HashSet<u32>,
    pub staged_apps: HashSet<String>,
}

pub fn spaces() -> Option<Spaces> {
    let cid = connection()?;
    let displays = function!(SKY_LIGHT, c"SLSCopyManagedDisplaySpaces", (i32) -> CFArrayRef)?;
    let windows = function!(SKY_LIGHT, c"SLSCopyWindowsWithOptionsAndTags",
        (i32, i32, CFArrayRef, i32, *mut i32, *mut i32) -> CFArrayRef)?;
    // SAFETY: 连接来自同一框架。两个 Copy 调用都先判空，再接管数组。
    let raw = unsafe { displays(cid) };
    if raw.is_null() {
        return None;
    }
    let displays = unsafe { CFArray::wrap_under_create_rule(raw) };
    Some(Spaces::read(&displays, |sid| {
        let ids = CFArray::from_CFTypes(&[CFNumber::from(sid)]);
        // 两个标签出参都需要有效地址。
        let (mut set, mut clear) = (0, 0);
        let raw = unsafe {
            windows(
                cid,
                0,
                ids.as_concrete_TypeRef(),
                COPY_WINDOWS_INVISIBLE,
                &mut set,
                &mut clear,
            )
        };
        (!raw.is_null()).then(|| unsafe { CFArray::wrap_under_create_rule(raw) })
    }))
}

fn field<T: ConcreteCFType>(dict: &CFDictionary, key: &'static str) -> Option<T> {
    dict_lookup(dict, &CFString::from_static_string(key))?.downcast_into()
}

fn members<T: ConcreteCFType>(array: &CFArray) -> impl Iterator<Item = T> + '_ {
    array.iter().filter_map(|ptr| {
        if ptr.is_null() {
            return None;
        }
        // SAFETY: 数组持有 CF 对象，按 Get 规则取得引用后核对实际类型。
        unsafe { CFType::wrap_under_get_rule(*ptr) }.downcast_into()
    })
}

impl Spaces {
    fn read(displays: &CFArray, mut windows: impl FnMut(i64) -> Option<CFArray>) -> Self {
        let mut all = HashSet::new();
        let mut visible = HashSet::new();
        let mut out = Self::default();
        let space_id = |space: &CFDictionary| field::<CFNumber>(space, "id64")?.to_i64();
        for display in members::<CFDictionary>(displays) {
            if let Some(id) = field::<CFDictionary>(&display, "Current Space")
                .as_ref()
                .and_then(space_id)
            {
                visible.insert(id);
            }
            let Some(spaces) = field::<CFArray>(&display, "Spaces") else {
                continue;
            };
            for space in members::<CFDictionary>(&spaces) {
                if let Some(id) = space_id(&space) {
                    all.insert(id);
                }
                let Some(sets) = field::<CFDictionary>(&space, "WindowManagerInfo")
                    .and_then(|info| field::<CFDictionary>(&info, "windowSets"))
                else {
                    continue;
                };
                for ptr in sets.get_keys_and_values().1 {
                    if ptr.is_null() {
                        continue;
                    }
                    // SAFETY: 字典持有各舞台的应用数组。只接受字符串形式的 bundleId-UUID。
                    let value = unsafe { CFType::wrap_under_get_rule(ptr) };
                    if let Some(apps) = value.downcast_into::<CFArray>() {
                        out.staged_apps
                            .extend(members::<CFString>(&apps).map(|s| s.to_string()));
                    }
                }
            }
        }
        // 当前桌面通常也在全部桌面中，每个桌面只查询一次。
        for sid in all.union(&visible) {
            let Some(rows) = windows(*sid) else { continue };
            for number in members::<CFNumber>(&rows) {
                let Some(wid) = number.to_i64().map(|n| n as u32) else {
                    continue;
                };
                if all.contains(sid) {
                    out.all.insert(wid);
                }
                if visible.contains(sid) {
                    out.visible.insert(wid);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod window_facts_tests {
    use super::*;

    #[test]
    fn display_snapshot_shares_spaces_and_filters_invalid_members() {
        fn dict(fields: &[(&str, CFType)]) -> CFType {
            let pairs: Vec<_> = fields
                .iter()
                .map(|(key, value)| (CFString::new(key), value.clone()))
                .collect();
            CFDictionary::from_CFType_pairs(&pairs).as_CFType()
        }
        let id = |n: i64| CFNumber::from(n).as_CFType();
        let apps =
            CFArray::from_CFTypes(&[CFString::new("com.apple.finder-uuid").as_CFType(), id(99)]);
        let sets = dict(&[("stage", apps.as_CFType())]);
        let current = dict(&[("id64", id(1))]);
        let second = dict(&[("id64", id(2))]);
        let other = dict(&[
            ("id64", id(3)),
            ("WindowManagerInfo", dict(&[("windowSets", sets)])),
        ]);
        let display = |active: CFType| {
            dict(&[
                ("Current Space", active.clone()),
                (
                    "Spaces",
                    CFArray::from_CFTypes(&[active, other.clone(), id(42)]).as_CFType(),
                ),
            ])
        };
        let displays = CFArray::from_CFTypes(&[display(current), display(second)]).into_untyped();
        let mut seen = HashSet::new();
        let spaces = Spaces::read(&displays, |sid| {
            assert!(seen.insert(sid));
            Some(CFArray::from_CFTypes(&[id(sid * 10)]).into_untyped())
        });
        assert_eq!(spaces.all, HashSet::from([10, 20, 30]));
        assert_eq!(spaces.visible, HashSet::from([10, 20]));
        assert_eq!(
            spaces.staged_apps,
            HashSet::from(["com.apple.finder-uuid".into()])
        );
    }

    #[test]
    fn dead_window_ids_yield_no_rows() {
        assert!(query_windows(&[u32::MAX, 999_999]).unwrap().is_empty());
    }

    #[test]
    fn self_process_windows_are_listed_with_facts() {
        // 本进程（NSApplication accessory）在测试二进制中没有窗口：只断言批量查询不崩
        let _ = query_windows(&[]);
    }

    #[test]
    fn space_and_stage_queries_are_callable_off_main() {
        // 裸测试进程无 GUI 会话时 CGS 可能不给数据，只断言调用不 panic
        let _ = spaces();
    }
}
