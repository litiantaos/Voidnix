//! 转码与进度解析。调用方持有取消令牌，不依赖窗口或事件总线。
use super::args::{
    action_label, build_ffmpeg_args, resolve_format, EncodeParams, OutputFormat, VideoMode,
};
use crate::runtime::work::Reporter;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command as TokioCommand;

const JOB_TIMEOUT: Duration = Duration::from_secs(6 * 3600);

#[derive(uniffi::Record)]
pub struct VideoRequest {
    pub input_path: String,
    pub output_dir: Option<String>,
    pub params: EncodeParams,
    /// 探测得到的时长（秒），用于进度百分比。传入 0 时重新探测。
    pub duration_secs: f64,
}

/// 校验输出目录安全后确保存在：向上找最近已存在祖先 → validate → create_dir_all。
fn ensure_output_dir(dir: &Path) -> Result<(), String> {
    let mut probe = dir.to_path_buf();
    loop {
        if probe.exists() {
            if !crate::platform::path_guard::validate(&probe) {
                return Err("输出目录不安全".into());
            }
            break;
        }
        match probe.parent() {
            Some(p) if p != probe.as_path() => probe = p.to_path_buf(),
            _ => return Err("输出目录不安全".into()),
        }
    }
    if !dir.exists() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建输出目录失败: {e}"))?;
        if !crate::platform::path_guard::validate(dir) {
            let _ = std::fs::remove_dir(dir);
            return Err("输出目录不安全".into());
        }
    }
    Ok(())
}

/// 净化文件名片段（去控制字符与路径分隔）。
fn sanitize_stem(stem: &str) -> String {
    stem.chars()
        .map(|c| {
            if c.is_control() || c == '/' || c == '\\' || c == '\0' {
                '_'
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_string()
}

/// 生成不冲突的输出路径：`{stem}.{action}.{ext}`，冲突则追加 -1/-2。
pub fn build_output_path(
    input: &Path,
    output_dir: Option<&Path>,
    mode: VideoMode,
    format: OutputFormat,
) -> Result<PathBuf, String> {
    let format = resolve_format(mode, format);
    let dir = match output_dir {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => input
            .parent()
            .map(|p| p.to_path_buf())
            .ok_or("无法解析输出目录")?,
    };
    // 先校验已存在的最近祖先，再 create（避免拒写路径先落盘）
    ensure_output_dir(&dir)?;

    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .map(sanitize_stem)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "video".into());
    let label = action_label(mode, format);
    let ext = format.as_str();
    let base = format!("{stem}.{label}.{ext}");
    let mut candidate = dir.join(&base);
    if !candidate.exists() {
        return Ok(candidate);
    }
    for i in 1..1000 {
        candidate = dir.join(format!("{stem}.{label}-{i}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("无法生成唯一输出文件名".into())
}
use super::{bins::FfmpegBins, output::Output};

pub(super) async fn transcode(
    bins: &FfmpegBins,
    req: VideoRequest,
    report: &Reporter,
) -> Result<(), String> {
    let input = PathBuf::from(&req.input_path);
    if !crate::platform::path_guard::validate(&input) {
        return Err("输入路径不安全或不存在".into());
    }
    if report.cancel.is_cancelled() {
        return Err("已取消".into());
    }
    let dir = req
        .output_dir
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(Path::new);
    let target = build_output_path(&input, dir, req.params.mode, req.params.format)?;
    let output = Output::new(target)?;
    let temp = output.temp().to_str().ok_or("输出路径不是 UTF-8")?;
    let duration = if req.duration_secs > 0.0 {
        req.duration_secs
    } else {
        let p = req.input_path.clone();
        let bins = bins.clone();
        tokio::task::spawn_blocking(move || {
            super::bins::probe(&bins, &p)
                .map(|m| m.duration_secs)
                .unwrap_or(0.0)
        })
        .await
        .map_err(|e| e.to_string())?
    };
    report.progress(Some(0.), output.path.to_string_lossy());
    let run = |software| {
        encode_once(
            bins,
            &req.input_path,
            temp,
            &req.params,
            software,
            duration,
            report,
        )
    };
    match run(false).await {
        Err(e) if e.starts_with("hw encode failed") && !report.cancel.is_cancelled() => {
            log::warn!("[video] 硬件编码失败，切换到软件编码");
            run(true).await?;
        }
        result => result?,
    }
    if report.cancel.is_cancelled() {
        return Err("已取消".into());
    }
    report.output(output.commit()?);
    Ok(())
}

async fn encode_once(
    bins: &FfmpegBins,
    input: &str,
    output: &str,
    params: &EncodeParams,
    force_software: bool,
    duration_secs: f64,
    report: &Reporter,
) -> Result<(), String> {
    let (args, use_hw) = build_ffmpeg_args(input, output, params, force_software);
    let mut child = TokioCommand::new(&bins.ffmpeg)
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("启动 ffmpeg 失败: {e}"))?;

    let stdout = child.stdout.take().ok_or("无法获取 ffmpeg stdout")?;
    let stderr = child.stderr.take().ok_or("无法获取 ffmpeg stderr")?;

    let mut stdout_reader = BufReader::new(stdout).lines();
    let mut stderr_reader = BufReader::new(stderr).lines();
    let mut stderr_buf = String::new();
    let mut last_percent = 0.0f64;
    let mut speed = String::new();
    let mut out_time_us: u64 = 0;
    let mut stderr_done = false;

    // 整段 encode（进度循环 + wait）统一超时；sleep 用 pin 避免每轮 select 重置
    let deadline = tokio::time::sleep(JOB_TIMEOUT);
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            biased;
            _ = report.cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err("已取消".to_string());
            }
            _ = &mut deadline => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                return Err("转码超时".to_string());
            }
            line = stdout_reader.next_line() => {
                match line {
                    Ok(Some(line)) => {
                        if let Some((k, v)) = line.split_once('=') {
                            match k.trim() {
                                // ffmpeg progress：out_time_ms 名虽带 ms，单位实为微秒
                                "out_time_ms" | "out_time_us" => {
                                    if let Ok(us) = v.trim().parse::<u64>() {
                                        out_time_us = us;
                                    }
                                }
                                "speed" => {
                                    speed = v.trim().to_string();
                                }
                                _ => {}
                            }
                            if duration_secs > 0.0 {
                                let t = out_time_us as f64 / 1_000_000.0;
                                let percent =
                                    ((t / duration_secs) * 100.0).clamp(0.0, 99.5);
                                if (percent - last_percent).abs() >= 0.5 {
                                    last_percent = percent;
                                    report.progress(Some(percent / 100.), speed.clone());
                                }
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(e) => return Err(format!("读取进度失败: {e}")),
                }
            }
            line = stderr_reader.next_line(), if !stderr_done => {
                match line {
                    Ok(Some(line)) => {
                        if stderr_buf.len() < 8192 {
                            stderr_buf.push_str(&line);
                            stderr_buf.push('\n');
                        }
                    }
                    Ok(None) | Err(_) => {
                        stderr_done = true;
                    }
                }
            }
        }
    }

    if !stderr_done {
        loop {
            tokio::select! {
                biased;
                _ = report.cancel.cancelled() => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err("已取消".to_string());
                }
                _ = &mut deadline => {
                    let _ = child.kill().await;
                    let _ = child.wait().await;
                    return Err("转码超时".to_string());
                }
                line = stderr_reader.next_line() => {
                    match line {
                        Ok(Some(line)) => {
                            if stderr_buf.len() < 8192 {
                                stderr_buf.push_str(&line);
                                stderr_buf.push('\n');
                            }
                        }
                        Ok(None) | Err(_) => break,
                    }
                }
            }
        }
    }

    let status = tokio::select! {
        biased;
        _ = report.cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("已取消".to_string());
        }
        _ = &mut deadline => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("转码超时".to_string());
        }
        status = child.wait() => {
            status.map_err(|e| format!("等待 ffmpeg 退出失败: {e}"))?
        }
    };

    if !status.success() {
        // use_hw 本趟失败一律标记，外层统一软重试（VT 错误信息不稳定，子串匹配易漏）
        if use_hw {
            return Err(format!("hw encode failed: {stderr_buf}"));
        }
        return Err(if stderr_buf.is_empty() {
            format!("ffmpeg 退出码 {:?}", status.code())
        } else {
            let tail: String = stderr_buf
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            format!("ffmpeg 失败:\n{tail}")
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::video::args::{OutputFormat, VideoMode};

    #[test]
    fn build_output_path_unique() {
        let dir = std::env::temp_dir().join(format!("voidnix-video-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let input = dir.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();
        // path_guard needs canonicalize-able path — file exists
        let out = build_output_path(&input, Some(&dir), VideoMode::Compress, OutputFormat::Mp4)
            .expect("output path");
        assert!(out
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains("compressed"));
        assert_eq!(out.extension().and_then(|e| e.to_str()), Some("mp4"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
