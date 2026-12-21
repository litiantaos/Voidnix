mod usage;

use crate::ai::ProviderDefinition;
use crate::runtime::{run, storage::atomic_write, ServiceResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use usage::{deepseek, zhipu};

#[derive(Serialize, Deserialize)]
struct Snapshot {
    providers: Vec<ProviderDefinition>,
}

#[derive(uniffi::Object)]
pub struct ProviderStore {
    path: PathBuf,
}

#[uniffi::export]
impl ProviderStore {
    #[uniffi::constructor]
    pub fn new(directory: String) -> Self {
        Self {
            path: PathBuf::from(directory).join("config.json"),
        }
    }
    pub fn load(&self) -> ServiceResult<Vec<ProviderDefinition>> {
        match crate::runtime::storage::read_private(&self.path) {
            Ok(data) => Ok(serde_json::from_str::<Snapshot>(&data)?.providers),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
            Err(e) => Err(e.into()),
        }
    }
    pub fn save(&self, providers: Vec<ProviderDefinition>) -> ServiceResult<()> {
        let mut ids = HashSet::new();
        for p in &providers {
            if p.id.is_empty() || !ids.insert(&p.id) || p.keys.is_empty() {
                return Err("提供商标识重复或缺少 Key".to_string().into());
            }
            for key in &p.keys {
                if key.id.is_empty() || !ids.insert(&key.id) {
                    return Err("Key 标识重复".to_string().into());
                }
            }
            for endpoint in [
                &p.chat_endpoint,
                &p.responses_endpoint,
                &p.anthropic_endpoint,
            ] {
                if !endpoint.trim().is_empty() {
                    crate::http::validate_endpoint_url(endpoint)?;
                }
            }
        }
        atomic_write(&self.path, &serde_json::to_string(&Snapshot { providers })?)?;
        Ok(())
    }
    pub async fn balance(
        &self,
        api_key: String,
        endpoint: String,
    ) -> ServiceResult<deepseek::DeepseekBalanceResult> {
        run(deepseek::query(api_key, endpoint)).await
    }
    pub async fn quota(&self, api_key: String) -> ServiceResult<zhipu::ZhipuQuotaResult> {
        run(zhipu::query(api_key)).await
    }
}
