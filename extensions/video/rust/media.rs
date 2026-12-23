//! 原始素材探测、方向和静音区间。时间基准为整数微秒。
use super::{bins::FfmpegBins, process};
use serde_json::Value;
use std::{io, path::Path};
use tokio::io::AsyncRead;
use tokio_util::sync::CancellationToken;

/// ffprobe 结构化元数据。
#[derive(uniffi::Record, Debug)]
pub struct VideoMeta {
    pub path: String,
    pub duration_secs: f64,
    pub width: u32,
    pub height: u32,
    pub video_codec: String,
    pub audio_codec: String,
    pub size_bytes: u64,
    pub container: String,
}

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

pub(super) struct Probe {
    pub meta: VideoMeta,
    video: Value,
    audio: Value,
}

pub(super) async fn probe(
    bins: &FfmpegBins,
    path: &str,
    cancel: &CancellationToken,
) -> Result<Probe, String> {
    if !crate::platform::path_guard::validate(Path::new(path)) {
        return Err(format!("路径不安全或不存在：{path}"));
    }
    // 只请求两个入口实际使用的字段，避免把封面、章节和任意标签读入内存。
    let bytes = process::query(
        bins.ffprobe().args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_entries",
            concat!(
                "format=duration,format_name:",
                "stream=codec_type,codec_name,width,height,avg_frame_rate,r_frame_rate,",
                "pix_fmt,sample_rate,channels:stream_tags=rotate:stream_side_data=rotation"
            ),
            path,
        ]),
        cancel,
    )
    .await?;
    let json = serde_json::from_slice(&bytes).map_err(|e| format!("ffprobe 输出解析失败：{e}"))?;
    Ok(Probe::parse(
        path,
        json,
        std::fs::metadata(path).map_or(0, |m| m.len()),
    ))
}

fn rotation_of(stream: &Value) -> i32 {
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

impl Probe {
    fn parse(path: &str, mut json: Value, size_bytes: u64) -> Self {
        let duration_secs = json
            .pointer("/format/duration")
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| v.as_f64())
            })
            .unwrap_or_default();
        let mut video = Value::Null;
        let mut audio = Value::Null;
        if let Some(streams) = json.get_mut("streams").and_then(Value::as_array_mut) {
            for stream in streams {
                match stream["codec_type"].as_str() {
                    Some("video") if video.is_null() => video = stream.take(),
                    Some("audio") if audio.is_null() => audio = stream.take(),
                    _ => {}
                }
            }
        }
        let meta = VideoMeta {
            path: path.to_owned(),
            duration_secs,
            width: video["width"].as_u64().unwrap_or_default() as u32,
            height: video["height"].as_u64().unwrap_or_default() as u32,
            video_codec: video["codec_name"].as_str().unwrap_or_default().to_owned(),
            audio_codec: audio["codec_name"].as_str().unwrap_or_default().to_owned(),
            container: json["format"]["format_name"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            size_bytes,
        };
        Self { meta, video, audio }
    }

    // 普通检查也接受纯音频，只有进入剪辑时才要求有效画面。
    pub fn clip(self) -> Result<ClipMeta, String> {
        let Self { meta, video, audio } = self;
        if video.is_null() {
            return Err("未找到视频流".into());
        }
        let VideoMeta {
            path,
            width,
            height,
            video_codec,
            audio_codec,
            duration_secs,
            size_bytes,
            ..
        } = meta;
        if width == 0 || height == 0 {
            return Err("视频尺寸无效".into());
        }
        let duration_us = (duration_secs * 1_000_000.).round() as i64;
        let rotation = rotation_of(&video);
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

        let pix_fmt = video["pix_fmt"].as_str().unwrap_or_default().to_owned();
        Ok(ClipMeta {
            path,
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
            has_audio: !audio.is_null(),
            audio_codec,
            sample_rate: audio["sample_rate"]
                .as_str()
                .and_then(|s| s.parse().ok())
                .unwrap_or_default(),
            channels: audio["channels"].as_u64().unwrap_or_default() as u32,
            size_bytes,
        })
    }
}

/// 静音区间（微秒，[start, end)）。
#[derive(uniffi::Record, Debug, Clone)]
pub struct SilenceRange {
    pub start_us: i64,
    pub end_us: i64,
}

/// 从 silencedetect 的 stderr 输出解析静音区间（未闭合的尾部静音补到素材结尾）。
async fn parse_silence(
    stderr: impl AsyncRead + Unpin,
    duration_us: i64,
) -> io::Result<Vec<SilenceRange>> {
    let mut ranges = Vec::new();
    let mut open_start: Option<i64> = None;
    process::lines(stderr, |line| {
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
    })
    .await?;
    if let Some(start) = open_start {
        if duration_us > start {
            ranges.push(SilenceRange {
                start_us: start,
                end_us: duration_us,
            });
        }
    }
    Ok(ranges)
}

/// 分析静音/停顿区间（「一键去停顿」的数据源）。
///
/// silencedetect 默认参数是 -60dB / 2s，对口播素材过于宽松；默认 -35dB / 300ms。
/// 前端按「保留气口」把静音区间收窄为删减集合，再由用户审阅应用（非破坏）。
pub async fn analyze(
    bins: &FfmpegBins,
    path: String,
    noise_db: Option<f64>,
    min_silence_ms: Option<u32>,
) -> Result<Vec<SilenceRange>, String> {
    let cancel = CancellationToken::new();
    let duration_us = probe(bins, &path, &cancel).await?.clip()?.duration_us;
    let noise = noise_db.unwrap_or(-35.0);
    let min_ms = min_silence_ms.unwrap_or(300).clamp(50, 30_000);
    let filter = format!(
        "silencedetect=noise={noise}dB:d={:.3}",
        min_ms as f64 / 1000.0
    );
    let mut cmd = bins.ffmpeg();
    cmd.args(["-hide_banner", "-nostdin", "-nostats", "-i"])
        .arg(&path)
        .args(["-vn", "-af", &filter, "-f", "null", "-"]);
    let (status, _, ranges) = process::run(
        &mut cmd,
        &cancel,
        process::JOB_TIMEOUT,
        async |mut out| tokio::io::copy(&mut out, &mut tokio::io::sink()).await,
        async |err| parse_silence(err, duration_us).await,
    )
    .await?;
    if !status.success() {
        return Err(format!("静音分析失败：{status}"));
    }
    Ok(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_and_clips_share_metadata_without_rejecting_audio_files() {
        let audio = Probe::parse(
            "a",
            serde_json::json!({
                "format": {"duration": 1.25},
                "streams": [{"codec_type":"audio","codec_name":"aac"}]
            }),
            42,
        );
        assert_eq!(audio.meta.duration_secs, 1.25);
        assert_eq!(audio.meta.audio_codec, "aac");
        assert!(audio.clip().is_err());
        let video = Probe::parse(
            "b",
            serde_json::json!({
                "format": {"duration": "1.25", "format_name":"mp4"},
                "streams": [
                    {"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"tags":{"rotate":"90"}},
                    {"codec_type":"audio","codec_name":"aac","sample_rate":"48000","channels":2}
                ]
            }),
            84,
        );
        assert_eq!(video.meta.container, "mp4");
        assert_eq!(video.meta.duration_secs, 1.25);
        assert_eq!((video.meta.width, video.meta.height), (1920, 1080));
        let clip = video.clip().unwrap();
        assert_eq!((clip.display_width, clip.display_height), (1080, 1920));
        assert_eq!(
            (
                clip.duration_us,
                clip.sample_rate,
                clip.channels,
                clip.size_bytes
            ),
            (1_250_000, 48000, 2, 84)
        );
        assert_eq!(
            (clip.video_codec.as_str(), clip.audio_codec.as_str()),
            ("h264", "aac")
        );
    }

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

    #[tokio::test]
    async fn silence_parsing() {
        let stderr = "[silencedetect @ 0x1] silence_start: 1.5\n\
[silencedetect @ 0x1] silence_end: 3.25 | silence_duration: 1.75\n\
[silencedetect @ 0x1] silence_start: 8.0\n";
        let ranges = parse_silence(stderr.as_bytes(), 10_000_000).await.unwrap();
        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].start_us, 1_500_000);
        assert_eq!(ranges[0].end_us, 3_250_000);
        // 未闭合的尾部静音补到素材结尾
        assert_eq!(ranges[1].start_us, 8_000_000);
        assert_eq!(ranges[1].end_us, 10_000_000);
    }

    #[tokio::test]
    async fn silence_parsing_empty() {
        for data in ["", "[silencedetect @ 0x1] silence_end: 1\n"] {
            assert!(parse_silence(data.as_bytes(), 1_000_000)
                .await
                .unwrap()
                .is_empty());
        }
    }
}
