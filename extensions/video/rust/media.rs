//! 原始素材探测、方向和静音区间。时间基准为整数微秒。
use super::bins::FfmpegBins;
use std::path::{Path, PathBuf};
use std::process::Command;

/// 剪辑会话的素材元数据。
#[derive(uniffi::Record, Debug, Clone)]
pub struct ClipMeta {
    pub path: String,
    pub duration_us: i64,
    pub width: u32,
    pub height: u32,
    /// 应用 rotation 后的展示尺寸（竖拍交换宽高）
    pub display_width: u32,
    pub display_height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_codec: String,
    pub pix_fmt: String,
    pub rotation: i32,
    pub has_audio: bool,
    pub audio_codec: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub size_bytes: u64,
}

fn parse_fps(raw: &str) -> (u32, u32) {
    let mut parts = raw.split('/');
    let num = parts.next().and_then(|s| s.trim().parse::<u32>().ok());
    let den = parts.next().and_then(|s| s.trim().parse::<u32>().ok());
    match (num, den) {
        (Some(n), Some(d)) if n > 0 && d > 0 => (n, d),
        _ => (30, 1),
    }
}

fn ffprobe_json(bins: &FfmpegBins, path: &Path) -> Result<serde_json::Value, String> {
    let out = Command::new(&bins.ffprobe)
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(|e| format!("ffprobe 调用失败：{e}"))?;
    if !out.status.success() {
        return Err(format!(
            "ffprobe 解析失败：{}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("ffprobe 输出解析失败：{e}"))
}

fn rotation_of(stream: &serde_json::Value) -> i32 {
    if let Some(list) = stream.get("side_data_list").and_then(|v| v.as_array()) {
        for sd in list {
            if let Some(r) = sd.get("rotation").and_then(|v| v.as_f64()) {
                return r.round() as i32;
            }
        }
    }
    stream
        .pointer("/tags/rotate")
        .and_then(|v| v.as_str())
        .and_then(|s| s.trim().parse::<i32>().ok())
        .unwrap_or(0)
}

pub fn probe_one(bins: &FfmpegBins, path: &str) -> Result<ClipMeta, String> {
    let p = Path::new(path);
    if !crate::platform::path_guard::validate(p) {
        return Err(format!("路径不安全或不存在：{path}"));
    }
    let size_bytes = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let json = ffprobe_json(bins, p)?;

    let duration_us = json
        .pointer("/format/duration")
        .and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| v.as_f64())
        })
        .map(|secs| (secs * 1_000_000.0).round() as i64)
        .unwrap_or(0);

    let streams = json
        .get("streams")
        .and_then(|v| v.as_array())
        .ok_or("未找到视频流")?;

    let mut video: Option<&serde_json::Value> = None;
    let mut audio: Option<&serde_json::Value> = None;
    for s in streams {
        match s.get("codec_type").and_then(|v| v.as_str()) {
            Some("video") if video.is_none() => video = Some(s),
            Some("audio") if audio.is_none() => audio = Some(s),
            _ => {}
        }
    }
    let video = video.ok_or("未找到视频流")?;

    let width = video.get("width").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let height = video.get("height").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    if width == 0 || height == 0 {
        return Err("视频尺寸无效".into());
    }
    let rotation = rotation_of(video);
    let swapped = rotation.unsigned_abs() % 180 == 90;
    let (display_width, display_height) = if swapped {
        (height, width)
    } else {
        (width, height)
    };

    let (fps_num, fps_den) = video
        .get("avg_frame_rate")
        .and_then(|v| v.as_str())
        .filter(|s| *s != "0/0")
        .map(parse_fps)
        .unwrap_or_else(|| {
            video
                .get("r_frame_rate")
                .and_then(|v| v.as_str())
                .map(parse_fps)
                .unwrap_or((30, 1))
        });

    let video_codec = video
        .get("codec_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let pix_fmt = video
        .get("pix_fmt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    Ok(ClipMeta {
        path: path.to_string(),
        duration_us,
        width,
        height,
        display_width,
        display_height,
        fps_num,
        fps_den,
        video_codec,
        pix_fmt,
        rotation,
        has_audio: audio.is_some(),
        audio_codec: audio
            .and_then(|a| a.get("codec_name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        sample_rate: audio
            .and_then(|a| a.get("sample_rate"))
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0),
        channels: audio
            .and_then(|a| a.get("channels"))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32,
        size_bytes,
    })
}

/// 静音区间（微秒，[start, end)）。
#[derive(uniffi::Record, Debug, Clone)]
pub struct SilenceRange {
    pub start_us: i64,
    pub end_us: i64,
}

/// 从 silencedetect 的 stderr 输出解析静音区间（未闭合的尾部静音补到素材结尾）。
fn parse_silence(stderr: &str, duration_us: i64) -> Vec<SilenceRange> {
    let mut ranges = Vec::new();
    let mut open_start: Option<i64> = None;
    for line in stderr.lines() {
        if let Some(rest) = line.split("silence_start:").nth(1) {
            if let Ok(secs) = rest.trim().parse::<f64>() {
                open_start = Some((secs * 1_000_000.0).round() as i64);
            }
        } else if let Some(rest) = line.split("silence_end:").nth(1) {
            let secs = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok());
            if let (Some(start), Some(secs)) = (open_start.take(), secs) {
                ranges.push(SilenceRange {
                    start_us: start,
                    end_us: (secs * 1_000_000.0).round() as i64,
                });
            }
        }
    }
    if let Some(start) = open_start {
        if duration_us > start {
            ranges.push(SilenceRange {
                start_us: start,
                end_us: duration_us,
            });
        }
    }
    ranges
}

/// 分析静音/停顿区间（「一键去停顿」的数据源）。
///
/// silencedetect 默认参数是 -60dB / 2s，对口播素材过于宽松；默认 -35dB / 300ms。
/// 前端按「保留气口」把静音区间收窄为删减集合，再由用户审阅应用（非破坏）。
pub fn analyze(
    bins: &FfmpegBins,
    path: String,
    noise_db: Option<f64>,
    min_silence_ms: Option<u32>,
) -> Result<Vec<SilenceRange>, String> {
    let src = PathBuf::from(&path);
    if !crate::platform::path_guard::validate(&src) {
        return Err("路径不安全或不存在".into());
    }
    let duration_us = probe_one(bins, &path)?.duration_us;
    let noise = noise_db.unwrap_or(-35.0);
    let min_ms = min_silence_ms.unwrap_or(300).clamp(50, 30_000);
    let filter = format!(
        "silencedetect=noise={noise}dB:d={:.3}",
        min_ms as f64 / 1000.0
    );
    let out = Command::new(&bins.ffmpeg)
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(&src)
        // -vn 跳过视频解码（silencedetect 只消费音轨），长素材分析快约一个数量级
        .args(["-vn", "-af", &filter, "-f", "null", "-"])
        .output()
        .map_err(|e| format!("静音分析失败：{e}"))?;
    let text = String::from_utf8_lossy(&out.stderr);
    Ok(parse_silence(&text, duration_us))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_parsing() {
        assert_eq!(parse_fps("30000/1001"), (30000, 1001));
        assert_eq!(parse_fps("30/1"), (30, 1));
        assert_eq!(parse_fps("0/0"), (30, 1));
        assert_eq!(parse_fps("garbage"), (30, 1));
    }

    #[test]
    fn rotation_swaps_display_size() {
        let mut stream = serde_json::json!({"width": 1920, "height": 1080});
        stream["side_data_list"] = serde_json::json!([{ "rotation": -90 }]);
        let r = rotation_of(&stream);
        assert_eq!(r, -90);
        assert_eq!(r.abs() % 180, 90);
    }

    #[test]
    fn silence_parsing() {
        let stderr = "[silencedetect @ 0x1] silence_start: 1.5\n\
[silencedetect @ 0x1] silence_end: 3.25 | silence_duration: 1.75\n\
[silencedetect @ 0x1] silence_start: 8.0\n";
        let ranges = parse_silence(stderr, 10_000_000);
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].start_us, 1_500_000);
        assert_eq!(ranges[0].end_us, 3_250_000);
        // 未闭合的尾部静音补到素材结尾
        assert_eq!(ranges[1].start_us, 8_000_000);
        assert_eq!(ranges[1].end_us, 10_000_000);
    }

    #[test]
    fn silence_parsing_empty() {
        assert!(parse_silence("", 1_000_000).is_empty());
        assert!(parse_silence("[silencedetect @ 0x1] silence_end: 1\n", 1_000_000).is_empty());
    }
}
