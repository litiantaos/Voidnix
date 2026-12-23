//! TUN 模式 root 提权：mihomo 经 launchd LaunchDaemon 托管。
//!
//! 首次开启代理时 osascript 提权一次安装 LaunchDaemon（`/Library/LaunchDaemons/<id>.mihomo.plist`），
//! 之后 mihomo 由 launchd 托管常驻（RunAtLoad 开机自启 + KeepAlive 崩溃自愈），Voidnix 全程经
//! controller API 热重载 active/idle config 控制，日常零提权。binary 升级/卸载才再次提权。

use super::host::{self, Host};
use crate::platform::elevate::{
    self, plist_install_path, shell_quote, verified_files, ElevateError, Install,
};
use crate::platform::process;
use std::path::{Path, PathBuf};

/// LaunchDaemon label。
fn daemon_label(app: &Host) -> String {
    format!("{}.mihomo", host::id(app))
}

/// plist 是否已安装（`/Library/LaunchDaemons` 全局可读，无需 root）。
pub(crate) fn plist_installed(app: &Host) -> bool {
    plist_install_path(&daemon_label(app)).exists()
}

fn helper_path(label: &str) -> PathBuf {
    PathBuf::from("/Library/PrivilegedHelperTools").join(label)
}

/// 控制器重连需要识别正在运行的扩展核心和系统辅助程序。
pub(super) fn matches_process(command: &str, dir: &Path) -> bool {
    let local = dir.join("mihomo");
    if command
        .strip_prefix(local.to_string_lossy().as_ref())
        .is_some_and(|s| s.is_empty() || s.starts_with(' '))
    {
        return true;
    }
    let Some(id) = dir
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
    else {
        return false;
    };
    let bin = helper_path(&format!("{id}.mihomo"));
    command == format!("{} -d {}", bin.display(), dir.display())
}

fn log_file(label: &str) -> PathBuf {
    PathBuf::from("/Library/Logs").join(format!("{label}.log"))
}

pub(super) fn log_path(app: &Host) -> Option<PathBuf> {
    let log = log_file(&daemon_label(app));
    if log.is_file() {
        Some(log)
    } else {
        host::directory(app).ok().map(|d| d.join("mihomo.log"))
    }
}

/// 内核安装与硬重启共用同一套校验。运行时的版本缓存仍位于本用户的扩展目录。
struct Deployment {
    label: String,
    prepared: String,
    current: bool,
}

impl Deployment {
    async fn prepare(app: &Host, bin: PathBuf) -> Result<Self, String> {
        let label = daemon_label(app);
        let dir = host::directory(app)?;
        tokio::task::spawn_blocking(move || Self::plan(label, &dir, &bin))
            .await
            .map_err(|e| e.to_string())?
    }

    fn plan(label: String, dir: &Path, bin: &Path) -> Result<Self, String> {
        if !elevate::valid_daemon_label(&label) {
            return Err("代理服务标识无效".into());
        }
        let helper = helper_path(&label);
        let target = plist_install_path(&label);
        let log = log_file(&label);
        let log = log.to_string_lossy();
        let draft = dir.join("mihomo-daemon.plist");
        let hash = crate::runtime::storage::sha256_file(bin)?;
        let mut job = elevate::daemon_plist(
            &label,
            &[&helper.to_string_lossy(), "-d", &dir.to_string_lossy()],
            30,
        );
        for key in ["StandardOutPath", "StandardErrorPath"] {
            job.insert(key.into(), log.as_ref().into());
        }
        let current = elevate::matches_installation(&target, &job);
        let plist = elevate::plist_xml(job)?;
        crate::runtime::storage::atomic_write(&draft, &plist)?;
        let check = verified_files(&[
            Install::Executable(bin, &helper, &hash),
            Install::Plist(&draft, &target, &plist),
        ]);
        // 日志放在系统目录，避免授权进程跟随用户目录中的日志链接。
        let log = shell_quote(&log);
        let uid = unsafe { libc::getuid() };
        let prepared = format!(
            "umask 077; [ ! -L {log} ] && /usr/bin/touch {log} \
             && /usr/sbin/chown -h {uid} {log} && /bin/chmod 600 {log} \
             && {check} || exit 1"
        );
        Ok(Self {
            label,
            prepared,
            current,
        })
    }

    fn start(&self, restart: bool) -> String {
        let label = &self.label;
        let dest = shell_quote(&plist_install_path(label).to_string_lossy());
        if restart && self.current {
            format!("{}; /bin/launchctl kickstart -k system/{label} 2>/dev/null || /bin/launchctl bootstrap system {dest}", self.prepared)
        } else {
            format!("{}; /bin/launchctl bootout system/{label} 2>/dev/null || :; /bin/launchctl bootstrap system {dest}", self.prepared)
        }
    }

    /// 这里只检查端口是否响应。身份由宿主复验，凭据不进入进程参数。
    fn install(&self, port: u16) -> String {
        let start = self.start(false);
        let cleanup = uninstall(&self.label);
        format!(
            "if {start}; then \
                for i in 1 2 3 4 5 6 7 8 9 10; do \
                    if /usr/bin/curl -q --noproxy '*' -s -m 1 http://127.0.0.1:{port}/version >/dev/null 2>&1; then exit 0; fi; \
                    /bin/sleep 0.2; \
                done; \
             fi; \
             {cleanup} && echo MIHOMO_LAUNCH_FAILED"
        )
    }
}

/// 只对应用标识对应的服务操作。无法卸载仍在运行的作业时保留其文件。
fn uninstall(label: &str) -> String {
    let dest = shell_quote(&plist_install_path(label).to_string_lossy());
    let helper = shell_quote(&helper_path(label).to_string_lossy());
    let log = shell_quote(&log_file(label).to_string_lossy());
    format!("/bin/launchctl bootout system/{label} 2>/dev/null || ! /bin/launchctl print system/{label} >/dev/null 2>&1 || exit 1; /bin/rm -f {dest} {helper} {log}")
}

/// 安装 LaunchDaemon 并启动 mihomo（osascript 提权一次）。
///
/// 生成 **idle config**（direct + 无 tun 段）作为 mihomo 启动初始配置——idle 不占 TUN，是安全
/// 默认；开启代理由 `start_core` 随后热重载 active config 完成。
///
/// **冲突处理（三层）**：
/// 1. 安装前探测端口（`port_occupant`）：mixed-port/controller 被别的程序占 → 直接报错不强杀，
///    让用户知情（关别的工具 / 改端口）。
/// 2. 只操作精确的 launchd label。安装前验证两个副本，启动后应用侧独立认证控制器。
/// 3. wait_ready 超时后读 mihomo.log + lsof 拼精确诊断（端口占用者 / TUN 冲突）。
pub async fn install_launchdaemon(
    app: &Host,
    params: &super::core::RunParams,
) -> Result<(), String> {
    // 第一层：端口预探测——别的程序占端口则报错（提示用户处理）
    for &port in &[params.mixed_port, params.controller_port] {
        if let Some((pid, command)) = port_occupant(port) {
            if !is_own_mihomo(&command, app) {
                return Err(format!(
                    "{port} 端口被 {}（PID {pid}）占用，请先关闭它或在设置中修改 Voidnix 端口",
                    process_name(&command)
                ));
            }
        }
    }

    let bin = super::core::ensure_bin(app).await?;
    super::core::ensure_geo_files(app).await?;
    // idle config：mihomo 启动不代理（start_core 随后热重载 active 开启代理）
    let idle = params.clone().into_idle();
    let yaml = super::subscription::build_run_config(app, &idle)?;
    crate::runtime::storage::atomic_write(&super::core::run_config_path(app)?, &yaml)?;

    let deployment = Deployment::prepare(app, bin).await?;
    let cmd = deployment.install(params.controller_port);
    let stdout = host::authorize(app, &cmd)
        .await
        .map_err(ElevateError::into_message)?;

    if stdout.contains("MIHOMO_LAUNCH_FAILED") {
        return Err(diagnose_launch_failure(app, params, true));
    }

    // install 内的 curl 在 osascript root shell 中验证（独立进程上下文），但从 Voidnix 进程
    // 再次确认 controller 稳定——mihomo 刚 bootstrap 后 providers/geo 初始化有短暂抖动窗口，
    // root shell 的 curl 命中不代表 Voidnix 进程的 reqwest 首次连接必达。wait_ready 用同一
    // CONTROLLER client 轮询，成功即本进程连接已就绪，为紧随的 reload_config 铺路。
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    match super::controller::wait_ready(&base, &params.secret, 8000).await {
        Ok(()) => Ok(()),
        Err(_) => Err(diagnose_launch_failure(app, params, false)),
    }
}

/// 卸载 LaunchDaemon（osascript 提权）：bootout 停 mihomo + 删 plist。core 升级/卸载用。
pub async fn uninstall_launchdaemon(app: &Host) -> Result<(), String> {
    host::authorize(app, &uninstall(&daemon_label(app)))
        .await
        .map_err(ElevateError::into_message)?;
    Ok(())
}

/// 用户明确要求重启或已完成核心更新。复用有效作业，旧安装在本次授权时迁入系统目录。
pub async fn restart_launchdaemon(app: &Host) -> Result<(), String> {
    let bin = host::directory(app)?.join("mihomo");
    let deployment = Deployment::prepare(app, bin).await?;
    host::authorize(app, &deployment.start(true))
        .await
        .map_err(ElevateError::into_message)?;
    Ok(())
}

// ── 冲突诊断 ──

/// 查端口 LISTEN 占用者，返回 (pid, 完整 command 行)。无占用返回 None。
/// macOS 上 lsof 查网络端口无需 root，普通权限即可见所有进程的监听 socket。
/// 返回完整 command（非 basename）供 `is_own_mihomo` 做路径匹配；展示用
/// `process_name` 从 command 提取 basename。
fn port_occupant(port: u16) -> Option<(u32, String)> {
    let filter = format!("-iTCP:{port}");
    let out = process::command("/usr/sbin/lsof")
        .args(["-nP", &filter, "-sTCP:LISTEN", "-t"])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let pid_str = stdout.lines().next()?.trim();
    if pid_str.is_empty() {
        return None;
    }
    let pid: u32 = pid_str.parse().ok()?;
    let cmd_out = process::ps()
        .args(["-p", &pid.to_string(), "-o", "command="])
        .output()
        .ok()?;
    let command = String::from_utf8_lossy(&cmd_out.stdout).trim().to_string();
    if command.is_empty() {
        return None;
    }
    Some((pid, command))
}

/// command 是否是 Voidnix 自己的 mihomo（路径含 proxy 数据目录的 mihomo binary）。
fn is_own_mihomo(command: &str, app: &Host) -> bool {
    let Ok(dir) = host::directory(app) else {
        return false;
    };
    matches_process(command, &dir)
}

/// 从 command 行提取进程可读名（取程序路径 basename，如 Clash Verge 的 mihomo → mihomo）。
fn process_name(command: &str) -> String {
    command
        .split_whitespace()
        .next()
        .and_then(|s| {
            std::path::Path::new(s)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| command.to_string())
}

/// mihomo 启动失败诊断：读 mihomo.log 尾部识别端口/TUN 冲突 + lsof 查端口占用者。
/// 用于 install fatal 回收后 / wait_ready 超时后，把笼统的「启动失败」转为可操作的提示。
fn diagnose_launch_failure(
    app: &Host,
    params: &super::core::RunParams,
    rolled_back: bool,
) -> String {
    let mut reasons: Vec<String> = Vec::new();

    // 端口被别的程序占（install 前探测放行后，启动期间又被抢 / TUN 冲突以外的端口冲突）
    for &port in &[params.mixed_port, params.controller_port] {
        if let Some((pid, command)) = port_occupant(port) {
            if !is_own_mihomo(&command, app) {
                reasons.push(format!(
                    "{port} 端口被 {}（PID {pid}）占用",
                    process_name(&command)
                ));
            }
        }
    }

    // 读 mihomo.log 尾部识别已知错误模式（尾读窗口防无限增长日志的全量读取）
    if let Some(log) = log_path(app).filter(|_| !rolled_back) {
        let lines = super::lifecycle::read_log_tail(&log, 0);
        for line in lines.iter().rev().take(30) {
            let l = line.to_lowercase();
            if l.contains("address already in use") {
                if !reasons.iter().any(|r| r.contains("端口")) {
                    reasons.push("监听端口已被占用".into());
                }
                break;
            }
            if (l.contains("tun") || l.contains("route"))
                && (l.contains("file exists") || l.contains("exists") || l.contains("permission"))
            {
                reasons.push("TUN 网卡或路由被其他代理工具占用".into());
                break;
            }
        }
    }

    if rolled_back && reasons.is_empty() {
        "代理核心未能启动，已撤销安装，请检查端口和配置".into()
    } else if reasons.is_empty() {
        "代理核心启动失败，请查看 mihomo.log".into()
    } else {
        format!("代理核心启动失败：{}", reasons.join("；"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_staged_binary_and_plist_before_replacing_anything() {
        let root = tempfile::tempdir().unwrap();
        let dir = root
            .path()
            .join("Voidnix ' & \"<测试>\" sample")
            .join("extensions/proxy");
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("mihomo");
        std::fs::write(&bin, b"not an executable").unwrap();
        let mut job = Deployment::plan("com.test.local.mihomo".into(), &dir, &bin).unwrap();
        let cmd = job.start(false);
        assert_eq!(cmd.matches("shasum -a 256").count(), 2);
        assert!(cmd.find("plutil -lint").unwrap() < cmd.find("/bin/mv").unwrap());
        assert!(cmd.rfind("/bin/mv").unwrap() < cmd.find("bootout").unwrap());
        assert!(!cmd.contains("kill -9"));
        let document = plist::Value::from_file(dir.join("mihomo-daemon.plist")).unwrap();
        let fields = document.as_dictionary().unwrap();
        assert_eq!(fields.len(), 7);
        assert_eq!(fields["Label"].as_string(), Some(job.label.as_str()));
        assert_eq!(fields["KeepAlive"].as_boolean(), Some(true));
        assert_eq!(fields["RunAtLoad"].as_boolean(), Some(true));
        assert_eq!(fields["ThrottleInterval"].as_unsigned_integer(), Some(30));
        for key in ["StandardOutPath", "StandardErrorPath"] {
            assert_eq!(
                fields[key].as_string(),
                Some("/Library/Logs/com.test.local.mihomo.log")
            );
        }
        let args = fields["ProgramArguments"].as_array().unwrap();
        assert_eq!(
            args[0].as_string(),
            Some("/Library/PrivilegedHelperTools/com.test.local.mihomo")
        );
        assert_eq!(args.len(), 3);
        assert_eq!(args[1].as_string(), Some("-d"));
        assert_eq!(args[2].as_string(), dir.to_str());
        let installed = dir.join("installed.plist");
        let xml = std::fs::read_to_string(dir.join("mihomo-daemon.plist")).unwrap();
        // 之前的手写 XML 只转义 &、<、>，引号保留原样。
        std::fs::write(
            &installed,
            xml.replace("&apos;", "'").replace("&quot;", "\""),
        )
        .unwrap();
        job.current = elevate::matches_installation(&installed, fields);
        assert!(job.current);
        std::fs::write(&installed, xml.replace("-d</string>", "-f</string>")).unwrap();
        assert!(!elevate::matches_installation(&installed, fields));
        let restart = job.start(true);
        assert!(restart.contains("kickstart -k"));
        assert!(restart.contains("|| /bin/launchctl bootstrap"));
        assert!(!restart.contains("bootout"));
        // 仅进行语法检查，不执行授权、文件操作或作业管理。
        let install = job.install(12345);
        assert!(install.contains("127.0.0.1:12345/version"));
        assert!(install.contains("MIHOMO_LAUNCH_FAILED"));
        assert!(install.contains(&uninstall(&job.label)));
        for script in [cmd, restart, install, uninstall(&job.label)] {
            assert!(process::command("/bin/sh")
                .args(["-n", "-c", &script])
                .status()
                .unwrap()
                .success());
        }
        assert!(Deployment::plan("bad label".into(), &dir, &bin).is_err());
    }

    #[test]
    fn process_belongs_to_current_data_directory() {
        let dir = Path::new("/tmp/example.app/extensions/proxy");
        let helper = "/Library/PrivilegedHelperTools/example.app.mihomo";
        assert!(matches_process(
            &format!("{helper} -d {}", dir.display()),
            dir
        ));
        assert!(!matches_process(&format!("{helper} -d /tmp/other"), dir));
        assert!(matches_process(
            "/tmp/example.app/extensions/proxy/mihomo -d /tmp/example.app/extensions/proxy",
            dir
        ));
        assert!(!matches_process(
            "tail -f /tmp/example.app/extensions/proxy/mihomo.log",
            dir
        ));
    }
}
