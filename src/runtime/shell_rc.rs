//! 只有扩展登记的标记和紧随其后的完整命令同时匹配时，才允许修改。
use crate::runtime::storage::{commit, FileEdit};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

/// 按读取、合并、替换整个过程串行化，避免启动恢复与清理相互覆盖。
pub(crate) fn edit_guard() -> MutexGuard<'static, ()> {
    static EDIT: Mutex<()> = Mutex::new(());
    crate::runtime::lock_or_recover(&EDIT)
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct StartupCommand {
    pub scope: String,
    pub body: String,
}

/// shell 单引号包裹（POSIX）。
pub fn quote_shell(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn valid_scope(scope: &str) -> bool {
    scope.split('-').all(|part| {
        !part.is_empty()
            && part
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("{file} 中有未知的 Voidnix 标记")]
    Unknown { file: String },
    #[error("{file} 中的 Voidnix 加载行缺失或已被修改")]
    Modified { file: String },
    #[error("{0}")]
    File(String),
}

impl From<String> for StartupError {
    fn from(reason: String) -> Self {
        Self::File(reason)
    }
}

fn validate(commands: &[StartupCommand]) -> Result<(), String> {
    if commands.is_empty()
        || commands.iter().any(|command| {
            !valid_scope(&command.scope)
                || command.body.trim().is_empty()
                || command.body.trim_start().starts_with('#')
                || command.body.contains(['\r', '\n'])
        })
    {
        return Err("无效的配置标记或加载命令".into());
    }
    Ok(())
}

const PREFIX: &str = "# voidnix";

fn marker(line: &str) -> Option<&str> {
    let tail = line.trim().strip_prefix(PREFIX)?;
    // 单个未知标识也要拦截，多词的普通注释仍归用户所有。
    if tail.is_empty()
        || (tail.starts_with(char::is_whitespace) && !tail.trim().contains(char::is_whitespace))
    {
        Some(tail.strip_prefix(' ').unwrap_or(tail))
    } else {
        None
    }
}

/// 开关仅处理自己的标记。全局清理时，任何未登记的标记都应阻止整次操作。
#[derive(Clone, Copy)]
enum Operation {
    Toggle,
    Cleanup,
}

fn strip_commands(
    file: &str,
    content: &str,
    commands: &[StartupCommand],
    operation: Operation,
) -> Result<String, StartupError> {
    let lines = content.split_inclusive('\n').collect::<Vec<_>>();
    let mut result = String::with_capacity(content.len());
    let mut index = 0;
    let blank = |s: &str| matches!(s, "\n" | "\r\n");
    while index < lines.len() {
        let padding = usize::from(blank(lines[index]) && index + 1 < lines.len());
        let start = index + padding;
        if let Some(name) = marker(lines[start]) {
            let body = lines.get(start + 1).map(|s| s.trim());
            if commands
                .iter()
                .any(|c| c.scope == name && Some(c.body.as_str()) == body)
            {
                index = start + 2;
                if index < lines.len() && blank(lines[index]) {
                    index += 1;
                }
                continue;
            }
            if commands.iter().any(|c| c.scope == name) {
                return Err(StartupError::Modified { file: file.into() });
            }
            if matches!(operation, Operation::Cleanup) {
                return Err(StartupError::Unknown { file: file.into() });
            }
        }
        result.push_str(lines[index]);
        index += 1;
    }
    Ok(result)
}

pub struct ProfileEdit(FileEdit);

impl ProfileEdit {
    fn backup(rc: &Path, after: Option<String>) -> Result<FileEdit, String> {
        let mut backup = FileEdit::open(rc.with_extension("voidnix-bak"))?;
        backup.after = after;
        Ok(backup)
    }

    fn load(
        path: &Path,
        commands: &[StartupCommand],
        operation: Operation,
    ) -> Result<Self, StartupError> {
        validate(commands)?;
        let mut edit = FileEdit::open(path)?;
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        edit.after = edit
            .before
            .as_ref()
            .map(|s| strip_commands(&file, s, commands, operation))
            .transpose()?;
        Ok(Self(edit))
    }

    pub fn open(path: &Path, command: &StartupCommand) -> Result<Self, String> {
        Self::load(path, std::slice::from_ref(command), Operation::Toggle)
            .map_err(|e| e.to_string())
    }

    pub fn active(&self) -> bool {
        self.0.before != self.0.after
    }

    /// 使用解析时的原文作为备份和写入前的校验依据，避免覆盖并发编辑。
    pub fn set(self, commands: &[StartupCommand]) -> Result<bool, String> {
        let mut edit = self.0;
        if !commands.is_empty() {
            validate(commands)?;
            let text = edit.after.get_or_insert_default();
            if !text.is_empty() {
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                text.push('\n');
            }
            for command in commands {
                text.push_str(&format!("{PREFIX} {}\n{}\n", command.scope, command.body));
            }
            text.push('\n');
        }
        if edit.before == edit.after {
            return Ok(false);
        }
        let mut changes = Vec::new();
        if edit.before.is_some() {
            changes.push(Self::backup(&edit.path, edit.before.clone())?);
        }
        changes.push(edit);
        commit(&changes)?;
        Ok(true)
    }
}

pub fn clear_injections(
    home: &Path,
    commands: &[StartupCommand],
) -> Result<Vec<String>, StartupError> {
    let _guard = edit_guard();
    let mut cleared = Vec::new();
    let mut profiles = Vec::new();
    let mut backups = Vec::new();
    for name in [".zshrc", ".zprofile"] {
        let path = home.join(name);
        let profile = ProfileEdit::load(&path, commands, Operation::Cleanup)?;
        let backup = ProfileEdit::backup(&path, None)?;
        if profile.active() || backup.before.is_some() {
            cleared.push(path.display().to_string());
        }
        profiles.push(profile.0);
        backups.push(backup);
    }
    profiles.extend(backups);
    commit(&profiles)?;
    Ok(cleared)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn command(scope: &str, body: &str) -> StartupCommand {
        StartupCommand {
            scope: scope.into(),
            body: body.into(),
        }
    }

    fn sample() -> StartupCommand {
        command("sample", "source sample")
    }

    #[test]
    fn filter_and_upsert_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let rc = dir.path().join(".zshrc");
        let original = "# user stuff\nexport FOO=1\n";
        fs::write(&rc, original).unwrap();
        let first = command("sample", r#"[ -f "$HOME/x" ] && source "$HOME/x""#);
        let second = command("sample", "export BAR=2");
        let enable = || {
            ProfileEdit::open(&rc, &first)
                .unwrap()
                .set(std::slice::from_ref(&first))
                .unwrap()
        };
        assert!(enable());
        assert!(!enable());
        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            format!("{original}\n# voidnix sample\n{}\n\n", first.body)
        );
        assert!(ProfileEdit::open(&rc, &first)
            .unwrap()
            .set(std::slice::from_ref(&second))
            .unwrap());
        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            format!("{original}\n# voidnix sample\nexport BAR=2\n\n")
        );
        assert!(ProfileEdit::open(&rc, &second).unwrap().set(&[]).unwrap());
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
    }

    #[test]
    fn upsert_shrink_multiline_body_removes_leftover() {
        let dir = tempfile::tempdir().unwrap();
        let rc = dir.path().join(".zshrc");
        fs::write(&rc, "export FOO=1\n").unwrap();
        let commands = [
            command("sample", "export BAR=2"),
            command("sample", "export BAZ=3"),
        ];
        let open = || ProfileEdit::load(&rc, &commands, Operation::Toggle).unwrap();
        assert!(open().set(&commands).unwrap());
        assert!(open().set(&commands[..1]).unwrap());
        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            "export FOO=1\n\n# voidnix sample\nexport BAR=2\n\n"
        );
    }

    #[test]
    fn user_edits_after_a_managed_line_are_not_owned_by_the_marker() {
        let first = "alias ll=ls\r\n\r\n";
        let last = "export KEEP=1\r\n# voidnix is a user comment\nalias after=true";
        let whole = format!("{first}\n# voidnix sample\r\nsource sample\r\n{last}");
        let expected = format!("{first}{last}");
        for scope in [Operation::Toggle, Operation::Cleanup] {
            assert_eq!(
                strip_commands(".zshrc", &whole, &[sample()], scope).unwrap(),
                expected
            );
            assert_eq!(
                strip_commands(".zshrc", &expected, &[sample()], scope).unwrap(),
                expected
            );
        }
        assert_eq!(
            strip_commands(
                ".zshrc",
                &whole,
                &[command("other", "cmd")],
                Operation::Toggle
            )
            .unwrap(),
            whole
        );
        let commands = [command("one", "cmd"), command("two", "cmd")];
        for gap in ["", "\n", "\n\n"] {
            let text =
                format!("alias user=true\n\n# voidnix one\ncmd\n{gap}# voidnix two\ncmd\n\n");
            assert_eq!(
                strip_commands(".zshrc", &text, &commands, Operation::Cleanup).unwrap(),
                "alias user=true\n"
            );
        }
    }

    #[test]
    fn cleanup_stops_before_either_file_or_backup_changes() {
        for problem in [
            "# voidnix sample\nexport KEEP=1\n",
            "# voidnix sample",
            "# voidnix sample\n\nsource sample",
            "# voidnix sample\nsource sample\n# voidnix sample\nexport KEEP=1",
            "# voidnix sample\n# user note\n",
            "# voidnix unknown\nsource unknown\n",
            "# voidnix legacy_scope\nsource legacy",
            "# voidnix",
            "# voidnix sample\nsource sample && echo keep\n",
        ] {
            let root = tempfile::tempdir().unwrap();
            let home = root.path();
            let originals = [
                (
                    ".zshrc",
                    "export HELLO=1\n\n# voidnix sample\nsource sample\n\n",
                ),
                (".zprofile", problem),
                (".zshrc.voidnix-bak", "before rc"),
                (".zprofile.voidnix-bak", "before profile"),
            ];
            for (name, original) in originals {
                fs::write(home.join(name), original).unwrap();
            }
            let result = clear_injections(home, &[sample()]);
            for (name, original) in originals {
                assert_eq!(
                    fs::read_to_string(home.join(name)).unwrap(),
                    original,
                    "{name}"
                );
            }
            assert!(result.is_err(), "{problem}");
        }
    }

    #[test]
    fn cleanup_requires_valid_rules_and_private_profiles_and_backups() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let rc = home.join(".zshrc");
        let original = "# voidnix sample\nsource sample";
        fs::write(&rc, original).unwrap();
        let backup = home.join(".zshrc.voidnix-bak");
        fs::write(&backup, "old").unwrap();
        for bad in [
            vec![],
            vec![command("sample", "source sample\nexport KEEP=1")],
            vec![command("", "source sample")],
        ] {
            assert!(clear_injections(home, &bad).is_err());
        }
        for file in [".zprofile", ".zprofile.voidnix-bak"] {
            let path = home.join(file);
            symlink(home.join("missing"), &path).unwrap();
            assert!(clear_injections(home, &[sample()]).is_err());
            assert!(path.is_symlink());
            fs::remove_file(&path).unwrap();
            fs::hard_link(&backup, &path).unwrap();
            assert!(clear_injections(home, &[sample()]).is_err());
            fs::remove_file(&path).unwrap();
        }
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        assert_eq!(fs::read_to_string(&backup).unwrap(), "old");
    }

    #[test]
    fn cleanup_removes_only_registered_commands_and_backups_once() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let rc = home.join(".zshrc");
        fs::write(&rc, "export A=1\r\n\r\n# voidnix sample\r\nsource sample").unwrap();
        let backups = [
            home.join(".zshrc.voidnix-bak"),
            home.join(".zprofile.voidnix-bak"),
        ];
        for path in &backups {
            fs::write(path, "old").unwrap();
        }
        let clean = || clear_injections(home, &[sample()]).unwrap();
        assert_eq!(clean().len(), 2);
        assert_eq!(fs::read_to_string(&rc).unwrap(), "export A=1\r\n");
        assert!(!home.join(".zprofile").exists());
        assert!(backups.iter().all(|path| !path.exists()));
        assert!(clean().is_empty());
    }

    #[test]
    fn concurrent_edits_prevent_writes_and_backup_deletion() {
        let root = tempfile::tempdir().unwrap();
        let rc = root.path().join(".zshrc");
        let backup = rc.with_extension("voidnix-bak");
        let original = "# voidnix sample\nsource sample";
        for changed in [&rc, &backup] {
            fs::write(&rc, original).unwrap();
            fs::write(&backup, "old").unwrap();
            let profile = ProfileEdit::open(&rc, &sample()).unwrap();
            let deletion = ProfileEdit::backup(&rc, None).unwrap();
            fs::write(changed, "edited").unwrap();
            assert!(commit(&[profile.0, deletion]).is_err());
            assert_eq!(
                fs::read_to_string(&rc).unwrap(),
                if *changed == rc { "edited" } else { original }
            );
            assert_eq!(
                fs::read_to_string(&backup).unwrap(),
                if *changed == backup { "edited" } else { "old" }
            );
        }
        let profile = ProfileEdit::open(&rc, &sample()).unwrap();
        fs::write(&rc, "export KEEP=1").unwrap();
        assert!(profile.set(&[]).is_err());
        assert_eq!(fs::read_to_string(&rc).unwrap(), "export KEEP=1");
        assert_eq!(fs::read_to_string(&backup).unwrap(), "edited");
    }

    #[test]
    fn failed_second_replacement_restores_the_first() {
        let root = tempfile::tempdir().unwrap();
        let rc = root.path().join(".zshrc");
        let original = "# voidnix sample\nsource sample";
        fs::write(&rc, original).unwrap();
        let profile = ProfileEdit::open(&rc, &sample()).unwrap();
        // 文件名合法，但加临时文件后缀会超过单个文件名上限。
        let long = root.path().join("a".repeat(255));
        fs::write(&long, original).unwrap();
        let second = ProfileEdit::open(&long, &sample()).unwrap();
        assert!(commit(&[profile.0, second.0]).is_err());
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        assert_eq!(fs::read_to_string(&long).unwrap(), original);
    }

    #[test]
    fn quote_shell_escapes() {
        assert_eq!(quote_shell("a'b"), r"'a'\''b'");
    }
}
