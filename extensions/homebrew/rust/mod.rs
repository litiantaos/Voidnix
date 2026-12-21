//! 列表和详情走一次性请求。长任务把最新进度交给所属扩展，结束时释放写锁。
mod ledger;
mod manager;

use crate::runtime::{run, ServiceResult, TASKS};
use ledger::{BrewProgress, Ledger};
use manager::{Brew, BrewInfo, BrewService, BrewStatus};
use std::sync::Arc;
use tokio::sync::{watch, Mutex};

#[derive(uniffi::Object)]
pub struct BrewClient(Brew);
#[derive(uniffi::Record)]
pub struct BrewCatalog {
    pub status: BrewStatus,
    pub services: Vec<BrewService>,
}
#[derive(uniffi::Object)]
pub struct BrewJob(Mutex<watch::Receiver<Ledger>>);
#[derive(uniffi::Enum, Clone, Copy)]
pub enum BrewAction {
    Refresh,
    Update,
    Uninstall,
    Start,
    Stop,
    Restart,
}
impl BrewAction {
    fn name(self) -> &'static str {
        match self {
            Self::Refresh => "update",
            Self::Update => "update_upgrade",
            Self::Uninstall => "uninstall",
            Self::Start => "services_start",
            Self::Stop => "services_stop",
            Self::Restart => "services_restart",
        }
    }
}

#[uniffi::export]
impl BrewClient {
    #[uniffi::constructor]
    pub fn new(directory: String, system: bool) -> ServiceResult<Self> {
        Ok(Self(if cfg!(feature = "fixtures") {
            Brew::fixture(directory.into())?
        } else {
            Brew::system(system)?
        }))
    }
    pub async fn catalog(self: Arc<Self>) -> ServiceResult<BrewCatalog> {
        run(async move {
            let (status, services) = tokio::join!(self.0.status(), self.0.services());
            Ok(BrewCatalog {
                status: status?,
                services: services.unwrap_or_default(),
            })
        })
        .await
    }
    pub async fn info(self: Arc<Self>, name: String) -> ServiceResult<BrewInfo> {
        run(async move { self.0.info(&name).await }).await
    }
    pub fn begin(
        self: Arc<Self>,
        action: BrewAction,
        target: Option<String>,
    ) -> ServiceResult<Arc<BrewJob>> {
        if !self.0.writable {
            return Err("预览版只读".to_owned().into());
        }
        let permit = manager::reserve()?;
        let (tx, rx) = watch::channel(Ledger::default());
        TASKS.spawn(async move {
            let result = if matches!(action, BrewAction::Refresh) {
                self.0.refresh().await
            } else {
                let queue = tx.clone();
                self.0
                    .execute(
                        action.name(),
                        target,
                        Box::new(move |event| {
                            queue.send_if_modified(|p| p.accept(event));
                        }),
                    )
                    .await
            };
            drop(permit);
            tx.send_modify(|state| {
                state.frame.completed = true;
                state.frame.error = result.err();
            });
        });
        Ok(Arc::new(BrewJob(Mutex::new(rx))))
    }
}

#[uniffi::export]
impl BrewJob {
    pub async fn next(&self) -> Option<BrewProgress> {
        let mut rx = self.0.lock().await;
        rx.changed().await.ok()?;
        let frame = rx.borrow_and_update().frame.clone();
        Some(frame)
    }
}
