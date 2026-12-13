// 统一菜单栏：框架唯一托盘图标，聚合所有扩展贡献的菜单项。
//
// 镜像 `shortcut.rs` 的扩展钩子注册范式（LazyLock<Mutex<Vec>> + free function）。
// 扩展在 setup 内 `register` 一个贡献段，状态变化后 `refresh` 触发原地同步。
// 图标常驻显示，显隐由设置开关 `set_menubar_visible` 驱动（前端 settings watch 同步，
// 生效值到位前不显示——启动 bootstrap 期扩展 setup 的 refresh 不建托盘，避免配置为
// 关闭时启动闪现）：菜单首组恒为框架基础项「打开 Voidnix / 检查更新」，扩展段居中按需
// 追加，尾部框架基础项「退出」垫底；扩展开/关状态反映在 build 返回空/非空。
// 底层托盘与 NSMenu 交由 `platform/menubar.rs` 原生管理：CheckItem 使用自定义 NSView
// 点击后保持菜单展开，且 refresh 原地 diff 更新 NSMenu（展开期间不关闭菜单）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use tauri::AppHandle;

use crate::runtime::lock_or_recover;

/// 框架基础项 id（打开主窗口，菜单首组）。
const OPEN_APP_ID: &str = "__open_app";

/// 框架基础项 id（检查更新，与打开主窗口同组；updater 在前端，emit 事件驱动）。
const CHECK_UPDATE_ID: &str = "__check_update";

/// 框架基础项 id（退出，菜单尾部；复用 quit_app 命令路径）。
const QUIT_APP_ID: &str = "__quit_app";

/// 生效的图标显示开关（前端设置同步，默认 false：设置值到位前不建托盘）。
/// false 时即使有扩展贡献也隐藏。
static ICON_VISIBLE: AtomicBool = AtomicBool::new(false);

/// 检查更新项当前的新版本号（None = 显示「检查更新」，Some = 显示「更新到版本 x.x.x」）。
/// updater 在前端：update store 检测到新版本后经 `set_update_version` 命令同步。
static UPDATE_VERSION: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

/// 点击回调是否已绑定到 platform/menubar。
static HANDLER_BOUND: AtomicBool = AtomicBool::new(false);

/// 扩展供给的菜单项描述（框架不定义业务语义）。
#[derive(Clone)]
pub enum MenuEntry {
    /// 普通文本项（点击后关闭菜单）。
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    /// 带勾选标记的项（节点选中 / 开关状态；点击后保持菜单展开并原地更新）。
    CheckItem {
        id: String,
        label: String,
        checked: bool,
    },
    /// 子菜单（如「熄屏方式」）。
    Submenu {
        label: String,
        items: Vec<MenuEntry>,
    },
    /// 分隔线。
    Separator,
}

/// 扩展向聚合菜单贡献的一个段落。
///
/// - `title`：分组标题（disabled 项渲染，如「保持系统唤醒」/「代理」）。
/// - `build`：返回当前快照；空 Vec = 该扩展当前不贡献（不参与菜单、不影响图标可见性）。
/// - `on_event`：收到所有点击的 item id，扩展自行过滤归属项（约定 id 以扩展 id 为前缀避免碰撞）。
///
/// `build`/`on_event` 为 `Arc<dyn Fn>` 以便在锁外调用：on_event 内部常触发状态变更 → `refresh`，
/// 若持锁调用将重入死锁（std::sync::Mutex 非重入）。
pub struct MenuBarContribution {
    pub title: &'static str,
    /// 段落排序键，与前端扩展 `meta.order` 同值（升序渲染）。扩展 setup 为
    /// join_all 并行，register 完成顺序不定，排序保证菜单段顺序跨启动稳定
    pub order: u32,
    pub build: MenuBuild,
    pub on_event: MenuOnEvent,
}

type MenuBuild = Arc<dyn Fn(&AppHandle) -> Vec<MenuEntry> + Send + Sync>;
type MenuOnEvent = Arc<dyn Fn(&AppHandle, &str) + Send + Sync>;

static CONTRIBUTIONS: LazyLock<Mutex<Vec<MenuBarContribution>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

/// 注册一个菜单栏贡献段（扩展 setup 内调用）。
pub fn register(contribution: MenuBarContribution) {
    lock_or_recover(&CONTRIBUTIONS).push(contribution);
}

/// 原地同步聚合菜单 + 应用图标显示开关（扩展状态变化后调用）。
pub fn refresh(app: &AppHandle) {
    rebuild(app);
}

/// 菜单栏图标是否可见（常驻采样方据此挂起，图标隐藏时零采样开销）。
pub fn is_icon_visible() -> bool {
    ICON_VISIBLE.load(Ordering::Relaxed)
}

/// 设置开关：菜单栏图标显隐（前端 settings watch 同步，Rust 侧不读配置文件）。
#[tauri::command]
pub fn set_menubar_visible(app: AppHandle, visible: bool) {
    ICON_VISIBLE.store(visible, Ordering::Relaxed);
    rebuild(&app);
}

/// 同步检查更新项的新版本号（Some = 显示「更新到版本 x.x.x」，None = 还原「检查更新」）。
#[tauri::command]
pub fn set_update_version(app: AppHandle, version: Option<String>) {
    *lock_or_recover(&UPDATE_VERSION) = version;
    rebuild(&app);
}

fn ensure_click_handler(app: &AppHandle) {
    if !HANDLER_BOUND.swap(true, Ordering::Relaxed) {
        let app_for_click = app.clone();
        crate::platform::menubar::set_click_handler(Arc::new(move |id: &str| {
            dispatch_event(&app_for_click, id);
        }));
    }
}

fn rebuild(app: &AppHandle) {
    if !ICON_VISIBLE.load(Ordering::Relaxed) {
        crate::platform::menubar::hide(app);
        return;
    }

    ensure_click_handler(app);

    // 锁内仅克隆 title/order + build 句柄，锁外调用 build 闭包（防 build/on_event → refresh 重入死锁）
    let mut specs: Vec<(u32, &'static str, MenuBuild)> = {
        let guard = lock_or_recover(&CONTRIBUTIONS);
        guard
            .iter()
            .map(|c| (c.order, c.title, c.build.clone()))
            .collect()
    };
    specs.sort_by_key(|(order, _, _)| *order);
    // build 快照，过滤空段
    let sections: Vec<(&'static str, Vec<MenuEntry>)> = specs
        .iter()
        .map(|(_, title, build)| (*title, build(app)))
        .filter(|(_, items)| !items.is_empty())
        .collect();

    // 首组恒为框架基础项「打开 Voidnix / 检查更新」，扩展段居中按需追加，
    // 尾部框架基础项「退出」垫底（macOS 菜单惯例：退出居末）
    let update_label = lock_or_recover(&UPDATE_VERSION)
        .as_ref()
        .map(|v| format!("更新到版本 {v}"))
        .unwrap_or_else(|| "检查更新".to_string());
    let mut entries: Vec<MenuEntry> = vec![
        MenuEntry::Item {
            id: OPEN_APP_ID.to_string(),
            label: "打开 Voidnix".to_string(),
            enabled: true,
        },
        MenuEntry::Item {
            id: CHECK_UPDATE_ID.to_string(),
            label: update_label,
            enabled: true,
        },
    ];
    for (i, (title, items)) in sections.iter().enumerate() {
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Item {
            id: format!("__section_{i}"),
            label: title.to_string(),
            enabled: false,
        });
        entries.extend(items.iter().cloned());
    }
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Item {
        id: QUIT_APP_ID.to_string(),
        label: "退出".to_string(),
        enabled: true,
    });

    crate::platform::menubar::sync_menu(app, entries);
}

/// 菜单点击分派：框架基础项直接处理（打开窗口 / 检查更新 emit 前端 / 退出），
/// 其余锁内克隆 on_event 句柄，锁外逐个调用（防重入死锁）。
fn dispatch_event(app: &AppHandle, id: &str) {
    use tauri::Emitter;

    match id {
        OPEN_APP_ID => crate::runtime::window::show_main(app),
        // updater 插件在前端：emit 事件由 useAppLifecycle 接收（唤起窗口 + 走检查流程）
        CHECK_UPDATE_ID => {
            let _ = app.emit("check-update", ());
        }
        QUIT_APP_ID => crate::runtime::window::quit_app(app.clone()),
        _ => {
            let handlers: Vec<MenuOnEvent> = lock_or_recover(&CONTRIBUTIONS)
                .iter()
                .map(|c| c.on_event.clone())
                .collect();
            for h in handlers {
                h(app, id);
            }
        }
    }
}
