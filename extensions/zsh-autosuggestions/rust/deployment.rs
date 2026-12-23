//! 终端建议程序的部署事务。交互式 zsh 在启动后只依赖自己的目录。
use crate::runtime::shell_rc::{self, ProfileEdit, StartupCommand};
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub(super) const BIN_NAME: &str = "zsh-autosuggestions";

pub(super) fn is_non_empty_binary(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() != 0)
}

// 安装的副本可在终端单独执行。直接核对程序本身，连同内嵌脚本和签名一起更新。
fn current(source: &Path, dest: &Path) -> io::Result<bool> {
    let meta = dest.symlink_metadata()?;
    if !meta.is_file()
        || meta.nlink() != 1
        || meta.mode() & 0o7777 != 0o755
        || meta.len() != source.metadata()?.len()
    {
        return Ok(false);
    }
    let (mut a, mut b) = (fs::File::open(source)?, fs::File::open(dest)?);
    let (mut left, mut right) = ([0; 8192], [0; 8192]);
    loop {
        let n = a.read(&mut left)?;
        if n == 0 {
            return Ok(true);
        }
        b.read_exact(&mut right[..n])?;
        if left[..n] != right[..n] {
            return Ok(false);
        }
    }
}

fn install_bin_to(source: &Path, dest: &Path) -> Result<(), String> {
    if !is_non_empty_binary(source) || dest.is_symlink() {
        return Err("终端自动建议程序不完整或路径为符号链接".into());
    }
    if current(source, dest).unwrap_or(false) {
        return Ok(());
    }
    // 同目录原子替换，不截断正在被其它终端调用的程序。
    let replace = || -> io::Result<()> {
        let parent = dest.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        let mut from = fs::File::open(source)?;
        if !from.metadata()?.is_file() || io::copy(&mut from, &mut temp)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o755))?;
        temp.persist(dest)?;
        Ok(())
    };
    replace().map_err(|e| format!("部署终端自动建议失败: {e}"))
}

pub(super) fn startup_command(dir: &Path) -> StartupCommand {
    let dir = shell_rc::quote_shell(&dir.display().to_string());
    StartupCommand {
        scope: BIN_NAME.into(),
        body: format!("export ZSH_AS_DIR={dir}; eval \"$( \"$ZSH_AS_DIR/bin/{BIN_NAME}\" init )\""),
    }
}

/// 未指定开关是在启动或进入页面时按实际标记恢复，绝不重新开启已被手动移除的配置。
pub(super) fn apply(
    home: &Path,
    dir: &Path,
    source: Option<&Path>,
    enabled: Option<bool>,
) -> Result<bool, String> {
    let _guard = shell_rc::edit_guard();
    let rc = home.join(".zshrc");
    let bin = dir.join("bin");
    if [home, &rc, dir, &bin].iter().any(|path| path.is_symlink()) {
        return Err("拒绝通过符号链接更改终端配置".into());
    }
    let command = startup_command(dir);
    let profile = ProfileEdit::open(&rc, &command)?;
    if enabled.is_none() && !profile.active() {
        return Ok(false);
    }
    if enabled == Some(false) {
        profile.set(&[])?;
        for file in ["index.zsh", "signals.log"] {
            let _ = fs::remove_file(dir.join(file));
        }
        return Ok(false);
    }
    let dest = bin.join(BIN_NAME);
    if let Some(src) = source {
        install_bin_to(src, &dest)?;
    } else if !is_non_empty_binary(&dest) {
        return Err("找不到终端自动建议程序".into());
    }
    // 启动只修复可执行文件，保留用户自定义的行序和空白。
    if enabled == Some(true) {
        profile.set(&[command])?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_format() {
        let command = startup_command(Path::new("/u/Lib/x/extensions/zsh-autosuggestions"));
        assert_eq!(command.scope, "zsh-autosuggestions");
        assert_eq!(
            command.body,
            "export ZSH_AS_DIR='/u/Lib/x/extensions/zsh-autosuggestions'; eval \"$( \"$ZSH_AS_DIR/bin/zsh-autosuggestions\" init )\""
        );
    }

    #[test]
    fn upsert_via_shell_rc() {
        let dir = tempfile::tempdir().unwrap();
        let zshrc = dir.path().join(".zshrc");
        fs::write(&zshrc, "alias ll='ls -la'\n").unwrap();
        let command = startup_command(Path::new("/app/dir"));
        let enable = || {
            ProfileEdit::open(&zshrc, &command)
                .unwrap()
                .set(std::slice::from_ref(&command))
                .unwrap()
        };
        assert!(enable());
        assert!(!enable());
        let text = fs::read_to_string(&zshrc).unwrap();
        assert!(text.contains("alias ll="));
        assert!(text.contains("# voidnix zsh-autosuggestions"));
        assert!(text.contains("ZSH_AS_DIR='/app/dir'"));
    }

    #[test]
    fn deployment_compares_all_bytes_and_replaces_only_stale_files() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dest = dir.path().join("dest");
        let mut data = vec![4u8; 32769];
        fs::write(&src, &data).unwrap();
        let install = || install_bin_to(&src, &dest).unwrap();
        install();
        let node = dest.metadata().unwrap().ino();
        install();
        assert_eq!(dest.metadata().unwrap().ino(), node);
        for i in [0, 8192, data.len() - 1] {
            data[i] += 1;
            fs::write(&src, &data).unwrap();
            install();
            assert_eq!(fs::read(&dest).unwrap(), data);
        }
        fs::write(&dest, []).unwrap();
        install();
        assert_eq!(fs::read(&dest).unwrap(), data);
        let user = dir.path().join("keep");
        fs::hard_link(&dest, &user).unwrap();
        fs::set_permissions(&user, fs::Permissions::from_mode(0o600)).unwrap();
        install();
        assert_eq!(user.metadata().unwrap().mode() & 0o777, 0o600);
        assert_eq!(dest.metadata().unwrap().mode() & 0o777, 0o755);
    }

    #[test]
    fn missing_command_does_not_swallow_the_next_user_line() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let rc = home.join(".zshrc");
        let original = format!("# voidnix {BIN_NAME}\nexport KEEP=1\n");
        fs::write(&rc, &original).unwrap();
        for enabled in [None, Some(true), Some(false)] {
            assert!(apply(home, &home.join("ext"), None, enabled).is_err());
            assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        }
        assert!(shell_rc::clear_injections(home, &[startup_command(&home.join("ext"))]).is_err());
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
    }

    #[test]
    fn disable_respects_other_blocks_and_manual_removal() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home");
        let dir = t.path().join("a b'c");
        let src = t.path().join("source");
        fs::write(&src, b"tool").unwrap();
        let sync = |e| apply(&home, &dir, Some(&src), e).unwrap();
        assert!(!sync(None));
        assert!(!dir.exists() && !home.exists());
        let rc = home.join(".zshrc");
        fs::create_dir(&home).unwrap();
        fs::write(&rc, "# voidnix other\nexport OTHER=yes\n\n").unwrap();
        assert!(sync(Some(true)));
        let original = fs::read_to_string(&rc).unwrap();
        assert!(original.contains(r"a b'\''c"));
        assert!(sync(None));
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        fs::write(dir.join("index.zsh"), "cache").unwrap();
        assert!(!sync(Some(false)));
        assert!(!dir.join("index.zsh").exists() && dir.join("bin").join(BIN_NAME).exists());
        assert!(fs::read_to_string(&rc)
            .unwrap()
            .contains("export OTHER=yes"));
        assert!(sync(Some(true)));
        let command = startup_command(&dir);
        assert!(shell_rc::clear_injections(&home, std::slice::from_ref(&command)).is_err());
        assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        let other = StartupCommand {
            scope: "other".into(),
            body: "export OTHER=yes".into(),
        };
        shell_rc::clear_injections(&home, &[command, other]).unwrap();
        assert!(!sync(None));
    }

    #[test]
    fn startup_and_disable_preserve_new_lines_below_the_loader() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let rc = home.join(".zshrc");
        let src = home.join("tool");
        fs::write(&src, "tool").unwrap();
        let dir = home.join("production");
        let sync = |enabled| apply(home, &dir, Some(&src), enabled).unwrap();
        let before = "# a\nexport OLD=1\n";
        fs::write(&rc, before).unwrap();
        assert!(sync(Some(true)));
        let active = fs::read_to_string(&rc).unwrap();
        let edited = format!("{}\nexport NEW=2\n", active.trim_end());
        fs::write(&rc, &edited).unwrap();
        assert!(sync(None));
        assert_eq!(fs::read_to_string(&rc).unwrap(), edited);
        assert!(!sync(Some(false)));
        assert_eq!(
            fs::read_to_string(&rc).unwrap(),
            format!("{before}export NEW=2\n")
        );
        assert_eq!(
            fs::read_to_string(home.join(".zshrc.voidnix-bak")).unwrap(),
            edited
        );
    }

    #[test]
    fn failed_deployment_preserves_files() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let dir = home.join("ext");
        let src = home.join("src");
        let rc = home.join(".zshrc");
        fs::write(&src, "working").unwrap();
        let enable = || apply(home, &dir, Some(&src), Some(true));
        symlink(&src, &rc).unwrap();
        assert!(enable().is_err());
        assert!(!dir.exists());
        fs::remove_file(&rc).unwrap();
        assert!(enable().unwrap());
        fs::write(&src, "").unwrap();
        assert!(enable().is_err());
        let dest = dir.join("bin").join(BIN_NAME);
        assert_eq!(fs::read(&dest).unwrap(), b"working");
        fs::remove_file(&dest).unwrap();
        symlink(&src, &dest).unwrap();
        assert!(enable().is_err());
        assert_eq!(fs::metadata(&src).unwrap().len(), 0);
    }
}
