//! macOS 的交互式管理员授权。调用方负责窗口与取消策略。
use plist::{Dictionary, Value, XmlWriteOptions};
use std::path::{Path, PathBuf};

/// 提权执行失败分类。
pub enum ElevateError {
    /// 用户取消了管理员授权弹窗（osascript error -128）
    Cancelled,
    /// 授权通过但命令执行失败，携带 stderr
    Failed(String),
}

impl ElevateError {
    /// 展开为面向用户的错误文案（proxy 的历史文案语义，含取消识别）
    pub fn into_message(self) -> String {
        match self {
            ElevateError::Cancelled => "已取消授权".into(),
            ElevateError::Failed(msg) => msg,
        }
    }
}

/// 单引号 shell 转义：app data dir 含空格（Application Support），须引号包裹。
/// 单引号内唯一无法出现的字符是单引号本身，以 `'\''` 断开重开转义。
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

pub fn valid_daemon_label(label: &str) -> bool {
    !label.is_empty()
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
}

pub fn plist_install_path(label: &str) -> PathBuf {
    PathBuf::from("/Library/LaunchDaemons").join(format!("{label}.plist"))
}

/// 两个常驻守护进程共用的 launchd 字段。扩展补充各自的版本或日志路径。
pub fn daemon_plist(label: &str, arguments: &[&str], throttle_secs: u64) -> Dictionary {
    [
        ("Label", Value::from(label)),
        (
            "ProgramArguments",
            Value::Array(arguments.iter().copied().map(Value::from).collect()),
        ),
        ("RunAtLoad", true.into()),
        ("KeepAlive", true.into()),
        ("ThrottleInterval", throttle_secs.into()),
    ]
    .into_iter()
    .collect()
}

/// 复用取决于完整配置，安装时仍校验草稿的原始字节。
pub fn matches_installation(installed: &Path, expected: &Dictionary) -> bool {
    std::fs::read(installed).is_ok_and(|bytes| {
        Value::from_reader_xml(bytes.as_slice())
            .is_ok_and(|value| value.as_dictionary() == Some(expected))
    })
}

pub fn plist_xml(fields: Dictionary) -> Result<String, String> {
    let mut bytes = Vec::new();
    Value::Dictionary(fields)
        .to_writer_xml_with_options(&mut bytes, &XmlWriteOptions::default().indent(b' ', 4))
        .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// 目标必须是由应用身份决定的系统路径。安装前在目标旁验证副本，
/// 所有文件通过后才替换，授权窗口打开期间不会重新信任用户目录里的草稿。
pub enum Install<'a> {
    Plist(&'a Path, &'a Path, &'a str),
    Executable(&'a Path, &'a Path, &'a str),
}

pub fn verified_files(files: &[Install<'_>]) -> String {
    use sha2::{Digest, Sha256};
    if files.is_empty() {
        return "false".to_owned();
    }
    let mut check = Vec::new();
    let mut commit = Vec::new();
    let mut cleanup = Vec::new();
    for file in files {
        let (source, dest, digest, mode) = match file {
            Install::Plist(src, dest, text) => {
                let digest = Sha256::digest(text.as_bytes())
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>();
                (src, dest, digest, "644")
            }
            Install::Executable(src, dest, digest) => (src, dest, (*digest).to_owned(), "755"),
        };
        let src = shell_quote(&source.to_string_lossy());
        let tmp = shell_quote(&format!("{}.tmp", dest.display()));
        let dest = shell_quote(&dest.to_string_lossy());
        let hash = shell_quote(&digest);
        check.push(format!(
            "[ -f {src} ] && [ ! -L {src} ] && [ -s {src} ] \
             && /usr/bin/install -o root -g wheel -m {mode} {src} {tmp} \
             && [ \"$(/usr/bin/shasum -a 256 {tmp} | /usr/bin/awk '{{print $1}}')\" = {hash} ]"
        ));
        if matches!(file, Install::Plist(..)) {
            check.push(format!("/usr/bin/plutil -lint -s {tmp}"));
        }
        commit.push(format!("/bin/mv -f {tmp} {dest}"));
        cleanup.push(tmp);
    }
    check.extend(commit);
    format!(
        "{{ {} || {{ /bin/rm -f {}; false; }}; }}",
        check.join(" && "),
        cleanup.join(" ")
    )
}

/// 包裹 shell 命令为 `do shell script` AppleScript 源，并做 AppleScript 字符串转义。
/// cmd 须先经 shell_quote 拼装；其 `'\''` 转义携带反斜杠、用户名/路径含引号或反斜杠时，
/// 未转义嵌入双引号 AppleScript 字符串会提前终止或编译失败（-2740），提权入口整体失效
/// （用户名含 `'` 的账户 restart/install 恒报错）。`\` 先于 `"` 转义，防止转义引入的
/// 反斜杠被二次转义。
pub fn do_shell_script(cmd: &str) -> String {
    format!(
        "do shell script \"{}\" with administrator privileges",
        cmd.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// osascript 失败输出分类（纯函数供单测）：-128 / User canceled 为取消，其余透传 stderr。
fn classify_osascript_failure(stderr: &str, fallback: &str) -> ElevateError {
    let lower = stderr.to_lowercase();
    if stderr.contains("-128") || lower.contains("user canceled") {
        return ElevateError::Cancelled;
    }
    let message = stderr.trim();
    ElevateError::Failed(if message.is_empty() {
        fallback.into()
    } else {
        message.into()
    })
}

pub(crate) async fn execute(cmd: &str) -> Result<String, ElevateError> {
    let script = do_shell_script(cmd);
    tokio::task::spawn_blocking(move || {
        let out = super::process::osascript()
            .args(["-e", &script])
            .output()
            .map_err(|e| ElevateError::Failed(format!("osascript 调用失败: {e}")))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).trim().to_string());
        }
        Err(classify_osascript_failure(
            &String::from_utf8_lossy(&out.stderr),
            "osascript exited with error",
        ))
    })
    .await
    .unwrap_or_else(|e| Err(ElevateError::Failed(format!("osascript 执行失败: {e}"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_files_are_checked_before_replacement() {
        use std::fs;
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("trial ' & 临时");
        fs::create_dir(&root).unwrap();
        let src = root.join("new hello");
        let draft = root.join("draft.plist");
        let bin = root.join("installed");
        let dest = root.join("installed.plist");
        let plist = "<plist version=\"1.0\"><dict/></plist>";
        fs::write(&src, "sample").unwrap();
        fs::write(&bin, "old").unwrap();
        fs::write(&dest, "saved").unwrap();
        let hash = crate::runtime::storage::sha256_file(&src).unwrap();
        let run = |expected| {
            let cmd = verified_files(&[
                Install::Executable(&src, &bin, &hash),
                Install::Plist(&draft, &dest, expected),
            ]);
            // 只在此临时目录内操作，省去管理员属主参数。样本从不执行。
            let trial = cmd.replace("-o root -g wheel ", "");
            let result = crate::platform::process::command("/bin/sh")
                .arg("-c")
                .arg(trial)
                .output()
                .unwrap();
            assert!(!root.join("installed.tmp").exists());
            assert!(!root.join("installed.plist.tmp").exists());
            if !result.status.success() {
                assert_eq!(fs::read_to_string(&bin).unwrap(), "old");
                assert_eq!(fs::read_to_string(&dest).unwrap(), "saved");
            }
            result.status.success()
        };
        assert!(!run(plist));
        fs::write(&draft, "</broken>").unwrap();
        assert!(!run(plist));
        assert!(!run("</broken>"));
        fs::rename(&draft, root.join("linked")).unwrap();
        fs::write(root.join("linked"), plist).unwrap();
        symlink(root.join("linked"), &draft).unwrap();
        assert!(!run(plist));
        fs::remove_file(&draft).unwrap();
        fs::write(&draft, plist).unwrap();
        fs::write(&src, "replaced").unwrap();
        assert!(!run(plist));
        fs::write(&src, "sample").unwrap();
        assert!(run(plist));
        assert_eq!(fs::read_to_string(&bin).unwrap(), "sample");
        assert_eq!(fs::read_to_string(&dest).unwrap(), plist);
    }

    #[test]
    fn shell_quotes_spaces_and_apostrophes() {
        assert_eq!(shell_quote("/a b/c"), "'/a b/c'");
        assert_eq!(shell_quote("/us'er/x"), "'/us'\\''er/x'");
    }

    #[test]
    fn do_shell_script_escapes_applescript_string() {
        // shell_quote 的 `'\''` 转义含反斜杠：未转义嵌入 AppleScript 双引号字符串会 -2740
        let quoted = shell_quote("o'brien");
        let script = do_shell_script(&format!("chown {quoted} /tmp/x"));
        // 反斜杠转义为 `\\`，AppleScript 解码后 shell 仍收到正确的 `'\''`
        assert!(script.contains("chown 'o'\\\\''brien' /tmp/x"));
        // 引号内的双引号同样转义（未来脚本若引入），外层仍是一对完整双引号
        let script2 = do_shell_script("echo \"hi\"");
        assert!(script2.contains("echo \\\"hi\\\""));
    }

    #[test]
    fn osascript_failure_classification() {
        // -128 / User canceled（大小写不敏感）→ 取消
        assert!(matches!(
            classify_osascript_failure("134:148: execution error: User canceled. (-128)", ""),
            ElevateError::Cancelled
        ));
        assert!(matches!(
            classify_osascript_failure("execution error: user canceled", ""),
            ElevateError::Cancelled
        ));
        // 其他 → Failed 透传 stderr；空 stderr 用 fallback
        assert!(matches!(
            classify_osascript_failure("some failure", ""),
            ElevateError::Failed(m) if m == "some failure"
        ));
        assert!(matches!(
            classify_osascript_failure("  ", "osascript exited with error"),
            ElevateError::Failed(m) if m == "osascript exited with error"
        ));
    }
}
