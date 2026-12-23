//! 转码与进度解析。调用方持有取消令牌，不依赖窗口或事件总线。
use super::args::{build_ffmpeg_args, EncodeParams, OutputFormat, VideoMode};
use super::{bins::FfmpegBins, media, output::Output, process};
use crate::runtime::work::Reporter;
use std::path::{Path, PathBuf};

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
    if !mode.formats().contains(&format) {
        return Err("视频处理模式与输出格式不匹配".into());
    }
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
    let label = mode.action_label();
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
        media::probe(bins, &req.input_path, &report.cancel)
            .await
            .map_or(0., |probe| probe.meta.duration_secs)
    };
    report.progress(Some(0.), output.path.to_string_lossy());
    let mut force_software = false;
    loop {
        let (args, hardware) =
            build_ffmpeg_args(&req.input_path, temp, &req.params, force_software);
        let (status, diagnostic) = process::encode(
            bins.ffmpeg().args(args),
            &report.cancel,
            progress(duration, report),
        )
        .await?;
        if status.success() {
            break;
        }
        if !hardware {
            if diagnostic.is_empty() {
                return Err(format!("ffmpeg 退出码 {:?}", status.code()));
            }
            let mut tail: Vec<_> = diagnostic.lines().rev().take(6).collect();
            tail.reverse();
            return Err(format!("ffmpeg 失败:\n{}", tail.join("\n")));
        }
        // 只在硬件编码进程返回失败时重试，取消、超时和管道异常直接返回。
        log::warn!("[video] 硬件编码失败，切换到软件编码");
        force_software = true;
    }
    if report.cancel.is_cancelled() {
        return Err("已取消".into());
    }
    report.output(output.commit()?);
    Ok(())
}

fn progress(duration_secs: f64, report: &Reporter) -> impl FnMut(&str) + '_ {
    let mut last_percent = 0.;
    let mut speed = String::new();
    move |line| {
        let Some((key, value)) = line.split_once('=') else {
            return;
        };
        match key.trim() {
            "speed" => speed = value.trim().to_owned(),
            // ffmpeg 的 out_time_ms 实际也使用微秒。
            "out_time_ms" | "out_time_us" if duration_secs > 0. => {
                let Ok(us) = value.trim().parse::<u64>() else {
                    return;
                };
                let percent = (us as f64 / 1_000_000. / duration_secs * 100.).clamp(0., 99.5);
                if (percent - last_percent).abs() >= 0.5 {
                    last_percent = percent;
                    report.progress(Some(percent / 100.), speed.clone());
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::video::args::{OutputFormat, VideoMode};

    #[test]
    fn mismatched_formats_never_create_the_output_directory() {
        use OutputFormat::*;
        let root = tempfile::tempdir().unwrap();
        let output = root.path().join("unused");
        for (mode, invalid) in [
            (VideoMode::Compress, &[Webm, Gif, M4a, Mp3][..]),
            (VideoMode::Convert, &[M4a, Mp3]),
            (VideoMode::ExtractAudio, &[Mp4, Mov, Mkv, Webm, Gif]),
        ] {
            for &format in invalid {
                assert!(
                    build_output_path(Path::new("in.mp4"), Some(&output), mode, format).is_err()
                );
            }
        }
        assert!(!output.exists());
    }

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
