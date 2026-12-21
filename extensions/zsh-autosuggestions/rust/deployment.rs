//! 终端建议程序的部署事务。交互式 zsh 在启动后只依赖自己的目录。
use crate::runtime::shell_rc;
use std::{
    fs,
    io::{self, Read},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

pub(super) const BIN_NAME: &str = "zsh-autosuggestions";
const ZSHRC_SCOPE: &str = BIN_NAME;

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

/// body 行：export ZSH_AS_DIR + eval init（无 marker，由 shell_rc 拼接）。
/// 子路径（bin/cache/signals）由 init.zsh 从 ZSH_AS_DIR 内部 derive。
fn build_zshrc_body(dir: &std::path::Path) -> String {
    format!(
        "export ZSH_AS_DIR={dir}; eval \"$( \"$ZSH_AS_DIR/bin/{bin}\" init )\"",
        dir = crate::runtime::shell_rc::quote_shell(&dir.display().to_string()),
        bin = BIN_NAME,
    )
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
    let content = match crate::runtime::storage::read_private(&rc) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let body = build_zshrc_body(dir);
    let marker = shell_rc::marker_line(ZSHRC_SCOPE);
    let mut lines = content.lines().map(str::trim);
    let mut active = false;
    while let Some(line) = lines.next() {
        if line == marker {
            if lines.next() != Some(body.as_str()) {
                return Err(format!("终端加载行已被修改，请检查 ~/.zshrc 中的 {marker}"));
            }
            active = true;
        }
    }
    if enabled.is_none() && !active {
        return Ok(false);
    }
    if enabled == Some(false) {
        shell_rc::remove_block(&rc, ZSHRC_SCOPE)?;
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
        shell_rc::upsert_block(&rc, ZSHRC_SCOPE, &body)?;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn tmp_dir(label: &str) -> std::path::PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("zsh-as-mod-{label}-{}-{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn build_zshrc_body_format() {
        let dir = std::path::Path::new("/u/Lib/x/extensions/zsh-autosuggestions");
        let body = build_zshrc_body(dir);
        assert_eq!(
            body,
            "export ZSH_AS_DIR='/u/Lib/x/extensions/zsh-autosuggestions'; eval \"$( \"$ZSH_AS_DIR/bin/zsh-autosuggestions\" init )\""
        );
        let full = format!(
            "{}\n{body}",
            crate::runtime::shell_rc::marker_line(ZSHRC_SCOPE)
        );
        assert!(full.starts_with("# voidnix zsh-autosuggestions\n"));
    }

    #[test]
    fn upsert_via_shell_rc() {
        let dir = tmp_dir("shell-rc");
        let zshrc = dir.join(".zshrc");
        std::fs::write(&zshrc, "alias ll='ls -la'\n").unwrap();
        let body = build_zshrc_body(std::path::Path::new("/app/dir"));
        assert!(crate::runtime::shell_rc::upsert_block(&zshrc, ZSHRC_SCOPE, &body).unwrap());
        assert!(!crate::runtime::shell_rc::upsert_block(&zshrc, ZSHRC_SCOPE, &body).unwrap());
        let text = std::fs::read_to_string(&zshrc).unwrap();
        assert!(text.contains("alias ll="));
        assert!(text.contains("# voidnix zsh-autosuggestions"));
        assert!(text.contains("ZSH_AS_DIR='/app/dir'"));
        let _ = std::fs::remove_dir_all(&dir);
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
        let original = format!("{}\nexport KEEP=1\n", shell_rc::marker_line(ZSHRC_SCOPE));
        fs::write(&rc, &original).unwrap();
        for enabled in [None, Some(true), Some(false)] {
            assert!(apply(home, &home.join("ext"), None, enabled).is_err());
            assert_eq!(fs::read_to_string(&rc).unwrap(), original);
        }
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
        shell_rc::upsert_block(&rc, "other", "export OTHER=yes").unwrap();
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
        shell_rc::clear_injections(&home).unwrap();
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
