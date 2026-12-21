//! 只传路径、时间与进度。探测和静音分析使用阻塞池，转码和导出在主窗隐藏后继续。
mod args;
mod bins;
mod encode;
mod media;
mod output;
mod splice;

use crate::runtime::{work::WorkTask, ServiceResult};
use bins::{FfmpegBins, VideoCoreStatus, VideoMeta};
use encode::VideoRequest;
use media::{ClipMeta, SilenceRange};
use splice::ClipExportRequest;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(uniffi::Object)]
pub struct VideoService {
    directory: PathBuf,
}
fn ready(dir: &Path) -> Result<FfmpegBins, String> {
    bins::resolve_bins(Some(dir)).ok_or_else(|| "FFmpeg 未就绪，请先下载核心".into())
}
#[uniffi::export]
impl VideoService {
    #[uniffi::constructor]
    pub fn new(directory: String) -> Self {
        Self {
            directory: directory.into(),
        }
    }
    pub async fn status(&self) -> ServiceResult<VideoCoreStatus> {
        let dir = self.directory.clone();
        crate::runtime::blocking(move || Ok(bins::core_status(Some(&dir), false))).await
    }
    pub fn install(&self) -> Arc<WorkTask> {
        let directory = self.directory.clone();
        WorkTask::start(move |notify| async move {
            static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
            let _guard = LOCK.lock().await;
            if ready(&directory).is_ok() {
                return Ok(());
            }
            bins::download(&directory, &notify.cancel, |event| {
                let fraction = event
                    .total
                    .filter(|n| *n > 0)
                    .map(|n| event.received as f64 / n as f64);
                notify.progress(
                    fraction,
                    format!("{:.1} MiB", event.received as f64 / 1048576.),
                )
            })
            .await?;
            ready(&directory).map(|_| ())
        })
    }
    pub async fn inspect(&self, path: String) -> ServiceResult<VideoMeta> {
        let dir = self.directory.clone();
        crate::runtime::blocking(move || bins::probe(&ready(&dir)?, &path)).await
    }
    pub async fn clips(&self, paths: Vec<String>) -> ServiceResult<Vec<ClipMeta>> {
        let dir = self.directory.clone();
        crate::runtime::blocking(move || {
            let bins = ready(&dir)?;
            paths.iter().map(|p| media::probe_one(&bins, p)).collect()
        })
        .await
    }
    pub async fn silence(
        &self,
        path: String,
        noise_db: Option<f64>,
        min_silence_ms: Option<u32>,
    ) -> ServiceResult<Vec<SilenceRange>> {
        let dir = self.directory.clone();
        crate::runtime::blocking(move || {
            media::analyze(&ready(&dir)?, path, noise_db, min_silence_ms)
        })
        .await
    }
    pub fn encode(&self, request: VideoRequest) -> Arc<WorkTask> {
        let dir = self.directory.clone();
        WorkTask::start(move |notify| async move {
            encode::transcode(&ready(&dir)?, request, &notify).await
        })
    }
    pub fn export(&self, request: ClipExportRequest) -> Arc<WorkTask> {
        let dir = self.directory.clone();
        WorkTask::start(move |notify| async move {
            splice::run_export(ready(&dir)?, request, &notify).await
        })
    }
}

#[cfg(test)]
mod tests;
