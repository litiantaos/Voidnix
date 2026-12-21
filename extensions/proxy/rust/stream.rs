//! mihomo controller WebSocket 流桥接（/traffic /connections /logs）。
//!
//! 只连接本机控制器，按需建立连接。关闭订阅或停用代理时取消读写。

use crate::runtime::lock_or_recover;
use futures_util::StreamExt;
use serde_json::Value;
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tokio_util::sync::CancellationToken;

/// 流 id 单例：同一时刻只有一份 traffic / connections / logs 流（key 固定，覆盖式重开）。
pub const ID_TRAFFIC: &str = "traffic";
pub const ID_CONNECTIONS: &str = "connections";
pub const ID_LOGS: &str = "logs";

/// /traffic 帧：上下行速率（bytes/s，mihomo 每秒推送一次）。
#[derive(Clone, serde::Deserialize)]
pub struct TrafficFrame {
    pub up: u64,
    pub down: u64,
}

/// /logs 帧：单行日志。
#[derive(Clone, serde::Deserialize)]
pub struct LogFrame {
    #[serde(rename = "type")]
    pub level: String,
    pub payload: String,
}

/// 流注册器：stream_id → CancellationToken。
///
/// register 时若 id 已存在，先 cancel 旧 token 再覆盖（防泄漏；前端覆盖式重开场景）。
/// cancel 触发对应 task 的 `select!` 分支退出，WS 连接随之 drop。
#[derive(Clone, Default)]
pub struct StreamRegistry {
    tokens: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl StreamRegistry {
    /// 注册一条流，返回其 token。id 已存在时先 cancel 并替换。
    pub fn register(&self, id: String) -> CancellationToken {
        let token = CancellationToken::new();
        let mut guard = lock_or_recover(&self.tokens);
        if let Some(old) = guard.insert(id, token.clone()) {
            old.cancel();
        }
        token
    }

    /// 停止并移除一条流（前端离开子视图时调用）。
    #[cfg(test)]
    pub fn cancel(&self, id: &str) -> bool {
        if let Some(token) = self
            .tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
        {
            token.cancel();
            true
        } else {
            false
        }
    }

    /// 停止所有流（关代理 / 进程退出兜底，避免 idle 进程下残留 WS）。
    pub fn cancel_all(&self) {
        let map = std::mem::take(&mut *lock_or_recover(&self.tokens));
        for (_, token) in map {
            token.cancel();
        }
    }
}

/// 拼接 controller WS URL：`ws://127.0.0.1:{port}{path}[?qs]&token={secret}`。
/// path 形如 `/traffic`、`/logs?level=info`。
fn ws_url(port: u16, secret: &str, path: &str) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    format!(
        "ws://127.0.0.1:{port}{path}{sep}token={}",
        urlencoding::encode(secret)
    )
}

/// 等待消费者接收后再读下一帧，环回压力峰值时也不会丢掉最新日志。
/// 整段连接受同一个令牌保护，取消会解除 connect、读取和写入队列的等待。
async fn frames<T: serde::de::DeserializeOwned, F: Future<Output = bool>>(
    port: u16,
    secret: &str,
    path: &str,
    token: CancellationToken,
    send: impl Fn(T) -> F,
) {
    let run = async {
        let Ok((mut socket, _)) = connect_async(ws_url(port, secret, path)).await else {
            return;
        };
        while let Some(Ok(message)) = socket.next().await {
            let Message::Text(text) = message else {
                continue;
            };
            if let Ok(value) = serde_json::from_str::<T>(&text) {
                if !send(value).await {
                    return;
                }
            }
        }
    };
    tokio::select! { biased; _ = token.cancelled() => (), _ = run => () }
}

pub async fn traffic_loop<F: Future<Output = bool>>(
    port: u16,
    secret: &str,
    token: CancellationToken,
    send: impl Fn(TrafficFrame) -> F,
) {
    frames(port, secret, "/traffic", token, send).await
}

pub async fn connections_loop<F: Future<Output = bool>>(
    port: u16,
    secret: &str,
    token: CancellationToken,
    send: impl Fn(Value) -> F,
) {
    frames(port, secret, "/connections?interval=500", token, send).await
}

pub async fn logs_loop<F: Future<Output = bool>>(
    port: u16,
    secret: &str,
    level: &str,
    token: CancellationToken,
    send: impl Fn(LogFrame) -> F,
) {
    let path = format!("/logs?level={}", urlencoding::encode(level));
    frames(port, secret, &path, token, send).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_and_cancel() {
        let reg = StreamRegistry::default();
        let token = reg.register("traffic".into());
        assert!(!token.is_cancelled());
        assert!(reg.cancel("traffic"));
        assert!(token.is_cancelled());
        assert!(!reg.cancel("traffic")); // 已移除，重复 cancel 返回 false
    }

    #[test]
    fn cancel_unknown_returns_false() {
        let reg = StreamRegistry::default();
        assert!(!reg.cancel("missing"));
    }

    #[test]
    fn register_replaces_and_cancels_old() {
        let reg = StreamRegistry::default();
        let t1 = reg.register("logs".into());
        let t2 = reg.register("logs".into()); // 覆盖式重开
        assert!(t1.is_cancelled()); // 旧 token 被 cancel
        assert!(!t2.is_cancelled()); // 新 token 活跃
        reg.cancel("logs");
        assert!(t2.is_cancelled());
    }

    #[test]
    fn cancel_all_triggers_every() {
        let reg = StreamRegistry::default();
        let t1 = reg.register("a".into());
        let t2 = reg.register("b".into());
        reg.cancel_all();
        assert!(t1.is_cancelled());
        assert!(t2.is_cancelled());
        assert!(!reg.cancel("a")); // 全部清空
    }
}
