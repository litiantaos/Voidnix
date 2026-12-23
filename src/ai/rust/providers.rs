//! 提供商配置快照。网关消费全量路由，模型调用只取得本次请求的凭据。
use reqwest::Url;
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

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderEndpoints {
    pub chat: Option<Url>,
    pub responses: Option<Url>,
    pub anthropic: Option<Url>,
}

impl ProviderDefinition {
    pub fn endpoints(&self) -> Result<ProviderEndpoints, String> {
        let parse = |value: &str| {
            (!value.trim().is_empty())
                .then(|| crate::http::validate_endpoint_url(value))
                .transpose()
        };
        Ok(ProviderEndpoints {
            chat: parse(&self.chat_endpoint)?,
            responses: parse(&self.responses_endpoint)?,
            anthropic: parse(&self.anthropic_endpoint)?,
        })
    }
}

pub const CHAT_PATH: &str = "/chat/completions";

/// 提供商可填基目录或完整端点。只拼接路径，保留原有转义和查询参数。
pub fn api_url(base: &Url, path: &str) -> Url {
    let mut url = base.clone();
    let root = base.path().trim_end_matches('/');
    if root.ends_with(path) {
        url.set_path(root);
    } else {
        url.set_path(&format!("{root}{path}"));
    }
    url
}
