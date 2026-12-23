//! FFmpeg / ffprobe 解析与按需下载（对齐 proxy ensure_bin 模式）。

use crate::platform::process::{command, find_executable, is_executable};
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

/// 静态构建版本标签（eugeneware/ffmpeg-static）。
const FFMPEG_STATIC_TAG: &str = "b6.1.1";
const RELEASE_BASE: &str = "https://github.com/eugeneware/ffmpeg-static/releases/download";
/// 国内镜像前缀（与 proxy 同策略）。
const MIRROR_PREFIX: &str = "https://gh-proxy.com/";

const SHA256_FFMPEG_ARM64: &str =
    "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa";
const SHA256_FFMPEG_X64: &str = "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106";
const SHA256_FFPROBE_ARM64: &str =
    "d986a8ec7b030899fe66a8a288ed809a3543338705a3ce178cfb85869c5d80be";
const SHA256_FFPROBE_X64: &str = "d4da574d6e2e197bd259b47d69cf262df9e312af24ad960444f6d806d3d4c186";

#[derive(uniffi::Record)]
pub struct VideoCoreStatus {
    /// 是否可调用（系统或已下载）。
    pub available: bool,
    /// `path` | `bundled` | `none`
    pub source: String,
    pub version: String,
    pub downloading: bool,
}

/// 已解析的 ffmpeg / ffprobe 可执行路径。
#[derive(Clone, Debug)]
pub struct FfmpegBins {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    source: &'static str,
}

/// ffmpeg-static asset 架构名（arm64 / x64）。
fn ffmpeg_arch_slug() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

impl FfmpegBins {
    pub fn ffmpeg(&self) -> Command {
        command(&self.ffmpeg).into()
    }

    pub fn ffprobe(&self) -> Command {
        command(&self.ffprobe).into()
    }

    async fn version(&self) -> String {
        let out = super::process::query(self.ffmpeg().arg("-version"), &CancellationToken::new())
            .await
            .unwrap_or_default();
        // "ffmpeg version N.M.P ..."
        String::from_utf8_lossy(&out)
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(2))
            .unwrap_or_default()
            .trim_end_matches(',')
            .to_owned()
    }
}

/// 解析可用的 ffmpeg/ffprobe（不触发下载）。
pub fn resolve_bins(directory: Option<&Path>) -> Option<FfmpegBins> {
    locate(&std::env::var_os("PATH").unwrap_or_default(), directory)
}

fn locate(path: &std::ffi::OsStr, directory: Option<&Path>) -> Option<FfmpegBins> {
    let find = |name| {
        find_executable(
            name,
            std::env::split_paths(path)
                .chain(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from)),
        )
    };
    if let (Some(ffmpeg), Some(ffprobe)) = (find("ffmpeg"), find("ffprobe")) {
        return Some(FfmpegBins {
            ffmpeg,
            ffprobe,
            source: "path",
        });
    }
    let dir = directory.filter(|dir| dir.is_absolute())?;
    let ffmpeg = dir.join("ffmpeg");
    let ffprobe = dir.join("ffprobe");
    if is_executable(&ffmpeg) && is_executable(&ffprobe) {
        return Some(FfmpegBins {
            ffmpeg,
            ffprobe,
            source: "bundled",
        });
    }
    None
}

pub async fn core_status(directory: Option<&Path>, downloading: bool) -> VideoCoreStatus {
    match resolve_bins(directory) {
        Some(bins) => VideoCoreStatus {
            available: true,
            source: bins.source.into(),
            version: bins.version().await,
            downloading,
        },
        None => VideoCoreStatus {
            available: false,
            source: "none".into(),
            version: String::new(),
            downloading,
        },
    }
}

/// 确保 bin 就绪：系统/已下载直接返回，否则下载。
pub async fn download(
    dir: &Path,
    cancel: &CancellationToken,
    report: impl Fn(crate::runtime::binary_fetch::FetchProgress) + Sync,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let arch = ffmpeg_arch_slug();
    let (ffmpeg_sha, ffprobe_sha) = if arch == "arm64" {
        (SHA256_FFMPEG_ARM64, SHA256_FFPROBE_ARM64)
    } else {
        (SHA256_FFMPEG_X64, SHA256_FFPROBE_X64)
    };

    use crate::runtime::binary_fetch::{fetch_with, BinaryFetch};

    // 第一段实际下载的压缩字节数作为第二段的累计偏移，避免第二段进度从 0 回跳。
    // 不能用 ffmpeg.gz 的文件大小：finalize 成功后 gz 已被 gunzip 删除，第二段读到的恒为 0。
    let ffmpeg_gz = dir.join("ffmpeg.gz");
    let ffmpeg_bin = dir.join("ffmpeg");
    let ffmpeg_url = format!("{RELEASE_BASE}/{FFMPEG_STATIC_TAG}/ffmpeg-darwin-{arch}.gz");
    let ffmpeg_bytes = fetch_with(
        BinaryFetch {
            urls: vec![format!("{MIRROR_PREFIX}{ffmpeg_url}"), ffmpeg_url],
            gz_path: &ffmpeg_gz,
            bin_path: &ffmpeg_bin,
            expected_sha256: ffmpeg_sha,
            progress_event: "video-core-progress",
            progress_base: 0,
            cancel: Some(cancel),
        },
        &report,
    )
    .await?;

    let ffprobe_gz = dir.join("ffprobe.gz");
    let ffprobe_bin = dir.join("ffprobe");
    let ffprobe_url = format!("{RELEASE_BASE}/{FFMPEG_STATIC_TAG}/ffprobe-darwin-{arch}.gz");
    fetch_with(
        BinaryFetch {
            urls: vec![format!("{MIRROR_PREFIX}{ffprobe_url}"), ffprobe_url],
            gz_path: &ffprobe_gz,
            bin_path: &ffprobe_bin,
            expected_sha256: ffprobe_sha,
            progress_event: "video-core-progress",
            progress_base: ffmpeg_bytes,
            cancel: Some(cancel),
        },
        &report,
    )
    .await?;

    let _ = std::fs::write(dir.join("ffmpeg.version"), FFMPEG_STATIC_TAG);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::process::SYSTEM_PATH;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn resolved_tools_share_the_same_environment() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = tmp.path().join("custom tools");
        std::fs::create_dir(&bin).unwrap();
        for name in ["ffmpeg", "ffprobe"] {
            let file = bin.join(name);
            std::fs::write(
                &file,
                r#"#!/bin/sh
test "$PATH" = "$1" || test "$1" = -version || exit 1
test -z "${CARGO_MANIFEST_DIR+x}${FFREPORT+x}${HTTPS_PROXY+x}" || exit 2
printf '%s version 6.1,\n' "${0##*/}"
"#,
            )
            .unwrap();
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let path = std::env::join_paths([Path::new(""), Path::new("."), &bin]).unwrap();
        let tools = locate(&path, None).unwrap();
        assert_eq!(tools.version().await, "6.1");
        let probe = tools.ffprobe().arg(SYSTEM_PATH).output().await.unwrap();
        assert_eq!(probe.stdout, b"ffprobe version 6.1,\n");
        let encode = tools.ffmpeg().arg(SYSTEM_PATH).output().await.unwrap();
        assert_eq!(encode.stdout, b"ffmpeg version 6.1,\n");
    }
}
