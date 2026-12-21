//! 唤醒标志和双向心跳。宿主只提供扩展目录与明确授权的系统安装入口。
use super::policy;
use crate::platform::elevate::{shell_quote, ElevateError};
use crate::runtime::storage::atomic_write;
use std::fs::OpenOptions;
use std::future::Future;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub(super) struct Daemon {
    directory: PathBuf,
    label: String,
}

impl Daemon {
    pub(super) fn new(directory: PathBuf, id: &str) -> Self {
        Self {
            directory,
            label: format!("{id}.awake"),
        }
    }

    pub(super) fn touch_beat(&self) -> Result<(), String> {
        let file = self.directory.join("awake.beat");
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(file)
            .and_then(|file| file.set_modified(std::time::SystemTime::now()))
            .map_err(|e| e.to_string())
    }
    pub(super) fn write_flag(&self) -> Result<(), String> {
        atomic_write(&self.directory.join("awake.flag"), "")
    }
    pub(super) fn remove_flag(&self) {
        let _ = std::fs::remove_file(self.directory.join("awake.flag"));
    }
    pub(super) fn flag_exists(&self) -> bool {
        self.directory.join("awake.flag").is_file()
    }
    pub(super) fn alive(&self) -> bool {
        beat_is_fresh(
            &self.directory.join("awake.daemon-beat"),
            DAEMON_ALIVE_GRACE_SECS,
        )
    }

    pub(super) async fn ensure<F: Future<Output = Result<String, ElevateError>>>(
        &self,
        authorize: impl FnOnce(String) -> F,
    ) -> Result<(), String> {
        if !self
            .label
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
        {
            return Err("应用标识无效".into());
        }
        let installed =
            PathBuf::from("/Library/LaunchDaemons").join(format!("{}.plist", self.label));
        let current = std::fs::read_to_string(&installed).unwrap_or_default();
        let daemon_beat = self.directory.join("awake.daemon-beat");
        let script = policy::daemon_loop_script(
            &self.directory.join("awake.flag").to_string_lossy(),
            &self.directory.join("awake.beat").to_string_lossy(),
            &daemon_beat.to_string_lossy(),
        );
        let plist = policy::awake_daemon_plist(&self.label, &script);
        if matches_installation(&current, &plist) && self.alive() {
            return Ok(());
        }
        let draft = self.directory.join("awake-daemon.plist");
        atomic_write(&draft, &plist)?;
        let cmd = install_command(&self.label, &draft, &installed, &plist);
        let stdout = authorize(cmd).await.map_err(|e| match e {
            ElevateError::Cancelled => "已取消管理员授权".into(),
            ElevateError::Failed(msg) => format!("安装睡眠守护失败：{msg}"),
        })?;
        if stdout.contains("VOIDNIX_DRAFT_MISSING") {
            return Err("安装草稿缺失，请重试".into());
        }
        if stdout.contains("VOIDNIX_INSTALL_FAILED") {
            return Err("睡眠守护安装失败，请重试".into());
        }
        reset_heartbeat(&daemon_beat)?;
        for _ in 0..30 {
            if beat_is_fresh(&daemon_beat, policy::DAEMON_CYCLE_SECS * 3) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        Err("睡眠守护已安装但未检测到运行心跳".into())
    }
}

/// 只比较完整配置。排版、键顺序不影响复用，换用户或数据目录后不可误用旧守护。
fn matches_installation(installed: &str, expected: &str) -> bool {
    if installed.is_empty() {
        return false;
    }
    let (Ok(current), Ok(target)) = (
        plist::Value::from_reader_xml(installed.as_bytes()),
        plist::Value::from_reader_xml(expected.as_bytes()),
    ) else {
        return false;
    };
    current == target
}

/// macOS 的 touch -h 不会创建新文件。用普通用户的过期文件替换旧心跳，
/// 只有下一次守护进程真正更新 mtime 后才能通过存活校验。
fn reset_heartbeat(path: &Path) -> Result<(), String> {
    let dir = path.parent().ok_or("心跳目录无效")?;
    let file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.as_file()
        .set_modified(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

fn beat_is_fresh(path: &Path, max_age: u64) -> bool {
    std::fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .and_then(|m| m.modified().ok())
        .map(|t| t.elapsed().unwrap_or(Duration::ZERO))
        .is_some_and(|age| age.as_secs() <= max_age)
}

/// daemon 存活判定阈值（秒）：不小于 plist 的 ThrottleInterval（10）+ 周期
/// 余量——KeepAlive 重生最长隔一个 throttle 窗口，阈值过紧会把重生间隙误判
/// 死亡、对健康 daemon 触发多余的提权重装。
const DAEMON_ALIVE_GRACE_SECS: u64 = 15;

/// 核对配置后才停止既有服务。心跳由宿主在授权返回后重置。
fn install_command(label: &str, draft: &Path, dest: &Path, expected_plist: &str) -> String {
    use crate::platform::elevate::{verified_files, Install};
    let checked = verified_files(&[Install::Plist(draft, dest, expected_plist)]);
    let q = shell_quote;
    format!(
        "if [ ! -f {draft} ] || [ -L {draft} ] || [ ! -s {draft} ]; then echo VOIDNIX_DRAFT_MISSING; \
         elif {checked} \
         && {{ /bin/launchctl bootout system/{label} 2>/dev/null || :; }} \
         && /bin/launchctl bootstrap system {dest}; then :; \
         else echo VOIDNIX_INSTALL_FAILED; fi",
        draft = q(&draft.display().to_string()),
        dest = q(&dest.display().to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn no_install_without_explicit_grant() {
        let t = tempfile::tempdir().unwrap();
        let d = Daemon::new(t.path().join("test ' space"), "com.voidnix.offline.test");
        let result = d
            .ensure(|cmd| async move {
                assert!(cmd.find("shasum -a 256").unwrap() < cmd.find("bootout").unwrap());
                assert!(cmd.find("plutil -lint").unwrap() < cmd.find("bootout").unwrap());
                assert!(cmd.find("bootout").unwrap() < cmd.find("bootstrap").unwrap());
                Err(ElevateError::Cancelled)
            })
            .await;
        assert_eq!(result.unwrap_err(), "已取消管理员授权");
        assert!(!d.flag_exists() && !d.alive());
        d.touch_beat().unwrap();
        d.write_flag().unwrap();
        assert!(d.flag_exists());
        d.remove_flag();
        assert!(!d.flag_exists());
    }
    #[test]
    fn same_service_survives_formatting_but_requires_the_correct_directory() {
        let plist = policy::awake_daemon_plist("io.test", "echo '/a & b/awake.flag'");
        assert!(matches_installation(&plist.replace("    <", "  <"), &plist));
        assert!(!matches_installation(
            &plist.replace("/a ", "/other "),
            &plist
        ));
        assert!(!matches_installation("invalid", "invalid"));
    }
    #[test]
    fn heartbeat_never_follows_a_link() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let d = Daemon::new(t.path().to_owned(), "offline");
        let other = t.path().join("other");
        std::fs::write(&other, "keep").unwrap();
        symlink(&other, t.path().join("awake.beat")).unwrap();
        symlink(&other, t.path().join("awake.daemon-beat")).unwrap();
        assert!(d.touch_beat().is_err());
        assert!(!d.alive());
        let signal = t.path().join("awake.daemon-beat");
        reset_heartbeat(&signal).unwrap();
        assert!(!d.alive());
        assert!(std::process::Command::new("/usr/bin/touch")
            .arg("-h")
            .arg(signal)
            .status()
            .unwrap()
            .success());
        assert!(d.alive());
        assert_eq!(std::fs::read(other).unwrap(), b"keep");
    }
}
