use super::*;
use std::fs;
use std::os::unix::fs::{symlink, MetadataExt};

fn store(root: &tempfile::TempDir) -> ProviderStore {
    ProviderStore::new(root.path().join("providers").to_str().unwrap().into())
}

fn rows(name: &str) -> Vec<ProviderDefinition> {
    vec![serde_json::from_value(serde_json::json!({
        "id": "p", "name": name, "chatEndpoint": "", "models": ["a", "b"],
        "keys": [{"id": "k", "label": "", "apiKey": ""}]
    }))
    .unwrap()]
}

#[test]
fn endpoint_validation_preserves_the_saved_spelling() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    let mut providers = rows("original");
    providers[0].chat_endpoint = "https://例子.测试:443/v1/?q=a@b".into();
    providers[0].responses_endpoint = "http://[::1]:8888/".into();
    local.save(providers.clone()).unwrap();
    assert!(local.load().unwrap() == providers);
    providers[0].anthropic_endpoint = "https://192.168.0.1?q=@public.example".into();
    assert!(local.save(providers).is_err());
    assert!(local.load().unwrap()[0].anthropic_endpoint.is_empty());
}

#[test]
fn external_edits_survive_retries_until_reload() {
    let root = tempfile::tempdir().unwrap();
    let first = store(&root);
    first.save(rows("original")).unwrap();
    let second = store(&root);
    assert!(second.load().unwrap() == rows("original"));
    first.save(rows("external")).unwrap();
    let external = fs::read(&first.path).unwrap();
    for edit in [rows("local"), vec![]] {
        assert!(matches!(
            second.save(edit),
            Err(ServiceError::ConfigChanged { .. })
        ));
        assert_eq!(fs::read(&first.path).unwrap(), external);
    }
    assert!(second.load().unwrap() == rows("external"));
    second.save(vec![]).unwrap();
    assert!(first.load().unwrap().is_empty());
}

#[test]
fn missing_file_is_distinct_from_an_empty_list() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    assert!(local.load().unwrap().is_empty());
    store(&root).save(vec![]).unwrap();
    assert!(local.save(rows("new")).is_err());
    assert!(local.load().unwrap().is_empty());
    fs::remove_file(&local.path).unwrap();
    assert!(local.save(vec![]).is_err());
    assert!(!local.path.exists());
    local.load().unwrap();
    local.save(rows("new")).unwrap();
}

#[test]
fn identical_external_result_is_adopted_without_replacement() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    local.load().unwrap();
    store(&root).save(rows("same")).unwrap();
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&local.path).unwrap()).unwrap();
    let pretty = serde_json::to_vec_pretty(&value).unwrap();
    fs::write(&local.path, &pretty).unwrap();
    let inode = local.path.metadata().unwrap().ino();
    local.save(rows("same")).unwrap();
    assert_eq!(local.path.metadata().unwrap().ino(), inode);
    assert_eq!(fs::read(&local.path).unwrap(), pretty);
    local.save(rows("next")).unwrap();
}

#[test]
fn compares_unknown_fields_but_ignores_layout_and_object_order() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    let original = r#"{"providers":[],"extra":{"a":1,"b":2}}"#;
    crate::runtime::storage::atomic_write(&local.path, original).unwrap();
    local.load().unwrap();
    let external = r#"{"providers":[],"extra":{"a":1,"b":3}}"#;
    fs::write(&local.path, external).unwrap();
    assert!(local.save(rows("local")).is_err());
    assert_eq!(fs::read_to_string(&local.path).unwrap(), external);
    fs::write(
        &local.path,
        r#"{ "extra": {"b":2,"a":1}, "providers": [] }"#,
    )
    .unwrap();
    local.save(rows("local")).unwrap();
}

#[test]
fn failed_reads_and_validation_do_not_advance_baseline() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    local.save(rows("old")).unwrap();
    let saved = fs::read(&local.path).unwrap();
    for raw in [
        "{",
        r#"{"providers":false}"#,
        r#"{"providers":[],"providers":[]}"#,
    ] {
        fs::write(&local.path, raw).unwrap();
        assert!(local.load().is_err());
        assert!(local.save(vec![]).is_err());
        assert_eq!(fs::read_to_string(&local.path).unwrap(), raw);
    }
    fs::write(&local.path, saved).unwrap();
    let mut invalid = rows("bad");
    invalid[0].keys.clear();
    assert!(matches!(
        local.save(invalid),
        Err(ServiceError::InvalidRecord {
            index: 0,
            child: None
        })
    ));
    let mut invalid = rows("bad");
    let duplicate = invalid[0].keys[0].clone();
    invalid[0].keys.push(duplicate);
    assert!(matches!(
        local.save(invalid),
        Err(ServiceError::InvalidRecord {
            index: 0,
            child: Some(1)
        })
    ));
    local.save(rows("ok")).unwrap();
}

#[test]
fn matching_content_never_bypasses_private_path_checks() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    local.save(vec![]).unwrap();
    let other = root.path().join("other");
    fs::hard_link(&local.path, &other).unwrap();
    assert!(local.save(vec![]).is_err());
    fs::remove_file(&local.path).unwrap();
    symlink(&other, &local.path).unwrap();
    assert!(local.save(vec![]).is_err());
    fs::remove_file(&local.path).unwrap();
    fs::rename(&other, &local.path).unwrap();
    let directory = local.path.parent().unwrap();
    fs::rename(directory, &other).unwrap();
    symlink(&other, directory).unwrap();
    assert!(local.load().is_err());
    assert!(local.save(vec![]).is_err());
}

#[test]
fn migration_checks_the_original_and_only_replaces_keys() {
    let root = tempfile::tempdir().unwrap();
    let local = store(&root);
    let raw = r#"{"extra":42,"providers":[{"id":"p","name":"A","chatEndpoint":"","models":[],"keys":[{"id":"k","label":"","apiKey":"sample","extra":7}]}]}"#;
    crate::runtime::storage::atomic_write(&local.path, raw).unwrap();
    let mut records = local.load().unwrap();
    assert!(local.save(records.clone()).is_err());
    records[0].keys[0].api_key = format!("{}{}", credential_prefix(), uuid::Uuid::new_v4());
    let other = raw.replace("42", "43");
    fs::write(&local.path, &other).unwrap();
    assert!(local.migrate(records.clone()).is_err());
    assert_eq!(fs::read_to_string(&local.path).unwrap(), other);
    local.load().unwrap();
    local.migrate(records.clone()).unwrap();
    assert!(local.load().unwrap() == records);
    let disk = fs::read_to_string(&local.path).unwrap();
    assert!(!disk.contains("sample"));
    let value: serde_json::Value = serde_json::from_str(&disk).unwrap();
    assert_eq!(value["extra"], 43);
    assert_eq!(value["providers"][0]["keys"][0]["extra"], 7);
}
