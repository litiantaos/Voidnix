// macOS 原生菜单栏托盘与 NSMenu 封装：
// - 直接管理 NSStatusItem + NSMenu，替代 Tauri tray-icon/muda 的整棵重建路径。
// - 标准 Item 使用原生 NSMenuItem（点击后自动关闭菜单）；
// - CheckItem 使用带自定义 NSView（VoidnixCheckMenuItemView）的 NSMenuItem：
//   AppKit 将鼠标事件直接交给自定义 view，点击后保持菜单展开，供用户连续切换
//   开关或确认状态；
// - 每次刷新按稳定 key 原地 diff 更新 NSMenu（含递归同步 Submenu），菜单或子菜单
//   展开期间原地更新标题/勾选态/增删项均不会关闭菜单。

use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSColor, NSEvent, NSFont, NSImage, NSMenu, NSMenuItem, NSStatusBar,
    NSStatusItem, NSTextField, NSTrackingArea, NSTrackingAreaOptions, NSVariableStatusItemLength,
    NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView,
};
use objc2_foundation::{MainThreadMarker, NSData, NSPoint, NSRect, NSSize, NSString};

use crate::runtime::lock_or_recover;
use crate::runtime::menubar::MenuEntry;

/// 托盘图标逻辑尺寸（pt）：与 bar_icon.png 36px @2x 对齐（18pt，Retina 锐度不丢）。
const ICON_SIZE_PT: f64 = 18.0;
/// 自定义 CheckItem 行高（对齐 macOS 原生菜单项 22pt）。
const ROW_H: f64 = 22.0;
/// hover 高亮胶囊水平外边距。
const HIGHLIGHT_PAD_X: f64 = 5.0;
/// hover 高亮胶囊圆角。
const HIGHLIGHT_RADIUS: f64 = 4.0;
/// 文本左侧起点（对齐无 state column 时原生 NSMenuItem 的左边缘）与右侧留白。
const LABEL_X: f64 = 14.0;
const LABEL_PAD_R: f64 = 14.0;
/// 勾选符号与文本末尾的间距。
const CHECK_GAP: f64 = 6.0;
/// 自定义项最小宽度。
const MIN_ROW_W: f64 = 120.0;

type ClickHandler = Arc<dyn Fn(&str) + Send + Sync>;

/// 全局点击回调（由 runtime/menubar.rs 注册一次）。
static ON_CLICK: LazyLock<Mutex<Option<ClickHandler>>> = LazyLock::new(|| Mutex::new(None));

/// 触发点击回调（锁外调用，防回调内触发 refresh 死锁）。
fn emit_click(id: &str) {
    let handler = lock_or_recover(&ON_CLICK).clone();
    if let Some(h) = handler {
        h(id);
    }
}

/// 全局托盘与根菜单状态（仅主线程访问；裸指针承载 Retained，随进程生命周期常驻）。
struct NativeTray {
    status_item: *mut AnyObject,
    root_menu: *mut AnyObject,
    target: *mut AnyObject,
}
unsafe impl Send for NativeTray {}

static TRAY: Mutex<Option<NativeTray>> = Mutex::new(None);
/// 目标可见性（防后台线程排队的 sync_menu 晚于 hide 到达，把已隐藏的托盘重新显示）。
static VISIBLE: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------------------
// 标准 NSMenuItem 点击目标（NSObject 子类）
// ---------------------------------------------------------------------------

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[name = "VoidnixMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(onMenuItemClick:))]
        fn on_menu_item_click(&self, sender: &NSMenuItem) {
            if let Some(obj) = sender.representedObject() {
                if let Ok(ns_str) = obj.downcast::<NSString>() {
                    let key = ns_str.to_string();
                    if let Some(id) = key.strip_prefix("item:") {
                        emit_click(id);
                    }
                }
            }
        }
    }

    unsafe impl NSObjectProtocol for MenuTarget {}
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![mtm.alloc::<Self>(), init] }
    }
}

// ---------------------------------------------------------------------------
// 自定义 CheckItem 视图（点击不关闭 NSMenu，hover 视觉对齐原生菜单项）
// ---------------------------------------------------------------------------

struct CheckViewIvars {
    item_id: RefCell<String>,
    highlight: Retained<NSVisualEffectView>,
    check_label: Retained<NSTextField>,
    title_label: Retained<NSTextField>,
    hovered: Cell<bool>,
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = CheckViewIvars]
    #[name = "VoidnixCheckMenuItemView"]
    struct CheckMenuItemView;

    impl CheckMenuItemView {
        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            unsafe {
                let _: () = msg_send![super(self), updateTrackingAreas];
            }
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            let opts = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    opts,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.set_hovered(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.set_hovered(false);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            // 吞掉 mouseDown，避免 NSMenu 默认路径拦截后续 mouseUp
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let loc = self.convertPoint_fromView(event.locationInWindow(), None);
            let b = self.bounds();
            let inside = loc.x >= b.origin.x
                && loc.x <= b.origin.x + b.size.width
                && loc.y >= b.origin.y
                && loc.y <= b.origin.y + b.size.height;
            if inside {
                let id = self.ivars().item_id.borrow().clone();
                emit_click(&id);
            }
        }

        #[unsafe(method(viewDidMoveToWindow))]
        fn view_did_move_to_window(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidMoveToWindow];
            }
            // 菜单关闭（window 置空）时重置 hover，防止下次打开残留高亮
            if self.window().is_none() {
                self.set_hovered(false);
            }
        }
    }

    unsafe impl NSObjectProtocol for CheckMenuItemView {}
);

impl CheckMenuItemView {
    fn new(mtm: MainThreadMarker, id: &str, label: &str, checked: bool) -> Retained<Self> {
        let font = NSFont::menuFontOfSize(0.0);
        let title_ns = NSString::from_str(label);
        let title_label = NSTextField::labelWithString(&title_ns, mtm);
        title_label.setFont(Some(&font));
        title_label.setTextColor(Some(&NSColor::labelColor()));
        title_label.sizeToFit();
        // 勾选标记（紧跟在文本末尾右侧）
        let check_ns = NSString::from_str("✓");
        let check_label = NSTextField::labelWithString(&check_ns, mtm);
        let check_font = NSFont::boldSystemFontOfSize(12.0);
        check_label.setFont(Some(&check_font));
        check_label.setTextColor(Some(&NSColor::labelColor()));
        check_label.sizeToFit();
        let check_size = check_label.frame().size;

        let text_size = title_label.frame().size;
        let width =
            (LABEL_X + text_size.width + CHECK_GAP + check_size.width + LABEL_PAD_R).max(MIN_ROW_W);

        // hover 高亮胶囊（NSVisualEffectView Selection 材质，与原生菜单选中态一致）
        let highlight = NSVisualEffectView::initWithFrame(
            NSVisualEffectView::alloc(mtm),
            NSRect::new(
                NSPoint::new(HIGHLIGHT_PAD_X, 0.0),
                NSSize::new((width - HIGHLIGHT_PAD_X * 2.0).max(0.0), ROW_H),
            ),
        );
        highlight.setMaterial(NSVisualEffectMaterial::Selection);
        highlight.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        highlight.setState(NSVisualEffectState::Active);
        highlight.setEmphasized(true);
        highlight.setWantsLayer(true);
        if let Some(layer) = highlight.layer() {
            layer.setCornerRadius(HIGHLIGHT_RADIUS);
            layer.setCornerCurve(unsafe { objc2_quartz_core::kCACornerCurveContinuous });
            layer.setMasksToBounds(true);
        }
        highlight.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        highlight.setHidden(true);

        // 标题定位（左边缘与原生 NSMenuItem 对齐，垂直居中）
        let title_y = ((ROW_H - text_size.height) / 2.0).round();
        title_label.setFrame(NSRect::new(NSPoint::new(LABEL_X, title_y), text_size));

        // 勾选标记紧跟标题右侧
        check_label.setFrame(NSRect::new(
            NSPoint::new(
                (LABEL_X + text_size.width + CHECK_GAP).round(),
                ((ROW_H - check_size.height) / 2.0).round(),
            ),
            check_size,
        ));
        check_label.setHidden(!checked);

        let this = mtm.alloc::<Self>().set_ivars(CheckViewIvars {
            item_id: RefCell::new(id.to_string()),
            highlight: highlight.clone(),
            check_label: check_label.clone(),
            title_label: title_label.clone(),
            hovered: Cell::new(false),
            tracking: RefCell::new(None),
        });
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, ROW_H));
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        view.addSubview(&highlight);
        view.addSubview(&check_label);
        view.addSubview(&title_label);
        view
    }

    fn set_hovered(&self, hovered: bool) {
        if self.ivars().hovered.replace(hovered) == hovered {
            return;
        }
        self.ivars().highlight.setHidden(!hovered);
        let color = if hovered {
            NSColor::selectedMenuItemTextColor()
        } else {
            NSColor::labelColor()
        };
        self.ivars().check_label.setTextColor(Some(&color));
        self.ivars().title_label.setTextColor(Some(&color));
    }

    fn update(&self, id: &str, label: &str, checked: bool) {
        *self.ivars().item_id.borrow_mut() = id.to_string();
        self.ivars().check_label.setHidden(!checked);

        let title_label = &self.ivars().title_label;
        let current = title_label.stringValue().to_string();
        if current != label {
            let ns = NSString::from_str(label);
            title_label.setStringValue(&ns);
            title_label.sizeToFit();
            let text_size = title_label.frame().size;
            let check_label = &self.ivars().check_label;
            let check_size = check_label.frame().size;
            let min_w = (LABEL_X + text_size.width + CHECK_GAP + check_size.width + LABEL_PAD_R)
                .max(MIN_ROW_W);
            let mut frame = self.frame();
            if frame.size.width < min_w {
                frame.size.width = min_w;
                self.setFrame(frame);
            }
            let title_y = ((ROW_H - text_size.height) / 2.0).round();
            title_label.setFrame(NSRect::new(NSPoint::new(LABEL_X, title_y), text_size));
            check_label.setFrame(NSRect::new(
                NSPoint::new(
                    (LABEL_X + text_size.width + CHECK_GAP).round(),
                    ((ROW_H - check_size.height) / 2.0).round(),
                ),
                check_size,
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// NSMenu 原地同步（不替换 NSMenu，展开期间安全更新）
// ---------------------------------------------------------------------------

/// 计算 MenuEntry 的稳定同步 key，用于原地复用已有 NSMenuItem。
fn entry_key(entry: &MenuEntry) -> String {
    match entry {
        MenuEntry::Item { id, .. } => format!("item:{id}"),
        MenuEntry::CheckItem { id, .. } => format!("check:{id}"),
        MenuEntry::Submenu { label, .. } => {
            // 子菜单父项文案常带动态后缀（如「节点：香港 01」「开盖时屏幕：跟随系统」），
            // 取中文冒号前缀作为稳定 key，切换选项时原地改标题而不重建子菜单。
            let prefix = label.split('：').next().unwrap_or(label);
            format!("sub:{prefix}")
        }
        MenuEntry::Separator => "sep".to_string(),
    }
}

/// 读取 NSMenuItem 的同步 key。
fn item_key(item: &NSMenuItem) -> Option<String> {
    if item.isSeparatorItem() {
        return Some("sep".to_string());
    }
    item.representedObject()
        .and_then(|o| o.downcast::<NSString>().ok())
        .map(|s| s.to_string())
}

/// 创建单个 NSMenuItem。
fn create_menu_item(
    mtm: MainThreadMarker,
    target: &MenuTarget,
    entry: &MenuEntry,
) -> Retained<NSMenuItem> {
    let key = entry_key(entry);
    match entry {
        MenuEntry::Separator => NSMenuItem::separatorItem(mtm),
        MenuEntry::Item {
            id: _,
            label,
            enabled,
        } => {
            let title = NSString::from_str(label);
            let empty = NSString::from_str("");
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &title,
                    Some(sel!(onMenuItemClick:)),
                    &empty,
                )
            };
            unsafe {
                item.setTarget(Some(target));
                item.setRepresentedObject(Some(&NSString::from_str(&key)));
            }
            item.setEnabled(*enabled);
            item
        }
        MenuEntry::CheckItem { id, label, checked } => {
            let title = NSString::from_str(label);
            let empty = NSString::from_str("");
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &title,
                    None,
                    &empty,
                )
            };
            let view = CheckMenuItemView::new(mtm, id, label, *checked);
            item.setView(Some(&view));
            unsafe {
                item.setRepresentedObject(Some(&NSString::from_str(&key)));
            }
            item
        }
        MenuEntry::Submenu { label, items } => {
            let title = NSString::from_str(label);
            let empty = NSString::from_str("");
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc::<NSMenuItem>(),
                    &title,
                    None,
                    &empty,
                )
            };
            let sub = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &title);
            sub.setAutoenablesItems(false);
            sync_ns_menu(mtm, &sub, target, items);
            item.setSubmenu(Some(&sub));
            unsafe {
                item.setRepresentedObject(Some(&NSString::from_str(&key)));
            }
            item
        }
    }
}

/// 原地更新已匹配的 NSMenuItem。
fn update_menu_item(
    mtm: MainThreadMarker,
    target: &MenuTarget,
    item: &NSMenuItem,
    entry: &MenuEntry,
) {
    match entry {
        MenuEntry::Separator => {}
        MenuEntry::Item { label, enabled, .. } => {
            let title = NSString::from_str(label);
            if item.title().to_string() != *label {
                item.setTitle(&title);
            }
            if item.isEnabled() != *enabled {
                item.setEnabled(*enabled);
            }
        }
        MenuEntry::CheckItem { id, label, checked } => {
            if let Some(v) = item.view() {
                if let Ok(check_view) = v.downcast::<CheckMenuItemView>() {
                    check_view.update(id, label, *checked);
                }
            }
        }
        MenuEntry::Submenu { label, items } => {
            let title = NSString::from_str(label);
            if item.title().to_string() != *label {
                item.setTitle(&title);
            }
            if let Some(sub) = item.submenu() {
                sync_ns_menu(mtm, &sub, target, items);
            } else {
                let sub = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &title);
                sub.setAutoenablesItems(false);
                sync_ns_menu(mtm, &sub, target, items);
                item.setSubmenu(Some(&sub));
            }
        }
    }
}

/// 原地将 `entries` 同步到 `menu`（递归同步子菜单）。
fn sync_ns_menu(mtm: MainThreadMarker, menu: &NSMenu, target: &MenuTarget, entries: &[MenuEntry]) {
    for (i, entry) in entries.iter().enumerate() {
        let want_key = entry_key(entry);
        let current_count = menu.numberOfItems() as usize;

        // 1. 当前位置恰好匹配：直接原地更新
        if i < current_count {
            if let Some(existing) = menu.itemAtIndex(i as isize) {
                if item_key(&existing).as_deref() == Some(want_key.as_str()) {
                    update_menu_item(mtm, target, &existing, entry);
                    continue;
                }
            }
        }

        // 2. 非分隔线项：向后查找同 key 项，找到则搬移到位置 i 并原地更新
        let mut moved = false;
        if want_key != "sep" {
            for j in (i + 1)..current_count {
                if let Some(candidate) = menu.itemAtIndex(j as isize) {
                    if item_key(&candidate).as_deref() == Some(want_key.as_str()) {
                        menu.removeItemAtIndex(j as isize);
                        menu.insertItem_atIndex(&candidate, i as isize);
                        update_menu_item(mtm, target, &candidate, entry);
                        moved = true;
                        break;
                    }
                }
            }
        }

        // 3. 未命中：在位置 i 插入新项
        if !moved {
            let new_item = create_menu_item(mtm, target, entry);
            menu.insertItem_atIndex(&new_item, i as isize);
        }
    }

    // 清理尾部多余的旧项
    while (menu.numberOfItems() as usize) > entries.len() {
        menu.removeItemAtIndex(menu.numberOfItems() - 1);
    }
}

// ---------------------------------------------------------------------------
// 对外原语（主线程调度）
// ---------------------------------------------------------------------------

/// 惰性初始化 NSStatusItem + 根 NSMenu（仅主线程调用）。
fn ensure_tray_on_main(mtm: MainThreadMarker) {
    let mut guard = lock_or_recover(&TRAY);
    if guard.is_some() {
        return;
    }

    let status_bar = NSStatusBar::systemStatusBar();
    let status_item = status_bar.statusItemWithLength(NSVariableStatusItemLength);
    if let Some(button) = status_item.button(mtm) {
        let bytes = include_bytes!("../../../public/bar_icon.png");
        let data = NSData::with_bytes(bytes);
        if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
            img.setSize(NSSize::new(ICON_SIZE_PT, ICON_SIZE_PT));
            img.setTemplate(true);
            button.setImage(Some(&img));
        }
        button.setToolTip(Some(&NSString::from_str("Voidnix")));
    }

    let root_menu = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str("Voidnix"));
    root_menu.setAutoenablesItems(false);
    status_item.setMenu(Some(&root_menu));

    let target = MenuTarget::new(mtm);

    *guard = Some(NativeTray {
        status_item: Retained::into_raw(status_item) as *mut AnyObject,
        root_menu: Retained::into_raw(root_menu) as *mut AnyObject,
        target: Retained::into_raw(target) as *mut AnyObject,
    });
}

fn sync_on_main(entries: &[MenuEntry]) {
    if !VISIBLE.load(Ordering::Acquire) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    ensure_tray_on_main(mtm);
    let guard = lock_or_recover(&TRAY);
    let Some(tray) = guard.as_ref() else {
        return;
    };
    unsafe {
        let Some(menu) = (tray.root_menu as *mut NSMenu).as_ref() else {
            return;
        };
        let Some(target) = (tray.target as *mut MenuTarget).as_ref() else {
            return;
        };
        let Some(status_item) = (tray.status_item as *mut NSStatusItem).as_ref() else {
            return;
        };
        sync_ns_menu(mtm, menu, target, entries);
        status_item.setVisible(true);
    }
}

fn hide_on_main() {
    let guard = lock_or_recover(&TRAY);
    let Some(tray) = guard.as_ref() else {
        return;
    };
    unsafe {
        if let Some(status_item) = (tray.status_item as *mut NSStatusItem).as_ref() {
            status_item.setVisible(false);
        }
    }
}

/// 注册全局菜单项点击回调。
pub fn set_click_handler(handler: ClickHandler) {
    *lock_or_recover(&ON_CLICK) = Some(handler);
}

/// 原地同步菜单项并显示托盘图标（任意线程可调，自动切主线程）。
pub fn sync_menu(app: &tauri::AppHandle, entries: Vec<MenuEntry>) {
    VISIBLE.store(true, Ordering::Release);
    if MainThreadMarker::new().is_some() {
        sync_on_main(&entries);
        return;
    }
    let _ = app.run_on_main_thread(move || sync_on_main(&entries));
}

/// 隐藏托盘图标（任意线程可调，自动切主线程）。
pub fn hide(app: &tauri::AppHandle) {
    VISIBLE.store(false, Ordering::Release);
    if MainThreadMarker::new().is_some() {
        hide_on_main();
        return;
    }
    let _ = app.run_on_main_thread(hide_on_main);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_key_uses_stable_prefix_for_submenu() {
        assert_eq!(
            entry_key(&MenuEntry::Submenu {
                label: "节点：香港 01".into(),
                items: vec![],
            }),
            "sub:节点"
        );
        assert_eq!(
            entry_key(&MenuEntry::Submenu {
                label: "开盖时屏幕：跟随系统".into(),
                items: vec![],
            }),
            "sub:开盖时屏幕"
        );
        assert_eq!(
            entry_key(&MenuEntry::Submenu {
                label: "节点".into(),
                items: vec![],
            }),
            "sub:节点"
        );
        assert_eq!(
            entry_key(&MenuEntry::CheckItem {
                id: "awake_toggle".into(),
                label: "开启唤醒".into(),
                checked: true,
            }),
            "check:awake_toggle"
        );
        assert_eq!(
            entry_key(&MenuEntry::Item {
                id: "__open_app".into(),
                label: "打开 Voidnix".into(),
                enabled: true,
            }),
            "item:__open_app"
        );
        assert_eq!(entry_key(&MenuEntry::Separator), "sep");
    }
}
