//! 原生图片任务只传路径和元数据，像素与编码数据不跨绑定。
mod cloud;
mod compose;
mod layout;

use crate::platform::{bitmap, path_guard};
use crate::runtime::{blocking, storage::persist_unique, work::WorkTask, ServiceResult};
use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use std::{path::Path, sync::Arc};
use tempfile::NamedTempFile;

#[derive(Clone, uniffi::Record)]
pub struct Photo {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

fn output(dir: &str) -> Result<NamedTempFile, String> {
    if !path_guard::validate(Path::new(dir)) {
        return Err("输出目录不可用".into());
    }
    tempfile::Builder::new()
        .prefix(".voidnix-native-")
        .suffix(".png")
        .tempfile_in(dir)
        .map_err(|e| e.to_string())
}
fn keep(temp: NamedTempFile) -> Result<String, String> {
    let (_, path) = temp.keep().map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[uniffi::export]
pub async fn image_stitch(
    images: Vec<Photo>,
    vertical: bool,
    edge: u32,
    gap: i32,
    cache: String,
) -> ServiceResult<String> {
    blocking(move || {
        let mut temp = output(&cache)?;
        compose::write(&images, vertical, edge, gap, temp.as_file_mut())?;
        keep(temp)
    })
    .await
}

#[uniffi::export]
pub async fn image_export(source: String, destination: String, batch: bool) -> ServiceResult<()> {
    blocking(move || {
        let target = Path::new(&destination);
        if !path_guard::validate(Path::new(&source))
            || (!batch && target.is_symlink())
            || target.extension().is_none_or(|e| e != "png")
        {
            return Err("图片路径无效".into());
        }
        let parent = target
            .parent()
            .and_then(Path::to_str)
            .ok_or("没有目标目录")?;
        let mut file = output(parent)?;
        let mut input = std::fs::File::open(&source).map_err(|e| e.to_string())?;
        std::io::copy(&mut input, file.as_file_mut()).map_err(|e| e.to_string())?;
        if batch {
            persist_unique(file, target)?;
        } else {
            file.persist(target).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
}

fn prepare(photo: Photo, max_edge: u32) -> Result<Vec<u8>, String> {
    let path = Path::new(&photo.path);
    if !path_guard::validate(path) || photo.width == 0 || photo.height == 0 {
        return Err("无法读取图片".into());
    }
    let scale = cloud::target_scale(photo.width, photo.height, max_edge);
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let length = path.metadata().map_err(|e| e.to_string())?.len();
    if scale >= 1.0
        && matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
        && length <= cloud::RECOMPRESS_BYTES as u64
    {
        return std::fs::read(path).map_err(|e| e.to_string());
    }
    let width = (f64::from(photo.width) * scale).round().max(1.) as usize;
    let height = (f64::from(photo.height) * scale).round().max(1.) as usize;
    let image = bitmap::thumbnail(path, width.max(height) as u32).ok_or("无法读取图片")?;
    let canvas = bitmap::rgba(width, height).ok_or("无法创建位图")?;
    let rect = CGRect::new(
        &CGPoint::new(0., 0.),
        &CGSize::new(width as f64, height as f64),
    );
    canvas.set_rgb_fill_color(1., 1., 1., 1.);
    canvas.fill_rect(rect);
    canvas.draw_image(rect, &image);
    canvas
        .create_image()
        .and_then(|img| bitmap::jpeg(&img, cloud::JPEG_QUALITY))
        .ok_or_else(|| "图片预处理失败".into())
}

#[uniffi::export]
pub fn image_bria(photo: Photo, token: String, max_edge: u32, cache: String) -> Arc<WorkTask> {
    WorkTask::start(move |progress| async move {
        let token = token.trim();
        if token.is_empty() {
            return Err("请先配置 Bria API Token".into());
        }
        progress.progress(None, "preparing");
        let prepared = tokio::task::spawn_blocking(move || prepare(photo, max_edge))
            .await
            .map_err(|e| e.to_string())??;
        let temp = output(&cache)?;
        let mut out = tokio::fs::File::from_std(temp.reopen().map_err(|e| e.to_string())?);
        let result = cloud::transfer(token, prepared, &mut out, |stage| {
            progress.progress(None, stage)
        });
        tokio::select! {
            _ = progress.cancel.cancelled()=>return Err("已停止".into()),
            value=result=>value?,
        }
        drop(out);
        progress.output(keep(temp)?);
        Ok(())
    })
}

#[test]
fn batch_export_skips_links_and_occupied_numbers() {
    use crate::runtime::TASKS;
    use std::{fs, os::unix::fs::symlink};

    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.png");
    let target = dir.path().join("a.nobg.png");
    let second = dir.path().join("a.nobg 2.png");
    fs::write(&source, b"new").unwrap();
    symlink(&source, &target).unwrap();
    fs::write(&second, b"old").unwrap();

    let export = |batch| {
        TASKS.block_on(image_export(
            source.to_str().unwrap().into(),
            target.to_str().unwrap().into(),
            batch,
        ))
    };
    assert!(export(false).is_err());
    export(true).unwrap();
    assert_eq!(fs::read_link(target).unwrap(), source);
    assert_eq!(fs::read(second).unwrap(), b"old");
    assert_eq!(fs::read(dir.path().join("a.nobg 3.png")).unwrap(), b"new");
}
