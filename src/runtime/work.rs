//! 最新进度覆盖上一帧，终态只发一次。任务不持有界面。媒体使用路径，文本使用当前完整快照。
use super::{lock_or_recover, TASKS};
use std::{
    future::Future,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, uniffi::Enum)]
pub enum WorkState {
    #[default]
    Running,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Default, Debug, uniffi::Record)]
pub struct WorkProgress {
    pub state: WorkState,
    pub fraction: Option<f64>,
    pub detail: String,
    pub outputs: Vec<String>,
    pub processed: u64,
    pub skipped: u64,
}

pub(crate) struct Reporter {
    pub cancel: CancellationToken,
    tx: watch::Sender<WorkProgress>,
}
impl Reporter {
    pub fn progress(&self, fraction: Option<f64>, detail: impl Into<String>) {
        self.tx.send_modify(|p| {
            p.fraction = fraction.filter(|n| n.is_finite()).map(|n| n.clamp(0., 1.));
            p.detail = detail.into();
        });
    }
    pub fn counts(&self, processed: u64, skipped: u64) {
        self.tx.send_modify(|progress| {
            progress.processed = processed;
            progress.skipped = skipped;
        });
    }
    pub fn output(&self, path: String) {
        self.tx.send_modify(|p| p.outputs.push(path));
    }
}

#[derive(uniffi::Object)]
pub struct WorkTask {
    cancel: CancellationToken,
    rx: tokio::sync::Mutex<watch::Receiver<WorkProgress>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}
impl WorkTask {
    pub(crate) fn start<F>(run: impl FnOnce(Reporter) -> F + Send + 'static) -> Arc<Self>
    where
        F: Future<Output = Result<(), String>> + Send + 'static,
    {
        let cancel = CancellationToken::new();
        let (tx, rx) = watch::channel(WorkProgress::default());
        let reporter = Reporter {
            cancel: cancel.clone(),
            tx: tx.clone(),
        };
        let token = cancel.clone();
        let handle = TASKS.spawn(async move {
            let result = run(reporter).await;
            tx.send_modify(|p| match result {
                Ok(()) => {
                    p.state = WorkState::Completed;
                    p.fraction = Some(1.0);
                }
                Err(_) if token.is_cancelled() => {
                    p.state = WorkState::Cancelled;
                    p.detail.clear();
                }
                Err(reason) => {
                    p.state = WorkState::Failed;
                    p.detail = reason;
                }
            });
        });
        Arc::new(Self {
            cancel,
            rx: tokio::sync::Mutex::new(rx),
            handle: Mutex::new(Some(handle)),
        })
    }
}
#[uniffi::export]
impl WorkTask {
    pub async fn next(&self) -> Option<WorkProgress> {
        let mut rx = self.rx.lock().await;
        rx.changed().await.ok()?;
        let current = rx.borrow_and_update().clone();
        Some(current)
    }
    pub fn cancel(&self) {
        self.cancel.cancel();
    }
    /// 应用退出时收回子进程。常规取消由工作本身完成清理，窗口切走不调用。
    pub async fn shutdown(&self) {
        self.cancel();
        let handle = lock_or_recover(&self.handle).take();
        if let Some(mut handle) = handle {
            // UniFFI 从 Swift 驱动 future，超时计时必须运行在 Tokio 上。
            let _ = TASKS
                .spawn(async move {
                    if tokio::time::timeout(Duration::from_secs(3), &mut handle)
                        .await
                        .is_err()
                    {
                        handle.abort();
                        let _ = handle.await;
                    }
                })
                .await;
        }
    }
}
impl Drop for WorkTask {
    fn drop(&mut self) {
        self.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unobserved_progress_is_coalesced_and_terminal_is_retained() {
        let task = WorkTask::start(|r| async move {
            for i in 0..5000 {
                r.progress(Some(i as f64 / 5000.), "处理中");
            }
            r.output("ok".into());
            Ok(())
        });
        let handle = lock_or_recover(&task.handle).take().unwrap();
        TASKS.block_on(handle).unwrap();
        let last = TASKS.block_on(task.next()).unwrap();
        assert_eq!(last.state, WorkState::Completed);
        assert_eq!(last.outputs, ["ok"]);
        assert!(TASKS.block_on(task.next()).is_none());
    }
    #[test]
    fn cancellation_is_not_a_failed_job() {
        let task = WorkTask::start(|r| async move {
            r.cancel.cancelled().await;
            Err("已取消".into())
        });
        task.cancel();
        let state = TASKS.block_on(task.next()).unwrap();
        assert_eq!(state.state, WorkState::Cancelled);
        TASKS.block_on(task.shutdown());
    }

    #[test]
    fn shutdown_waits_for_silent_task_cleanup() {
        let (tx, mut rx) = tokio::sync::oneshot::channel();
        let task = WorkTask::start(|r| async move {
            r.cancel.cancelled().await;
            tokio::task::yield_now().await;
            tx.send(()).unwrap();
            Err("stopped".into())
        });
        TASKS.block_on(task.shutdown());
        assert_eq!(rx.try_recv(), Ok(()));
        TASKS.block_on(task.shutdown());
    }
}
