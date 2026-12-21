//! Claude Code settings.json 自有键接管:读-合-写 + 首次触碰备份 + Rust 侧持有还原快照。
//!
//! 只动 `OWNED_POINTERS` 列出的键,用户自有配置(`CLAUDE_CODE_EFFORT_LEVEL` 等)不碰;
//! 首次触碰前写 `settings.json.voidnix-bak` 原文兜底 + `cc-backup.json` 精确还原快照,
//! 关闭接管时按快照逐键还原。serde_json `preserve_order` 特性保证用户键序不变。

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// 只备份和修改网关接管的字段。
const OWNED_POINTERS: &[&str] = &[
    "/apiKeyHelper",
    "/env/ANTHROPIC_BASE_URL",
    "/env/ANTHROPIC_AUTH_TOKEN",
    "/env/ANTHROPIC_API_KEY",
    "/env/ANTHROPIC_DEFAULT_SONNET_MODEL",
    "/env/ANTHROPIC_DEFAULT_OPUS_MODEL",
    "/env/ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "/env/CLAUDE_CODE_AUTO_MODE_SERVER",
    "/modelPicker",
];

/// 占位凭证:网关注入真实 Key,客户端凭证仅为满足 CC 非空校验
const PLACEHOLDER_TOKEN: &str = "voidnix-claude-code";

#[derive(Debug, Clone)]
pub struct CcPickerRow {
    pub model: String,
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct CcApplyPayload {
    pub port: u16,
    /// 新会话默认模型(sonnet 档别名;空 = 移除该键)
    pub sonnet_model: String,
    /// 旗舰档模型(opus 档别名;空 = 移除该键)
    pub opus_model: String,
    /// 后台任务模型(haiku 档别名;空 = 移除该键,后台流量走主模型)
    pub haiku_model: String,
    pub picker_rows: Vec<CcPickerRow>,
}

fn backup_file(dir: &Path) -> PathBuf {
    dir.join("cc-backup.json")
}

/// CC 接管标记(状态查询用):还原快照存在 = 处于接管态
pub fn backup_exists(dir: &Path) -> bool {
    backup_file(dir).exists()
}

pub(super) fn apply_at(
    settings: &Path,
    dir: &Path,
    payload: &CcApplyPayload,
) -> Result<(), String> {
    let mut root = read_settings(settings)?;

    // 只有明确属于本地网关的设置才可接管。用户自配的回环地址也要原样备份。
    let managed = managed_port(&root);
    if managed.is_some_and(|port| port != payload.port) {
        return Err("Claude Code 已连接到另一个 Voidnix 网关，请先解除接管".into());
    }

    let backup = backup_file(dir);
    if !backup.exists() {
        let snapshot = if managed.is_some() {
            null_owned()
        } else {
            if settings.exists() {
                let raw = crate::runtime::storage::read_private(settings)
                    .map_err(|e| format!("读取 {} 失败: {e}", settings.display()))?;
                let bak = settings.with_extension("json.voidnix-bak");
                if !bak.exists() {
                    crate::runtime::storage::atomic_write(&bak, &raw)
                        .map_err(|e| format!("写备份失败: {e}"))?;
                }
            }
            collect_owned(&root)
        };
        let text = serde_json::to_string_pretty(&snapshot).map_err(|e| e.to_string())?;
        crate::runtime::storage::atomic_write(&backup, &(text + "\n"))?;
    }

    remove_pointer(&mut root, "/apiKeyHelper");
    remove_pointer(&mut root, "/env/ANTHROPIC_API_KEY");
    set_pointer(
        &mut root,
        "/env/ANTHROPIC_BASE_URL",
        Value::String(format!("http://127.0.0.1:{}", payload.port)),
    );
    set_pointer(
        &mut root,
        "/env/ANTHROPIC_AUTH_TOKEN",
        Value::String(PLACEHOLDER_TOKEN.to_string()),
    );
    // 关闭 auto mode 服务端分类器检查:应答(响应流 safeguard_results)只有 Anthropic
    // 端点会返回,网关上游是第三方时永不 eligible,CC 每会话 fallback 成立即弹计费变更
    // 提示(Enter 仅抑制 24h)。设 0 让 CC 不再请求服务端检查,分类器请求照旧自发走网关
    // 由归一特判兜底
    set_pointer(
        &mut root,
        "/env/CLAUDE_CODE_AUTO_MODE_SERVER",
        Value::String("0".to_string()),
    );
    let aliases = [
        ("/env/ANTHROPIC_DEFAULT_SONNET_MODEL", &payload.sonnet_model),
        ("/env/ANTHROPIC_DEFAULT_OPUS_MODEL", &payload.opus_model),
        ("/env/ANTHROPIC_DEFAULT_HAIKU_MODEL", &payload.haiku_model),
    ];
    for (pointer, model) in aliases {
        if model.trim().is_empty() {
            remove_pointer(&mut root, pointer);
        } else {
            set_pointer(&mut root, pointer, Value::String(model.trim().to_string()));
        }
    }
    if payload.picker_rows.is_empty() {
        remove_pointer(&mut root, "/modelPicker");
    } else {
        set_pointer(
            &mut root,
            "/modelPicker",
            build_picker(&payload.picker_rows),
        );
    }

    write_settings(settings, &root)
}

pub(super) fn remove_at(settings: &Path, dir: &Path, my_port: u16) -> Result<(), String> {
    let backup = backup_file(dir);
    let snapshot: Value = if backup.exists() {
        let text = crate::runtime::storage::read_private(&backup).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())?
    } else {
        Value::Null
    };

    let discard = || match std::fs::remove_file(&backup) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("无法清理客户端备份文件 {e}")),
    };
    // settings.json 不存在(用户手删):只清快照
    if !settings.exists() {
        return discard();
    }
    let mut root = read_settings(settings)?;
    // 用户已改用其他端点时，不能用之前的快照覆盖其新配置。
    if managed_port(&root) != Some(my_port) {
        return discard();
    }

    for pointer in OWNED_POINTERS {
        let restored = snapshot.get(pointer.trim_start_matches('/'));
        match restored {
            Some(v) if !v.is_null() => set_pointer(&mut root, pointer, v.clone()),
            _ => remove_pointer(&mut root, pointer),
        }
    }
    // env 被清空且快照里原本无 env:整体摘除
    if let Some(env) = root.get("env") {
        if env.as_object().is_some_and(Map::is_empty) && snapshot.get("env").is_none() {
            remove_pointer(&mut root, "/env");
        }
    }

    write_settings(settings, &root)?;
    discard()
}

/// modelPicker(v2.1.242+;旧版本 CC 忽略未知键):注入网关全部可路由模型进 /model 选择器,
/// replaceBuiltInOptions 收敛为纯网关阵容
fn build_picker(rows: &[CcPickerRow]) -> Value {
    let options: Vec<Value> = rows
        .iter()
        .map(|r| serde_json::json!({ "model": r.model, "label": r.label }))
        .collect();
    serde_json::json!({ "options": options, "replaceBuiltInOptions": true })
}

/// 自有键快照:pointer(去首斜杠)→ 原值(null = 原本不存在)
fn collect_owned(root: &Value) -> Value {
    let mut map = Map::new();
    for pointer in OWNED_POINTERS {
        map.insert(
            pointer.trim_start_matches('/').to_string(),
            root.pointer(pointer).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(map)
}

fn read_settings(path: &Path) -> Result<Value, String> {
    if !path.exists() {
        return Ok(Value::Object(Map::new()));
    }
    let text = crate::runtime::storage::read_private(path).map_err(|e| format!("读取失败: {e}"))?;
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("settings.json 非合法 JSON: {e}"))?;
    if !v.is_object() {
        return Err("settings.json 顶层不是对象,拒绝改写".to_string());
    }
    Ok(v)
}

fn managed_port(root: &Value) -> Option<u16> {
    let token = root.pointer("/env/ANTHROPIC_AUTH_TOKEN")?.as_str()?;
    if token != PLACEHOLDER_TOKEN {
        return None;
    }
    root.pointer("/env/ANTHROPIC_BASE_URL")?
        .as_str()?
        .strip_prefix("http://127.0.0.1:")?
        .parse()
        .ok()
}

/// 全摘除快照:所有自有键记为「原本不存在」,还原时整体摘除(接管态覆盖自愈场景的原始态不可考)
fn null_owned() -> Value {
    let mut map = Map::new();
    for pointer in OWNED_POINTERS {
        map.insert(pointer.trim_start_matches('/').to_string(), Value::Null);
    }
    Value::Object(map)
}

fn write_settings(path: &Path, root: &Value) -> Result<(), String> {
    let text = serde_json::to_string_pretty(root).map_err(|e| e.to_string())?;
    crate::runtime::storage::atomic_write(path, &(text + "\n"))
}

// ─── json pointer 原语(serde_json 无 set/remove pointer,自实现中间层创建)──

fn set_pointer(root: &mut Value, pointer: &str, v: Value) {
    let segments: Vec<&str> = pointer.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return;
    }
    let mut cur = root;
    for seg in &segments[..segments.len() - 1] {
        if !cur.is_object() {
            *cur = Value::Object(Map::new());
        }
        cur = cur
            .as_object_mut()
            .unwrap()
            .entry(seg.to_string())
            .or_insert_with(|| Value::Object(Map::new()));
    }
    if !cur.is_object() {
        *cur = Value::Object(Map::new());
    }
    cur.as_object_mut()
        .unwrap()
        .insert(segments.last().unwrap().to_string(), v);
}

fn remove_pointer(root: &mut Value, pointer: &str) {
    let segments: Vec<&str> = pointer.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return;
    }
    let mut cur = root;
    for seg in &segments[..segments.len() - 1] {
        if !cur.is_object() {
            return;
        }
        match cur.as_object_mut().unwrap().get_mut(*seg) {
            Some(v) => cur = v,
            None => return,
        }
    }
    if let Some(map) = cur.as_object_mut() {
        map.remove(*segments.last().unwrap());
    }
}

// ─── 单元测试 ─────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

    fn setup(dir: &Path, settings: &Path) {
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_file(settings);
        let _ = std::fs::remove_file(settings.with_extension("json.voidnix-bak"));
        std::fs::create_dir_all(dir).unwrap();
        std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    }

    #[test]
    fn apply_writes_owned_keys_and_preserves_foreign() {
        let dir = std::env::temp_dir().join("voidnix-cc-1");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);
        std::fs::write(
            &settings,
            r#"{
  "apiKeyHelper": "echo $OLD",
  "env": { "ANTHROPIC_BASE_URL": "http://old", "ANTHROPIC_DEFAULT_OPUS_MODEL": "old-opus", "CLAUDE_CODE_EFFORT_LEVEL": "max" },
  "tui": "fullscreen"
}"#,
        )
        .unwrap();

        apply_at(&settings, &dir, &payload()).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();

        assert_eq!(v["apiKeyHelper"], Value::Null);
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
        assert!(backup_file(&dir).exists());
        assert!(settings.with_extension("json.voidnix-bak").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_restores_original_exactly() {
        let dir = std::env::temp_dir().join("voidnix-cc-2");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);
        let original = r#"{"apiKeyHelper":"echo $OLD","env":{"ANTHROPIC_BASE_URL":"http://old","CLAUDE_CODE_AUTO_MODE_SERVER":"1","CLAUDE_CODE_EFFORT_LEVEL":"max"},"tui":"fullscreen"}"#;
        std::fs::write(&settings, original).unwrap();

        apply_at(&settings, &dir, &payload()).unwrap();
        apply_at(&settings, &dir, &payload()).unwrap(); // 幂等:快照仍是首次原貌

        // 用户原设 1 被接管值覆写为 0
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["CLAUDE_CODE_AUTO_MODE_SERVER"], "0");
        remove_at(&settings, &dir, 8788).unwrap();

        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["apiKeyHelper"], "echo $OLD");
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "http://old");
        assert_eq!(v["env"]["ANTHROPIC_AUTH_TOKEN"], Value::Null);
        // 用户原设的自有键:还原恢复原值(非自有键不动)
        assert_eq!(v["env"]["CLAUDE_CODE_AUTO_MODE_SERVER"], "1");
        assert_eq!(v["env"]["CLAUDE_CODE_EFFORT_LEVEL"], "max");
        assert_eq!(v["modelPicker"], Value::Null);
        assert!(!backup_file(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_on_missing_settings_creates_minimal() {
        let dir = std::env::temp_dir().join("voidnix-cc-3");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);

        apply_at(&settings, &dir, &payload()).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], "http://127.0.0.1:8788");

        // 无原文:还原后 env 清空被整体摘除,settings 回到空对象
        remove_at(&settings, &dir, 8788).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v.as_object().map(Map::len), Some(0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_alias_omits_env_key() {
        let dir = std::env::temp_dir().join("voidnix-cc-4");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);
        let p = CcApplyPayload {
            haiku_model: String::new(),
            ..payload()
        };
        apply_at(&settings, &dir, &p).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"], "glm-5.3");
        assert_eq!(v["env"]["ANTHROPIC_DEFAULT_HAIKU_MODEL"], Value::Null);

        let _ = std::fs::remove_dir_all(&dir);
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
    fn apply_on_managed_state_writes_null_snapshot_for_self_heal() {
        // 死残留(接管态,占位凭证)上自愈接管:原始态不可考,快照记全摘除、无原文兜底副本;
        // 还原 = 摘除全部自有键(用户自有键不动)
        let dir = std::env::temp_dir().join("voidnix-cc-5");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);
        std::fs::write(
            &settings,
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:8788","ANTHROPIC_AUTH_TOKEN":"voidnix-claude-code"},"tui":"fullscreen"}"#,
        )
        .unwrap();

        apply_at(&settings, &dir, &payload()).unwrap();
        assert!(!settings.with_extension("json.voidnix-bak").exists());
        let snap: Value =
            serde_json::from_str(&std::fs::read_to_string(backup_file(&dir)).unwrap()).unwrap();
        assert_eq!(snap.get("env/ANTHROPIC_BASE_URL"), Some(&Value::Null));

        remove_at(&settings, &dir, 8788).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
        assert_eq!(v.pointer("/env/ANTHROPIC_BASE_URL"), None);
        assert_eq!(v.pointer("/env"), None);
        assert_eq!(v["tui"], "fullscreen");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_skips_foreign_takeover() {
        let dir = std::env::temp_dir().join("voidnix-cc-6");
        let settings = dir.join("cc").join("settings.json");
        setup(&dir, &settings);
        std::fs::write(
            &settings,
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:18788","ANTHROPIC_AUTH_TOKEN":"voidnix-claude-code"}}"#,
        )
        .unwrap();
        std::fs::write(
            backup_file(&dir),
            r#"{"env/ANTHROPIC_BASE_URL":"http://mine"}"#,
        )
        .unwrap();

        let before = std::fs::read_to_string(&settings).unwrap();
        assert!(apply_at(&settings, &dir, &payload()).is_err());
        remove_at(&settings, &dir, 8788).unwrap();
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), before);
        assert!(!backup_file(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
