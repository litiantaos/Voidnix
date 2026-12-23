use super::*;
use crate::runtime::{
    work::{WorkProgress, WorkState},
    TASKS,
};
use args::{EncodeParams, OutputFormat, Quality, Scale, VideoMode};
use splice::ClipSegmentRequest;

fn finish(task: Arc<WorkTask>) -> WorkProgress {
    TASKS.block_on(async {
        tokio::time::timeout(std::time::Duration::from_secs(12), async {
            while let Some(event) = task.next().await {
                if event.state != WorkState::Running {
                    return event;
                }
            }
            panic!("文件任务没有终态")
        })
        .await
        .unwrap()
    })
}

#[test]
fn inspect_transcode_detect_silence_and_splice_fractional_fps() {
    let tmp = tempfile::tempdir().unwrap();
    let service = VideoService::new(tmp.path().to_string_lossy().into());
    let Ok(bins) = ready(tmp.path()) else {
        eprintln!("无系统 FFmpeg，保留纯计算测试");
        return;
    };
    let src = tmp.path().join("录屏 '异常路径'.mp4");
    let status = TASKS.block_on(async {
        bins.ffmpeg()
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30000/1001:duration=3",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=3",
                "-af",
                "volume=0:enable='between(t,1,2)'",
                "-g",
                "30",
                "-vcodec",
                "libx264",
                "-preset",
                "ultrafast",
                "-c:a",
                "aac",
            ])
            .arg(&src)
            .status()
            .await
            .unwrap()
    });
    assert!(status.success());
    let path = src.to_string_lossy().to_string();
    let meta = TASKS
        .block_on(service.clips(vec![path.clone()]))
        .unwrap()
        .remove(0);
    assert_eq!((meta.fps_num, meta.fps_den), (30000, 1001));
    assert!((meta.duration_us - 3_000_000).abs() < 36_000 && meta.has_audio);
    let silent = TASKS
        .block_on(service.silence(path.clone(), None, None))
        .unwrap();
    assert_eq!(silent.len(), 1);
    assert!(
        (silent[0].start_us - 1_000_000).abs() < 80_000
            && (silent[0].end_us - 2_000_000).abs() < 80_000
    );
    let transcode = |format| VideoRequest {
        input_path: path.clone(),
        output_dir: None,
        params: EncodeParams {
            mode: VideoMode::Compress,
            format,
            quality: Quality::Small,
            scale: Scale::Original,
            prefer_hardware: false,
        },
        duration_secs: 3.,
    };
    let encode = finish(service.encode(transcode(OutputFormat::Mp4)));
    assert_eq!(encode.state, WorkState::Completed, "{}", encode.detail);
    let compact = TASKS
        .block_on(service.inspect(encode.outputs[0].clone()))
        .unwrap();
    assert!(compact.size_bytes > 0 && compact.duration_secs > 2.9);
    let segment = |start, end, speed| ClipSegmentRequest {
        path: path.clone(),
        in_us: start,
        out_us: end,
        speed,
    };
    let request = |mode: &str, segments| ClipExportRequest {
        segments,
        output_path: None,
        mode: mode.into(),
        target_height: 0,
    };
    let exact = finish(service.export(request(
        "precise",
        vec![segment(0, 1_000_000, 1.), segment(2_000_000, 3_000_000, 2.)],
    )));
    assert_eq!(exact.state, WorkState::Completed, "{}", exact.detail);
    let result = TASKS
        .block_on(service.clips(exact.outputs.clone()))
        .unwrap()
        .remove(0);
    assert!(
        (result.duration_us - 1_500_000).abs() < 100_000,
        "输出时长 {} μs",
        result.duration_us
    );
    assert!(result.has_audio);
    // 21 帧按两倍速剪 30 次，每刀独立取整会让成片多出 15 帧。
    let repeated = finish(service.export(request("precise", vec![segment(0, 700_700, 2.); 30])));
    assert_eq!(repeated.state, WorkState::Completed, "{}", repeated.detail);
    let joined = TASKS
        .block_on(service.clips(repeated.outputs.clone()))
        .unwrap()
        .remove(0);
    assert!(joined.has_audio && joined.audio_codec == "aac");
    assert!(
        (joined.duration_us - 10_510_500).abs() <= 33_367,
        "成片时长 {} μs",
        joined.duration_us
    );
    let invalid = finish(service.export(request("precise", vec![segment(0, i64::MAX, 1.)])));
    assert_eq!(invalid.state, WorkState::Failed);
    let copied = finish(service.export(request("copy", vec![segment(0, 1_001_000, 1.)])));
    assert_eq!(copied.state, WorkState::Completed, "{}", copied.detail);
    assert_ne!(exact.outputs, copied.outputs);
    assert!(Path::new(&copied.outputs[0]).exists());
    let mut conflict = request("precise", vec![segment(0, 1_000_000, 1.)]);
    conflict.output_path = Some(path.clone());
    let before = std::fs::metadata(&path).unwrap().len();
    assert_eq!(finish(service.export(conflict)).state, WorkState::Failed);
    assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
    let cancel = service.export(request("precise", vec![segment(0, 2_000_000, 1.); 10]));
    cancel.cancel();
    assert_eq!(finish(cancel).state, WorkState::Cancelled);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 5);
}
