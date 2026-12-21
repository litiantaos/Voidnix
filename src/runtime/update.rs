//! 只接受明确标注为原生版的当前架构产物。Swift 只接收版本、说明和验签成功的暂存路径。
use crate::{
    http,
    runtime::{
        run,
        work::{Reporter, WorkTask},
        ServiceResult,
    },
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::{collections::HashMap, io::Write, sync::Arc};

#[path = "update_archive.rs"]
mod archive;

const LIMIT: u64 = 512 * 1024 * 1024;
const INDEX_LIMIT: usize = 1024 * 1024;
const DOWNLOAD: &str = "https://github.com/litiantaos/Voidnix/releases/download/";

const PUBLIC_KEY: &str = include_str!("../../assets/update.pub");
pub(crate) const MANIFEST: &str =
    "https://github.com/litiantaos/Voidnix/releases/latest/download/native.json";

fn credentials(signature: &str) -> Result<(PublicKey, Signature), String> {
    #[cfg(feature = "fixtures")]
    let test_key = std::env::var("VOIDNIX_TEST_UPDATE_PUB").ok();
    let key = PUBLIC_KEY;
    #[cfg(feature = "fixtures")]
    let key = test_key.as_deref().unwrap_or(key);
    Ok((
        PublicKey::decode(key).map_err(|e| e.to_string())?,
        Signature::decode(&decode(signature)?).map_err(|e| e.to_string())?,
    ))
}

async fn index(url: String) -> Result<String, String> {
    #[cfg(feature = "fixtures")]
    let url = if std::env::var_os("VOIDNIX_TEST_UPDATE_PUB").is_some() {
        http::fixture_url("native.json")?
    } else {
        return http::get_text(url).await;
    };
    let mut response = http::stream_client()
        .get(url)
        .timeout(std::time::Duration::from_secs(15))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    if response
        .content_length()
        .is_some_and(|len| len > INDEX_LIMIT as u64)
    {
        return Err("更新信息过大".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        if bytes.len() + chunk.len() > INDEX_LIMIT {
            return Err("更新信息过大".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map_err(|_| "更新信息编码无效".into())
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    #[serde(default)]
    notes: String,
    platforms: HashMap<String, Artifact>,
}
#[derive(Deserialize)]
struct Artifact {
    url: String,
    signature: String,
}

#[derive(uniffi::Object)]
pub struct NativeRelease {
    version: String,
    notes: String,
    artifact: Artifact,
}

fn decode(value: &str) -> Result<String, String> {
    String::from_utf8(STANDARD.decode(value.trim()).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}
fn parse(current: &str, body: &str) -> Result<Option<Arc<NativeRelease>>, String> {
    if body.len() > INDEX_LIMIT {
        return Err("更新信息过大".into());
    }
    let mut manifest: Manifest = serde_json::from_str(body).map_err(|e| e.to_string())?;
    let version = Version::parse(&manifest.version).map_err(|e| e.to_string())?;
    if !version
        .cmp_precedence(&Version::parse(current).map_err(|e| e.to_string())?)
        .is_gt()
    {
        return Ok(None);
    }
    let key = format!("darwin-{}-native", std::env::consts::ARCH);
    let Some(artifact) = manifest.platforms.remove(&key) else {
        return Ok(None);
    };
    if artifact.url != format!("{DOWNLOAD}v{version}/Voidnix-{version}-{key}.app.tar.gz") {
        return Err("更新包来源与当前版本不符".into());
    }
    Signature::decode(&decode(&artifact.signature)?).map_err(|e| e.to_string())?;
    Ok(Some(Arc::new(NativeRelease {
        version: version.to_string(),
        notes: manifest.notes,
        artifact,
    })))
}

#[uniffi::export]
pub async fn check_native_release(current: String) -> ServiceResult<Option<Arc<NativeRelease>>> {
    run(async move {
        let body = index(MANIFEST.to_owned()).await?;
        parse(&current, &body)
    })
    .await
}

#[uniffi::export]
impl NativeRelease {
    pub fn version(&self) -> String {
        self.version.clone()
    }
    pub fn notes(&self) -> String {
        self.notes.clone()
    }
    pub async fn unpack(&self, package: String, directory: String) -> ServiceResult<()> {
        let signature = self.artifact.signature.clone();
        crate::runtime::blocking(move || {
            archive::unpack(package.as_ref(), directory.as_ref(), &signature)
        })
        .await
    }
    pub fn download(self: Arc<Self>, directory: String) -> Arc<WorkTask> {
        WorkTask::start(move |report| async move {
            tokio::select! {
                _=report.cancel.cancelled()=>Err("已取消".into()),
                result=self.stage(&directory,&report)=>result
            }
        })
    }
}
impl NativeRelease {
    async fn stage(&self, dir: &str, report: &Reporter) -> Result<(), String> {
        let (key, signature) = credentials(&self.artifact.signature)?;
        let mut verify = key.verify_stream(&signature).map_err(|e| e.to_string())?;
        #[cfg(feature = "fixtures")]
        let url = http::fixture_url("archive")?;
        #[cfg(not(feature = "fixtures"))]
        let url = &self.artifact.url;
        let mut response = http::stream_client()
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| e.to_string())?;
        let total = response.content_length().filter(|n| *n > 0);
        if total.is_some_and(|n| n > LIMIT) {
            return Err("更新包过大".into());
        }
        let mut out = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
        let mut bytes = 0_u64;
        let mut next = 0;
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            bytes += chunk.len() as u64;
            if bytes > LIMIT {
                return Err("更新包过大".into());
            }
            verify.update(&chunk);
            out.write_all(&chunk).map_err(|e| e.to_string())?;
            if bytes >= next {
                report.progress(total.map(|n| bytes as f64 / n as f64), bytes.to_string());
                next = bytes + 128 * 1024;
            }
        }
        if bytes == 0 || total.is_some_and(|n| n != bytes) {
            return Err("更新包不完整".into());
        }
        verify
            .finalize()
            .map_err(|e| format!("更新签名无效: {e}"))?;
        out.as_file().sync_all().map_err(|e| e.to_string())?;
        let (_, path) = out.keep().map_err(|e| e.to_string())?;
        report.output(path.to_string_lossy().into_owned());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn configured_public_key_is_readable() {
        assert!(PublicKey::decode(PUBLIC_KEY).is_ok());
    }
    #[test]
    fn ignore_other_platforms() {
        for version in ["1.3.0", "1.2.0", "1.2.1-beta.3"] {
            let data = serde_json::json!({"version":version,"platforms":{"other-platform":{"url":"unused","signature":""}}});
            assert!(parse("1.2.1", &data.to_string()).unwrap().is_none());
        }
    }
    #[test]
    fn manifest_version_is_a_semver_not_a_git_tag() {
        assert!(parse("1.2.1", r#"{"version":"v1.3.0","platforms":{}}"#).is_err());
    }
    #[test]
    fn skip_older_or_build_only_changes() {
        for version in ["1.0.1+build2", "1.0.1-alpha.1", "1.0.0"] {
            let key = format!("darwin-{}-native", std::env::consts::ARCH);
            let body = serde_json::json!({"version":version,"platforms":{(key):{"url":"invalid","signature":""}}});
            assert!(parse("1.0.1", &body.to_string()).unwrap().is_none());
        }
        assert!(parse("1.0.0", &" ".repeat(INDEX_LIMIT + 1)).is_err());
    }
    #[test]
    fn reject_untrusted_or_unsigned_packages() {
        let key = format!("darwin-{}-native", std::env::consts::ARCH);
        for url in [
            "https://example.org/a.app.tar.gz",
            "https://github.com/litiantaos/Voidnix/releases/download/v1.5.0/demo.app.tar.gz",
        ] {
            let data = serde_json::json!({"version":"1.5.0","platforms":{(key.clone()):{"url":url,"signature":"ZmFrZQ=="}}});
            assert!(parse("1.2.1", &data.to_string()).is_err());
        }
    }
}
