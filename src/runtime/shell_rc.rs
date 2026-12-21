//! 每条加载命令归上一行的 `# voidnix <scope>` 所有。只处理精确匹配的标记，
//! 保留用户追加的行和原始换行。备份后原子写入。

use crate::runtime::storage::read_private;
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

/// 按读取、合并、替换整个过程串行化，避免启动恢复与清理相互覆盖。
pub(crate) fn edit_guard() -> MutexGuard<'static, ()> {
    static EDIT: Mutex<()> = Mutex::new(());
    crate::runtime::lock_or_recover(&EDIT)
}

/// 生成 marker 注释行：`# voidnix <scope>`
pub fn marker_line(scope: &str) -> String {
    format!("# voidnix {scope}")
}

/// 判断 content 是否已含指定 scope 的 marker。
pub fn has_marker(content: &str, scope: &str) -> bool {
    let m = marker_line(scope);
    content.lines().any(|l| l.trim() == m)
}

/// shell 单引号包裹（POSIX）。
pub fn quote_shell(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for c in s.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

fn valid_scope(scope: &str) -> bool {
    scope.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// 保留原始行尾，只移除自己插入的一对空行。
fn strip_commands(content: &str, scope: Option<&str>) -> String {
    fn command_length(lines: &[&str], scope: Option<&str>) -> usize {
        let Some(name) = lines[0].trim().strip_prefix("# voidnix ") else {
            return 0;
        };
        if !valid_scope(name) || scope.is_some_and(|only| name != only) {
            return 0;
        }
        match lines.get(1).map(|s| s.trim()) {
            Some(body) if !body.is_empty() && !body.starts_with('#') => 2,
            _ => 1,
        }
    }
    let lines = content.split_inclusive('\n').collect::<Vec<_>>();
    let mut result = String::with_capacity(content.len());
    let mut index = 0;
    let blank = |s: &str| matches!(s, "\n" | "\r\n");
    while index < lines.len() {
        let padding = usize::from(blank(lines[index]) && index + 1 < lines.len());
        let count = command_length(&lines[index + padding..], scope);
        if count == 0 {
            result.push_str(lines[index]);
            index += 1;
            continue;
        }
        index += count + padding;
        if index < lines.len() && blank(lines[index]) {
            index += 1;
        }
    }
    result
}

pub fn filter_scope(content: &str, scope: &str) -> String {
    strip_commands(content, Some(scope))
}

pub fn filter_all_voidnix(content: &str) -> String {
    strip_commands(content, None)
}

/// 摘除旧块后写入新块。`body` 为无首尾换行的一行或多行。
/// 返回 `true` 表示文件有变更。
pub fn upsert_block(rc_path: &Path, scope: &str, body: &str) -> Result<bool, String> {
    let marker = marker_line(scope);
    let body = body.trim_matches('\n');
    if body.is_empty() {
        return Err("shell_rc body 不能为空".into());
    }
    if !valid_scope(scope)
        || body
            .lines()
            .any(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
    {
        return Err("无效的配置标记或加载命令".into());
    }

    let existing = if rc_path.exists() {
        read_private(rc_path).map_err(|e| format!("读取 {} 失败: {e}", rc_path.display()))?
    } else {
        String::new()
    };

    let mut new_content = filter_scope(&existing, scope);
    if !new_content.is_empty() {
        if !new_content.ends_with('\n') {
            new_content.push('\n');
        }
        new_content.push('\n');
    }
    for command in body.lines() {
        new_content.push_str(&marker);
        new_content.push('\n');
        new_content.push_str(command);
        new_content.push('\n');
    }
    new_content.push('\n');

    if new_content == existing {
        return Ok(false);
    }
    atomic_write_rc(rc_path, &new_content)?;
    Ok(true)
}

/// 摘除 scope 块。返回 `true` 表示有删除。
pub fn remove_block(rc_path: &Path, scope: &str) -> Result<bool, String> {
    if !rc_path.exists() {
        return Ok(false);
    }
    let existing =
        read_private(rc_path).map_err(|e| format!("读取 {} 失败: {e}", rc_path.display()))?;
    if !has_marker(&existing, scope) {
        return Ok(false);
    }
    let new_content = filter_scope(&existing, scope);
    if new_content == existing {
        return Ok(false);
    }
    atomic_write_rc(rc_path, &new_content)?;
    Ok(true)
}

/// 原子写 rc：备份 `*.voidnix-bak` + tmp+rename。
pub(crate) fn atomic_write_rc(rc_path: &Path, content: &str) -> Result<(), String> {
    let parent = rc_path.parent().unwrap_or(Path::new("."));
    let file_name = rc_path.file_name().and_then(|s| s.to_str()).unwrap_or("rc");
    let bak = parent.join(format!("{file_name}.voidnix-bak"));
    if rc_path.is_symlink() {
        return Err(format!("拒绝改写符号链接 {}", rc_path.display()));
    }
    if rc_path.exists() {
        let original = read_private(rc_path).map_err(|e| e.to_string())?;
        crate::runtime::storage::atomic_write(&bak, &original)?;
    }
    crate::runtime::storage::atomic_write(rc_path, content)
}

fn clear_rc_file(rc_path: &Path) -> Result<bool, String> {
    if rc_path.is_symlink() {
        return Err(format!("拒绝改写符号链接 {}", rc_path.display()));
    }
    let mut touched = false;
    if rc_path.exists() {
        let existing =
            read_private(rc_path).map_err(|e| format!("读取 {} 失败: {e}", rc_path.display()))?;
        let cleaned = filter_all_voidnix(&existing);
        if cleaned != existing {
            atomic_write_rc(rc_path, &cleaned)?;
            touched = true;
        }
    }
    // 备份路径镜像 atomic_write_rc 的拼接（dotfile 如 .zshrc 的 extension() 为 None）
    let file_name = rc_path.file_name().and_then(|s| s.to_str()).unwrap_or("rc");
    let bak = rc_path.with_file_name(format!("{file_name}.voidnix-bak"));
    if bak.exists() && std::fs::remove_file(&bak).is_ok() {
        touched = true;
    }
    Ok(touched)
}

/// 显式清理两个启动文件中的加载命令和对应备份。
pub fn clear_injections(home: &Path) -> Result<Vec<String>, String> {
    let _guard = edit_guard();
    if home.is_symlink() {
        return Err("拒绝通过符号链接清理用户目录".into());
    }
    let mut cleared: Vec<String> = Vec::new();
    for name in [".zshrc", ".zprofile"] {
        let path = home.join(name);
        match clear_rc_file(&path) {
            Ok(true) => cleared.push(path.display().to_string()),
            Ok(false) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn marker_format() {
        assert_eq!(marker_line("sample"), "# voidnix sample");
        assert_eq!(
            marker_line("zsh-autosuggestions"),
            "# voidnix zsh-autosuggestions"
        );
    }

    #[test]
    fn filter_all_voidnix_removes_every_scope() {
        let raw = "export A=1\n\
                   \n\
                   # voidnix sample\n\
                   source ~/sample.sh\n\
                   \n\
                   # user comment mentions voidnix marker\n\
                   export B=2\n\
                   \n\
                   # voidnix zsh-autosuggestions\n\
                   export ZSH_AS_DIR=/x\n\
                   \n\
                   export C=3\n";
        let out = filter_all_voidnix(raw);
        assert!(!out.contains("# voidnix"));
        assert!(!out.contains("sample.sh"));
        assert!(!out.contains("ZSH_AS_DIR"));
        // 用户内容与提及 marker 的普通注释不受影响
        assert!(out.contains("export A=1"));
        assert!(out.contains("# user comment mentions voidnix marker"));
        assert!(out.contains("export B=2"));
        assert!(out.contains("export C=3"));
    }

    #[test]
    fn clear_rc_file_strips_all_and_bak() {
        let dir = std::env::temp_dir().join(format!("voidnix-shell-clear-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        fs::write(&rc, "export A=1\n\n# voidnix sample\nsource x\n\n").unwrap();
        fs::write(dir.join(".zshrc.voidnix-bak"), "backup").unwrap();

        assert!(clear_rc_file(&rc).unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        // 用户内容保留 + 尾部换行保持
        assert_eq!(text, "export A=1\n");
        assert!(!dir.join(".zshrc.voidnix-bak").exists());
        // 幂等：再次清理无动作
        assert!(!clear_rc_file(&rc).unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn filter_and_upsert_roundtrip() {
        let dir = std::env::temp_dir().join(format!("voidnix-shell-rc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        fs::write(&rc, "# user stuff\nexport FOO=1\n").unwrap();

        assert!(upsert_block(&rc, "sample", r#"[ -f "$HOME/x" ] && source "$HOME/x""#).unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("# voidnix sample"));
        assert!(text.contains("export FOO=1"));

        // idempotent
        assert!(!upsert_block(&rc, "sample", r#"[ -f "$HOME/x" ] && source "$HOME/x""#).unwrap());

        // replace body
        assert!(upsert_block(&rc, "sample", "export BAR=2").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert_eq!(text.matches("# voidnix sample").count(), 1);
        assert!(text.contains("export BAR=2"));
        assert!(!text.contains("$HOME/x"));

        assert!(remove_block(&rc, "sample").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(!text.contains("voidnix sample"));
        assert!(text.contains("export FOO=1"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upsert_shrink_multiline_body_removes_leftover() {
        let dir =
            std::env::temp_dir().join(format!("voidnix-shell-rc-shrink-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rc = dir.join(".zshrc");
        fs::write(&rc, "export FOO=1\n").unwrap();

        assert!(upsert_block(&rc, "sample", "export BAR=2\nexport BAZ=3").unwrap());
        assert!(upsert_block(&rc, "sample", "export BAR=2").unwrap());
        let text = fs::read_to_string(&rc).unwrap();
        assert!(text.contains("export BAR=2"));
        assert!(!text.contains("export BAZ=3"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_edits_after_a_managed_line_are_not_owned_by_the_marker() {
        let first = "alias ll=ls\r\n\r\n";
        let last = "export KEEP=1\r\n# voidnix is a user comment\nalias after=true";
        let whole = format!("{first}\n# voidnix sample\nsource tool\n{last}");
        let expected = format!("{first}{last}");
        assert_eq!(filter_scope(&whole, "sample"), expected);
        assert_eq!(filter_all_voidnix(&whole), expected);
        assert_eq!(filter_all_voidnix(&expected), expected);
        assert_eq!(filter_scope(&whole, "another"), whole);
        let broken = "# voidnix sample\n# user comment\nexport KEEP=1\n";
        assert_eq!(
            filter_all_voidnix(broken),
            "# user comment\nexport KEEP=1\n"
        );
        for gap in ["", "\n", "\n\n"] {
            let text =
                format!("alias user=true\n\n# voidnix one\ncmd\n{gap}# voidnix two\ncmd\n\n");
            assert_eq!(filter_all_voidnix(&text), "alias user=true\n");
        }
    }

    #[test]
    fn quote_shell_escapes() {
        assert_eq!(quote_shell("a'b"), r"'a'\''b'");
    }
}
