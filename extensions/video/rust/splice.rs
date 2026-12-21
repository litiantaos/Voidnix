//! 剪辑导出：逐段重编码 → concat 合并（精确档），或单段流拷贝（快速档）。
//!
//! 多段时逐段统一规格并回报进度。先保留无损音频，拼接时只编码一次 AAC，避免逐段插入编码延迟。
//! 快速档仅允许单段（多段带裁剪的 copy 段直接 concat 会显形隐藏 GOP 前缀，实测不可用）。

use super::{bins, media, output::Output};
use crate::runtime::work::Reporter;
use std::collections::{hash_map::Entry, HashMap, HashSet};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncReadExt};
use tokio_util::sync::CancellationToken;
/// 一个待导出片段（微秒时间轴）。
#[derive(uniffi::Record, Debug, Clone)]
pub struct ClipSegmentRequest {
    pub path: String,
    pub in_us: i64,
    pub out_us: i64,
    /// 倍速（0.25–8，钳制）：成片时长 = 源时长 / speed；1 = 原速
    pub speed: f64,
}

/// 导出时限制倍速，非法输入按原速处理。
fn clamp_speed(speed: f64) -> f64 {
    if !speed.is_finite() || speed <= 0.0 {
        return 1.0;
    }
    speed.clamp(0.25, 8.0)
}

/// 段在成片虚拟时间线上的时长（源时长 / 倍速，四舍五入；与 `total_us` 同口径）。
fn virtual_duration_us(in_us: i64, out_us: i64, speed: f64) -> i64 {
    (((out_us - in_us).max(1)) as f64 / clamp_speed(speed))
        .round()
        .max(1.0) as i64
}

/// 段进度窗口（0–95 区间）：已完成虚拟时长与当前段虚拟时长按总虚拟时长换算。
/// 两个输入同为虚拟时长，倍速 ≠ 1 时窗口仍首尾相接，不会出现基准偏移。
fn progress_window(completed_us: i64, seg_us: i64, total_us: i64) -> (f64, f64) {
    let total = total_us.max(1) as f64;
    (
        completed_us.max(0) as f64 / total * 95.0,
        seg_us.max(0) as f64 / total * 95.0,
    )
}

/// atempo 链：单实例只接受 [0.5, 2]，超出用链式分解（4 → 2×2，0.25 → 0.5×2）。
fn atempo_chain(speed: f64) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut remaining = speed;
    while remaining > 2.0 + f64::EPSILON {
        parts.push("atempo=2.0".into());
        remaining /= 2.0;
    }
    while remaining < 0.5 - f64::EPSILON {
        parts.push("atempo=0.5".into());
        remaining /= 0.5;
    }
    parts.push(format!("atempo={remaining:.4}"));
    parts.join(",")
}

#[derive(uniffi::Record, Debug, Clone)]
pub struct ClipExportRequest {
    pub segments: Vec<ClipSegmentRequest>,
    /// 输出文件绝对路径；空/None = 源文件旁 `{stem}-cut.mp4`
    pub output_path: Option<String>,
    /// "precise"（重编码，默认）| "copy"（仅单段，无损快速）
    pub mode: String,
    /// 统一高度：0/source = 保持源尺寸，1080 / 720 等比缩放
    pub target_height: u32,
}

/// 生成与源文件同目录的不冲突输出路径：`{stem}-cut.mp4` / `-cut-1.mp4` …
fn build_output_path(first_segment: &Path, explicit: Option<&str>) -> Result<PathBuf, String> {
    if let Some(raw) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        if !p.is_absolute() {
            return Err("输出路径必须是绝对路径".into());
        }
        let parent = p.parent().ok_or("输出路径无效")?;
        if !parent.is_dir() {
            return Err("输出目录不存在".into());
        }
        if !crate::platform::path_guard::validate(parent) {
            return Err("输出目录不安全".into());
        }
        return Ok(p);
    }
    let dir = first_segment
        .parent()
        .ok_or("源文件目录无效")?
        .to_path_buf();
    let stem = first_segment
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let base = dir.join(format!("{stem}-cut.mp4"));
    if !base.exists() {
        return Ok(base);
    }
    for index in 1..100 {
        let candidate = dir.join(format!("{stem}-cut-{index}.mp4"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("输出文件已存在且无法生成唯一名称".into())
}

fn seconds(micros: i64) -> String {
    format!("{:.6}", micros as f64 / 1_000_000.0)
}

const AAC: [&str; 4] = ["-c:a", "aac", "-b:a", "192k"];

/// 同一源的多个切点共用一次探测。无声素材仅在混剪时补静音。
struct EncodeSpec {
    width: u32,
    height: u32,
    fps: (u32, u32),
    audio_sources: HashSet<String>,
    join: bool,
}

fn derive_spec(
    bins: &bins::FfmpegBins,
    segments: &[ClipSegmentRequest],
    target_height: u32,
    cancel: &CancellationToken,
) -> Result<EncodeSpec, String> {
    let mut sources = HashMap::new();
    for seg in segments {
        if cancel.is_cancelled() {
            return Err("已取消".into());
        }
        let meta = match sources.entry(&seg.path) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => entry.insert(media::probe_one(bins, &seg.path)?),
        };
        // 出点允许按帧取整，不能让外部传入的异常时长无限补静音。
        let frame_us = i64::from(meta.fps_den) * 1_000_000 / i64::from(meta.fps_num) + 1;
        if seg.in_us >= meta.duration_us || seg.out_us > meta.duration_us.saturating_add(frame_us) {
            return Err("片段超出素材时长".into());
        }
    }
    let first_info = &sources[&segments[0].path];
    let target_h = if target_height > 0 {
        target_height
            .checked_add(target_height & 1)
            .ok_or("输出高度异常")?
    } else {
        first_info.display_height.max(2) & !1
    };
    let ratio = first_info.display_width as f64 / first_info.display_height.max(1) as f64;
    let target_w = ((((target_h as f64) * ratio).round() as u32).max(2)) & !1;
    Ok(EncodeSpec {
        width: target_w,
        height: target_h,
        fps: (first_info.fps_num, first_info.fps_den),
        join: segments.len() > 1,
        audio_sources: sources
            .into_values()
            .filter(|s| s.has_audio)
            .map(|s| s.path)
            .collect(),
    })
}

/// 跑一段编码（解码区间 = [in, out)）并回报段内进度。
async fn encode_segment(
    bins: &bins::FfmpegBins,
    seg: &ClipSegmentRequest,
    out_path: &Path,
    spec: &EncodeSpec,
    cancel: &CancellationToken,
    mut on_progress: impl FnMut(f64),
) -> Result<(), String> {
    if seg.out_us <= seg.in_us {
        return Err("片段时长无效".into());
    }
    let speed = clamp_speed(seg.speed);
    let retime = (speed - 1.0).abs() > f64::EPSILON;
    let mut cmd = tokio::process::Command::new(&bins.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-xerror",
        "-y",
        "-loglevel",
        "error",
        "-progress",
        "pipe:1",
    ])
    .arg("-ss")
    .arg(seconds(seg.in_us))
    .arg("-to")
    .arg(seconds(seg.out_us))
    .arg("-i")
    .arg(&seg.path);
    let fill = !spec.audio_sources.is_empty() && !spec.audio_sources.contains(&seg.path);
    if fill {
        cmd.args(["-f", "lavfi", "-i", "anullsrc"]);
    }
    let duration = virtual_duration_us(seg.in_us, seg.out_us, speed);
    cmd.args([
        "-t",
        &seconds(duration),
        "-map",
        "0:v:0",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "18",
        "-pix_fmt",
        "yuv420p",
    ]);
    if !spec.audio_sources.is_empty() {
        if fill {
            cmd.args(["-map", "1:a:0"]);
        } else {
            let filter = if retime {
                format!("{},apad", atempo_chain(speed))
            } else {
                "apad".into()
            };
            cmd.args(["-map", "0:a:0", "-af", &filter]);
        }
        cmd.args(["-ar", "48000", "-ac", "2"]);
        if spec.join {
            // 静音源和真实素材默认位深不同。拼接器按首段读整条音轨，必须统一到 24 位。
            cmd.args(["-c:a", "alac", "-sample_fmt", "s32p"]);
        } else {
            cmd.args(AAC);
        }
    }
    // 统一到目标框：等比缩放 + 居中补边（混合横竖屏也能 concat）；
    // 倍速经 setpts 拉伸时间戳，`-r` 在其后按目标帧率重采样（2x 丢帧 / 0.5x 补帧，
    // 输出恒定帧率保证 concat 规格一致）
    let mut filter = format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1",
        w = spec.width,
        h = spec.height
    );
    if retime {
        filter.push_str(&format!(",setpts=PTS/{speed:.4}"));
    }
    cmd.args(["-vf", &filter]);
    let (num, den) = spec.fps;
    cmd.args(["-r", &format!("{num}/{den}")]);
    if !spec.join {
        cmd.args(["-movflags", "+faststart"]);
    }
    cmd.arg(out_path);
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|e| format!("编码进程启动失败：{e}"))?;
    let stdout = child.stdout.take().ok_or("无法读取编码进度输出")?;
    let mut stderr = child.stderr.take().ok_or("无法读取编码错误输出")?;
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf).await;
        buf
    });

    let total = duration as f64;
    let mut lines = tokio::io::BufReader::new(stdout).lines();
    loop {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                let _ = child.kill().await;
                let _ = child.wait().await;
                let _ = stderr_task.await;
                return Err("已取消".into());
            }
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) => {
                        if let Some(raw) = line.strip_prefix("out_time_us=") {
                            if let Ok(us) = raw.trim().parse::<i64>() {
                                if us >= 0 {
                                    on_progress((us as f64 / total).clamp(0.0, 1.0));
                                }
                            }
                        } else if line.starts_with("progress=end") {
                            on_progress(1.0);
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
        }
    }
    let status = child
        .wait()
        .await
        .map_err(|e| format!("编码进程等待失败：{e}"))?;
    let stderr_bytes = stderr_task.await.unwrap_or_default();
    if !status.success() {
        let text = String::from_utf8_lossy(&stderr_bytes);
        let tail: String = text.lines().rev().take(4).collect::<Vec<_>>().join(" / ");
        return Err(if tail.is_empty() {
            "编码失败".into()
        } else {
            format!("编码失败：{tail}")
        });
    }
    if !out_path.is_file() || std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("编码输出为空".into());
    }
    Ok(())
}

/// 单段快速导出：输入侧 `-ss` + `-c copy`（mp4/mov 保留 edit list，画面精确到请求帧）。
async fn copy_segment(
    bins: &bins::FfmpegBins,
    seg: &ClipSegmentRequest,
    out_path: &Path,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(&bins.ffmpeg);
    cmd.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error"])
        .arg("-ss")
        .arg(seconds(seg.in_us))
        .arg("-to")
        .arg(seconds(seg.out_us))
        .arg("-i")
        .arg(&seg.path)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(out_path)
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("导出进程启动失败：{e}"))?;
    let status = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return Err("已取消".into());
        }
        status = child.wait() => status.map_err(|e| format!("导出进程等待失败：{e}"))?,
    };
    if !status.success() {
        return Err("快速导出失败（源文件可能不是 mp4/mov）".into());
    }
    if !out_path.is_file() || std::fs::metadata(out_path).map(|m| m.len()).unwrap_or(0) == 0 {
        return Err("导出输出为空".into());
    }
    Ok(())
}

async fn concat(
    bins: &bins::FfmpegBins,
    list: &Path,
    destination: &Path,
    with_audio: bool,
    cancel: &CancellationToken,
) -> Result<(), String> {
    let mut cmd = tokio::process::Command::new(&bins.ffmpeg);
    cmd.args([
        "-hide_banner",
        "-nostdin",
        "-xerror",
        "-y",
        "-loglevel",
        "error",
        "-f",
        "concat",
        "-i",
    ])
    .arg(list)
    .args(["-c:v", "copy"]);
    if with_audio {
        cmd.args(AAC);
    }
    cmd.args(["-movflags", "+faststart"])
        .arg(destination)
        .kill_on_drop(true);
    let output = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err("已取消".into()),
        output = cmd.output() => output.map_err(|e| format!("拼接进程失败：{e}"))?,
    };
    if !output.status.success() {
        return Err(format!(
            "拼接失败：{}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

pub(super) async fn run_export(
    bins: bins::FfmpegBins,
    request: ClipExportRequest,
    notify: &Reporter,
) -> Result<(), String> {
    let cancel = &notify.cancel;
    if request.segments.is_empty() {
        return Err("没有可导出的片段".into());
    }
    if cancel.is_cancelled() {
        return Err("已取消".into());
    }
    if !matches!(request.mode.as_str(), "copy" | "precise") {
        return Err("未知导出方式".into());
    }
    for seg in &request.segments {
        if !crate::platform::path_guard::validate(Path::new(&seg.path)) {
            return Err(format!("路径不安全或不存在：{}", seg.path));
        }
        if seg.in_us < 0 || seg.out_us <= seg.in_us || !seg.speed.is_finite() {
            return Err("片段时长无效".into());
        }
    }

    // 成片总长（虚拟时长 = Σ 源时长/倍速）：进度与 Done 回报的单一真相源
    let total_us: i64 = request
        .segments
        .iter()
        .map(|s| virtual_duration_us(s.in_us, s.out_us, s.speed))
        .try_fold(0i64, |a, b| a.checked_add(b))
        .ok_or("总时长异常")?;
    let first = Path::new(&request.segments[0].path);
    let output_path = build_output_path(first, request.output_path.as_deref())?;
    let output = Output::new(output_path)?;
    notify.progress(Some(0.), "");
    if request.mode == "copy" {
        if request.segments.len() != 1 {
            return Err("快速导出仅支持单段（多段拼接需精确导出）".into());
        }
        if (clamp_speed(request.segments[0].speed) - 1.0).abs() > f64::EPSILON {
            return Err("快速导出不支持倍速（倍速需精确导出）".into());
        }
        notify.progress(Some(0.05), "copy");
        copy_segment(&bins, &request.segments[0], output.temp(), cancel).await?;
    } else {
        let dir = tempfile::Builder::new()
            .prefix("voidnix-cut-")
            .tempdir()
            .map_err(|e| format!("临时目录创建失败：{e}"))?;
        let work_dir = dir.path();
        // 每个源只调用一次 ffprobe，切换素材前响应取消。
        let (segments, spec) = tokio::task::spawn_blocking({
            let bins = bins.clone();
            let segments = request.segments;
            let target_height = request.target_height;
            let cancel = cancel.clone();
            move || {
                derive_spec(&bins, &segments, target_height, &cancel).map(|spec| (segments, spec))
            }
        })
        .await
        .map_err(|e| e.to_string())??;
        let mut list = String::new();
        let mut completed_us: i64 = 0;

        for (index, seg) in segments.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err("已取消".into());
            }
            let seg_total = virtual_duration_us(seg.in_us, seg.out_us, seg.speed);
            let seg_path = if spec.join {
                // 只写内部相对路径。显式标注虚拟时长，避免每一刀的半帧舍入误差累加。
                let name = format!("seg-{index}.mp4");
                list.push_str(&format!("file {name}\nduration {}\n", seconds(seg_total)));
                work_dir.join(name)
            } else {
                output.temp().to_owned()
            };
            let (percent_base, percent_span) = progress_window(completed_us, seg_total, total_us);
            let stage = format!("segment {}/{}", index + 1, segments.len());
            encode_segment(&bins, seg, &seg_path, &spec, cancel, |fraction| {
                let percent = (percent_base + fraction * percent_span).clamp(0.0, 99.0);
                notify.progress(Some(percent / 100.), stage.clone());
            })
            .await?;
            completed_us += seg_total;
        }

        if spec.join {
            notify.progress(Some(0.97), "concat");
            let list_path = work_dir.join("concat.txt");
            tokio::fs::write(&list_path, list)
                .await
                .map_err(|e| format!("拼接清单写入失败：{e}"))?;
            concat(
                &bins,
                &list_path,
                output.temp(),
                !spec.audio_sources.is_empty(),
                cancel,
            )
            .await?;
        }
    }
    if cancel.is_cancelled() {
        return Err("已取消".into());
    }
    notify.output(output.commit()?);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atempo_covers_out_of_range_speeds() {
        assert_eq!(atempo_chain(1.5), "atempo=1.5000");
        assert_eq!(atempo_chain(4.0), "atempo=2.0,atempo=2.0000");
        assert_eq!(atempo_chain(0.25), "atempo=0.5,atempo=0.5000");
        assert_eq!(atempo_chain(3.0), "atempo=2.0,atempo=1.5000");
    }

    #[test]
    fn speed_clamp() {
        assert_eq!(clamp_speed(0.0), 1.0);
        assert_eq!(clamp_speed(f64::NAN), 1.0);
        assert_eq!(clamp_speed(0.1), 0.25);
        assert_eq!(clamp_speed(100.0), 8.0);
        assert_eq!(clamp_speed(2.0), 2.0);
    }

    #[test]
    fn virtual_duration_tracks_speed() {
        assert_eq!(virtual_duration_us(0, 1_000_000, 1.0), 1_000_000);
        assert_eq!(virtual_duration_us(0, 1_000_000, 2.0), 500_000);
        assert_eq!(virtual_duration_us(0, 1_000_000, 0.5), 2_000_000);
        assert_eq!(virtual_duration_us(0, 1_000_000, 3.0), 333_333);
        assert_eq!(virtual_duration_us(5, 5, 2.0), 1);
    }

    #[test]
    fn progress_windows_tile_with_mixed_speeds() {
        // 4s@2x + 3s@1x + 2s@0.5x = 2s + 3s + 4s = 9s virtual
        let segs = [
            (0i64, 4_000_000i64, 2.0),
            (0, 3_000_000, 1.0),
            (0, 2_000_000, 0.5),
        ];
        let total: i64 = segs
            .iter()
            .map(|(i, o, s)| virtual_duration_us(*i, *o, *s))
            .sum();
        assert_eq!(total, 9_000_000);
        let mut completed = 0i64;
        let mut end = 0.0f64;
        for (i, o, s) in segs {
            let seg_us = virtual_duration_us(i, o, s);
            let (base, span) = progress_window(completed, seg_us, total);
            assert!(
                (base - end).abs() < 1e-9,
                "window must start where the previous ended"
            );
            end = base + span;
            completed += seg_us;
        }
        assert!((end - 95.0).abs() < 1e-9, "windows must tile to 95%");
    }

    #[test]
    fn seconds_are_microsecond_precise() {
        assert_eq!(seconds(0), "0.000000");
        assert_eq!(seconds(1_000_000), "1.000000");
        assert_eq!(seconds(3_400_000), "3.400000");
        assert_eq!(seconds(8_333_000), "8.333000");
    }

    #[test]
    fn output_path_defaults_next_to_source() {
        let folder = tempfile::tempdir().unwrap();
        let dir = folder.path();
        let src = dir.join("demo.mp4");
        std::fs::write(&src, b"x").unwrap();
        let out = build_output_path(&src, None).unwrap();
        assert_eq!(out, dir.join("demo-cut.mp4"));
        std::fs::write(dir.join("demo-cut.mp4"), b"x").unwrap();
        let out2 = build_output_path(&src, None).unwrap();
        assert_eq!(out2, dir.join("demo-cut-1.mp4"));
    }
}
