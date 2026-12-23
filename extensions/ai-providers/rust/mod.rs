#[cfg(test)]
mod tests;
mod usage;

use crate::ai::ProviderDefinition;
use crate::runtime::storage::{
    check_version, credential_prefix, read_json, write_json, JsonVersion,
};
use crate::runtime::{lock_or_recover, run, ServiceError, ServiceResult};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use usage::{deepseek, zhipu};

#[derive(Serialize, Deserialize)]
struct Snapshot {
    providers: Vec<ProviderDefinition>,
}

fn validate(providers: &[ProviderDefinition]) -> ServiceResult<()> {
    let prefix = credential_prefix();
    let mut ids = HashSet::new();
    for (index, p) in providers.iter().enumerate() {
        let invalid = |child| ServiceError::InvalidRecord {
            index: index as u64,
            child,
        };
        if p.id.is_empty() || !ids.insert(&p.id) || p.keys.is_empty() {
            return Err(invalid(None));
        }
        for (i, key) in p.keys.iter().enumerate() {
            if key.id.is_empty()
                || !ids.insert(&key.id)
                || (!key.api_key.is_empty()
                    && !key
                        .api_key
                        .strip_prefix(&prefix)
                        .is_some_and(|id| uuid::Uuid::try_parse(id).is_ok()))
            {
                return Err(invalid(Some(i as u64)));
            }
        }
        p.endpoints()?;
    }
    Ok(())
}

#[derive(uniffi::Object)]
pub struct ProviderStore {
    path: PathBuf,
    baseline: Mutex<JsonVersion>,
}

#[uniffi::export]
impl ProviderStore {
    #[uniffi::constructor]
    pub fn new(directory: String) -> Self {
        Self {
            path: PathBuf::from(directory).join("config.json"),
            baseline: Mutex::new(None),
        }
    }
    pub fn load(&self) -> ServiceResult<Vec<ProviderDefinition>> {
        let mut baseline = lock_or_recover(&self.baseline);
        let (snapshot, version) = read_json::<Snapshot>(&self.path)?;
        *baseline = version;
        Ok(snapshot.map_or_else(Vec::new, |s| s.providers))
    }
    pub fn save(&self, providers: Vec<ProviderDefinition>) -> ServiceResult<()> {
        validate(&providers)?;
        let mut baseline = lock_or_recover(&self.baseline);
        *baseline = write_json(&self.path, &Snapshot { providers }, &baseline)?;
        Ok(())
    }
    // 保留原配置的未知字段，只替换经本次读取确认过的密钥。
    pub fn migrate(&self, providers: Vec<ProviderDefinition>) -> ServiceResult<()> {
        validate(&providers)?;
        let mut baseline = lock_or_recover(&self.baseline);
        let (raw, version) = read_json::<serde_json::Value>(&self.path)?;
        check_version(&baseline, &version)?;
        let mut raw = raw.ok_or(ServiceError::ConfigChanged { version: None })?;
        let mut original: Snapshot = serde_json::from_value(raw.clone())?;
        for (i, (old, new)) in original.providers.iter_mut().zip(&providers).enumerate() {
            for (j, (key, next)) in old.keys.iter_mut().zip(&new.keys).enumerate() {
                key.api_key.clone_from(&next.api_key);
                raw["providers"][i]["keys"][j]["apiKey"] = next.api_key.clone().into();
            }
        }
        if original.providers != providers {
            return Err(ServiceError::ConfigChanged { version });
        }
        *baseline = write_json(&self.path, &raw, &baseline)?;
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
