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
            .block_on(s.clone().configure(options(enabled), providers.clone()))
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
    service.shutdown().unwrap();
    assert_eq!(read(), original);
    assert!(service.options().unwrap().enabled);
    let restored = create();
    let status = TASKS
        .block_on(
            restored
                .clone()
                .configure(restored.options().unwrap(), providers),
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
    assert!(restored.shutdown().is_err());
    assert!(restored.managed() && client.is_symlink());
    assert_stopped();
    fs::remove_file(&client).unwrap();
    fs::rename(&held, &client).unwrap();
    restored.shutdown().unwrap();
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
    let payload = client_payload(&table, &mut opts, 18788).unwrap();
    assert_eq!(payload.sonnet_model, "first[1m]");
    assert_eq!(payload.opus_model, "next[1m]");
    assert_eq!(payload.haiku_model, "first[1m]");
    assert_eq!(opts.sonnet.as_ref().unwrap().model, "first[2m]");
    opts.cc_context = "default".into();
    p.models.pop();
    let changed = routes(vec![p.clone()]).unwrap();
    let payload = client_payload(&changed, &mut opts, 18788).unwrap();
    assert_eq!(payload.sonnet_model, "first");
    assert!(payload.opus_model.is_empty());
    assert_eq!(opts.opus.as_ref().unwrap().model, "next");
    assert_eq!(
        client_payload(&table, &mut opts, 18788).unwrap().opus_model,
        "next"
    );
    p.anthropic_endpoint.clear();
    assert!(!gateway_models(vec![p.clone()]).unwrap()[0].anthropic);
    assert!(client_payload(&routes(vec![p]).unwrap(), &mut opts, 18788).is_none());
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
