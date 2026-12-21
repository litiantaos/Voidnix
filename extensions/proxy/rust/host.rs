//! AppKit 代理宿主。只有正式实例可访问系统代理。
use super::{
    lifecycle::{ProxyState, ProxyStatus},
    stream::StreamRegistry,
};
use crate::{
    platform::elevate::{self, ElevateError},
    runtime::binary_fetch::FetchProgress,
};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::{watch, Mutex};

pub type Host = Arc<Session>;

#[derive(Clone, Default, uniffi::Record)]
pub struct ProxyUpdate {
    pub revision: u64,
    pub enabled: bool,
    pub running: bool,
    pub received: u64,
    pub total: Option<u64>,
    pub message_id: u64,
    pub message: String,
    pub failed: bool,
}

pub struct Session {
    pub directory: PathBuf,
    pub state: ProxyState,
    pub streams: StreamRegistry,
    pub live: AtomicBool,
    pub closing: AtomicBool,
    pub gate: Mutex<()>,
    pub updates: watch::Sender<ProxyUpdate>,
}
impl Session {
    pub fn new(directory: PathBuf) -> Host {
        Arc::new(Self {
            directory,
            state: ProxyState::default(),
            streams: StreamRegistry::default(),
            live: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            gate: Mutex::new(()),
            updates: watch::Sender::new(ProxyUpdate::default()),
        })
    }
    pub fn check(&self) -> Result<(), String> {
        if !self.live.load(Ordering::Acquire) || self.closing.load(Ordering::Acquire) {
            return Err("此会话未启用系统代理操作".into());
        }
        Ok(())
    }
    fn publish(&self, change: impl FnOnce(&mut ProxyUpdate)) {
        self.updates.send_modify(|v| {
            v.revision = v.revision.wrapping_add(1);
            v.enabled = self.state.enabled.load(Ordering::Relaxed);
            v.running = self.state.tun_active.load(Ordering::Relaxed);
            change(v)
        })
    }
}
pub fn directory(app: &Host) -> Result<PathBuf, String> {
    std::fs::create_dir_all(&app.directory).map_err(|e| e.to_string())?;
    Ok(app.directory.clone())
}
pub fn production(app: &Host) -> bool {
    !cfg!(any(test, feature = "fixtures")) && app.live.load(Ordering::Acquire)
}
pub fn id(app: &Host) -> &str {
    if production(app) {
        "com.litiantao.voidnix"
    } else {
        "com.litiantao.voidnix.native"
    }
}
pub fn state(app: &Host) -> &ProxyState {
    &app.state
}
pub fn streams(app: &Host) -> &StreamRegistry {
    &app.streams
}
pub fn enabled(app: &Host, _: bool) {
    refresh(app)
}
pub fn refresh(app: &Host) {
    app.publish(|_| {})
}
pub fn menu(app: &Host) {
    refresh(app)
}
pub fn status(app: &Host, update: ProxyStatus) {
    app.publish(|v| {
        v.message_id = v.revision;
        v.message = update.msg;
        v.failed = update.kind == "error";
    });
}
pub fn progress(app: &Host, update: FetchProgress) {
    app.publish(|v| {
        v.received = update.received;
        v.total = update.total;
    });
}
pub fn ready(app: &Host) {
    progress(
        app,
        FetchProgress {
            received: 0,
            total: None,
        },
    )
}
pub async fn authorize(app: &Host, cmd: &str) -> Result<String, ElevateError> {
    if !production(app) {
        return Err(ElevateError::Failed("当前版本不请求系统授权".into()));
    }
    app.check().map_err(ElevateError::Failed)?;
    elevate::execute(cmd).await
}
