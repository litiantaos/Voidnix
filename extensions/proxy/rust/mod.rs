//! 代理服务仅持有进程状态。偏好由 Swift 单写，运行前读取已提交的配置。
mod controller;
mod core;
mod diagnostics;
mod host;
mod lifecycle;
mod stream;
mod subconv;
mod subscription;
mod tun;

use crate::runtime::{blocking, lock_or_recover, run, ServiceResult};
use core::{CoreStatus, UpdateInfo};
use host::{Host, ProxyUpdate, Session};
use lifecycle as life;
use std::{collections::HashMap, path::PathBuf, sync::atomic::Ordering};
use subscription::NodeDetail;

#[derive(uniffi::Enum)]
pub enum ProxyOperation {
    Enable,
    Disable,
    Reconnect,
    Download,
    Update,
    Restart,
    Stop,
    Uninstall,
}

#[derive(Clone, uniffi::Record)]
pub struct ProxySubscriptionResult {
    pub count: u64,
    pub expire: Option<i64>,
    pub skipped: u64,
}

#[uniffi::export(callback_interface)]
#[async_trait::async_trait]
pub trait ProxySubscriptionEdit: Send + Sync {
    async fn current(&self) -> bool;
    async fn save(&self, result: ProxySubscriptionResult) -> Option<String>;
}

/// Swift 仍是偏好的唯一写者。返回错误信息表示本次选择未保存。
#[uniffi::export(callback_interface)]
#[async_trait::async_trait]
pub trait ProxySelection: Send + Sync {
    async fn save_selection(&self, id: String) -> Option<String>;
}

#[derive(uniffi::Object)]
pub struct ProxyService {
    host: Host,
}

#[uniffi::export]
impl ProxyService {
    #[uniffi::constructor]
    pub fn new(directory: String) -> Self {
        Self {
            host: Session::new(PathBuf::from(directory)),
        }
    }
    pub fn current(&self) -> ProxyUpdate {
        self.host.updates.borrow().clone()
    }
    /// 等待新快照。订阅建立之前发生的最后一次变动也能读到，不轮询。
    pub async fn next_update(&self, after: u64) -> Option<ProxyUpdate> {
        let mut rx = self.host.updates.subscribe();
        let value = rx
            .wait_for(|v| v.revision != after || self.host.closing.load(Ordering::Acquire))
            .await
            .ok()?;
        (!self.host.closing.load(Ordering::Acquire)).then(|| value.clone())
    }
    pub async fn restore(&self, production: bool) -> ServiceResult<()> {
        if !production || cfg!(any(test, feature = "fixtures")) {
            return Err("此会话不接管系统代理".to_owned().into());
        }
        let h = self.host.clone();
        if h.closing.load(Ordering::Acquire) || h.live.swap(true, Ordering::AcqRel) {
            return Ok(());
        }
        run(async move {
            let _guard = h.gate.lock().await;
            h.check()?;
            if h.directory.join("mihomo").is_file() && tun::plist_installed(&h) {
                life::reconnect_root_mihomo(&h).await;
            }
            Ok(())
        })
        .await
    }
    /// 应用退出只结束本实例的看护与诊断。用户明确停止时才会卸载守护服务。
    pub fn close(&self) {
        let h = &self.host;
        if h.closing.swap(true, Ordering::AcqRel) {
            return;
        }
        h.state.release_gen.fetch_add(1, Ordering::Relaxed);
        life::invalidate_monitor(&h.state);
        h.streams.cancel_all();
        if h.live.load(Ordering::Relaxed) {
            core::cancel_download();
        }
        host::refresh(h);
    }
    pub fn cancel_download(&self) {
        if self.host.live.load(Ordering::Relaxed) {
            core::cancel_download();
        }
    }
    pub async fn status(&self) -> ServiceResult<CoreStatus> {
        let h = self.host.clone();
        blocking(move || Ok(core::core_status(&h))).await
    }
    pub async fn check_update(&self) -> ServiceResult<UpdateInfo> {
        let h = self.host.clone();
        run(async move {
            h.check()?;
            Ok(core::check_update(&h).await)
        })
        .await
    }
    pub async fn perform(&self, operation: ProxyOperation) -> ServiceResult<()> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            h.check()?;
            let result = perform(&h, operation).await;
            if h.closing.load(Ordering::Acquire) {
                life::invalidate_monitor(&h.state);
            }
            host::ready(&h);
            result
        })
        .await
    }
    pub fn mode(&self) -> Option<String> {
        if !self.host.state.enabled.load(Ordering::Relaxed) {
            return None;
        }
        lock_or_recover(&self.host.state.run_params)
            .as_ref()
            .map(|p| p.mode.clone())
    }
    pub async fn change_mode(&self, mode: String) -> ServiceResult<()> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            if !core::user_mode(&mode) {
                return Err("未知代理模式".into());
            }
            if !h.state.enabled.load(Ordering::Relaxed) {
                return Ok(());
            }
            h.check()?;
            let (base, secret) = life::controller_endpoint(&h.state)?;
            controller::set_mode(&base, &secret, &mode).await?;
            if let Some(p) = lock_or_recover(&h.state.run_params).as_mut() {
                p.mode = mode;
            }
            host::refresh(&h);
            Ok(())
        })
        .await
    }
    pub async fn update_subscription(
        &self,
        id: String,
        url: String,
    ) -> ServiceResult<ProxySubscriptionResult> {
        update(self.host.clone(), id, url, None).await
    }
    pub async fn edit_subscription(
        &self,
        id: String,
        url: String,
        edit: Box<dyn ProxySubscriptionEdit>,
    ) -> ServiceResult<ProxySubscriptionResult> {
        update(self.host.clone(), id, url, Some(edit)).await
    }
    pub async fn choose_subscription(
        &self,
        id: String,
        selection: Box<dyn ProxySelection>,
    ) -> ServiceResult<()> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            if h.closing.load(Ordering::Acquire) {
                return Err("应用正在退出".into());
            }
            life::choose_subscription(&h, id, selection.as_ref()).await
        })
        .await
    }

    /// 返回值只报告保存成功后的缓存清理问题，调用方仍需刷新已提交的选择。
    pub async fn remove_subscription(
        &self,
        id: String,
        active: String,
        candidates: Vec<String>,
        draft: Option<String>,
        selection: Box<dyn ProxySelection>,
    ) -> ServiceResult<Option<String>> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            if h.closing.load(Ordering::Acquire) {
                return Err("应用正在退出".into());
            }
            life::remove_subscription(&h, id, active, candidates, draft, selection.as_ref()).await
        })
        .await
    }
    pub async fn details(&self, id: String) -> ServiceResult<HashMap<String, NodeDetail>> {
        let h = self.host.clone();
        blocking(move || Ok(subscription::node_details(&h, &id))).await
    }
}
impl Drop for ProxyService {
    fn drop(&mut self) {
        self.close();
    }
}

async fn update(
    h: Host,
    id: String,
    url: String,
    edit: Option<Box<dyn ProxySubscriptionEdit>>,
) -> ServiceResult<ProxySubscriptionResult> {
    run(async move {
        let check = || {
            if cfg!(feature = "fixtures") && edit.is_some() && !h.closing.load(Ordering::Acquire) {
                return Ok(());
            }
            h.check()
        };
        check()?;
        let cache = subscription::cache(&h, &id)?;
        let fetched = if cfg!(feature = "fixtures") && edit.is_some() {
            if url != "https://nodes.test.invalid/replacement" {
                return Err("测试订阅不可用".into());
            }
            let text = "proxies: [{name: replacement, type: ss}]".to_owned();
            subscription::FetchedSub {
                count: subscription::count_proxies(&text)?,
                text,
                expire: None,
                skipped: 0,
            }
        } else {
            subscription::fetch(&url).await?
        };
        let result = ProxySubscriptionResult {
            count: fetched.count as u64,
            expire: fetched.expire,
            skipped: fetched.skipped as u64,
        };
        let _guard = h.gate.lock().await;
        check()?;
        if let Some(writer) = &edit {
            if !writer.current().await {
                return Err("已取消编辑订阅".into());
            }
        }
        let save = edit.as_deref().map(|writer| (writer, &result));
        life::update_subscription(&h, &id, cache, fetched.text, save).await?;
        Ok(result)
    })
    .await
}

async fn perform(h: &Host, operation: ProxyOperation) -> Result<(), String> {
    let state = &h.state;
    use ProxyOperation::*;
    match operation {
        Enable => {
            let params = core::RunParams::read(h)?;
            if !life::root_mihomo_running(h) {
                // 端口已有监听者时，不向陌生进程提交控制器凭据。
                for port in [params.controller_port, params.mixed_port] {
                    if std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).is_err() {
                        return Err(format!("本地端口 {port} 已占用"));
                    }
                }
            }
            life::start_core(h, state, params).await
        }
        Disable => life::stop_core(h, state).await,
        Reconnect => {
            if !state.enabled.load(Ordering::Relaxed) || !life::root_mihomo_running(h) {
                return Err("代理未开启".into());
            }
            let mut params = lock_or_recover(&state.run_params)
                .clone()
                .ok_or("代理未开启")?;
            let (base, secret) = life::controller_endpoint(state)?;
            if !controller::check_auth(&base, &secret).await? {
                return Err("代理核心无响应".into());
            }
            params.tun = true;
            life::enable_active(h, state, &params).await
        }
        Download => core::ensure_bin(h).await.map(|_| ()),
        Update => {
            core::update_bin(h, state.enabled.load(Ordering::Relaxed)).await?;
            if tun::plist_installed(h) {
                life::restart_core(h, state).await?;
            }
            Ok(())
        }
        Restart => life::restart_core(h, state).await,
        Stop | Uninstall => {
            let remove = matches!(operation, Uninstall);
            if remove && state.enabled.load(Ordering::Relaxed) {
                life::stop_core(h, state).await?;
            }
            state.release_gen.fetch_add(1, Ordering::Relaxed);
            life::invalidate_monitor(state);
            if tun::plist_installed(h) {
                if let Err(err) = tun::uninstall_launchdaemon(h).await {
                    if state.enabled.load(Ordering::Relaxed) {
                        life::ensure_monitor(h);
                    }
                    return Err(err);
                }
            }
            *lock_or_recover(&state.run_params) = None;
            life::reset_stopped_state(h);
            if remove {
                core::remove_runtime_files(h)?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests;
