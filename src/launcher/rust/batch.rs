//! 本地结果只跨一次绑定。确有网络请求时再携带一次性的续查句柄。
//! 取消信号和超时覆盖等待与请求本身，过期结果不重写后来的查询。
use super::{Hit, Ticket};
use crate::runtime::{lock_or_recover, TASKS};
use futures_util::future::BoxFuture;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// 超时属于提供者失败，保留其错误提示与缓存策略。取消才静默丢弃。
pub(crate) async fn query_text(url: String) -> Result<String, String> {
    tokio::time::timeout(Duration::from_secs(3), crate::http::get_text(url))
        .await
        .map_err(|_| "request timed out".to_owned())?
}

#[derive(Default, uniffi::Record)]
pub struct SearchBatch {
    pub hits: Vec<Hit>,
    pub pending: Option<Arc<PendingAnswers>>,
}
impl From<Vec<Hit>> for SearchBatch {
    fn from(hits: Vec<Hit>) -> Self {
        Self {
            hits,
            pending: None,
        }
    }
}
impl SearchBatch {
    pub fn later(task: impl std::future::Future<Output = Vec<Hit>> + Send + 'static) -> Self {
        Self {
            hits: vec![],
            pending: Some(Arc::new(PendingAnswers(Mutex::new(Some(Box::pin(task)))))),
        }
    }
}

#[derive(uniffi::Object)]
pub struct PendingAnswers(Mutex<Option<BoxFuture<'static, Vec<Hit>>>>);
#[uniffi::export]
impl PendingAnswers {
    pub async fn complete(&self, ticket: Arc<Ticket>) -> Vec<Hit> {
        let Some(job) = lock_or_recover(&self.0).take() else {
            return vec![];
        };
        if ticket.cancelled() {
            return vec![];
        }
        TASKS
            .spawn(async move {
                tokio::select! {
                    biased;
                    _=ticket.wait()=>vec![],
                    rows=job=>rows
                }
            })
            .await
            .unwrap_or_default()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn drops_pending_work_on_cancellation_and_never_starts_it_twice() {
        let ticket = Arc::new(Ticket::new());
        let (start, started) = tokio::sync::oneshot::channel();
        let (guard, gone) = tokio::sync::oneshot::channel::<()>();
        let pending = SearchBatch::later(async move {
            let _guard = guard;
            start.send(()).unwrap();
            std::future::pending().await
        })
        .pending
        .unwrap();
        let (rows, ()) = tokio::join!(pending.complete(ticket.clone()), async {
            started.await.unwrap();
            ticket.cancel()
        });
        assert!(rows.is_empty());
        assert!(gone.await.is_err());
        assert!(pending.complete(Arc::new(Ticket::new())).await.is_empty());
        let unopened = SearchBatch::later(async { panic!("过期查询不应发请求") })
            .pending
            .unwrap();
        assert!(unopened.complete(ticket).await.is_empty());
    }
}
