//! 压缩和解压在阻塞池执行，进度和取消由 WorkTask 管理。
mod bsdtar;
mod compress;
mod extract;
mod format;
mod inspect;
mod junk;
mod preview;
mod rar;
mod sevenz;
use crate::runtime::{
    blocking,
    work::{Reporter, WorkTask},
    ServiceResult,
};
use compress::CompressRequest;
use extract::ExtractRequest;
use inspect::ArchiveInfo;
use preview::EntryPreview;
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;

fn detect(path: &Path) -> Result<format::ArchiveFormat, String> {
    if !crate::platform::path_guard::validate(path) {
        return Err("路径不可用".into());
    }
    format::detect(path).ok_or_else(|| "无法识别的归档格式".into())
}

#[uniffi::export]
pub async fn archive_inspect(path: String) -> ServiceResult<ArchiveInfo> {
    blocking(move || {
        let path = Path::new(&path);
        inspect::inspect(path, detect(path)?)
    })
    .await
}
#[uniffi::export]
pub async fn archive_preview(
    path: String,
    entry: String,
    password: Option<String>,
) -> ServiceResult<EntryPreview> {
    blocking(move || {
        let path = Path::new(&path);
        preview::preview(path, detect(path)?, &entry, password.as_deref())
    })
    .await
}

fn launch(
    operation: impl FnOnce(&dyn Fn(f64), &CancellationToken) -> Result<(String, u64, u64), String>
        + Send
        + 'static,
) -> Arc<WorkTask> {
    WorkTask::start(move |reporter: Reporter| async move {
        tokio::task::spawn_blocking(move || {
            reporter.progress(None, "");
            let progress = |percent: f64| reporter.progress(Some(percent / 100.), "");
            let (path, processed, skipped) = operation(&progress, &reporter.cancel)?;
            reporter.counts(processed, skipped);
            reporter.output(path);
            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?
    })
}
#[uniffi::export]
pub fn archive_compress(request: CompressRequest) -> Arc<WorkTask> {
    launch(move |progress, token| {
        let r = compress::compress_blocking(progress, &request, token)?;
        Ok((r.output_path, r.file_count, r.skipped_junk))
    })
}
#[uniffi::export]
pub fn archive_extract(request: ExtractRequest) -> Arc<WorkTask> {
    launch(move |progress, token| {
        let r = extract::extract_blocking(progress, &request, token)?;
        Ok((r.output_dir, r.file_count, r.skipped_unsafe))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use compress::CompressFormat;
    use format::ArchiveFormat;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn zip(
        source: &Path,
        output: &Path,
        token: &CancellationToken,
    ) -> Result<compress::CompressResult, String> {
        compress::compress_blocking(
            &|_| {},
            &CompressRequest {
                input_paths: vec![source.to_string_lossy().into_owned()],
                output_path: output.to_string_lossy().into_owned(),
                format: CompressFormat::Zip,
                level: 1,
                junk_filter: true,
                hidden_filter: false,
                password: None,
            },
            token,
        )
    }

    #[test]
    fn concurrent_writes_do_not_replace_links_or_completed_outputs() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("样本.txt");
        let target = dir.path().join("集合.zip");
        let dangling = dir.path().join("保留");
        fs::write(&source, "原生压缩").unwrap();
        symlink(&dangling, &target).unwrap();
        let mut outputs = std::thread::scope(|s| {
            let results = (0..5)
                .map(|_| s.spawn(|| zip(&source, &target, &CancellationToken::new()).unwrap()))
                .collect::<Vec<_>>();
            results
                .into_iter()
                .map(|j| j.join().unwrap().output_path)
                .collect::<Vec<_>>()
        });
        outputs.sort();
        outputs.dedup();
        assert_eq!(outputs.len(), 5);
        assert!(target.is_symlink() && !dangling.exists());
        for path in &outputs {
            let info = inspect::inspect(Path::new(path), ArchiveFormat::Zip).unwrap();
            assert_eq!(info.entries.len(), 1);
            assert_eq!(info.entries[0].path, "样本.txt");
        }
        let request = ExtractRequest {
            archive_path: outputs[0].clone(),
            dest_dir: dir.path().to_string_lossy().into_owned(),
            selected: None,
            password: None,
        };
        let folder = Path::new(&outputs[0]).with_extension("");
        symlink(&dangling, &folder).unwrap();
        let mut dirs = std::thread::scope(|s| {
            let tasks = (0..3)
                .map(|_| {
                    s.spawn(|| {
                        extract::extract_blocking(&|_| {}, &request, &CancellationToken::new())
                            .unwrap()
                    })
                })
                .collect::<Vec<_>>();
            tasks
                .into_iter()
                .map(|t| t.join().unwrap().output_dir)
                .collect::<Vec<_>>()
        });
        dirs.sort();
        dirs.dedup();
        assert_eq!(dirs.len(), 3);
        assert!(folder.is_symlink() && !dangling.exists());
        for output in dirs {
            assert_eq!(
                fs::read_to_string(Path::new(&output).join("样本.txt")).unwrap(),
                "原生压缩"
            );
        }
    }

    #[test]
    fn cancelled_operation_only_discards_its_own_work() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("data.txt");
        let target = dir.path().join("data.zip");
        fs::write(&source, b"example").unwrap();
        zip(&source, &target, &CancellationToken::new()).unwrap();
        let token = CancellationToken::new();
        token.cancel();
        assert!(zip(&source, &target, &token).is_err());
        let request = ExtractRequest {
            archive_path: target.to_string_lossy().into_owned(),
            dest_dir: dir.path().to_string_lossy().into_owned(),
            selected: None,
            password: None,
        };
        assert!(extract::extract_blocking(&|_| {}, &request, &token).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        assert_eq!(fs::read(&source).unwrap(), b"example");
    }
}
