//! 系统 bsdtar 负责裸 tar、bz2、xz、zst 和 ISO。目录和单文件均限量流式读取。

use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn tar() -> Command {
    let mut cmd = crate::platform::process::command("/usr/bin/tar");
    cmd.stdin(Stdio::null());
    cmd
}

/// 读取结束即关闭管道。命中上限或取消时直接终止，所有路径都等待子进程退出。
fn run<T>(
    command: &mut Command,
    receive: impl FnOnce(&mut Child) -> Result<(T, bool), String>,
) -> Result<(T, bool), String> {
    let mut child = command
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("启动 tar 失败: {e}"))?;
    let pipe = child.stderr.take().expect("piped stderr");
    let errors = std::thread::spawn(move || {
        // 只展示首条诊断，其余排空，避免错误输出挤满管道。
        let mut reader = BufReader::new(pipe);
        let mut message = String::new();
        let _ = reader.read_line(&mut message);
        let _ = io::copy(&mut reader, &mut io::sink());
        message
    });
    let result = receive(&mut child);
    if !matches!(result, Ok((_, false))) {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| format!("等待 tar 失败: {e}"));
    let message = errors.join().unwrap_or_default();
    let (value, truncated) = result?;
    if !status?.success() && !truncated {
        return Err(if message.trim().is_empty() {
            "tar 执行失败".into()
        } else {
            message.trim().into()
        });
    }
    Ok((value, truncated))
}

/// bsdtar -t 会转义反斜线和控制字符。还原真实名称，避免换行与文件名中的字面 \n 混淆。
fn filename(name: String) -> Result<String, String> {
    if !name.contains('\\') {
        return Ok(name);
    }
    let mut bytes = name.bytes();
    let mut result = Vec::with_capacity(name.len());
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            result.push(byte);
            continue;
        }
        let ch = match bytes.next() {
            Some(b'\\') => b'\\',
            Some(b'a') => 7,
            Some(b'b') => 8,
            Some(b't') => b'\t',
            Some(b'n') => b'\n',
            Some(b'v') => 11,
            Some(b'f') => 12,
            Some(b'r') => b'\r',
            Some(first @ b'0'..=b'3') => match (bytes.next(), bytes.next()) {
                (Some(b @ b'0'..=b'7'), Some(c @ b'0'..=b'7')) => {
                    ((first - b'0') << 6) | ((b - b'0') << 3) | (c - b'0')
                }
                _ => return Err("归档条目名转义无效".into()),
            },
            _ => return Err("归档条目名转义无效".into()),
        };
        result.push(ch);
    }
    String::from_utf8(result).map_err(|_| "归档条目名不是 UTF-8".into())
}

pub fn list(archive: &Path, limit: usize) -> Result<(Vec<String>, bool), String> {
    run(
        tar().arg("-tf").arg(archive).stdout(Stdio::piped()),
        |child| {
            let mut names = Vec::new();
            let output = child.stdout.take().expect("piped stdout");
            for raw in BufReader::new(output).lines() {
                let mut name = raw.map_err(|e| e.to_string())?;
                if name.starts_with("./") {
                    name.drain(..2);
                }
                if name.is_empty() {
                    continue;
                }
                if names.len() == limit {
                    return Ok((names, true));
                }
                names.push(filename(name)?);
            }
            Ok((names, false))
        },
    )
}

/// -- 只隔离命令选项，libarchive 仍按模式解析后面的操作数。
fn literal(name: &str) -> String {
    let mut pattern = String::with_capacity(name.len());
    for ch in name.chars() {
        if matches!(ch, '*' | '?' | '[' | '\\' | '^' | '$') {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern
}

/// -q 取第一个匹配项，末尾 $ 限定完整路径。预览不会拼接同名条目或同前缀子树。
pub fn stream_entry(archive: &Path, entry: &str, limit: usize) -> Result<(Vec<u8>, bool), String> {
    let mut cmd = tar();
    cmd.arg("-xOqf")
        .arg(archive)
        .arg("--")
        .arg(literal(entry) + "$");
    run(cmd.stdout(Stdio::piped()), |child| {
        super::inspect::read_prefix(child.stdout.take().expect("piped stdout"), limit)
            .map_err(|e| e.to_string())
    })
}

pub fn extract(
    archive: &Path,
    dest: &Path,
    names: Option<&[String]>,
    is_cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut cmd = tar();
    cmd.arg("-xf").arg(archive).arg("-C").arg(dest).arg("--");
    if let Some(names) = names {
        if names.is_empty() {
            return Ok(());
        }
        cmd.args(names.iter().map(|name| literal(name)));
    }
    run(cmd.stdout(Stdio::null()), |child| loop {
        if is_cancelled() {
            return Err("已取消".into());
        }
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Ok(((), false));
        }
        std::thread::sleep(Duration::from_millis(50));
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn create(args: &[String]) {
        assert!(tar().args(args).status().unwrap().success());
    }

    #[test]
    fn literal_entries_do_not_read_or_extract_their_neighbours() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let archive = root.join("names.tar");
        let sample = root.join("src");
        std::fs::create_dir(&sample).unwrap();
        let names = [
            "rev[1].txt",
            "rev1.txt",
            "a?.md",
            "ab.md",
            "a*.md",
            "^报告$",
            "报告",
            "-test",
            "目录\\文件",
            "换\n行",
            r"换\n行",
        ];
        for name in names {
            std::fs::write(sample.join(name), name).unwrap();
        }
        assert!(tar()
            .arg("-cf")
            .arg(&archive)
            .arg("-C")
            .arg(&sample)
            .arg(".")
            .status()
            .unwrap()
            .success());
        let (entries, clipped) = list(&archive, names.len()).unwrap();
        assert!(!clipped);
        assert_eq!(entries.len(), names.len());
        for entry in entries {
            assert!(names.contains(&entry.as_str()), "{entry:?}");
            let (bytes, truncated) = stream_entry(&archive, &entry, 1024).unwrap();
            assert_eq!(bytes, entry.as_bytes());
            assert!(!truncated);
        }
        let out = root.join("out");
        std::fs::create_dir(&out).unwrap();
        extract(&archive, &out, Some(&[]), &|| false).unwrap();
        assert_eq!(out.read_dir().unwrap().count(), 0);
        extract(
            &archive,
            &out,
            Some(&["rev[1].txt".into(), "a*.md".into()]),
            &|| false,
        )
        .unwrap();
        assert_eq!(out.read_dir().unwrap().count(), 2);
        assert!(out.join("rev[1].txt").is_file() && out.join("a*.md").is_file());
    }

    #[test]
    fn listing_stops_at_limit_and_failed_commands_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("many.tar");
        let mut writer = tar::Builder::new(std::fs::File::create(&archive).unwrap());
        for i in 0..10_000 {
            let mut header = tar::Header::new_gnu();
            header.set_size(0);
            header.set_mode(0o644);
            writer
                .append_data(&mut header, format!("record-{i}.txt"), io::empty())
                .unwrap();
        }
        writer.finish().unwrap();
        let (names, truncated) = list(&archive, super::super::inspect::MAX_ENTRIES).unwrap();
        assert!(truncated);
        assert_eq!(names.len(), super::super::inspect::MAX_ENTRIES);
        assert_eq!(names[0], "record-0.txt");
        assert!(stream_entry(&archive, "missing", 1024).is_err());
        assert!(list(&dir.path().join("absent"), 1).is_err());
    }

    /// 用系统 bsdtar 造一个 .tar.xz（含中文与空格文件名），走完整 inspect → stream → extract 链路。
    #[test]
    fn tar_xz_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("voidnix_bsdtar_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src/子 目录")).unwrap();
        std::fs::write(tmp.join("src/子 目录/文件 名.txt"), b"hello tar").unwrap();
        std::fs::write(tmp.join("src/plain.txt"), b"plain").unwrap();
        let archive = tmp.join("a.tar.xz");
        create(&[
            // -J = xz 压缩（bsdtar 无 --format xz 创建档位）
            "-Jcf".to_string(),
            archive.to_string_lossy().into_owned(),
            "-C".to_string(),
            tmp.join("src").to_string_lossy().into_owned(),
            ".".to_string(),
        ]);

        let info = crate::extensions::archive::inspect::inspect(
            &archive,
            crate::extensions::archive::format::ArchiveFormat::TarXz,
        )
        .unwrap();
        let names: Vec<&str> = info.entries.iter().map(|e| e.path.as_str()).collect();
        assert!(names.contains(&"子 目录/文件 名.txt"), "names: {names:?}");
        assert!(names.contains(&"plain.txt"));

        // 单条目流读（中文 + 空格名）
        let (bytes, truncated) = stream_entry(&archive, "子 目录/文件 名.txt", 1024).unwrap();
        assert!(!truncated);
        assert_eq!(String::from_utf8_lossy(&bytes), "hello tar");

        // 全量解包 + 选择性解包
        let no_cancel = || false;
        let dest: PathBuf = tmp.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        extract(&archive, &dest, None, &no_cancel).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("子 目录/文件 名.txt")).unwrap(),
            "hello tar"
        );
        let dest2 = tmp.join("out2");
        std::fs::create_dir_all(&dest2).unwrap();
        extract(
            &archive,
            &dest2,
            Some(&["plain.txt".to_string()]),
            &no_cancel,
        )
        .unwrap();
        assert!(dest2.join("plain.txt").exists());
        assert!(!dest2.join("子 目录").exists());

        // 取消：进程立即终止，返回明确文案
        let dest3 = tmp.join("out3");
        std::fs::create_dir_all(&dest3).unwrap();
        let err = extract(&archive, &dest3, None, &|| true).unwrap_err();
        assert!(err.contains("已取消"), "实际: {err}");
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// ISO9660（libarchive 读写均支持；魔数 CD001 在 0x8001 偏移经 format::detect 二次探测）。
    #[test]
    fn iso_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("voidnix_iso_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        std::fs::write(tmp.join("src/a.txt"), b"hello iso").unwrap();
        let archive = tmp.join("a.iso");
        create(&[
            "-cf".to_string(),
            archive.to_string_lossy().into_owned(),
            "--format".to_string(),
            "iso9660".to_string(),
            "-C".to_string(),
            tmp.to_string_lossy().into_owned(),
            "src".to_string(),
        ]);

        assert_eq!(
            crate::extensions::archive::format::detect(&archive),
            Some(crate::extensions::archive::format::ArchiveFormat::Iso)
        );
        let info = crate::extensions::archive::inspect::inspect(
            &archive,
            crate::extensions::archive::format::ArchiveFormat::Iso,
        )
        .unwrap();
        assert!(
            info.entries.iter().any(|e| e.path.ends_with("src/a.txt")),
            "entries: {:?}",
            info.entries
        );

        let dest = tmp.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        let no_cancel = || false;
        extract(&archive, &dest, None, &no_cancel).unwrap();
        assert_eq!(
            std::fs::read_to_string(dest.join("src/a.txt")).unwrap(),
            "hello iso"
        );
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// 读满上限后必须先断管再 wait：否则 bsdtar 写满管道阻塞，预览永久卡死。
    #[test]
    fn stream_entry_large_entry_does_not_deadlock() {
        let tmp = std::env::temp_dir().join(format!("voidnix_bsdtar_big_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let big: Vec<u8> = (0..4 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
        std::fs::write(tmp.join("big.bin"), &big).unwrap();
        let archive = tmp.join("big.tar.xz");
        create(&[
            "-Jcf".to_string(),
            archive.to_string_lossy().into_owned(),
            "-C".to_string(),
            tmp.to_string_lossy().into_owned(),
            "big.bin".to_string(),
        ]);

        let (tx, rx) = std::sync::mpsc::channel();
        let path = archive.clone();
        std::thread::spawn(move || {
            let _ = tx.send(stream_entry(&path, "big.bin", 1024 * 1024));
        });
        let (bytes, truncated) = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("stream_entry 超时：读满上限后未断管导致死锁")
            .unwrap();
        assert_eq!(bytes.len(), 1024 * 1024);
        assert!(truncated);
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
