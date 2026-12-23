//! 从同一次私有文件读取建立 JSON 比较依据。None 只表示文件不存在。
use super::atomic::{publish, read_optional};
use crate::runtime::{ServiceError, ServiceResult};
use serde::{de::DeserializeOwned, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

pub(crate) type JsonVersion = Option<Vec<u8>>;

// 包含未建模的字段。仅排版和对象键序变化不算外部修改。
fn digest(text: &str) -> ServiceResult<Vec<u8>> {
    let mut json: serde_json::Value = serde_json::from_str(text)?;
    json.sort_all_objects();
    Ok(Sha256::digest(serde_json::to_vec(&json)?).to_vec())
}

pub(crate) fn read_json<T: DeserializeOwned>(
    path: &Path,
) -> ServiceResult<(Option<T>, JsonVersion)> {
    parse(read_optional(path)?.as_deref())
}

// 直接从原文解码业务字段，避免 Value 合并重复键后掩盖错误。
fn parse<T: DeserializeOwned>(text: Option<&str>) -> ServiceResult<(Option<T>, JsonVersion)> {
    match text {
        Some(text) => Ok((Some(serde_json::from_str(text)?), Some(digest(text)?))),
        None => Ok((None, None)),
    }
}

pub(crate) fn check_version(expected: &JsonVersion, version: &JsonVersion) -> ServiceResult<()> {
    if expected == version {
        Ok(())
    } else {
        Err(ServiceError::ConfigChanged {
            version: version.clone(),
        })
    }
}

pub(crate) fn write_json<T: Serialize + DeserializeOwned>(
    path: &Path,
    value: &T,
    expected: &JsonVersion,
) -> ServiceResult<JsonVersion> {
    let text = serde_json::to_string(value)?;
    let next = Some(digest(&text)?);
    let before = read_optional(path)?;
    let current = parse::<T>(before.as_deref())?.1;
    if current != next {
        check_version(expected, &current)?;
        publish(path, &text, expected.is_none(), || {
            let latest = read_optional(path)?;
            if latest == before {
                return Ok(());
            }
            check_version(expected, &parse::<T>(latest.as_deref())?.1)
        })?;
    }
    Ok(next)
}
