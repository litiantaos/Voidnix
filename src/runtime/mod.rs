//! 原生服务共用同一个惰性执行器。仅本地查询和纯界面操作不创建工作线程。
use std::sync::{LazyLock, Mutex, MutexGuard};
use tokio::runtime::{Builder, Runtime};

pub mod binary_fetch;
pub mod http;
pub mod shell_rc;
pub mod storage;
pub mod update;
pub mod work;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ServiceError {
    #[error("{reason}")]
    Failed { reason: String },
    #[error("记录无效 (index={index}, child={child:?})")]
    InvalidRecord { index: u64, child: Option<u64> },
    #[error("配置已在外部更改")]
    ConfigChanged { version: Option<Vec<u8>> },
}

impl From<String> for ServiceError {
    fn from(reason: String) -> Self {
        Self::Failed { reason }
    }
}
impl From<std::io::Error> for ServiceError {
    fn from(e: std::io::Error) -> Self {
        e.to_string().into()
    }
}
impl From<serde_json::Error> for ServiceError {
    fn from(e: serde_json::Error) -> Self {
        e.to_string().into()
    }
}
pub type ServiceResult<T> = Result<T, ServiceError>;

pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> ServiceResult<T> {
    Ok(TASKS
        .spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())??)
}
pub async fn run<T: Send + 'static>(
    work: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
) -> ServiceResult<T> {
    Ok(TASKS.spawn(work).await.map_err(|e| e.to_string())??)
}

pub(crate) fn lock_or_recover<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub static TASKS: LazyLock<Runtime> = LazyLock::new(|| {
    Builder::new_multi_thread()
        .worker_threads(4)
        .thread_name("voidnix.worker")
        .enable_all()
        .build()
        .expect("无法初始化后台任务")
});
