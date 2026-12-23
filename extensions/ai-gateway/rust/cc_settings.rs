//! Claude Code 接管只修改白名单内的字段。原值缺失时记录中不含该键，显式 null 原样保留。
use crate::runtime::storage::{commit, FileEdit};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const BASE_URL: &str = "/env/ANTHROPIC_BASE_URL";
const TOKEN: &str = "/env/ANTHROPIC_AUTH_TOKEN";
const SONNET: &str = "/env/ANTHROPIC_DEFAULT_SONNET_MODEL";
const OPUS: &str = "/env/ANTHROPIC_DEFAULT_OPUS_MODEL";
const HAIKU: &str = "/env/ANTHROPIC_DEFAULT_HAIKU_MODEL";
const AUTO_MODE: &str = "/env/CLAUDE_CODE_AUTO_MODE_SERVER";
const PICKER: &str = "/modelPicker";
const OWNED: &[&str] = &[
    "/apiKeyHelper",
    "/env/ANTHROPIC_API_KEY",
    BASE_URL,
    TOKEN,
    SONNET,
    OPUS,
    HAIKU,
    AUTO_MODE,
    PICKER,
];
const PLACEHOLDER_TOKEN: &str = "voidnix-claude-code";
const LOCAL: &str = "http://127.0.0.1:";

#[derive(Serialize)]
pub(super) struct CcPickerRow {
    pub model: String,
    pub label: String,
}

pub(super) struct CcApplyPayload {
    pub port: u16,
    pub sonnet_model: String,
    pub opus_model: String,
    pub haiku_model: String,
    pub picker_rows: Vec<CcPickerRow>,
}

type Fields = Map<String, Value>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Takeover {
    had_env: bool,
    original: Fields,
    applied: Fields,
}

fn backup_file(dir: &Path) -> PathBuf {
    dir.join("cc-backup.json")
}

pub(super) fn backup_exists(dir: &Path) -> bool {
    backup_file(dir).symlink_metadata().is_ok()
}

fn settings_json(raw: Option<&str>) -> Result<Value, String> {
    let Some(text) = raw else {
        return Ok(json!({}));
    };
    let root: Value =
        serde_json::from_str(text).map_err(|e| format!("settings.json 非合法 JSON: {e}"))?;
    if !root.is_object() || root.get("env").is_some_and(|v| !v.is_object()) {
        return Err("settings.json 顶层和 env 必须是对象，未改写配置".into());
    }
    Ok(root)
}

fn owned(root: &Value) -> Fields {
    OWNED
        .iter()
        .filter_map(|&path| Some((path.to_owned(), root.pointer(path)?.clone())))
        .collect()
}

fn managed_port(root: &Value) -> Option<u16> {
    if root.pointer(TOKEN)?.as_str()? != PLACEHOLDER_TOKEN {
        return None;
    }
    root.pointer(BASE_URL)?
        .as_str()?
        .strip_prefix(LOCAL)?
        .parse()
        .ok()
}

fn build_picker(rows: &[CcPickerRow]) -> Value {
    json!({"options": rows, "replaceBuiltInOptions": true})
}

fn connection(port: u16) -> Fields {
    Fields::from_iter([
        (BASE_URL.into(), json!(format!("{LOCAL}{port}"))),
        (TOKEN.into(), json!(PLACEHOLDER_TOKEN)),
        // 网关处理本地分类，不请求客户端的服务端分类器。
        (AUTO_MODE.into(), json!("0")),
    ])
}

fn desired(payload: &CcApplyPayload) -> Fields {
    let mut fields = connection(payload.port);
    for (path, model) in [
        (SONNET, &payload.sonnet_model),
        (OPUS, &payload.opus_model),
        (HAIKU, &payload.haiku_model),
    ] {
        let model = model.trim();
        if !model.is_empty() {
            fields.insert(path.into(), json!(model));
        }
    }
    if !payload.picker_rows.is_empty() {
        fields.insert(PICKER.into(), build_picker(&payload.picker_rows));
    }
    fields
}

fn encode(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|s| s + "\n")
        .map_err(|e| e.to_string())
}

impl Takeover {
    fn decode(raw: &str, port: u16) -> Result<Self, String> {
        const INVALID: &str = "Claude Code 接管记录无效，已保留原文件";
        let record: Self = serde_json::from_str(raw).map_err(|_| INVALID)?;
        if connection(port)
            .iter()
            .any(|(key, value)| record.applied.get(key) != Some(value))
            || record
                .original
                .keys()
                .chain(record.applied.keys())
                .any(|key| !OWNED.contains(&key.as_str()))
        {
            return Err(INVALID.into());
        }
        Ok(record)
    }
}

// 只改动仍与上次写入一致的键，未托管字段留在原对象内。
fn patch(root: &mut Value, expected: &Fields, target: &Fields) {
    for &path in OWNED {
        if root.pointer(path) != expected.get(path) || expected.get(path) == target.get(path) {
            continue;
        }
        let (parent, key) = path.rsplit_once('/').unwrap();
        let object = root.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        if let Some(value) = target.get(path) {
            object.insert(key.into(), value.clone());
        } else {
            object.remove(key);
        }
    }
}

pub(super) fn apply_at(
    settings: &Path,
    dir: &Path,
    payload: &CcApplyPayload,
) -> Result<(), String> {
    let mut file = FileEdit::open(settings)?;
    let mut root = settings_json(file.before.as_deref())?;
    let port = managed_port(&root);
    if port.is_some_and(|p| p != payload.port) {
        return Err("Claude Code 已连接到另一个 Voidnix 网关，请先解除接管".into());
    }

    let mut record = FileEdit::open(backup_file(dir))?;
    let mut changes = Vec::new();
    let current = owned(&root);
    let applied = desired(payload);
    let (had_env, original) = if let Some(text) = &record.before {
        let active = Takeover::decode(text, payload.port)?;
        if current != active.applied {
            return Err("托管字段已在外部更改，本次未同步客户端配置".into());
        }
        if current == applied {
            return Ok(());
        }
        (active.had_env, active.original)
    } else {
        let mut original = current.clone();
        let mut had_env = root.get("env").is_some();
        if port.is_some() {
            // 只有端点与占位凭证能确认是本网关的残留，其他值不推测。
            original.remove(BASE_URL);
            original.remove(TOKEN);
            had_env = false;
        } else if file.before.is_some() {
            let mut raw = FileEdit::open(settings.with_extension("json.voidnix-bak"))?;
            if raw.before.is_none() {
                raw.after = file.before.clone();
                changes.push(raw);
            }
        }
        (had_env, original)
    };
    if current != applied {
        if root.get("env").is_none() {
            root["env"] = json!({});
        }
        patch(&mut root, &current, &applied);
        file.after = Some(encode(&root)?);
    }
    record.after = Some(encode(&Takeover {
        had_env,
        original,
        applied,
    })?);
    changes.extend([record, file]);
    commit(&changes)
}

pub(super) fn remove_at(settings: &Path, dir: &Path, my_port: u16) -> Result<(), String> {
    let mut record = FileEdit::open(backup_file(dir))?;
    let Some(text) = record.before.as_deref() else {
        return Ok(());
    };
    let takeover = Takeover::decode(text, my_port)?;
    let mut file = FileEdit::open(settings)?;
    let mut root = settings_json(file.before.as_deref())?;
    // 端点和占位凭证必须同时匹配，不能把原密钥恢复到用户换用的地址。
    if root.pointer(BASE_URL) == takeover.applied.get(BASE_URL)
        && root.pointer(TOKEN) == takeover.applied.get(TOKEN)
    {
        patch(&mut root, &takeover.applied, &takeover.original);
        if !takeover.had_env && root["env"].as_object().is_some_and(Map::is_empty) {
            root.as_object_mut().unwrap().remove("env");
        }
        file.after = Some(encode(&root)?);
    }
    record.after = None;
    commit(&[file, record])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn payload() -> CcApplyPayload {
        CcApplyPayload {
            port: 8788,
            sonnet_model: "glm-5.3".into(),
            opus_model: "glm-5.3".into(),
            haiku_model: "glm-5.3-flash".into(),
            picker_rows: vec![
                CcPickerRow {
                    model: "glm-5.3".into(),
                    label: "GLM 5.3".into(),
                },
                CcPickerRow {
                    model: "deepseek-chat".into(),
                    label: "DeepSeek".into(),
                },
            ],
        }
    }

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("cc/settings.json");
        fs::create_dir(settings.parent().unwrap()).unwrap();
        (dir, settings)
    }

    #[test]
    fn apply_writes_owned_keys_and_preserves_foreign() {
        let (root, settings) = fixture();
        let dir = root.path();
        fs::write(
            &settings,
            r#"{
      "apiKeyHelper": "echo $OLD",
      "env": { "ANTHROPIC_BASE_URL": "http://old", "ANTHROPIC_DEFAULT_OPUS_MODEL": "old-opus", "CLAUDE_CODE_EFFORT_LEVEL": "max" },
      "tui": "fullscreen"
    }"#,
        )
        .unwrap();

        apply_at(&settings, dir, &payload()).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();

        assert!(v.get("apiKeyHelper").is_none());
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8788");
        assert_eq!(v["env"]["ANTHROPIC_AUTH_TOKEN"], "voidnix-claude-code");
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "glm-5.3");
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "glm-5.3");
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"], "glm-5.3-flash");
        assert_eq!(v["env"]["CLAUDE_CODE_AUTO_MODE_SERVER"], "0");
        // 用户自有键不动
        assert_eq!(v["env"]["CLAUDE_CODE_EFFORT_LEVEL"], "max");
        assert_eq!(v["tui"], "fullscreen");
        // modelPicker 注入
        assert_eq!(v["modelPicker"]["replaceBuiltInOptions"], true);
        assert_eq!(v["modelPicker"]["options"][1]["model"], "deepseek-chat");

        // 快照与原文兜底已写
        assert!(backup_file(dir).exists());
        assert!(settings.with_extension("json.voidnix-bak").exists());
    }

    #[test]
    fn remove_restores_original_exactly() {
        let (root, settings) = fixture();
        let dir = root.path();
        let original = r#"{"apiKeyHelper":"echo $OLD","env":{"ANTHROPIC_BASE_URL":"http://old","CLAUDE_CODE_AUTO_MODE_SERVER":"1","CLAUDE_CODE_EFFORT_LEVEL":"max"},"tui":"fullscreen"}"#;
        fs::write(&settings, original).unwrap();

        apply_at(&settings, dir, &payload()).unwrap();
        apply_at(&settings, dir, &payload()).unwrap(); // 幂等:快照仍是首次原貌

        // 用户原设 1 被接管值覆写为 0
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["CLAUDE_CODE_AUTO_MODE_SERVER"], "0");
        remove_at(&settings, dir, 8788).unwrap();

        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["apiKeyHelper"], "echo $OLD");
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "http://old");
        assert!(v.pointer(TOKEN).is_none());
        // 用户原设的自有键:还原恢复原值(非自有键不动)
        assert_eq!(v["env"]["CLAUDE_CODE_AUTO_MODE_SERVER"], "1");
        assert_eq!(v["env"]["CLAUDE_CODE_EFFORT_LEVEL"], "max");
        assert!(v.pointer(PICKER).is_none());
        assert!(!backup_file(dir).exists());
    }

    #[test]
    fn apply_on_missing_settings_creates_minimal() {
        let (root, settings) = fixture();
        let dir = root.path();

        apply_at(&settings, dir, &payload()).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8788");

        // 无原文:还原后 env 清空被整体摘除,settings 回到空对象
        remove_at(&settings, dir, 8788).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v.as_object().map(Map::len), Some(0));
    }

    #[test]
    fn empty_alias_omits_env_key() {
        let (root, settings) = fixture();
        let dir = root.path();
        let p = CcApplyPayload {
            haiku_model: String::new(),
            ..payload()
        };
        apply_at(&settings, dir, &p).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "glm-5.3");
        assert!(v.pointer(HAIKU).is_none());
    }

    #[test]
    fn picker_shape_matches_cc_schema() {
        let p = build_picker(&[CcPickerRow {
            model: "glm-5.3".into(),
            label: "GLM".into(),
        }]);
        assert_eq!(
            p,
            json!({ "options": [{ "model": "glm-5.3", "label": "GLM" }], "replaceBuiltInOptions": true })
        );
    }

    #[test]
    fn managed_settings_require_both_marker_and_local_endpoint() {
        let base = |url: &str| json!({ "env": { "ANTHROPIC_BASE_URL": url, "ANTHROPIC_AUTH_TOKEN": PLACEHOLDER_TOKEN } });
        assert_eq!(managed_port(&base("http://127.0.0.1:8788")), Some(8788));
        assert_eq!(managed_port(&base("https://relay.example.org:8788")), None);
        assert_eq!(managed_port(&base("http://127.0.0.1:8788/v1")), None);
        assert_eq!(
            managed_port(&json!({"env": {"ANTHROPIC_BASE_URL": "http://127.0.0.1:8788"}})),
            None
        );
    }

    #[test]
    fn orphaned_marker_does_not_claim_other_user_settings() {
        let (root, settings) = fixture();
        let dir = root.path();
        fs::write(
            &settings,
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:8788","ANTHROPIC_AUTH_TOKEN":"voidnix-claude-code"},"tui":"fullscreen"}"#,
        )
        .unwrap();

        apply_at(&settings, dir, &payload()).unwrap();
        assert!(!settings.with_extension("json.voidnix-bak").exists());
        let snap: Value =
            serde_json::from_str(&fs::read_to_string(backup_file(dir)).unwrap()).unwrap();
        assert_eq!(snap["original"], json!({}));
        assert_eq!(snap["applied"][BASE_URL], "http://127.0.0.1:8788");

        remove_at(&settings, dir, 8788).unwrap();
        let v: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v.pointer("/env/ANTHROPIC_BASE_URL"), None);
        assert_eq!(v.pointer("/env"), None);
        assert_eq!(v["tui"], "fullscreen");
    }

    #[test]
    fn remove_skips_foreign_takeover() {
        let (root, settings) = fixture();
        let dir = root.path();
        apply_at(&settings, dir, &payload()).unwrap();
        fs::write(
            &settings,
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:18788","ANTHROPIC_AUTH_TOKEN":"voidnix-claude-code"}}"#,
        )
        .unwrap();

        let before = fs::read_to_string(&settings).unwrap();
        assert!(apply_at(&settings, dir, &payload()).is_err());
        remove_at(&settings, dir, 8788).unwrap();
        assert_eq!(fs::read_to_string(&settings).unwrap(), before);
        assert!(!backup_file(dir).exists());
    }

    fn read(path: &Path) -> Value {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn restores_absence_null_and_empty_env_independently() {
        for original in [
            json!({}),
            json!({"env": {}, "modelPicker": null}),
            json!({"apiKeyHelper": null, "modelPicker": {"options": []},
                "env": {"ANTHROPIC_BASE_URL": null, "ANTHROPIC_API_KEY": null,
                "ANTHROPIC_DEFAULT_OPUS_MODEL": null, "unrelated": 42}}),
        ] {
            let (root, settings) = fixture();
            let dir = root.path();
            let text = format!("  {original}\n");
            fs::write(&settings, &text).unwrap();
            apply_at(&settings, dir, &payload()).unwrap();
            let raw = settings.with_extension("json.voidnix-bak");
            assert_eq!(fs::read_to_string(&raw).unwrap(), text);
            remove_at(&settings, dir, 8788).unwrap();
            assert_eq!(read(&settings), original);
            remove_at(&settings, dir, 8788).unwrap();
            assert_eq!(read(&settings), original);
            assert_eq!(fs::read_to_string(&raw).unwrap(), text);
            assert!(!backup_exists(dir));
        }
    }

    #[test]
    fn invalid_settings_never_start_takeover_or_destroy_a_pending_restore() {
        for invalid in [
            "{",
            "[]",
            "null",
            r#"{"env":null}"#,
            r#"{"env":"mine"}"#,
            r#"{"env":[1]}"#,
        ] {
            let (root, settings) = fixture();
            let dir = root.path();
            fs::write(&settings, invalid).unwrap();
            assert!(apply_at(&settings, dir, &payload()).is_err());
            assert_eq!(fs::read_to_string(&settings).unwrap(), invalid);
            assert!(!backup_exists(dir) && !settings.with_extension("json.voidnix-bak").exists());
            fs::write(&settings, "{}").unwrap();
            apply_at(&settings, dir, &payload()).unwrap();
            let saved = fs::read(backup_file(dir)).unwrap();
            fs::write(&settings, invalid).unwrap();
            assert!(remove_at(&settings, dir, 8788).is_err());
            assert_eq!(fs::read_to_string(&settings).unwrap(), invalid);
            assert_eq!(fs::read(backup_file(dir)).unwrap(), saved);
        }
    }

    #[test]
    fn restore_only_reverts_values_still_owned_after_a_refresh() {
        let (root, settings) = fixture();
        let dir = root.path();
        let original = json!({"apiKeyHelper":"before","env":{"ANTHROPIC_DEFAULT_OPUS_MODEL":"old","ANTHROPIC_DEFAULT_HAIKU_MODEL":null}});
        fs::write(&settings, original.to_string()).unwrap();
        apply_at(&settings, dir, &payload()).unwrap();
        let next = CcApplyPayload {
            opus_model: "next".into(),
            haiku_model: String::new(),
            ..payload()
        };
        apply_at(&settings, dir, &next).unwrap();
        let mut external = read(&settings);
        assert_eq!(external.pointer(OPUS).unwrap(), "next");
        assert!(external.pointer(HAIKU).is_none());
        external["apiKeyHelper"] = json!("external");
        external["modelPicker"] = Value::Null;
        external["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"] = json!("manual");
        external["env"]["other"] = json!(true);
        external["env"]
            .as_object_mut()
            .unwrap()
            .remove("CLAUDE_CODE_AUTO_MODE_SERVER");
        fs::write(&settings, external.to_string()).unwrap();
        remove_at(&settings, dir, 8788).unwrap();
        assert_eq!(
            read(&settings),
            json!({"apiKeyHelper":"external","modelPicker":null,"env":{
            "ANTHROPIC_DEFAULT_SONNET_MODEL":"manual","ANTHROPIC_DEFAULT_OPUS_MODEL":"old",
            "ANTHROPIC_DEFAULT_HAIKU_MODEL":null,"other":true}})
        );
        assert!(!backup_exists(dir));
    }

    #[test]
    fn same_payload_keeps_both_files_and_the_first_raw_backup() {
        use std::os::unix::fs::MetadataExt;
        let (root, settings) = fixture();
        let dir = root.path();
        let raw = settings.with_extension("json.voidnix-bak");
        fs::write(&raw, "first").unwrap();
        fs::write(&settings, "{}").unwrap();
        apply_at(&settings, dir, &payload()).unwrap();
        let mut external = read(&settings);
        external["other"] = json!(true);
        let formatted = format!(" {external}\n");
        fs::write(&settings, &formatted).unwrap();
        let identities =
            || [&settings, &backup_file(dir), &raw].map(|p| p.metadata().unwrap().ino());
        let before = identities();
        apply_at(&settings, dir, &payload()).unwrap();
        assert_eq!(before, identities());
        assert_eq!(fs::read_to_string(&settings).unwrap(), formatted);
        remove_at(&settings, dir, 8788).unwrap();
        assert_eq!(read(&settings), json!({"other":true}));
        assert_eq!(fs::read_to_string(raw).unwrap(), "first");
    }

    #[test]
    fn an_unreadable_record_never_authorizes_replacement_or_cleanup() {
        let (root, settings) = fixture();
        let dir = root.path();
        apply_at(&settings, dir, &payload()).unwrap();
        let live = fs::read(&settings).unwrap();
        let file = backup_file(dir);
        for invalid in [
            "{",
            "{}",
            "null",
            r#"{"original":{},"applied":{},"had_env":false}"#,
        ] {
            fs::write(&file, invalid).unwrap();
            assert!(apply_at(&settings, dir, &payload()).is_err());
            assert!(remove_at(&settings, dir, 8788).is_err());
            assert_eq!(fs::read(&settings).unwrap(), live);
            assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
        }
    }

    #[test]
    fn no_restore_or_reapply_to_an_external_endpoint() {
        let (root, settings) = fixture();
        let dir = root.path();
        fs::write(&settings, r#"{"env":{"ANTHROPIC_API_KEY":"fixture"}}"#).unwrap();
        apply_at(&settings, dir, &payload()).unwrap();
        let mut external = read(&settings);
        external["env"]["ANTHROPIC_BASE_URL"] = json!("https://other.invalid");
        let bytes = serde_json::to_vec(&external).unwrap();
        fs::write(&settings, &bytes).unwrap();
        assert!(apply_at(&settings, dir, &payload()).is_err());
        remove_at(&settings, dir, 8788).unwrap();
        assert_eq!(fs::read(&settings).unwrap(), bytes);
        assert!(settings.with_extension("json.voidnix-bak").exists());
    }

    #[test]
    fn no_recreation_after_an_external_deletion() {
        let (root, settings) = fixture();
        let dir = root.path();
        apply_at(&settings, dir, &payload()).unwrap();
        fs::remove_file(&settings).unwrap();
        assert!(apply_at(&settings, dir, &payload()).is_err());
        remove_at(&settings, dir, 8788).unwrap();
        assert!(!settings.exists() && !backup_exists(dir));
    }

    #[test]
    fn unsafe_backup_paths_preserve_the_client_file() {
        use std::os::unix::fs::symlink;
        let (root, settings) = fixture();
        let dir = root.path();
        let other = dir.join("other");
        fs::write(&other, "unrelated").unwrap();
        fs::write(&settings, "{}").unwrap();
        for path in [
            settings.with_extension("json.voidnix-bak"),
            backup_file(dir),
        ] {
            symlink(&other, &path).unwrap();
            assert!(apply_at(&settings, dir, &payload()).is_err());
            assert!(path.is_symlink());
            assert_eq!(fs::read_to_string(&settings).unwrap(), "{}");
            assert_eq!(fs::read_to_string(&other).unwrap(), "unrelated");
            fs::remove_file(path).unwrap();
        }
        assert!(!backup_exists(dir));
    }

    #[test]
    fn failed_client_write_leaves_no_false_takeover() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let settings = dir.join("a".repeat(255));
        assert!(apply_at(&settings, dir, &payload()).is_err());
        assert!(!settings.exists() && !backup_exists(dir));
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    }
}
