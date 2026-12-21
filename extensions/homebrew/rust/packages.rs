//! 读取本地安装清单和依赖图。只解码界面需要的字段。
use super::{valid_name, Brew};
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};
#[derive(uniffi::Record)]
pub struct InstalledPackage {
    pub name: String,
    /// "formula" | "cask"
    pub kind: String,
    pub desc: String,
    /// 当前已安装版本
    pub version: String,
    /// 最新可用版本（空 = 已是最新）
    pub new_version: String,
}
#[derive(uniffi::Record)]
pub struct BrewStatus {
    pub version: String,
    pub packages: Vec<InstalledPackage>,
    pub has_update: bool,
    /// 元数据陈旧且后台刷新已启动或进行中。
    pub refreshing: bool,
}

#[derive(uniffi::Record)]
pub struct BrewService {
    pub name: String,
    pub status: String,
}

#[derive(uniffi::Record, Clone)]
pub struct PackageSummary {
    pub name: String,
    pub version: String,
    pub desc: String,
}

#[derive(uniffi::Record)]
pub struct BrewInfo {
    pub desc: String,
    pub deps: Vec<PackageSummary>,
    pub uses: Vec<PackageSummary>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Catalog {
    formulae: Vec<Formula>,
    casks: Vec<Cask>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Formula {
    name: String,
    desc: Option<String>,
    installed: Option<Vec<Release>>,
    versions: Option<Versions>,
}
#[derive(Deserialize)]
struct Versions {
    stable: Option<String>,
}
#[derive(Deserialize)]
struct Release {
    version: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default)]
struct Cask {
    token: String,
    desc: Option<String>,
    version: Option<String>,
    installed: Option<String>,
}

impl Catalog {
    fn read(json: &str) -> Self {
        if let Ok(catalog) = serde_json::from_str(json) {
            return catalog;
        }
        // 仅在第三方 tap 提供了异常字段时逐条恢复，正常清单一次解码即可。
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Partial<'a> {
            #[serde(borrow)]
            formulae: Vec<&'a serde_json::value::RawValue>,
            #[serde(borrow)]
            casks: Vec<&'a serde_json::value::RawValue>,
        }
        let partial: Partial<'_> = serde_json::from_str(json).unwrap_or_default();
        Self {
            formulae: partial
                .formulae
                .into_iter()
                .filter_map(|v| serde_json::from_str(v.get()).ok())
                .collect(),
            casks: partial
                .casks
                .into_iter()
                .filter_map(|v| serde_json::from_str(v.get()).ok())
                .collect(),
        }
    }
}

fn parse_installed(json: &str) -> Vec<InstalledPackage> {
    let Catalog { formulae, casks } = Catalog::read(json);
    let mut all = Vec::with_capacity(formulae.len() + casks.len());
    for p in formulae.into_iter().filter(|p| !p.name.is_empty()) {
        all.push(InstalledPackage {
            name: p.name,
            kind: "formula".into(),
            desc: p.desc.unwrap_or_default(),
            version: p
                .installed
                .and_then(|v| v.into_iter().next())
                .and_then(|r| r.version)
                .unwrap_or_default(),
            new_version: String::new(),
        })
    }
    all.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let start = all.len();
    for p in casks.into_iter().filter(|p| !p.token.is_empty()) {
        all.push(InstalledPackage {
            name: p.token,
            kind: "cask".into(),
            desc: p.desc.unwrap_or_default(),
            version: p.installed.unwrap_or_default(),
            new_version: String::new(),
        })
    }
    all[start..].sort_unstable_by(|a, b| a.name.cmp(&b.name));
    all
}
fn summaries(json: &str) -> HashMap<String, PackageSummary> {
    let Catalog { formulae, casks } = Catalog::read(json);
    let mut result = HashMap::new();
    for p in formulae.into_iter().filter(|p| !p.name.is_empty()) {
        result.insert(
            p.name.clone(),
            PackageSummary {
                name: p.name,
                desc: p.desc.unwrap_or_default(),
                version: p.versions.and_then(|v| v.stable).unwrap_or_default(),
            },
        );
    }
    for p in casks.into_iter().filter(|p| !p.token.is_empty()) {
        result
            .entry(p.token.clone())
            .or_insert_with(|| PackageSummary {
                name: p.token,
                desc: p.desc.unwrap_or_default(),
                version: p.version.unwrap_or_default(),
            });
    }
    result
}

/// 解析 brew outdated --json=v2 输出 → name → (installed, current) 映射。
/// 第三方 tap formula 的 name 是全限定名（如 `user/tap/pkg`），归一化为短名（`pkg`），
/// 与 `brew info --installed` 的 name 字段一致。
fn parse_outdated(json: &str) -> HashMap<String, (String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return HashMap::new();
    };
    let mut result = HashMap::new();
    for section in ["formulae", "casks"] {
        let Some(arr) = v.get(section).and_then(|v| v.as_array()) else {
            continue;
        };
        for item in arr {
            let name = item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let installed = item
                .get("installed_versions")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            let current = item
                .get("current_version")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            // 归一化：`user/tap/pkg` → `pkg`（核心 formula/cask 无 `/` 不受影响）
            let short = name.rsplit('/').next().unwrap_or(name);
            result.insert(short.to_string(), (installed, current));
        }
    }
    result
}

fn names(output: String) -> Vec<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|name| valid_name(name))
        .map(str::to_owned)
        .collect()
}

impl Brew {
    async fn read(&self, args: &[&str]) -> Result<String, String> {
        let output =
            tokio::time::timeout(Duration::from_secs(45), self.command().args(args).output())
                .await
                .map_err(|_| "Homebrew 查询超时".to_string())?
                .map_err(|e| e.to_string())?;
        if !output.status.success() {
            let reason = String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(240)
                .collect::<String>();
            return Err(if reason.is_empty() {
                "Homebrew 查询失败".to_owned()
            } else {
                reason
            });
        }
        String::from_utf8(output.stdout).map_err(|e| e.to_string())
    }
    pub async fn status(&self) -> Result<BrewStatus, String> {
        let (version, packages, outdated) = tokio::join!(
            self.read(&["--version"]),
            async {
                self.read(&["info", "--json=v2", "--installed"])
                    .await
                    .map(|s| parse_installed(&s))
            },
            async {
                self.read(&["outdated", "--json=v2"])
                    .await
                    .map(|s| parse_outdated(&s))
                    .unwrap_or_default()
            }
        );
        let version = version?
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .trim_start_matches("Homebrew ")
            .to_owned();
        let mut packages = packages?;
        for p in &mut packages {
            if let Some((_, v)) = outdated.get(&p.name) {
                p.new_version.clone_from(v)
            }
        }
        Ok(BrewStatus {
            version,
            packages,
            has_update: !outdated.is_empty(),
            refreshing: self.stale(),
        })
    }
    pub async fn services(&self) -> Result<Vec<BrewService>, String> {
        let list = self.read(&["services", "list"]).await?;
        Ok(list
            .lines()
            .skip(1)
            .filter_map(|line| {
                let mut parts = line.split_whitespace();
                let name = parts.next()?;
                if !valid_name(name) {
                    return None;
                }
                Some(BrewService {
                    name: name.into(),
                    status: parts.next().unwrap_or("unknown").into(),
                })
            })
            .collect())
    }
    pub async fn info(&self, name: &str) -> Result<BrewInfo, String> {
        if !valid_name(name) {
            return Err("无效的软件包名".into());
        }
        let (deps, uses, info) = tokio::join!(
            async { self.read(&["deps", name]).await },
            async { self.read(&["uses", "--installed", name]).await },
            async { self.read(&["info", "--json=v2", name]).await }
        );
        let (deps, uses) = (
            names(deps.unwrap_or_default()),
            names(uses.unwrap_or_default()),
        );
        let short = |s: &str| s.rsplit('/').next().unwrap_or_default().to_owned();
        let desc = summaries(&info?)
            .remove(&short(name))
            .map(|p| p.desc)
            .unwrap_or_default();
        let mut args = vec!["info", "--json=v2"];
        args.extend(deps.iter().chain(&uses).map(String::as_str));
        let map = if args.len() > 2 {
            summaries(&self.read(&args).await.unwrap_or_default())
        } else {
            HashMap::new()
        };
        let fill = |names: Vec<String>| {
            names
                .into_iter()
                .map(|name| {
                    let mut p = map
                        .get(&short(&name))
                        .cloned()
                        .unwrap_or_else(|| PackageSummary {
                            name: String::new(),
                            version: String::new(),
                            desc: String::new(),
                        });
                    p.name = name;
                    p
                })
                .collect()
        };
        Ok(BrewInfo {
            desc,
            deps: fill(deps),
            uses: fill(uses),
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    // ── parse_outdated ──

    #[test]
    fn parse_outdated_formula_and_cask() {
        let json = r#"{
            "formulae": [
                {"name": "git", "installed_versions": "2.40.0", "current_version": "2.43.0"},
                {"name": "curl", "installed_versions": "8.4.0", "current_version": "8.5.0"}
            ],
            "casks": [
                {"name": "firefox", "installed_versions": "120.0", "current_version": "121.0"}
            ]
        }"#;
        let map = parse_outdated(json);
        assert_eq!(map.get("git").unwrap(), &("2.40.0".into(), "2.43.0".into()));
        assert_eq!(map.get("curl").unwrap(), &("8.4.0".into(), "8.5.0".into()));
        assert_eq!(
            map.get("firefox").unwrap(),
            &("120.0".into(), "121.0".into())
        );
    }

    #[test]
    fn parse_outdated_empty_json() {
        let map = parse_outdated(r#"{"formulae":[],"casks":[]}"#);
        assert!(map.is_empty());
    }

    #[test]
    fn parse_outdated_invalid_json() {
        assert!(parse_outdated("not json").is_empty());
    }

    #[test]
    fn parse_outdated_skips_empty_name() {
        let json =
            r#"{"formulae":[{"name":"","installed_versions":"1.0","current_version":"2.0"}]}"#;
        assert!(parse_outdated(json).is_empty());
    }

    #[test]
    fn parse_outdated_normalizes_tap_full_name() {
        // 第三方 tap formula 的 name 是全限定名（user/tap/pkg），应归一化为短名
        let json = r#"{
            "formulae": [
                {"name": "anomalyco/tap/opencode", "installed_versions": "1.18.15", "current_version": "1.18.16"}
            ]
        }"#;
        let map = parse_outdated(json);
        assert_eq!(
            map.get("opencode").unwrap(),
            &("1.18.15".into(), "1.18.16".into())
        );
        // 全限定名不应残留在 map 中
        assert!(!map.contains_key("anomalyco/tap/opencode"));
    }

    // ── parse_summaries ──

    #[test]
    fn parse_summaries_formula() {
        let json = r#"{
            "formulae": [
                {"name": "git", "desc": "Distributed version control", "versions": {"stable": "2.43.0"}},
                {"name": "curl", "desc": "Get a file from HTTP", "versions": {"stable": "8.5.0"}}
            ]
        }"#;
        let map = summaries(json);
        let git = map.get("git").unwrap();
        assert_eq!(git.version, "2.43.0");
        assert_eq!(git.desc, "Distributed version control");
    }

    #[test]
    fn parse_summaries_cask_uses_token_and_version() {
        let json = r#"{
            "casks": [
                {"token": "firefox", "desc": "Web browser", "version": "121.0"}
            ]
        }"#;
        let map = summaries(json);
        let ff = map.get("firefox").unwrap();
        assert_eq!(ff.version, "121.0");
        assert_eq!(ff.desc, "Web browser");
    }

    #[test]
    fn parse_summaries_missing_desc_defaults_empty() {
        let json = r#"{"formulae":[{"name":"foo","versions":{"stable":"1.0"}}]}"#;
        let map = summaries(json);
        assert_eq!(map.get("foo").unwrap().desc, "");
    }

    #[test]
    fn parse_summaries_empty_name_skipped() {
        let json = r#"{"formulae":[{"name":"","desc":"x","versions":{"stable":"1.0"}}]}"#;
        let map = summaries(json);
        assert!(map.is_empty());
    }

    // ── parse_installed ──

    #[test]
    fn parse_installed_formula_and_cask() {
        let json = r#"{
            "formulae": [
                {"name": "git", "desc": "Distributed VCS", "versions": {"stable": "2.43.0"}, "installed": [{"version": "2.40.0"}]},
                {"name": "curl", "desc": "Get a file from HTTP", "versions": {"stable": "8.5.0"}, "installed": [{"version": "8.5.0"}]}
            ],
            "casks": [
                {"token": "firefox", "desc": "Web browser", "version": "121.0", "installed": "120.0"}
            ]
        }"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 3);
        // formulae 在前、各自按名排序
        assert_eq!(pkgs[0].name, "curl");
        assert_eq!(pkgs[0].kind, "formula");
        assert_eq!(pkgs[0].version, "8.5.0");
        assert_eq!(pkgs[1].name, "git");
        assert_eq!(pkgs[1].version, "2.40.0");
        assert_eq!(pkgs[1].desc, "Distributed VCS");
        // casks 在后
        assert_eq!(pkgs[2].name, "firefox");
        assert_eq!(pkgs[2].kind, "cask");
        assert_eq!(pkgs[2].version, "120.0");
    }

    #[test]
    fn malformed_package_does_not_hide_remainder() {
        let body = r#"{"formulae":[{"name":"a"},{"name":"bad","installed":false}],"casks":[{"token":"b"},false]}"#;
        let packages = parse_installed(body);
        assert_eq!(
            packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(summaries(body).len(), 2);
    }
    #[test]
    fn parse_installed_empty_json() {
        assert!(parse_installed(r#"{"formulae":[],"casks":[]}"#).is_empty());
    }

    #[test]
    fn parse_installed_invalid_json() {
        assert!(parse_installed("not json").is_empty());
    }

    #[test]
    fn parse_installed_missing_installed_defaults_empty() {
        let json = r#"{"formulae":[{"name":"foo","desc":"x"}]}"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].version, "");
    }

    #[test]
    fn parse_installed_cask_null_installed() {
        // 部分旧版 Homebrew cask 的 installed 字段可能为 null
        let json = r#"{"casks":[{"token":"firefox","desc":"Web browser","installed":null}]}"#;
        let pkgs = parse_installed(json);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].version, "");
    }
}
