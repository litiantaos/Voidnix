//! 界面退出不释放运行中的独占操作。
#[path = "packages.rs"]
mod packages;
#[path = "process.rs"]
mod process;
#[path = "terminal.rs"]
mod terminal;
use crate::platform::process::{self as platform, SYSTEM_PATH};
pub use packages::*;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};
use terminal::DownloadProgress;
use tokio::process::Command;
pub struct BrewEvent {
    /// "line" | "step" | "done" | "error" | "progress"
    pub kind: &'static str,
    pub text: String,
    /// progress 事件的结构化载荷（下载行解析），其余 kind 省略
    pub progress: Option<DownloadProgress>,
}
pub type Sink = Box<dyn Fn(BrewEvent) + Send + Sync>;

/// 用户操作和后台刷新共享一个名额。任务退出或被取消时自动释放。
pub(super) fn reserve() -> Result<tokio::sync::SemaphorePermit<'static>, String> {
    static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
    SLOT.try_acquire()
        .map_err(|_| "已有 Homebrew 操作正在运行".to_owned())
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && name.split('/').all(|s| {
            s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.@+".contains(&c))
        })
}

// Homebrew 用到的代理、镜像和用户偏好。不要按前缀透传令牌或工具链覆盖项。
const BREW_ENV: &[&str] = &[
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "HOMEBREW_API_DOMAIN",
    "HOMEBREW_BOTTLE_DOMAIN",
    "HOMEBREW_ARTIFACT_DOMAIN",
    "HOMEBREW_BREW_GIT_REMOTE",
    "HOMEBREW_CORE_GIT_REMOTE",
    "HOMEBREW_CACHE",
    "HOMEBREW_TEMP",
    "HOMEBREW_LOGS",
    "HOMEBREW_NO_ANALYTICS",
    "HOMEBREW_NO_INSTALL_CLEANUP",
    "HOMEBREW_NO_INSTALL_FROM_API",
    "HOMEBREW_CASK_OPTS",
];

pub struct Brew {
    binary: PathBuf,
    home: PathBuf,
    pub writable: bool,
}
impl Brew {
    pub fn system(writable: bool) -> Result<Self, String> {
        let binary = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew"]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
            .ok_or("未找到 Homebrew（请先安装 brew）")?;
        Ok(Self {
            binary,
            home: std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default(),
            writable,
        })
    }
    pub fn fixture(home: PathBuf) -> Result<Self, String> {
        let binary = home.join("brew");
        if !binary.is_file() {
            return Err("未找到 Homebrew（请先安装 brew）".into());
        }
        Ok(Self {
            binary,
            home,
            writable: true,
        })
    }
    fn command(&self) -> Command {
        let mut cmd = Command::from(platform::command(&self.binary));
        if cfg!(feature = "fixtures") {
            cmd.current_dir(&self.home);
        } else {
            cmd.envs(platform::inherited(BREW_ENV));
        }
        cmd.env("HOME", &self.home)
            .env("PATH", format!("{SYSTEM_PATH}:/opt/homebrew/bin:/opt/homebrew/sbin:/usr/local/bin:/usr/local/sbin"))
            .env("HOMEBREW_NO_AUTO_UPDATE", "1")
            .stdin(Stdio::null())
            .kill_on_drop(true);
        cmd
    }

    fn stale(&self) -> bool {
        self.writable
            && !self.home.as_os_str().is_empty()
            && !refresh_in_cooldown()
            && metadata_stale_since(api_metadata_mtime(
                &self.home.join("Library/Caches/Homebrew/api"),
            ))
    }
    pub async fn refresh(&self) -> Result<(), String> {
        if !self.stale() {
            return Ok(());
        }
        note_refresh_attempt();
        let status = tokio::time::timeout(
            METADATA_REFRESH_TIMEOUT,
            self.command()
                .arg("update")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
        )
        .await
        .map_err(|_| "刷新超时".to_owned())?
        .map_err(|e| e.to_string())?;
        if !status.success() {
            return Err("刷新失败".into());
        }
        Ok(())
    }
    pub async fn execute(
        &self,
        operation: &str,
        target: Option<String>,
        emit: Sink,
    ) -> Result<(), String> {
        if !self.writable {
            return Err("预览版只读".into());
        }
        if target.as_deref().is_some_and(|name| !valid_name(name)) {
            return Err("无效的软件包名".into());
        }
        // 每步操作：(label, args) — args 用 owned String 以支持动态 target
        let steps: Vec<(&str, Vec<String>)> = match operation {
            "update_upgrade" => vec![
                ("update", vec!["update".into()]),
                ("upgrade", vec!["upgrade".into()]),
                ("cleanup", vec!["cleanup".into()]),
                ("autoremove", vec!["autoremove".into()]),
            ],
            "uninstall" => {
                let name = target.ok_or("卸载需要包名")?;
                vec![
                    ("uninstall", vec!["uninstall".into(), name]),
                    ("autoremove", vec!["autoremove".into()]),
                ]
            }
            "autoremove" => vec![("autoremove", vec!["autoremove".into()])],
            "services_start" => {
                let name = target.ok_or("启动服务需要包名")?;
                vec![(
                    "services start",
                    vec!["services".into(), "start".into(), name],
                )]
            }
            "services_stop" => {
                let name = target.ok_or("停止服务需要包名")?;
                vec![(
                    "services stop",
                    vec!["services".into(), "stop".into(), name],
                )]
            }
            "services_restart" => {
                let name = target.ok_or("重启服务需要包名")?;
                vec![(
                    "services restart",
                    vec!["services".into(), "restart".into(), name],
                )]
            }
            _ => return Err(format!("未知操作: {operation}")),
        };
        for (label, args) in steps {
            emit(BrewEvent {
                kind: "step",
                text: label.into(),
                progress: None,
            });
            let mut cmd = self.command();
            cmd.args(args);
            if !process::run(cmd, &emit).await? {
                let text = format!("brew {label} 失败");
                emit(BrewEvent {
                    kind: "error",
                    text: text.clone(),
                    progress: None,
                });
                return Err(text);
            }
        }
        emit(BrewEvent {
            kind: "done",
            text: "完成".into(),
            progress: None,
        });
        Ok(())
    }
}
/// api 元数据最大年龄（对齐 brew auto-update 默认 24h 节律）
const METADATA_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);
/// 后台 `brew update` 超时上限（网络挂死避免一直占用任务名额）
const METADATA_REFRESH_TIMEOUT: Duration = Duration::from_secs(120);
/// 失败后限制重试频率，避免状态刷新立即启动下一次更新。
/// 成功路径不受影响（mtime 已被触碰刷新，实测 `Already up-to-date` 也触碰）。
const REFRESH_RETRY_COOLDOWN: Duration = Duration::from_secs(10 * 60);
/// 上次刷新发起时刻（进程内）
static LAST_REFRESH_ATTEMPT: LazyLock<Mutex<Option<Instant>>> = LazyLock::new(|| Mutex::new(None));

/// 是否处于失败重试冷却窗口内
fn refresh_in_cooldown() -> bool {
    LAST_REFRESH_ATTEMPT
        .lock()
        .unwrap()
        .map(|t| t.elapsed() < REFRESH_RETRY_COOLDOWN)
        .unwrap_or(false)
}

/// 记账一次刷新发起（真正占位成功后调用）
fn note_refresh_attempt() {
    *LAST_REFRESH_ATTEMPT.lock().unwrap() = Some(Instant::now());
}

/// api 元数据 mtime → 是否陈旧（None = 从未 update，视为陈旧；时钟异常 elapsed Err 也强制刷新）。
fn metadata_stale_since(mtime: Option<SystemTime>) -> bool {
    mtime
        .map(|t| {
            t.elapsed()
                .map(|age| age > METADATA_MAX_AGE)
                .unwrap_or(true)
        })
        .unwrap_or(true)
}

/// 探测 api 元数据最新 mtime：brew 6 起 `internal/packages.<arch>.jws.json`（arch 随系统后缀变化），
/// brew 4/5 为根目录 `formula.jws.json`，取所有候选中的最新值。
fn api_metadata_mtime(api_dir: &Path) -> Option<SystemTime> {
    let mut newest = std::fs::metadata(api_dir.join("formula.jws.json"))
        .and_then(|m| m.modified())
        .ok();
    if let Ok(entries) = std::fs::read_dir(api_dir.join("internal")) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("packages.") && name.ends_with(".jws.json") {
                if let Ok(t) = entry.metadata().and_then(|m| m.modified()) {
                    newest = Some(newest.map_or(t, |n: SystemTime| n.max(t)));
                }
            }
        }
    }
    newest
}
#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(feature = "fixtures"))]
    #[tokio::test]
    async fn brew_environment_is_scoped() {
        let home = tempfile::tempdir().unwrap();
        let brew = Brew {
            binary: "/bin/sh".into(),
            home: home.path().into(),
            writable: false,
        };
        let mut cmd = brew.command();
        // 只比较是否按原值传递，断言失败也不输出代理等变量的内容。
        for key in [
            "LANG",
            "LC_ALL",
            "https_proxy",
            "NO_PROXY",
            "HOMEBREW_API_DOMAIN",
        ] {
            let value = cmd
                .as_std()
                .get_envs()
                .find(|(name, _)| *name == key)
                .and_then(|(_, v)| v);
            let expected = std::env::var_os(key);
            assert!(value == expected.as_deref(), "{key}");
        }
        let status = cmd.arg("-c").arg(r#"
            test "$HOME" = "$1" && test "$HOMEBREW_NO_AUTO_UPDATE" = 1 &&
            test -z "${CARGO_MANIFEST_DIR+x}${ELECTRON_RUN_AS_NODE+x}${HOMEBREW_GITHUB_API_TOKEN+x}" &&
            test "${PATH%%:*}" = /usr/bin && test "$(command -v cat)" = /bin/cat
        "#).arg("brew").arg(home.path()).status().await.unwrap();
        assert!(status.success());
    }

    #[test]
    fn name_is_an_operand() {
        for name in ["user/tap/llvm@21", "libc++", "node.js", "foo-bar", "jq"] {
            assert!(valid_name(name))
        }
        for name in [
            "",
            "--all",
            "foo/--force",
            "../token",
            "user/tap/",
            "foo bar",
            "$USER",
        ] {
            assert!(!valid_name(name))
        }
    }
    // ── metadata_stale_since ──

    #[test]
    fn metadata_stale_since_none_is_stale() {
        // 从未 update（无 api 缓存）→ 需要刷新
        assert!(metadata_stale_since(None));
    }

    #[test]
    fn metadata_stale_since_recent_is_fresh() {
        let now = SystemTime::now();
        assert!(!metadata_stale_since(Some(now)));
        assert!(!metadata_stale_since(
            now.checked_sub(Duration::from_secs(3600))
        ));
    }

    #[test]
    fn metadata_stale_since_old_is_stale() {
        let now = SystemTime::now();
        assert!(metadata_stale_since(
            now.checked_sub(Duration::from_secs(24 * 3600 + 60))
        ));
    }

    #[test]
    fn metadata_stale_since_future_is_stale() {
        // 时钟异常（mtime 在未来，elapsed Err）→ 强制刷新防节流卡死
        let now = SystemTime::now();
        assert!(metadata_stale_since(
            now.checked_add(Duration::from_secs(3600))
        ));
    }

    // ── 刷新失败冷却（防 done→重拉→再 spawn 无限环）──

    #[test]
    fn refresh_cooldown_blocks_rapid_retry() {
        *LAST_REFRESH_ATTEMPT.lock().unwrap() = None;
        // 从未发起 → 放行
        assert!(!refresh_in_cooldown());
        note_refresh_attempt();
        // 刚发起 → 冷却内拦截
        assert!(refresh_in_cooldown());
        // 冷却过期 → 放行
        *LAST_REFRESH_ATTEMPT.lock().unwrap() =
            Some(Instant::now() - REFRESH_RETRY_COOLDOWN - Duration::from_secs(1));
        assert!(!refresh_in_cooldown());
        *LAST_REFRESH_ATTEMPT.lock().unwrap() = None; // 清零防影响其他测试
    }

    #[test]
    fn rejects_concurrent_operations_until_release() {
        let permit = reserve().unwrap();
        assert!(reserve().is_err());
        drop(permit);
        assert!(reserve().is_ok());
    }
}
