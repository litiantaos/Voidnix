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

#[derive(uniffi::Record)]
pub struct ProxySubscriptionResult {
    pub count: u64,
    pub expire: Option<i64>,
    pub skipped: u64,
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
        if !h.directory.join("config.json").exists() {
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
            if !matches!(mode.as_str(), "rule" | "global") {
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
        let h = self.host.clone();
        run(async move {
            h.check()?;
            let fetched = subscription::fetch(&url).await?;
            let _guard = h.gate.lock().await;
            h.check()?;
            subscription::save(&h, &id, &fetched.text)?;
            let active = lock_or_recover(&h.state.run_params)
                .as_ref()
                .is_some_and(|p| p.active_sub_id == id);
            if active {
                life::reload_running_config(&h, &h.state).await?;
            }
            Ok(ProxySubscriptionResult {
                count: fetched.count as u64,
                expire: fetched.expire,
                skipped: fetched.skipped as u64,
            })
        })
        .await
    }
    /// 先切换，再删除旧订阅。热重载失败时恢复上一个已知可用的选择。
    pub async fn choose_subscription(
        &self,
        id: String,
        remove: Option<String>,
    ) -> ServiceResult<()> {
        let h = self.host.clone();
        run(async move {
            let _guard = h.gate.lock().await;
            if h.closing.load(Ordering::Acquire) {
                return Err("应用正在退出".into());
            }
            if remove.as_ref() == Some(&id) {
                return Err("不能删除正在使用的订阅".into());
            }
            let old = lock_or_recover(&h.state.run_params).clone();
            if old.as_ref().is_some_and(|p| p.active_sub_id != id) {
                h.check()?;
                if let Some(p) = lock_or_recover(&h.state.run_params).as_mut() {
                    p.active_sub_id = id;
                }
                if let Err(err) = life::reload_running_config(&h, &h.state).await {
                    *lock_or_recover(&h.state.run_params) = old;
                    return Err(err);
                }
            }
            if let Some(key) = remove {
                subscription::remove(&h, &key)?;
            }
            Ok(())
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

async fn perform(h: &Host, operation: ProxyOperation) -> Result<(), String> {
    let state = &h.state;
    use ProxyOperation::*;
    match operation {
        Enable => {
            if !life::tun_confirmed(h) {
                return Err("请先确认启用 TUN".into());
            }
            let params = life::read_run_params(h).ok_or("代理配置无效，请重新保存")?;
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
