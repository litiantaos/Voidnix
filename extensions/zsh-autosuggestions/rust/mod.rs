mod deployment;
use crate::runtime::{blocking, ServiceResult};
use std::path::Path;

#[uniffi::export]
pub async fn terminal_suggestions(
    home: String,
    directory: String,
    enabled: Option<bool>,
) -> ServiceResult<bool> {
    blocking(move || {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bin = exe.with_file_name(deployment::BIN_NAME);
        deployment::apply(Path::new(&home), Path::new(&directory), Some(&bin), enabled)
    })
    .await
}
