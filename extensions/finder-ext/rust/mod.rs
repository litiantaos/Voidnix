//! 读取选区和操作文件由阻塞线程完成。Swift 在读取前和提交时复核前台应用。
mod selection;

use crate::runtime::{blocking, ServiceResult};
use selection::{
    create_named_file, finder_context, handle_open_terminal, handle_open_with,
    open_with_apps_inner, validate_path, FinderContext,
};
use std::path::Path;

#[uniffi::export]
pub async fn finder_selection() -> ServiceResult<FinderContext> {
    blocking(|| {
        let mut selection = finder_context()?;
        let from_items = !selection.paths.is_empty();
        selection
            .paths
            .retain(|p| Path::new(p).is_absolute() && validate_path(Path::new(p)));
        if from_items && selection.paths.is_empty() {
            return Err("选中项已失效或不允许操作".into());
        }
        if !selection.target.is_empty() && !validate_path(Path::new(&selection.target)) {
            selection.target.clear();
        }
        Ok(selection)
    })
    .await
}

#[uniffi::export]
pub async fn finder_applications(path: String) -> ServiceResult<Vec<String>> {
    blocking(move || open_with_apps_inner(&path)).await
}

#[uniffi::export]
pub async fn finder_open(selection: FinderContext, app: Option<String>) -> ServiceResult<()> {
    blocking(move || match app {
        Some(path) => handle_open_with(&selection.paths, &selection.target, &path),
        None => handle_open_terminal(&selection.paths, &selection.target),
    })
    .await
}

#[uniffi::export]
pub async fn finder_create(directory: String, name: String) -> ServiceResult<String> {
    blocking(move || {
        create_named_file(&directory, &name).map(|path| path.to_string_lossy().into_owned())
    })
    .await
}
