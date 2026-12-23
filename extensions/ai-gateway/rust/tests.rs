use super::*;
use crate::ai::ProviderKey;
use std::{fs, net::TcpListener, os::unix::fs::PermissionsExt, time::Duration};

fn options(enabled: bool) -> GatewayOptions {
    GatewayOptions {
        enabled,
        cc_takeover: enabled,
        cc_context: "1m".into(),
        ..Default::default()
    }
}
fn provider(endpoint: String) -> ProviderDefinition {
    ProviderDefinition {
        id: "test".into(),
        name: "Local".into(),
        chat_endpoint: endpoint.clone(),
        responses_endpoint: String::new(),
        anthropic_endpoint: endpoint,
        models: vec!["local-model".into()],
        keys: vec![ProviderKey {
            id: "id".into(),
            label: String::new(),
            api_key: "fixture-api-key".into(),
        }],
        usage_kind: String::new(),
    }
}

#[test]
fn gateway_bind_reload_cancel_restore_and_quit() {
    let lock = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = lock.local_addr().unwrap().port();
    let root = std::env::temp_dir().join(format!("vxn-gateway-{}-{port}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let client = root.join("client.json");
    let original = serde_json::json!({"theme":"light","env":{"MY_OWN":"here","ANTHROPIC_BASE_URL":"https://before.invalid"}});
    fs::write(&client, original.to_string()).unwrap();
    let read = || serde_json::from_slice::<serde_json::Value>(&fs::read(&client).unwrap()).unwrap();
    let create = || {
        Arc::new(GatewayService::new(
            root.to_string_lossy().into(),
            client.to_string_lossy().into(),
            port,
        ))
    };
    let service = create();
    assert!(!service.options().unwrap().enabled);
    let seen = Arc::default();
    let upstream = TASKS.block_on(server::tests::spawn_upstream(
        200,
        br#"{"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}]}"#,
        vec![("content-type", "application/json".to_string())],
        Arc::clone(&seen),
    ));
    let providers = vec![provider(upstream)];
    let set = |s: &Arc<GatewayService>, enabled| {
        TASKS
            .block_on(
                s.clone()
                    .configure(options(enabled), providers.clone(), None),
            )
            .unwrap()
    };
    let failed = set(&service, true);
    assert!(!failed.running && failed.error.is_some() && !failed.managed);
    assert_eq!(read(), original);
    drop(lock);
    let ok = set(&service, true);
    assert!(
        ok.running && ok.managed && ok.error.is_none(),
        "running={} managed={} error={:?}",
        ok.running,
        ok.managed,
        ok.error
    );
    assert_eq!(
        read()["env"]["ANTHROPIC_BASE_URL"],
        format!("http://127.0.0.1:{port}")
    );
    assert_eq!(read()["env"]["MY_OWN"], "here");
    assert_eq!(
        read()["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"],
        "local-model[1m]"
    );
    let file = root.join("config.json");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!fs::read_to_string(file)
        .unwrap()
        .contains("fixture-api-key"));
    assert!(!root.join("gateway-state.json").exists());
    TASKS.block_on(async {
        let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build().unwrap();
        let url = format!("http://127.0.0.1:{port}");
        assert!(http.get(format!("{url}/health")).send().await.unwrap().text().await.unwrap().contains("providers: 1"));
        assert!(http.get(format!("{url}/v1/models")).send().await.unwrap().text().await.unwrap().contains("local-model"));
        let response = http.post(format!("{url}/v1/chat/completions")).json(&serde_json::json!({"model":"local-model","messages":[{"role":"user","content":"test"}]})).send().await.unwrap();
        assert_eq!(response.status(),200);
        assert!(response.text().await.unwrap().contains("\"ok\""));
        assert_eq!(seen.lock().unwrap().len(),1);
        let ticket = Arc::new(Ticket::new());
        let changes=tokio::time::timeout(Duration::from_secs(1),service.changes(None,ticket.clone())).await.unwrap();
        assert_eq!(changes[0].model,"local-model");
        assert_eq!(changes[0].protocol_name,"chat");
        tokio::time::timeout(Duration::from_secs(1),async {
            let (events,()) = tokio::join!(service.changes(Some(changes[0].seq),ticket.clone()),async{tokio::task::yield_now().await;ticket.cancel()});
            assert!(events.is_empty());
        }).await.unwrap();
    });
    for _ in 0..3 {
        let off = set(&service, false);
        assert!(!off.running && !off.managed && off.routes == 0);
        assert_eq!(read(), original);
        assert!(set(&service, true).running);
    }
    TASKS.block_on(service.shutdown()).unwrap();
    assert_eq!(read(), original);
    assert!(service.options().unwrap().enabled);
    let restored = create();
    let status = TASKS
        .block_on(
            restored
                .clone()
                .configure(restored.options().unwrap(), providers, None),
        )
        .unwrap();
    assert!(status.running && status.managed);
    let assert_stopped = || {
        assert!(!restored.server.status().running);
        TASKS.block_on(restored.server.bind_listener()).unwrap();
    };
    let held = root.join("saved-client.json");
    fs::rename(&client, &held).unwrap();
    std::os::unix::fs::symlink(&held, &client).unwrap();
    assert!(TASKS.block_on(restored.shutdown()).is_err());
    assert!(restored.managed() && client.is_symlink());
    assert_stopped();
    fs::remove_file(&client).unwrap();
    fs::rename(&held, &client).unwrap();
    TASKS.block_on(restored.shutdown()).unwrap();
    assert!(!restored.managed());
    assert_eq!(read(), original);
    assert_stopped();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn tier_defaults_are_independent_and_survive_a_route_change() {
    let mut p = provider("http://127.0.0.1:34567/v1".into());
    p.models = vec!["first[2m]".into(), "next".into()];
    let visible = gateway_models(vec![p.clone()]).unwrap();
    assert_eq!(visible[0].label, "first");
    assert_eq!(visible[0].alias.model, "first[2m]");
    assert!(visible[1].anthropic);
    let mut opts = options(true);
    opts.opus = Some(visible[1].alias.clone());
    let table = routes(vec![p.clone()]).unwrap();
    let payload = client_payload(&table, &mut opts, 18788).unwrap().unwrap();
    assert_eq!(payload.sonnet_model, "first[1m]");
    assert_eq!(payload.opus_model, "next[1m]");
    assert_eq!(payload.haiku_model, "first[1m]");
    assert_eq!(opts.sonnet.as_ref().unwrap().model, "first[2m]");
    opts.cc_context = "default".into();
    p.models.pop();
    let changed = routes(vec![p.clone()]).unwrap();
    let payload = client_payload(&changed, &mut opts, 18788).unwrap().unwrap();
    assert_eq!(payload.sonnet_model, "first");
    assert!(payload.opus_model.is_empty());
    assert_eq!(opts.opus.as_ref().unwrap().model, "next");
    assert_eq!(
        client_payload(&table, &mut opts, 18788)
            .unwrap()
            .unwrap()
            .opus_model,
        "next"
    );
    p.anthropic_endpoint.clear();
    assert!(!gateway_models(vec![p.clone()]).unwrap()[0].anthropic);
    assert!(client_payload(&routes(vec![p]).unwrap(), &mut opts, 18788)
        .unwrap()
        .is_none());
}

#[test]
fn usage_starts_with_empty_snapshot_then_delivers_first_event() {
    let service = GatewayService::new(String::new(), String::new(), 0);
    TASKS.block_on(async {
        let ticket = Arc::new(Ticket::new());
        let empty = tokio::time::timeout(
            Duration::from_secs(1),
            service.changes(None, ticket.clone()),
        )
        .await
        .unwrap();
        assert!(empty.is_empty());
        let (first, ()) = tokio::join!(service.changes(Some(0), ticket.clone()), async {
            tokio::task::yield_now().await;
            service
                .server
                .record_usage("test", "Local", "chat", Some("Editor".into()));
        });
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].seq, 1);
        let (next, ()) = tokio::join!(service.changes(Some(first[0].seq), ticket.clone()), async {
            tokio::task::yield_now().await;
            service.server.record_usage("next", "Local", "chat", None);
        });
        assert_eq!(next.len(), 2);
        assert_eq!(next[0].seq, 2);
        ticket.cancel();
        assert!(service.changes(Some(next[0].seq), ticket).await.is_empty());
    });
}

fn isolated_gateway(root: &std::path::Path) -> Arc<GatewayService> {
    Arc::new(GatewayService::new(
        root.to_string_lossy().into(),
        root.join("client.json").to_string_lossy().into(),
        0,
    ))
}

#[test]
fn ambiguous_tiers_preserve_the_client_until_the_selected_provider_is_unique() {
    let root = tempfile::tempdir().unwrap();
    let gateway = isolated_gateway(root.path());
    let sync = |opts, rows| {
        TASKS
            .block_on(gateway.clone().configure(opts, rows, None))
            .unwrap()
    };
    let first = provider("http://127.0.0.1:34567/v1".into());
    let mut second = first.clone();
    second.id = "second".into();
    second.models = vec!["local-model[2m]".into()];
    let both = vec![first.clone(), second.clone()];
    let blocked = sync(options(true), both.clone());
    assert!(blocked.running && blocked.client_error.is_some() && !blocked.managed);
    assert!(!gateway.settings.exists() && blocked.options.sonnet.is_none());
    let original = sync(blocked.options, vec![second.clone()]);
    assert!(original.managed && original.client_error.is_none());
    let mut opts = original.options;
    assert_eq!(opts.opus.as_ref().unwrap().provider_id, second.id);
    let record = root.path().join("cc-backup.json");
    let before = || {
        (
            fs::read(&gateway.settings).unwrap(),
            fs::read(&record).unwrap(),
        )
    };
    let saved = before();
    let mut unavailable = second.clone();
    unavailable.keys[0].api_key.clear();
    let paused = sync(opts.clone(), vec![first.clone(), unavailable]);
    assert!(paused.running && paused.managed && paused.routes == 1);
    assert!(paused.client_error.is_some() && paused.options == opts);
    assert_eq!(before(), saved);
    opts.cc_context = "default".into();
    let blocked = sync(opts.clone(), both);
    assert!(blocked.managed && blocked.client_error.is_some());
    assert_eq!(before(), saved);

    second.models.push("other".into());
    let mixed = vec![first.clone(), second.clone()];
    let visible = gateway_models(mixed.clone()).unwrap();
    let mut choices = visible.iter().filter(|m| m.anthropic);
    let other = choices.next().unwrap();
    assert_eq!(other.label, "other");
    assert!(choices.next().is_none());
    opts.sonnet = Some(other.alias.clone());
    opts.haiku = None;
    let blocked = sync(opts.clone(), mixed.clone());
    assert!(blocked.running && blocked.routes == 2 && blocked.managed);
    assert!(blocked.options == opts && blocked.client_error.is_some());
    assert_eq!(before(), saved);

    let read = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&gateway.settings).unwrap()).unwrap()
    };
    let resumed = sync(opts.clone(), vec![second.clone()]);
    assert!(resumed.managed && resumed.client_error.is_none());
    assert_eq!(read()["env"]["ANTHROPIC_DEFAULT_OPUS_MODEL"], "local-model");
    let offline = sync(resumed.options, vec![first]);
    assert_eq!(offline.options.opus.unwrap().provider_id, second.id);
    assert!(read()["env"].get("ANTHROPIC_DEFAULT_OPUS_MODEL").is_none());

    opts.opus = None;
    let picked = sync(opts, mixed);
    assert!(picked.managed && picked.client_error.is_none());
    assert_eq!(picked.options.opus.unwrap().model, "other");
    assert_eq!(
        read()["modelPicker"]["options"].as_array().unwrap().len(),
        1
    );
    TASKS.block_on(gateway.shutdown()).unwrap();
}

#[test]
fn edited_client_pauses_the_whole_client_sync_but_not_route_updates() {
    let root = tempfile::tempdir().unwrap();
    let gateway = isolated_gateway(root.path());
    let first = provider("http://127.0.0.1:34567/v1".into());
    let sync = |opts, rows| {
        TASKS
            .block_on(gateway.clone().configure(opts, rows, None))
            .unwrap()
    };
    let initial = sync(options(true), vec![first.clone()]);
    assert!(initial.managed && initial.client_error.is_none() && initial.routes == 1);
    let record = root.path().join("cc-backup.json");
    let before = fs::read(&record).unwrap();
    let read = || {
        serde_json::from_slice::<serde_json::Value>(&fs::read(&gateway.settings).unwrap()).unwrap()
    };
    let mut external = read();
    external["env"]["ANTHROPIC_DEFAULT_SONNET_MODEL"] = serde_json::json!("manual");
    let bytes = serde_json::to_vec(&external).unwrap();
    fs::write(&gateway.settings, &bytes).unwrap();
    let mut second = first.clone();
    second.id = "second".into();
    second.models = vec!["another-model".into()];
    let updated = sync(initial.options, vec![first, second]);
    assert!(updated.running && updated.routes == 2 && updated.managed);
    assert!(updated.error.is_none() && updated.client_error.is_some());
    assert_eq!(fs::read(&gateway.settings).unwrap(), bytes);
    assert_eq!(fs::read(&record).unwrap(), before);
    let stopped = sync(options(false), vec![]);
    assert!(!stopped.managed && stopped.client_error.is_none());
    assert_eq!(
        read(),
        serde_json::json!({"env":{"ANTHROPIC_DEFAULT_SONNET_MODEL":"manual"}})
    );
    TASKS.block_on(gateway.shutdown()).unwrap();
}

fn conflict(result: ServiceResult<GatewayReport>) -> JsonVersion {
    match result {
        Err(crate::runtime::ServiceError::ConfigChanged { version }) => version,
        _ => panic!("expected a configuration conflict"),
    }
}

#[test]
fn route_refresh_keeps_the_original_file_and_live_options() {
    use std::os::unix::fs::MetadataExt;
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config.json");
    let gateway = isolated_gateway(root.path());
    let mut live = gateway.options().unwrap();
    let sync = |options, providers| {
        TASKS
            .block_on(gateway.clone().configure(options, providers, None))
            .unwrap()
    };
    assert!(!sync(live.clone(), vec![]).running);
    assert!(!file.exists());
    live.enabled = true;
    assert!(sync(live.clone(), vec![]).running);
    let external = serde_json::to_vec(&options(false)).unwrap();
    fs::write(&file, &external).unwrap();
    let inode = file.metadata().unwrap().ino();
    let row = provider("http://127.0.0.1:34567/v1".into());
    let refreshed = sync(live.clone(), vec![row]);
    assert!(refreshed.running && !refreshed.managed && refreshed.routes == 1);
    assert_eq!(fs::read(&file).unwrap(), external);
    assert_eq!(file.metadata().unwrap().ino(), inode);
    fs::remove_file(&file).unwrap();
    assert_eq!(sync(live.clone(), vec![]).routes, 0);
    assert!(!file.exists());
    live.cc_context = "default".into();
    assert!(conflict(TASKS.block_on(gateway.clone().configure(live, vec![], None))).is_none());
    TASKS.block_on(gateway.shutdown()).unwrap();
}

#[test]
fn only_confirmed_versions_can_replace_or_reload_a_config() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config.json");
    let gateway = isolated_gateway(root.path());
    let mut edit = gateway.options().unwrap();
    edit.cc_context = "default".into();
    let save = |choice| TASKS.block_on(gateway.clone().configure(edit.clone(), vec![], choice));
    let first = serde_json::to_vec(&options(true)).unwrap();
    fs::write(&file, &first).unwrap();
    let version = conflict(save(None));
    assert!(version.is_some() && !gateway.server.status().running && !gateway.managed());
    assert_eq!(version, conflict(save(None)));
    let other = br#"{"enabled":false,"ccTakeover":false,"ccContext":"1m","other":1}"#;
    fs::write(&file, other).unwrap();
    let stale = GatewayResolution::Reload {
        version: version.clone(),
    };
    let changed = conflict(save(Some(stale)));
    assert_ne!(version, changed);
    assert_eq!(
        changed,
        conflict(save(Some(GatewayResolution::Overwrite { version })))
    );
    assert_eq!(fs::read(&file).unwrap(), other);
    let reload = save(Some(GatewayResolution::Reload { version: changed })).unwrap();
    assert!(reload.options == options(false));
    assert_eq!(fs::read(&file).unwrap(), other);
    fs::remove_file(&file).unwrap();
    let version = conflict(save(None));
    assert!(version.is_none());
    assert!(
        save(Some(GatewayResolution::Overwrite { version }))
            .unwrap()
            .options
            == edit
    );
    assert!(gateway.options().unwrap() == edit);
    fs::remove_file(&file).unwrap();
    let version = conflict(TASKS.block_on(gateway.clone().configure(options(true), vec![], None)));
    let report = save(Some(GatewayResolution::Reload { version })).unwrap();
    assert!(!report.running && report.options == options(false) && !file.exists());
    TASKS.block_on(gateway.shutdown()).unwrap();
}

#[test]
fn filling_missing_tiers_is_a_real_edit_before_takeover() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("config.json");
    let gateway = isolated_gateway(root.path());
    let initial = serde_json::to_vec(&options(true)).unwrap();
    fs::write(&file, &initial).unwrap();
    let opts = gateway.options().unwrap();
    let row = provider("http://127.0.0.1:34567/v1".into());
    let sync = || {
        TASKS.block_on(
            gateway
                .clone()
                .configure(opts.clone(), vec![row.clone()], None),
        )
    };
    fs::write(&file, "{").unwrap();
    assert!(matches!(
        sync(),
        Err(crate::runtime::ServiceError::Failed { .. })
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), "{");
    let external = serde_json::to_vec(&options(false)).unwrap();
    fs::write(&file, &external).unwrap();
    assert!(conflict(sync()).is_some());
    assert_eq!(fs::read(&file).unwrap(), external);
    assert!(!gateway.server.status().running && !gateway.managed() && !gateway.settings.exists());
    fs::write(&file, initial).unwrap();
    let report = sync().unwrap();
    let persisted: GatewayOptions = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(report.options == persisted);
    for tier in [persisted.sonnet, persisted.opus, persisted.haiku] {
        assert_eq!(tier.unwrap().model, "local-model");
    }
    TASKS.block_on(gateway.shutdown()).unwrap();
}
