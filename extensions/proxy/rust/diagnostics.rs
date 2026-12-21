//! 按屏订阅，最新状态优先，日志有界。Swift 释放订阅本身即可中止连接。
use super::{controller, lifecycle as life, stream, ProxyService};
use crate::runtime::{run, ServiceResult, TASKS};
use futures_util::{stream as futures, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(uniffi::Record)]
pub struct ProxyNode {
    pub name: String,
    pub delay: u32,
}
#[derive(uniffi::Record)]
pub struct ProxyGroup {
    pub name: String,
    pub selected: String,
    pub nodes: Vec<ProxyNode>,
}
#[derive(uniffi::Record)]
pub struct ProxyRule {
    pub kind: String,
    pub payload: String,
    pub proxy: String,
}
#[derive(uniffi::Record)]
pub struct ProxyConnection {
    pub id: String,
    pub network: String,
    pub host: String,
    pub address: String,
    pub port: String,
    pub process: String,
    pub node: String,
    pub upload: u64,
    pub download: u64,
}
fn field(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}
fn connections(frame: Value) -> Vec<ProxyConnection> {
    frame["connections"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let m = &c["metadata"];
            ProxyConnection {
                id: field(c, "id"),
                network: field(m, "network"),
                host: field(m, "host"),
                address: field(m, "destinationIP"),
                port: m["destinationPort"]
                    .as_u64()
                    .map_or_else(|| field(m, "destinationPort"), |p| p.to_string()),
                process: field(m, "processPath"),
                node: c["chains"][0].as_str().unwrap_or_default().to_owned(),
                upload: c["upload"].as_u64().unwrap_or(0),
                download: c["download"].as_u64().unwrap_or(0),
            }
        })
        .collect()
}
fn groups(v: &Value) -> Vec<ProxyGroup> {
    let map = &v["proxies"];
    life::selectors(v)
        .map(|group| {
            let nodes = group
                .names
                .into_iter()
                .map(|name| {
                    let delay = map[&name]["history"]
                        .as_array()
                        .and_then(|history| history.last())
                        .and_then(|last| last["delay"].as_u64())
                        .unwrap_or(0);
                    ProxyNode {
                        name,
                        delay: delay.min(u32::MAX as u64) as u32,
                    }
                })
                .collect();
            ProxyGroup {
                name: group.group,
                selected: group.now.unwrap_or_default(),
                nodes,
            }
        })
        .collect()
}
#[derive(uniffi::Enum)]
pub enum ProxyChannel {
    Traffic,
    Connections,
    Logs { level: String },
    Delay { group: String },
}
#[derive(uniffi::Enum)]
pub enum ProxyEvent {
    Traffic { up: u64, down: u64 },
    Connections { items: Vec<ProxyConnection> },
    Log { level: String, text: String },
    Delay { name: String, ms: u32 },
}
#[derive(uniffi::Object)]
pub struct ProxyFeed {
    stop: CancellationToken,
    rx: Mutex<mpsc::Receiver<ProxyEvent>>,
}
impl Drop for ProxyFeed {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
#[uniffi::export]
impl ProxyFeed {
    pub fn cancel(&self) {
        self.stop.cancel();
    }
    pub async fn next(&self) -> Option<ProxyEvent> {
        tokio::select! {biased;_ = self.stop.cancelled()=>None,event=async {self.rx.lock().await.recv().await}=>event}
    }
}
#[uniffi::export]
impl ProxyService {
    pub async fn groups(&self) -> ServiceResult<Vec<ProxyGroup>> {
        let (base, secret) = life::controller_endpoint(&self.host.state)?;
        run(async move { Ok(groups(&controller::get_proxies(&base, &secret).await?)) }).await
    }
    pub async fn rules(&self) -> ServiceResult<Vec<ProxyRule>> {
        let (base, secret) = life::controller_endpoint(&self.host.state)?;
        run(async move {
            let response = controller::get_rules(&base, &secret).await?;
            Ok(response["rules"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| ProxyRule {
                    kind: field(r, "type"),
                    payload: field(r, "payload"),
                    proxy: field(r, "proxy"),
                })
                .collect())
        })
        .await
    }
    pub async fn select(&self, group: String, name: String) -> ServiceResult<()> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            h.check()?;
            let (base, secret) = life::controller_endpoint(&h.state)?;
            controller::select_proxy(&base, &secret, &group, &name).await
        })
        .await
    }
    pub fn listen(&self, channel: ProxyChannel) -> ServiceResult<ProxyFeed> {
        self.host.check()?;
        let (port, secret) =
            life::controller_creds_opt(&self.host.state).ok_or("代理核心未运行".to_string())?;
        let (id, capacity) = match &channel {
            ProxyChannel::Traffic => (stream::ID_TRAFFIC, 2),
            ProxyChannel::Connections => (stream::ID_CONNECTIONS, 1),
            ProxyChannel::Logs { level }
                if matches!(
                    level.as_str(),
                    "debug" | "info" | "warning" | "error" | "silent"
                ) =>
            {
                (stream::ID_LOGS, 128)
            }
            ProxyChannel::Logs { .. } => return Err("未知日志级别".to_string().into()),
            ProxyChannel::Delay { .. } => ("delay", 16),
        };
        let token = self.host.streams.register(id.into());
        let stop = token.clone();
        let (tx, rx) = mpsc::channel(capacity);
        TASKS.spawn(async move {
            let cancel = token.clone();
            let work = async move {
                let tx = &tx;
                match channel {
                    ProxyChannel::Traffic => {
                        stream::traffic_loop(port, &secret, token, |f| async move {
                            tx.send(ProxyEvent::Traffic {
                                up: f.up,
                                down: f.down,
                            })
                            .await
                            .is_ok()
                        })
                        .await
                    }
                    ProxyChannel::Connections => {
                        stream::connections_loop(port, &secret, token, |f| async move {
                            tx.send(ProxyEvent::Connections {
                                items: connections(f),
                            })
                            .await
                            .is_ok()
                        })
                        .await
                    }
                    ProxyChannel::Logs { level } => {
                        stream::logs_loop(port, &secret, &level, token, |f| async move {
                            tx.send(ProxyEvent::Log {
                                level: f.level,
                                text: f.payload,
                            })
                            .await
                            .is_ok()
                        })
                        .await
                    }
                    ProxyChannel::Delay { group } => {
                        let base = format!("http://127.0.0.1:{port}");
                        let Ok(v) = controller::get_proxies(&base, &secret).await else {
                            return;
                        };
                        let Some(group) = groups(&v).into_iter().find(|g| g.name == group) else {
                            return;
                        };
                        let mut jobs = futures::iter(group.nodes)
                            .map(|node| {
                                let (base, secret) = (&base, &secret);
                                async move {
                                    let ms = controller::test_delay(base, secret, &node.name)
                                        .await
                                        .unwrap_or(0);
                                    ProxyEvent::Delay {
                                        name: node.name,
                                        ms,
                                    }
                                }
                            })
                            .buffer_unordered(10);
                        while let Some(event) = jobs.next().await {
                            if tx.send(event).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            };
            tokio::select! {biased;_ = cancel.cancelled()=>(),_ = work=>()}
        });
        Ok(ProxyFeed {
            stop,
            rx: Mutex::new(rx),
        })
    }
}
