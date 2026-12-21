//! 监听、路由热替换与客户端接线在同一条串行路径。路径和端口由装配方给出。
mod cc_settings;
mod guard;
mod normalize;
mod server;
mod state;
mod usage;

use crate::ai::ProviderDefinition;
use crate::launcher::Ticket;
use crate::runtime::{storage::atomic_write, ServiceResult, TASKS};
use cc_settings::{CcApplyPayload, CcPickerRow};
use serde::{Deserialize, Serialize};
use server::{Gateway, GatewayKey, GatewayRoute};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;

#[derive(Clone, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct GatewayAlias {
    pub provider_id: String,
    pub model: String,
}
#[derive(Clone, Default, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct GatewayOptions {
    pub enabled: bool,
    pub cc_takeover: bool,
    pub cc_context: String,
    pub sonnet: Option<GatewayAlias>,
    pub opus: Option<GatewayAlias>,
    pub haiku: Option<GatewayAlias>,
}

#[derive(uniffi::Record)]
pub struct GatewayReport {
    pub running: bool,
    pub port: u16,
    pub routes: u32,
    pub managed: bool,
    pub error: Option<String>,
    pub client_error: Option<String>,
    pub options: GatewayOptions,
}

#[derive(uniffi::Record)]
pub struct GatewayActivity {
    pub seq: u64,
    pub model: String,
    pub provider: String,
    pub protocol_name: String,
    pub consumer: Option<String>,
    pub timestamp: i64,
}

fn routes(providers: Vec<ProviderDefinition>) -> Result<Vec<GatewayRoute>, String> {
    let mut active = Vec::new();
    for provider in providers {
        let mut keys: Vec<GatewayKey> = provider
            .keys
            .into_iter()
            .filter(|k| !k.api_key.trim().is_empty())
            .map(|k| GatewayKey {
                label: k.label.trim().to_owned(),
                api_key: k.api_key.trim().to_owned(),
            })
            .collect();
        let models: Vec<_> = provider
            .models
            .iter()
            .map(|m| m.trim().to_owned())
            .filter(|m| !m.is_empty())
            .collect();
        if keys.is_empty() || models.is_empty() {
            continue;
        }
        for key in &mut keys {
            if key.label.is_empty() {
                key.label = "Key".into()
            }
        }
        let chat = provider.chat_endpoint.trim();
        let messages = provider.anthropic_endpoint.trim();
        let responses = provider.responses_endpoint.trim();
        if [chat, messages, responses].iter().all(|s| s.is_empty()) {
            continue;
        }
        for url in [chat, messages, responses] {
            if !url.is_empty() {
                crate::http::validate_endpoint_url(url)?;
            }
        }
        let name = if provider.name.trim().is_empty() {
            crate::http::parse_scheme_host(chat)
                .map_or("AI", |(_, host)| host)
                .to_string()
        } else {
            provider.name
        };
        active.push(GatewayRoute {
            provider_id: provider.id,
            name,
            chat_url: chat.into(),
            responses_url: responses.into(),
            anthropic_url: messages.into(),
            keys,
            models,
        });
    }
    Ok(active)
}

/// 列表、流向图与实际转发共用路由过滤和模型归一。返回值不携带端点或密钥。
#[derive(uniffi::Record)]
pub struct GatewayModel {
    pub alias: GatewayAlias,
    pub provider: String,
    pub label: String,
    pub anthropic: bool,
}

#[uniffi::export]
pub fn gateway_models(providers: Vec<ProviderDefinition>) -> ServiceResult<Vec<GatewayModel>> {
    let mut entries = Vec::new();
    for r in routes(providers)? {
        for model in r.models {
            entries.push(GatewayModel {
                label: normalize::norm_model(&model).into(),
                alias: GatewayAlias {
                    provider_id: r.provider_id.clone(),
                    model,
                },
                provider: r.name.clone(),
                anthropic: !r.anthropic_url.is_empty(),
            });
        }
    }
    Ok(entries)
}

fn client_payload(
    routes: &[GatewayRoute],
    opts: &mut GatewayOptions,
    port: u16,
) -> Option<CcApplyPayload> {
    if !opts.enabled || !opts.cc_takeover {
        return None;
    }
    let mut rows = Vec::new();
    let mut models = Vec::new();
    for r in routes.iter().filter(|r| !r.anthropic_url.is_empty()) {
        for model in &r.models {
            let label = normalize::norm_model(model);
            let name = if opts.cc_context == "1m" {
                format!("{label}[1m]")
            } else {
                label.to_string()
            };
            models.push((&r.provider_id, model, name.clone()));
            rows.push(CcPickerRow {
                model: name,
                label: label.into(),
            });
        }
    }
    let first = models.first()?;
    // 只在首次接管或某一档缺失时补齐。用户选中的模型暂时下线时保留原选择。
    for slot in [&mut opts.sonnet, &mut opts.opus, &mut opts.haiku] {
        slot.get_or_insert_with(|| GatewayAlias {
            provider_id: first.0.clone(),
            model: first.1.clone(),
        });
    }
    let alias = |key: &Option<GatewayAlias>| {
        key.as_ref()
            .and_then(|sel| {
                models.iter().find(|(provider, model, _)| {
                    *provider == &sel.provider_id && model.as_str() == sel.model.trim()
                })
            })
            .map(|(_, _, name)| name.clone())
            .unwrap_or_default()
    };
    Some(CcApplyPayload {
        port,
        sonnet_model: alias(&opts.sonnet),
        opus_model: alias(&opts.opus),
        haiku_model: alias(&opts.haiku),
        picker_rows: rows,
    })
}

#[derive(uniffi::Object)]
pub struct GatewayService {
    server: Arc<Gateway>,
    directory: PathBuf,
    settings: PathBuf,
    changes: Mutex<()>,
    closed: AtomicBool,
}

fn reconcile(
    dir: &Path,
    settings: &Path,
    port: u16,
    payload: Option<CcApplyPayload>,
) -> Result<bool, String> {
    if let Some(payload) = payload {
        cc_settings::apply_at(settings, dir, &payload)?;
    } else if cc_settings::backup_exists(dir) {
        cc_settings::remove_at(settings, dir, port)?;
    }
    Ok(cc_settings::backup_exists(dir))
}

#[uniffi::export]
impl GatewayService {
    #[uniffi::constructor]
    pub fn new(directory: String, client_settings: String, port: u16) -> Self {
        Self {
            server: Arc::new(Gateway::new(port)),
            directory: directory.into(),
            settings: client_settings.into(),
            changes: Mutex::new(()),
            closed: AtomicBool::new(false),
        }
    }

    pub fn options(&self) -> ServiceResult<GatewayOptions> {
        match crate::runtime::storage::read_private(&self.directory.join("config.json")) {
            Ok(data) => Ok(serde_json::from_str(&data)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(GatewayOptions {
                cc_context: "1m".into(),
                ..Default::default()
            }),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn configure(
        self: Arc<Self>,
        options: GatewayOptions,
        providers: Vec<ProviderDefinition>,
    ) -> ServiceResult<GatewayReport> {
        crate::runtime::run(async move {
            let _guard = self.changes.lock().await;
            if self.closed.load(Ordering::Acquire) {
                return Err("网关已停止".into());
            }
            // 关闭时丢弃所有路由与密钥。冷启动从提供商快照重建，无需第二份凭据。
            let routes = if options.enabled {
                routes(providers)?
            } else {
                vec![]
            };
            let mut options = options;
            let payload = client_payload(&routes, &mut options, self.server.status().port);
            let file = self.directory.join("config.json");
            let data = serde_json::to_string(&options).map_err(|e| e.to_string())?;
            tokio::task::spawn_blocking(move || atomic_write(&file, &data))
                .await
                .map_err(|e| e.to_string())??;
            self.server
                .update(options.enabled, routes, &self.directory)
                .await?;
            let status = self.server.status();
            let payload = if status.running && status.bind_error.is_none() {
                payload
            } else {
                None
            };
            let (dir, client) = (self.directory.clone(), self.settings.clone());
            let (managed, failure) = tokio::task::spawn_blocking(move || {
                match reconcile(&dir, &client, status.port, payload) {
                    Ok(active) => (active, None),
                    Err(e) => (cc_settings::backup_exists(&dir), Some(e)),
                }
            })
            .await
            .map_err(|e| e.to_string())?;
            Ok(GatewayReport {
                running: status.running,
                port: status.port,
                routes: status.route_count as u32,
                managed,
                error: status.bind_error,
                client_error: failure,
                options,
            })
        })
        .await
    }

    pub fn managed(&self) -> bool {
        cc_settings::backup_exists(&self.directory)
    }

    pub async fn changes(&self, since: Option<u64>, ticket: Arc<Ticket>) -> Vec<GatewayActivity> {
        loop {
            let notice = self.server.usage.changed.notified();
            if ticket.cancelled() || self.closed.load(Ordering::Acquire) {
                return vec![];
            }
            let events = self.server.usage.snapshot();
            // 首次订阅立即交付快照（包括空集）。游标为下一条序号，零表示尚无历史。
            if since.is_none_or(|cursor| events.first().is_some_and(|e| e.seq >= cursor)) {
                return events
                    .into_iter()
                    .map(|e| GatewayActivity {
                        seq: e.seq + 1,
                        model: e.model,
                        provider: e.provider,
                        protocol_name: e.protocol.into(),
                        consumer: e.consumer,
                        timestamp: e.ts,
                    })
                    .collect();
            }
            tokio::select! {
                _ = ticket.wait() => return vec![],
                _ = notice => {}
            }
        }
    }

    /// 退出保留启用意愿，停止监听并解除本实例接管。调用方在退出阶段等待收尾。
    pub fn shutdown(&self) -> ServiceResult<()> {
        if !self.closed.swap(true, Ordering::AcqRel) {
            self.server.usage.changed.notify_waiters();
        }
        // 首次收尾即停止监听。若客户端文件暂时无法写入，保留快照允许再次归还。
        TASKS.block_on(async {
            let _guard = self.changes.lock().await;
            let result = reconcile(
                &self.directory,
                &self.settings,
                self.server.status().port,
                None,
            );
            self.server.shutdown().await;
            result.map(|_| ()).map_err(Into::into)
        })
    }
}

#[cfg(test)]
mod tests;
