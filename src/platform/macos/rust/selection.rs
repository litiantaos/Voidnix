//! 粘贴判断和划词翻译共享焦点读取。只有粘贴判断可唤醒休眠的辅助功能树。
use super::ax::{self, AxElement, ENHANCED_UI, NO_VALUE};
use std::time::Duration;

const SELECTION_TIMEOUT: Duration = Duration::from_millis(50);
const WAKE_DELAY: Duration = Duration::from_millis(40);
const CHILD_PROBE_LIMIT: usize = 8;
const FOCUSED: &str = "AXFocusedUIElement";
const SECURE: &str = "AXSecureTextField";

fn application(pid: i32) -> Option<AxElement> {
    if pid <= 0 || !ax::trusted() {
        return None;
    }
    AxElement::application(pid, SELECTION_TIMEOUT)
}

#[derive(uniffi::Enum)]
pub enum AxSelection {
    Secure,
    Text { value: String },
}

/// 安全输入框禁止读取正文或回退到模拟复制。普通应用未提供选区时由 Swift 复核焦点。
#[uniffi::export]
pub fn focused_selection(pid: i32) -> Option<AxSelection> {
    let element = application(pid)?.element(FOCUSED).ok()?;
    if element.string("AXSubrole").as_deref() == Some(SECURE) {
        return Some(AxSelection::Secure);
    }
    element
        .string("AXSelectedText")
        .map(|value| AxSelection::Text { value })
}

/// Chromium 的树休眠时焦点属性无值。只在此时唤醒一次，超时和未知角色均不重试。
#[uniffi::export]
pub fn focused_text_input(pid: i32) -> Option<bool> {
    let app = application(pid)?;
    let element = match app.element(FOCUSED) {
        Err(NO_VALUE) => {
            app.set_bool(ENHANCED_UI, true);
            app.set_bool("AXManualAccessibility", true);
            std::thread::sleep(WAKE_DELAY);
            app.element(FOCUSED).ok()?
        }
        result => result.ok()?,
    };
    let role = element.string("AXRole").as_deref().and_then(classify_role);
    if role == Some(true) || element.boolean("AXEditable") == Some(true) {
        return Some(true);
    }
    role.or_else(|| {
        let children = element.elements("AXChildren")?.take(CHILD_PROBE_LIMIT);
        classify_children(children.map(|child| child?.string("AXRole")))
    })
}

fn icon_like(role: &str) -> bool {
    matches!(
        role,
        "AXImage" | "AXCell" | "AXRow" | "AXList" | "AXOutline" | "AXTable" | "AXWebArea"
    )
}

fn classify_role(role: &str) -> Option<bool> {
    match role {
        "AXTextField" | SECURE | "AXSearchField" | "AXComboBox" | "AXTextArea" => Some(true),
        "AXButton" | "AXStaticText" => Some(false),
        _ if icon_like(role) => Some(false),
        _ => None,
    }
}

/// 空桌面或全是图标、列表等内容的容器可判定为非输入区。
/// 自绘编辑器也可能只暴露标题栏按钮，缺少明确证据时保持未知。
fn classify_children(mut roles: impl Iterator<Item = Option<String>>) -> Option<bool> {
    roles
        .all(|role| role.as_deref().is_some_and(icon_like))
        .then_some(false)
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn missing_targets_never_provide_text_or_editability() {
        for pid in [0, -1, i32::MAX] {
            assert!(focused_text_input(pid).is_none());
            assert!(focused_selection(pid).is_none());
        }
    }

    #[test]
    fn empty_and_icon_only_containers_are_not_editors() {
        assert_eq!(classify_children(std::iter::empty()), Some(false));
        let roles = [
            "AXImage",
            "AXCell",
            "AXList",
            "AXRow",
            "AXTable",
            "AXWebArea",
            "AXOutline",
        ];
        assert_eq!(
            classify_children(roles.into_iter().map(|role| Some(role.to_owned()))),
            Some(false)
        );
        for child in [Some("AXButton"), Some("AXTextField"), None] {
            assert_eq!(
                classify_children(
                    [Some("AXRow"), child]
                        .into_iter()
                        .map(|role| role.map(str::to_owned))
                ),
                None
            );
        }
    }

    #[test]
    fn text_input_roles_classified_editable() {
        // 标准可编辑控件 + 终端 / IDE 正文（AXTextArea）
        for role in [
            "AXTextField",
            "AXSecureTextField",
            "AXSearchField",
            "AXComboBox",
            "AXTextArea",
        ] {
            assert_eq!(classify_role(role), Some(true), "{role} 应为输入区");
        }
    }

    #[test]
    fn definite_non_text_roles_classified_not_input() {
        // Finder/边栏列表、表格、按钮、静态文本、图片、网页正文
        for role in [
            "AXOutline",
            "AXList",
            "AXTable",
            "AXRow",
            "AXCell",
            "AXButton",
            "AXStaticText",
            "AXImage",
            "AXWebArea",
        ] {
            assert_eq!(classify_role(role), Some(false), "{role} 应为非输入区");
        }
    }

    #[test]
    fn container_and_unknown_roles_stay_undetermined() {
        // 自绘引擎（Zed 等 GPUI/Qt 应用）AX 树只到容器层：误判非输入区会让
        // 编辑器内粘贴回退成复制，未知角色必须维持 None（调用方默认粘贴）
        for role in [
            "AXWindow",
            "AXGroup",
            "AXScrollArea",
            "AXSplitGroup",
            "AXUnknownRole",
            "",
        ] {
            assert_eq!(classify_role(role), None, "{role} 应为未知");
        }
    }
}
