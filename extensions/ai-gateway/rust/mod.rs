//! 监听、路由热替换与客户端接线在同一条串行路径。路径和端口由装配方给出。
mod cc_settings;
mod guard;
mod normalize;
mod server;
mod state;
mod usage;

use crate::ai::{ProviderDefinition, ProviderEndpoints};
use crate::launcher::Ticket;
use crate::runtime::storage::{check_version, read_json, write_json, JsonVersion};
use crate::runtime::{blocking, ServiceResult, TASKS};
use cc_settings::{CcApplyPayload, CcPickerRow};
use normalize::norm_model;
use serde::{Deserialize, Serialize};
use server::{Gateway, GatewayKey, GatewayRoute, Protocol, RouteError, Routes};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use tokio::sync::Mutex;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct GatewayAlias {
    pub provider_id: String,
    pub model: String,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct GatewayOptions {
    pub enabled: bool,
    pub cc_takeover: bool,
    pub cc_context: String,
    pub sonnet: Option<GatewayAlias>,
    pub opus: Option<GatewayAlias>,
    pub haiku: Option<GatewayAlias>,
}

#[derive(uniffi::Enum)]
pub enum GatewayResolution {
    Reload { version: Option<Vec<u8>> },
    Overwrite { version: Option<Vec<u8>> },
}

#[derive(Default)]
struct SavedOptions {
    options: GatewayOptions,
    version: JsonVersion,
}

impl SavedOptions {
    fn read(path: &Path) -> ServiceResult<Self> {
        let (options, version) = read_json(path)?;
        Ok(Self {
            options: options.unwrap_or_else(|| GatewayOptions {
                cc_context: "1m".into(),
                ..Default::default()
            }),
            version,
        })
    }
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

fn routes(providers: Vec<ProviderDefinition>) -> Result<Routes, String> {
    let mut active = Vec::new();
    for provider in providers {
        let mut keys: Vec<GatewayKey> = provider
            .keys
            .iter()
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
            .filter(|m| !norm_model(m).is_empty())
            .collect();
        if keys.is_empty() || models.is_empty() {
            continue;
        }
        for key in &mut keys {
            if key.label.is_empty() {
                key.label = "Key".into()
            }
        }
        let endpoints = provider.endpoints()?;
        if endpoints == ProviderEndpoints::default() {
            continue;
        }
        let name = if provider.name.trim().is_empty() {
            endpoints
                .chat
                .as_ref()
                .and_then(|url| url.host_str())
                .unwrap_or("AI")
                .trim_matches(['[', ']'])
                .to_owned()
        } else {
            provider.name
        };
        active.push(GatewayRoute {
            provider_id: provider.id,
            name,
            endpoints,
            keys,
            models,
        });
    }
    Ok(active.into())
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
pub fn gateway_model_label(model: &str) -> String {
    norm_model(model).to_owned()
}

#[uniffi::export]
pub fn gateway_models(providers: Vec<ProviderDefinition>) -> ServiceResult<Vec<GatewayModel>> {
    let routes = routes(providers)?;
    Ok(routes
        .models()
        .map(|(id, route, model)| GatewayModel {
            label: gateway_model_label(model),
            alias: GatewayAlias {
                provider_id: route.provider_id.clone(),
                model: model.to_owned(),
            },
            provider: route.name.clone(),
            anthropic: routes.resolve(Protocol::Anthropic, model) == Ok(id),
        })
        .collect())
}

fn client_payload(
    routes: &Routes,
    opts: &mut GatewayOptions,
    port: u16,
) -> Result<Option<CcApplyPayload>, String> {
    if !opts.enabled || !opts.cc_takeover {
        return Ok(None);
    }
    let protocol = Protocol::Anthropic;
    let models: Vec<_> = routes.available(protocol).collect();
    // 只有已选档位冲突或所有候选都冲突时才暂停。其余重名项不进入选择器。
    let conflict = |name: &str| routes.resolve(protocol, name) == Err(RouteError::Conflict);
    let blocked = if models.is_empty() {
        routes
            .models()
            .map(|(_, _, model)| model)
            .find(|m| conflict(m))
    } else {
        [&opts.sonnet, &opts.opus, &opts.haiku]
            .into_iter()
            .flatten()
            .map(|sel| sel.model.as_str())
            .find(|m| conflict(m))
    };
    if let Some(model) = blocked {
        return Err(format!(
            "模型 {} 在多个提供商中重名，已暂停同步",
            norm_model(model)
        ));
    }
    let Some(&(first, model)) = models.first() else {
        return Ok(None);
    };

    let long = opts.cc_context == "1m";
    let name = |label: &str| {
        if long {
            format!("{label}[1m]")
        } else {
            label.to_owned()
        }
    };
    // 只补齐缺失档位。已选提供商下线时保留选择，不借用另一家的同名模型。
    let tier = |slot: &mut Option<GatewayAlias>| {
        let sel = slot.get_or_insert_with(|| GatewayAlias {
            provider_id: first.provider_id.clone(),
            model: model.to_owned(),
        });
        let label = norm_model(&sel.model);
        if models
            .iter()
            .any(|(route, raw)| route.provider_id == sel.provider_id && norm_model(raw) == label)
        {
            name(label)
        } else {
            String::new()
        }
    };
    Ok(Some(CcApplyPayload {
        port,
        sonnet_model: tier(&mut opts.sonnet),
        opus_model: tier(&mut opts.opus),
        haiku_model: tier(&mut opts.haiku),
        picker_rows: models
            .into_iter()
            .map(|(_, raw)| {
                let label = norm_model(raw);
                CcPickerRow {
                    model: name(label),
                    label: label.into(),
                }
            })
            .collect(),
    }))
}

#[derive(uniffi::Object)]
pub struct GatewayService {
    server: Arc<Gateway>,
    directory: PathBuf,
    settings: PathBuf,
    changes: Mutex<SavedOptions>,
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
            changes: Mutex::default(),
            closed: AtomicBool::new(false),
        }
    }

    pub fn options(&self) -> ServiceResult<GatewayOptions> {
        let mut saved = self
            .changes
            .try_lock()
            .map_err(|_| "网关正在更新".to_owned())?;
        *saved = SavedOptions::read(&self.directory.join("config.json"))?;
        Ok(saved.options.clone())
    }

    pub async fn configure(
        self: Arc<Self>,
        mut options: GatewayOptions,
        providers: Vec<ProviderDefinition>,
        resolution: Option<GatewayResolution>,
    ) -> ServiceResult<GatewayReport> {
        TASKS
            .spawn(async move {
                let mut saved = self.changes.lock().await;
                if self.closed.load(Ordering::Acquire) {
                    return Err("网关已停止".to_owned().into());
                }
                let file = self.directory.join("config.json");
                let reload = if let Some(GatewayResolution::Reload { version }) = &resolution {
                    let path = file.clone();
                    let disk = tokio::task::spawn_blocking(move || SavedOptions::read(&path))
                        .await
                        .map_err(|e| e.to_string())??;
                    check_version(version, &disk.version)?;
                    options = disk.options.clone();
                    Some(disk)
                } else {
                    None
                };
                // 关闭时丢弃所有路由与密钥。冷启动从提供商快照重建，无需第二份凭据。
                // 恢复配置后可能尚未补录密钥。保留接管文件，其他可用路由仍正常更新。
                let missing_keys = options.enabled
                    && options.cc_takeover
                    && providers.iter().any(|p| {
                        !p.anthropic_endpoint.trim().is_empty()
                            && !p.models.is_empty()
                            && p.keys.iter().all(|k| k.api_key.trim().is_empty())
                    });
                let routes = if options.enabled {
                    routes(providers)?
                } else {
                    Routes::default()
                };
                let payload = if missing_keys {
                    Err("请在 AI 提供商中重新填写密钥".to_string())
                } else {
                    client_payload(&routes, &mut options, self.server.status().port)
                };
                // 必须先补齐档位。纯路由同步仍更新监听和客户端，但不改写网关配置。
                let baseline = reload.as_ref().unwrap_or(&saved);
                if options != baseline.options {
                    let expected = match resolution {
                        Some(GatewayResolution::Overwrite { version }) => version,
                        _ => baseline.version.clone(),
                    };
                    let next = options.clone();
                    let version =
                        tokio::task::spawn_blocking(move || write_json(&file, &next, &expected))
                            .await
                            .map_err(|e| e.to_string())??;
                    *saved = SavedOptions {
                        options: options.clone(),
                        version,
                    };
                } else if let Some(disk) = reload {
                    *saved = disk;
                }
                self.server
                    .update(options.enabled, routes, &self.directory)
                    .await?;
                let status = self.server.status();
                let payload = if missing_keys || (status.running && status.bind_error.is_none()) {
                    payload
                } else {
                    Ok(None)
                };
                let (dir, client) = (self.directory.clone(), self.settings.clone());
                let (managed, failure) = tokio::task::spawn_blocking(move || {
                    match payload.and_then(|p| reconcile(&dir, &client, status.port, p)) {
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
            .map_err(|e| e.to_string())?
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
    pub async fn shutdown(&self) -> ServiceResult<()> {
        if !self.closed.swap(true, Ordering::AcqRel) {
            self.server.usage.changed.notify_waiters();
        }
        // 首次收尾即停止监听。若客户端文件暂时无法写入，保留快照允许再次归还。
        let _guard = self.changes.lock().await;
        let directory = self.directory.clone();
        let settings = self.settings.clone();
        let port = self.server.status().port;
        let result = blocking(move || reconcile(&directory, &settings, port, None)).await;
        self.server.shutdown().await;
        result.map(|_| ())
    }
}

#[cfg(test)]
mod tests;
