//! 每个 AgentJob 独占一次运行。取消和自然完成只有一方能取走运行状态。
use crate::runtime::lock_or_recover;
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Running {
    handle: Option<JoinHandle<()>>,
    approvals: HashMap<String, oneshot::Sender<bool>>,
}

pub struct Session {
    pub token: CancellationToken,
    running: Mutex<Option<Running>>,
}

impl Session {
    pub fn new() -> Self {
        Self {
            token: CancellationToken::new(),
            running: Mutex::new(Some(Running::default())),
        }
    }

    /// 后台任务可能在句柄写回前就已结束或被取消，不能重新激活会话。
    pub fn set_handle(&self, handle: JoinHandle<()>) -> bool {
        let mut state = lock_or_recover(&self.running);
        let Some(running) = state.as_mut() else {
            handle.abort();
            return false;
        };
        running.handle = Some(handle);
        true
    }

    pub fn cancel(&self) -> bool {
        let Some(running) = lock_or_recover(&self.running).take() else {
            return false;
        };
        self.token.cancel();
        if let Some(handle) = running.handle {
            handle.abort();
        }
        true
    }

    pub fn finish(&self) -> bool {
        lock_or_recover(&self.running).take().is_some()
    }

    pub fn approval(&self, call_id: &str) -> oneshot::Receiver<bool> {
        let (tx, rx) = oneshot::channel();
        if let Some(running) = lock_or_recover(&self.running).as_mut() {
            running.approvals.insert(call_id.to_owned(), tx);
        }
        rx
    }

    pub fn respond(&self, call_id: &str, approved: bool) -> bool {
        lock_or_recover(&self.running)
            .as_mut()
            .and_then(|running| running.approvals.remove(call_id))
            .is_some_and(|tx| tx.send(approved).is_ok())
    }

    #[cfg(test)]
    pub fn has_active(&self) -> bool {
        lock_or_recover(&self.running).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_cancel() {
        let session = Session::new();
        assert!(!session.token.is_cancelled());
        assert!(session.cancel());
        assert!(session.token.is_cancelled());
        assert!(!session.cancel());
    }

    #[test]
    fn cancel_unknown_session_returns_false() {
        let session = Session::new();
        session.finish();
        assert!(!session.cancel());
    }

    #[test]
    fn has_active_reflects_lifecycle() {
        let session = Session::new();
        assert!(session.has_active());
        session.finish();
        assert!(!session.has_active());
    }

    #[test]
    fn unregister_removes_without_cancelling_token() {
        let session = Session::new();
        assert!(session.finish());
        assert!(!session.token.is_cancelled());
        assert!(!session.has_active());
        assert!(!session.finish());
        assert!(!session.cancel());
    }

    #[test]
    fn unregister_after_cancel_is_noop() {
        let session = Session::new();
        assert!(session.cancel());
        assert!(!session.finish());
        assert!(!session.has_active());
    }

    #[tokio::test]
    async fn approval_register_and_respond() {
        let session = Session::new();
        let first = session.approval("call1");
        let second = session.approval("call2");
        assert!(session.respond("call1", true));
        assert!(!session.respond("call1", true));
        assert_eq!(first.await, Ok(true));
        assert!(!Session::new().respond("call2", false));
        assert!(!session.respond("missing", false));
        assert!(session.respond("call2", false));
        assert_eq!(second.await, Ok(false));
        drop(session.approval("stale"));
        assert!(!session.respond("stale", true));
    }

    #[tokio::test]
    async fn approval_session_removed_denies_pending() {
        let session = Session::new();
        let pending = session.approval("call1");
        assert!(session.cancel());
        assert!(pending.await.is_err());
        assert!(session.approval("call1").await.is_err());
    }

    // 通过通道关闭确认任务已释放，避免按固定时间猜测 abort 是否执行完。
    fn pending_task() -> (JoinHandle<()>, oneshot::Receiver<()>) {
        let (keep, dropped) = oneshot::channel();
        let handle = tokio::spawn(async move {
            let _keep = keep;
            std::future::pending::<()>().await;
        });
        (handle, dropped)
    }

    async fn assert_released(dropped: oneshot::Receiver<()>) {
        let result = tokio::time::timeout(std::time::Duration::from_secs(2), dropped)
            .await
            .unwrap();
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn set_handle_after_cancel_aborts_task() {
        for cancelled in [true, false] {
            let session = Session::new();
            let (handle, dropped) = pending_task();
            if cancelled {
                assert!(session.cancel());
            } else {
                assert!(session.finish());
            }
            assert!(!session.set_handle(handle));
            assert_released(dropped).await;
            assert_eq!(session.token.is_cancelled(), cancelled);
            assert!(!session.has_active());
        }
    }

    #[tokio::test]
    async fn set_handle_attaches_and_cancel_aborts() {
        let session = Session::new();
        let (handle, dropped) = pending_task();
        assert!(session.set_handle(handle));
        assert!(session.cancel());
        assert_released(dropped).await;
        assert!(session.token.is_cancelled());
        assert!(!session.has_active());
    }
}
