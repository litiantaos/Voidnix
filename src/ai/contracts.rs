//! 提供商配置快照。网关消费全量路由，模型调用只取得本次请求的凭据。
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, uniffi::Record, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderKey {
    pub id: String,
    pub label: String,
    pub api_key: String,
}

#[derive(Clone, Serialize, Deserialize, uniffi::Record, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDefinition {
    pub id: String,
    pub name: String,
    pub chat_endpoint: String,
    #[serde(default)]
    pub responses_endpoint: String,
    #[serde(default)]
    pub anthropic_endpoint: String,
    pub models: Vec<String>,
    pub keys: Vec<ProviderKey>,
    #[serde(default)]
    pub usage_kind: String,
}
