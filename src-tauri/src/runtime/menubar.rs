// 统一菜单栏：框架唯一托盘图标，聚合所有扩展贡献的菜单项。
//
// 镜像 `shortcut.rs` 的扩展钩子注册范式（LazyLock<Mutex<Vec>> + free function）。
// 扩展在 setup 内 `register` 一个贡献段，状态变化后 `refresh` 触发重建。
// 图标常驻显示，显隐由设置开关 `set_menubar_visible` 驱动（前端 settings watch 同步，
// 生效值到位前不显示——启动 bootstrap 期扩展 setup 的 refresh 不建托盘，避免配置为
// 关闭时启动闪现）：菜单首组恒为框架基础项「打开 Voidnix / 检查更新」，扩展段居中按需
// 追加，尾部框架基础项「退出」垫底；扩展开/关状态反映在 build 返回空/非空。
// 托盘用 Tauri 跨平台 tray API（非裸 NSStatusItem），故归 runtime（平台无关）而非 platform。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use tauri::menu::{
    CheckMenuItem, IsMenuItem, Menu, MenuBuilder, MenuEvent, MenuItem, PredefinedMenuItem,
    SubmenuBuilder,
};
use tauri::tray::TrayIconBuilder;
use tauri::AppHandle;

use crate::runtime::lock_or_recover;

/// 框架唯一的菜单栏托盘 id。
const TRAY_ID: &str = "voidnix_menubar";

/// 菜单栏图标显示高度（pt）：tray-icon 0.25 时代固定渲染的高度，升级后须主动保持。
const TRAY_ICON_HEIGHT_PT: u32 = 18;

/// 图标注入倍率（像素/point）：@2x 恰合 Retina 菜单栏。
const TRAY_ICON_SCALE: f64 = 2.0;

/// 框架基础项 id（打开主窗口，菜单首组）。
const OPEN_APP_ID: &str = "__open_app";

/// 框架基础项 id（检查更新，与打开主窗口同组；updater 在前端，emit 事件驱动）。
const CHECK_UPDATE_ID: &str = "__check_update";

/// 框架基础项 id（退出，菜单尾部；复用 quit_app 命令路径）。
const QUIT_APP_ID: &str = "__quit_app";

/// 生效的图标显示开关（前端设置同步，默认 false：设置值到位前不建托盘）。
/// false 时即使有扩展贡献也隐藏。
static ICON_VISIBLE: AtomicBool = AtomicBool::new(false);

/// 检查更新项当前的新版本号（None = 显示「检查更新」，Some = 显示「更新到新版本（x.x.x）」）。
/// updater 在前端：update store 检测到新版本后经 `set_update_version` 命令同步。
static UPDATE_VERSION: LazyLock<Mutex<Option<String>>> = LazyLock::new(|| Mutex::new(None));

/// 扩展供给的菜单项描述（框架不定义业务语义）。
#[derive(Clone)]
pub enum MenuEntry {
    /// 普通文本项。
    Item {
        id: String,
        label: String,
        enabled: bool,
    },
    /// 带勾选标记的项（节点选中 / 开关状态）。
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

/// 重建聚合菜单 + 应用图标显示开关（扩展状态变化后调用）。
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

/// 同步检查更新项的新版本号（Some = 显示「更新到新版本（x.x.x）」，None = 还原「检查更新」）。
#[tauri::command]
pub fn set_update_version(app: AppHandle, version: Option<String>) {
    *lock_or_recover(&UPDATE_VERSION) = version;
    rebuild(&app);
}

/// 菜单浏览期间跳过重建后的延迟重试单飞（防长开菜单期间重试线程堆积）。
static RETRY_SCHEDULED: AtomicBool = AtomicBool::new(false);

fn rebuild(app: &AppHandle) {
    if !ICON_VISIBLE.load(Ordering::Relaxed) {
        if let Some(tray) = app.tray_by_id(TRAY_ID) {
            let _ = tray.set_visible(false);
        }
        return;
    }

    // 菜单浏览期间跳过重建：set_menu 替换 NSMenu 会立即关闭打开中的下拉菜单。
    // 悬挂的重建由 500ms 延迟重试补齐（单飞守卫，菜单长开期间每 500ms 复查一次，
    // 不依赖任何扩展的采样轮次）。
    if crate::platform::window::is_menu_open(app) {
        if !RETRY_SCHEDULED.swap(true, Ordering::Relaxed) {
            let retry_app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(500));
                RETRY_SCHEDULED.store(false, Ordering::Relaxed);
                rebuild(&retry_app);
            });
        }
        return;
    }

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

    if let Err(e) = ensure_tray(app) {
        eprintln!("[menubar] ensure tray: {e}");
        return;
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };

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

    match build_menu(app, &entries) {
        Ok(menu) => {
            let _ = tray.set_menu(Some(menu));
            let _ = tray.set_visible(true);
        }
        Err(e) => eprintln!("[menubar] build menu: {e}"),
    }
}

/// 构建托盘（若已存在则跳过）。惰性创建，复用不销毁。
fn ensure_tray(app: &AppHandle) -> Result<(), String> {
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let src = tauri::image::Image::from_bytes(include_bytes!("../../../public/bar_icon.png"))
        .map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Voidnix")
        .show_menu_on_left_click(true)
        .on_menu_event(dispatch_event)
        .build(app)
        .map_err(|e| e.to_string())?;
    // tray-icon 0.27 起图标按自然尺寸（px/scale）显示并封顶 22pt，而 tauri builder
    // 转换图标时固定 scale=1（64px 母图落到 22pt，比历史上固定 18pt 渲染大一圈）；
    // 故不走 builder 的 icon 通道，改经 inner tray 以 @2x 注入模板图标，显示尺寸回到
    // 18pt 且 Retina 下锐度不丢。注入在 build 同步段内、托盘可见前完成，无闪变。
    let icon_px = (f64::from(TRAY_ICON_HEIGHT_PT) * TRAY_ICON_SCALE) as u32;
    let rgba = downscale_rgba(src.rgba(), src.width(), src.height(), icon_px, icon_px);
    let icon = tray_icon::Icon::from_rgba_with_scale(rgba, icon_px, icon_px, TRAY_ICON_SCALE)
        .map_err(|e| e.to_string())?;
    let res: Result<(), tray_icon::Error> = tray
        .with_inner_tray_icon(|inner| inner.set_icon_templated(Some(icon)))
        .map_err(|e| e.to_string())?;
    res.map_err(|e| e.to_string())?;
    Ok(())
}

/// RGBA 面积平均下采样（图标母图缩到注入尺寸；模板图标仅 alpha 参与显示，
/// 四通道等权平均即可）。src 长度须为 sw*sh*4，dw/dh 非零。
fn downscale_rgba(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    debug_assert_eq!(src.len(), (sw * sh * 4) as usize);
    debug_assert!(dw > 0 && dh > 0);
    let mut out = vec![0u8; (dw * dh * 4) as usize];
    let (swf, shf) = (f64::from(sw), f64::from(sh));
    for dy in 0..dh {
        let y0 = f64::from(dy) * shf / f64::from(dh);
        let y1 = f64::from(dy + 1) * shf / f64::from(dh);
        for dx in 0..dw {
            let x0 = f64::from(dx) * swf / f64::from(dw);
            let x1 = f64::from(dx + 1) * swf / f64::from(dw);
            let mut acc = [0f64; 4];
            let mut weight_sum = 0f64;
            for sy in y0.floor() as u32..y1.ceil() as u32 {
                let oy = (f64::from(sy + 1).min(y1) - f64::from(sy).max(y0)).max(0.0);
                if oy == 0.0 {
                    continue;
                }
                for sx in x0.floor() as u32..x1.ceil() as u32 {
                    let ox = (f64::from(sx + 1).min(x1) - f64::from(sx).max(x0)).max(0.0);
                    let w = ox * oy;
                    if w == 0.0 {
                        continue;
                    }
                    let i = ((sy * sw + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += f64::from(src[i + c]) * w;
                    }
                    weight_sum += w;
                }
            }
            let o = ((dy * dw + dx) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / weight_sum).round() as u8;
            }
        }
    }
    out
}

/// 菜单点击分派：框架基础项直接处理（打开窗口 / 检查更新 emit 前端 / 退出），
/// 其余锁内克隆 on_event 句柄，锁外逐个调用（防重入死锁）。
fn dispatch_event(app: &AppHandle, event: MenuEvent) {
    use tauri::Emitter;

    let id = event.id().as_ref();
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

/// 递归把 MenuEntry 列表构建为原生 Menu。
fn build_menu(app: &AppHandle, entries: &[MenuEntry]) -> Result<Menu<tauri::Wry>, String> {
    let owned = entries_to_items(app, entries)?;
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = owned.iter().map(|b| &**b).collect();
    MenuBuilder::new(app)
        .items(&refs)
        .build()
        .map_err(|e| e.to_string())
}

/// MenuEntry → 拥有的 IsMenuItem（子菜单的子项存活至本次 build 完成，NSMenu 底层已 retain）。
fn entries_to_items(
    app: &AppHandle,
    entries: &[MenuEntry],
) -> Result<Vec<Box<dyn IsMenuItem<tauri::Wry>>>, String> {
    let mut out: Vec<Box<dyn IsMenuItem<tauri::Wry>>> = Vec::new();
    for e in entries {
        match e {
            MenuEntry::Item { id, label, enabled } => {
                let it = MenuItem::with_id(app, id.clone(), label.as_str(), *enabled, None::<&str>)
                    .map_err(|e| e.to_string())?;
                out.push(Box::new(it));
            }
            MenuEntry::CheckItem { id, label, checked } => {
                let it = CheckMenuItem::with_id(
                    app,
                    id.clone(),
                    label.as_str(),
                    true,
                    *checked,
                    None::<&str>,
                )
                .map_err(|e| e.to_string())?;
                out.push(Box::new(it));
            }
            MenuEntry::Submenu { label, items } => {
                let child = entries_to_items(app, items)?;
                let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = child.iter().map(|b| &**b).collect();
                let sub = SubmenuBuilder::new(app, label.as_str())
                    .items(&refs)
                    .build()
                    .map_err(|e| e.to_string())?;
                out.push(Box::new(sub));
            }
            MenuEntry::Separator => {
                let it = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
                out.push(Box::new(it));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::downscale_rgba;

    #[test]
    fn downscale_identity_keeps_pixels() {
        let src: Vec<u8> = vec![10, 20, 30, 40, 50, 60, 70, 80];
        assert_eq!(downscale_rgba(&src, 2, 1, 2, 1), src);
    }

    #[test]
    fn downscale_averages_area() {
        // 2x2 → 1x1：四像素等权面积平均（0+100+200+255）/4 = 138.75 → 139
        let src: Vec<u8> = vec![
            0, 0, 0, 0, //
            100, 100, 100, 100, //
            200, 200, 200, 200, //
            255, 255, 255, 255,
        ];
        assert_eq!(downscale_rgba(&src, 2, 2, 1, 1), vec![139, 139, 139, 139]);
    }
}
