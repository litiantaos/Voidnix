use super::diagnostics::{ProxyChannel, ProxyEvent};
use super::*;
use crate::runtime::storage::FileEdit;
use axum::{extract::Request, http::StatusCode, Router};
use futures_util::SinkExt;
use serde_json::json;
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, time::timeout};

struct Controller {
    _root: tempfile::TempDir,
    service: ProxyService,
    configs: Arc<Mutex<Option<String>>>,
    writes: Arc<Mutex<Vec<String>>>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Controller {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Controller {
    async fn launch(body: &str, authorized: bool) -> Self {
        Self::with_reload(body, authorized, |_| StatusCode::OK).await
    }

    async fn with_reload(
        body: &str,
        authorized: bool,
        reload: impl Fn(&Path) -> StatusCode + Send + Sync + Clone + 'static,
    ) -> Self {
        let root = tempfile::tempdir().unwrap();
        let service = ProxyService::new(root.path().display().to_string());
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = socket.local_addr().unwrap().port();
        let writes = Arc::new(Mutex::new(Vec::new()));
        let captured = writes.clone();
        let configs = Arc::new(Mutex::new(Some(body.to_owned())));
        let value = configs.clone();
        let router=Router::new().fallback(move |request:Request| {
            let captured=captured.clone();
            let value=value.clone();
            let reload=reload.clone();
            async move{
                if !authorized || request.headers().get("authorization").and_then(|v|v.to_str().ok())!=Some("Bearer only-in-tests") {
                    return (StatusCode::UNAUTHORIZED,"{}".to_string());
                }
                let path=request.uri().path();
                let response=match (request.method().as_str(),path){
                    ("GET","/version")=>r#"{"version":"fixture"}"#.to_string(),
                    ("GET","/configs")=>match value.lock().unwrap().clone() {
                        Some(json) => json,
                        None => return (StatusCode::UNAUTHORIZED,"{}".into()),
                    },
                    ("GET","/proxies")=>r#"{"proxies":{"GLOBAL":{"type":"Selector"},"Main":{"type":"Selector","all":["a","b"],"now":"b"},"a":{"history":[{"delay":31}]}}}"#.into(),
                    ("GET","/rules")=>r#"{"rules":[{"type":"DOMAIN","payload":"example.invalid","proxy":"Main"}]}"#.into(),
                    ("PUT"|"PATCH","/configs")=>{
                        let put=request.method()=="PUT";
                        let data=axum::body::to_bytes(request.into_body(),16384).await.unwrap();
                        captured.lock().unwrap().push(String::from_utf8(data.to_vec()).unwrap());
                        if put {
                            let body:serde_json::Value=serde_json::from_slice(&data).unwrap();
                            return (reload(Path::new(body["path"].as_str().unwrap())), "{}".into());
                        }
                        "{}".to_string()
                    }
                    _=>return (StatusCode::NOT_FOUND,"{}".to_string())
                };
                (StatusCode::OK,response)
            }
        });
        let task = tokio::spawn(async move {
            let _ = axum::serve(socket, router).await;
        });
        let config = json!({"mixedPort":7892,"controllerPort":port,"secret":"only-in-tests","tunConfirmed":true,"mode":"rule"});
        crate::runtime::storage::atomic_write(
            &root.path().join("config.json"),
            &config.to_string(),
        )
        .unwrap();
        service.host.live.store(true, Ordering::Release);
        life::resume_owned(&service.host).await;
        Self {
            _root: root,
            service,
            configs,
            writes,
            task,
        }
    }
    fn history(&self) -> Vec<String> {
        self.writes.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn hot_resume_reads_live_mode_and_quit_does_not_change_routes() {
    let c = Controller::launch(r#"{"tun":{"enable":true},"mode":"global"}"#, true).await;
    let s = &c.service;
    assert!(s.current().enabled && s.current().running);
    assert_eq!(s.current().revision, 1, "恢复连接只发布一次状态");
    assert_eq!(s.mode().as_deref(), Some("global"));
    assert!(c.history().is_empty());
    let groups = s.groups().await.unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].nodes[0].delay, 31);
    assert_eq!(groups[0].selected, "b");
    assert_eq!(s.rules().await.unwrap()[0].payload, "example.invalid");
    let old = s.current().revision;
    s.change_mode("rule".into()).await.unwrap();
    assert_eq!(s.mode().as_deref(), Some("rule"));
    assert!(s.next_update(old).await.unwrap().revision > old);
    let token = s.host.streams.register("traffic".into());
    let revision = s.current().revision;
    s.close();
    assert!(s.next_update(revision).await.is_none());
    assert!(token.is_cancelled());
    assert_eq!(c.history().len(), 1);
    assert!(c.history()[0].contains("rule"));
    assert!(s.perform(ProxyOperation::Disable).await.is_err());
    assert_eq!(c.history().len(), 1);
}

#[tokio::test]
async fn monitor_requires_explicit_authenticated_tun_off() {
    let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
    let params = core::RunParams::read(&c.service.host).unwrap();
    let base = format!("http://127.0.0.1:{}", params.controller_port);
    for configs in [
        Some(r#"{"tun":{"enable":true}}"#),
        Some(r#"{"tun":{}}"#),
        Some(r#"{"tun":{"enable":"false"}}"#),
        None,
    ] {
        *c.configs.lock().unwrap() = configs.map(String::from);
        assert!(!life::tun_disabled(&base, &params.secret).await);
    }
    *c.configs.lock().unwrap() = Some(r#"{"tun":{"enable":false}}"#.into());
    assert!(life::tun_disabled(&base, &params.secret).await);
    assert!(c.history().is_empty());
    c.service.close();
}

#[tokio::test]
async fn unauthorized_unknown_or_partial_configs_are_read_only() {
    for (json, authorized) in [
        (r#"{"tun":{"enable":true}}"#, false),
        ("{}", true),
        ("unavailable", true),
        (r#"{"tun":{"enable":"false"}}"#, true),
    ] {
        let c = Controller::launch(json, authorized).await;
        assert!(!c.service.current().enabled && !c.service.current().running);
        assert!(c.history().is_empty());
        assert!(!c.service.host.directory.join("config.yaml").exists());
    }
}

#[tokio::test]
async fn idle_resume_switches_live_and_back_without_privileges() {
    use std::os::unix::fs::PermissionsExt;
    let c = Controller::launch(r#"{"tun":{"enable":false}}"#, true).await;
    let s = &c.service;
    let h = &s.host;
    assert!(!s.current().enabled && s.current().running);
    assert_eq!(c.history().len(), 1);
    let path = h.directory.join("config.yaml");
    assert!(c.history()[0].contains("config.yaml"));
    let idle = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(idle.contains("mode: direct"));
    let params = core::RunParams::read(h).unwrap();
    life::enable_active(h, &h.state, &params).await.unwrap();
    assert!(h.state.enabled.load(Ordering::Relaxed));
    assert!(c.history()[1].contains("config-active.yaml"));
    s.perform(ProxyOperation::Disable).await.unwrap();
    assert!(!s.current().enabled && s.current().running);
    assert!(c.history()[2].contains("config.yaml"));
    assert_eq!(c.history().len(), 3);
}

fn set_selected(host: &Host, id: &str) {
    lock_or_recover(&host.state.run_params)
        .as_mut()
        .unwrap()
        .active_sub_id = id.into();
}

fn selected(host: &Host) -> String {
    lock_or_recover(&host.state.run_params)
        .as_ref()
        .unwrap()
        .active_sub_id
        .clone()
}

#[tokio::test]
async fn subscription_reload_precedes_commit_and_restores_after_conflict() {
    const OLD: &str = "proxies: [{name: original, type: ss}]";
    const NEW: &str = "proxies: [{name: changed, type: ss}]";
    for case in ["reject", "success", "conflict"] {
        let loaded = Arc::new(Mutex::new(Vec::new()));
        let history = loaded.clone();
        let c = Controller::with_reload(
            r#"{"tun":{"enable":true},"mode":"global"}"#,
            true,
            move |path| {
                let yaml = fs::read_to_string(path).unwrap();
                let dir = path.parent().unwrap();
                let cache = dir.join("subs/current.yaml");
                history
                    .lock()
                    .unwrap()
                    .push((yaml, fs::read_to_string(&cache).unwrap()));
                if case == "conflict" && history.lock().unwrap().len() == 1 {
                    fs::write(cache, "external").unwrap();
                }
                if case == "reject" {
                    StatusCode::BAD_REQUEST
                } else {
                    StatusCode::OK
                }
            },
        )
        .await;
        let h = &c.service.host;
        let config = core::active_config_path(h).unwrap();
        let cache = subscription::sub_yaml_path(h, "current").unwrap();
        crate::runtime::storage::atomic_write(&cache, OLD).unwrap();
        fs::write(&config, "unchanged").unwrap();
        set_selected(h, "current");
        let file = FileEdit::open(&cache).unwrap();
        let result = life::update_subscription(h, "current", file, NEW.into(), None).await;
        let requests = loaded.lock().unwrap();
        assert_eq!(requests[0].1, OLD);
        assert!(requests[0].0.contains("changed"));
        assert_eq!(requests.len(), if case == "conflict" { 2 } else { 1 });
        let on_disk = fs::read_to_string(config).unwrap();
        let content = fs::read_to_string(cache).unwrap();
        if case == "success" {
            result.unwrap();
            assert_eq!(content, NEW);
            assert_eq!(on_disk, requests[0].0);
        } else {
            assert!(result.is_err());
            assert_eq!(on_disk, "unchanged");
            if case == "conflict" {
                assert_eq!(content, "external");
                assert!(
                    requests[1].0.contains("original") && requests[1].0.contains("mode: global")
                );
            } else {
                assert_eq!(content, OLD);
            }
        }
        for request in c.history() {
            let body: serde_json::Value = serde_json::from_str(&request).unwrap();
            assert!(!Path::new(body["path"].as_str().unwrap()).exists());
        }
    }
}

struct Edit(bool);

#[async_trait::async_trait]
impl ProxySubscriptionEdit for Edit {
    async fn current(&self) -> bool {
        true
    }
    async fn save(&self, result: ProxySubscriptionResult) -> Option<String> {
        assert_eq!(result.count, 1);
        (!self.0).then(|| "save failed".into())
    }
}

#[tokio::test]
async fn editing_subscription_restores_cache_and_running_config_if_saving_fails() {
    const OLD: &str = "proxies: [{name: old, type: ss}]";
    const NEW: &str = "proxies: [{name: replacement, type: ss}]";
    let result = ProxySubscriptionResult {
        count: 1,
        expire: None,
        skipped: 0,
    };
    for current in [true, false] {
        let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
        let h = &c.service.host;
        set_selected(h, if current { "edit" } else { "other" });
        let path = subscription::sub_yaml_path(h, "edit").unwrap();
        let config = core::active_config_path(h).unwrap();
        crate::runtime::storage::atomic_write(&path, OLD).unwrap();
        fs::write(&config, "previous").unwrap();
        for success in [false, true] {
            let cache = subscription::cache(h, "edit").unwrap();
            let outcome = life::update_subscription(
                h,
                "edit",
                cache,
                NEW.into(),
                Some((&Edit(success), &result)),
            )
            .await;
            assert_eq!(outcome.is_ok(), success);
            assert_eq!(
                fs::read_to_string(&path).unwrap(),
                if success { NEW } else { OLD }
            );
            let yaml = fs::read_to_string(&config).unwrap();
            if current && success {
                assert!(yaml.contains("replacement"));
            } else {
                assert_eq!(yaml, "previous");
            }
            assert_eq!(
                c.history().len(),
                if current { 2 + usize::from(success) } else { 0 }
            );
        }
    }
}

struct SaveSelection<F>(F);

#[async_trait::async_trait]
impl<F: Fn(String) -> Option<String> + Send + Sync> ProxySelection for SaveSelection<F> {
    async fn save_selection(&self, id: String) -> Option<String> {
        (self.0)(id)
    }
}

#[tokio::test]
async fn stopped_choice_requires_a_valid_cache_and_only_saves_preferences() {
    let root = tempfile::tempdir().unwrap();
    let service = ProxyService::new(root.path().display().to_string());
    let target = subscription::sub_yaml_path(&service.host, "new").unwrap();
    for content in [
        None,
        Some("proxies: ["),
        Some("proxies: []"),
        Some("proxies: [{name: bad}]"),
    ] {
        if let Some(text) = content {
            crate::runtime::storage::atomic_write(&target, text).unwrap();
        }
        let writer = SaveSelection(|_| panic!("invalid subscriptions cannot be selected"));
        assert!(service
            .choose_subscription("new".into(), Box::new(writer))
            .await
            .is_err());
    }
    crate::runtime::storage::atomic_write(&target, "proxies: [{name: new, type: ss}]").unwrap();
    for error in [Some("save failed"), None] {
        let writer = SaveSelection(move |id: String| {
            assert_eq!(id, "new");
            error.map(String::from)
        });
        let result = service
            .choose_subscription("new".into(), Box::new(writer))
            .await;
        assert_eq!(result.is_err(), error.is_some());
        assert!(!service.current().running);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn switching_waits_for_preferences_and_restores_the_previous_subscription() {
    check_switch(false).await;
}

#[tokio::test]
async fn removing_active_waits_for_preferences_and_restores_the_previous_subscription() {
    check_switch(true).await;
}

async fn check_switch(removing: bool) {
    const OLD: &str = "proxies: [{name: original, type: ss}]";
    const NEW: &str = "proxies: [{name: next, type: ss}]";
    for case in [
        "reject",
        "changed",
        "save failed",
        "restore failed",
        "success",
    ] {
        let loaded = Arc::new(Mutex::new(Vec::new()));
        let history = loaded.clone();
        let c = Controller::with_reload(
            r#"{"tun":{"enable":true},"mode":"global"}"#,
            true,
            move |path| {
                let mut list = history.lock().unwrap();
                list.push(fs::read_to_string(path).unwrap());
                if case == "changed" && list.len() == 1 {
                    fs::write(path.parent().unwrap().join("subs/new.yaml"), "external").unwrap();
                }
                if case == "reject" || (case == "restore failed" && list.len() == 2) {
                    StatusCode::BAD_REQUEST
                } else {
                    StatusCode::OK
                }
            },
        )
        .await;
        let h = &c.service.host;
        let config = core::active_config_path(h).unwrap();
        fs::write(&config, "previous").unwrap();
        for (id, yaml) in [("old", OLD), ("new", NEW)] {
            crate::runtime::storage::atomic_write(
                &subscription::sub_yaml_path(h, id).unwrap(),
                yaml,
            )
            .unwrap();
        }
        set_selected(h, "old");
        let host = h.clone();
        let writer = SaveSelection(move |id: String| {
            assert!(host.gate.try_lock().is_err());
            assert_eq!(selected(&host), "old");
            assert_eq!(id, "new");
            assert!(!matches!(case, "reject" | "changed"));
            assert_eq!(
                fs::read_to_string(host.directory.join("subs/old.yaml")).unwrap(),
                OLD
            );
            (case != "success").then(|| "save failed".to_owned())
        });
        let result = if removing {
            c.service
                .remove_subscription(
                    "old".into(),
                    "old".into(),
                    vec!["missing".into(), "new".into()],
                    None,
                    Box::new(writer),
                )
                .await
                .map(|warning| assert!(warning.is_none()))
        } else {
            c.service
                .choose_subscription("new".into(), Box::new(writer))
                .await
        };
        let old = h.directory.join("subs/old.yaml");
        if removing && case == "success" {
            assert!(!old.exists());
        } else {
            assert_eq!(fs::read_to_string(old).unwrap(), OLD);
        }
        let requests = loaded.lock().unwrap();
        let disk = fs::read_to_string(config).unwrap();
        assert!(requests[0].contains("next"));
        if case == "success" {
            result.unwrap();
            assert_eq!(requests.len(), 1);
            assert_eq!(selected(h), "new");
            assert_eq!(disk, requests[0]);
        } else {
            let error = result.unwrap_err().to_string();
            assert_eq!(error.contains("运行状态未确认"), case == "restore failed");
            assert_eq!(selected(h), "old");
            assert_eq!(disk, "previous");
            assert_eq!(requests.len(), if case == "reject" { 1 } else { 2 });
            if let Some(restored) = requests.get(1) {
                assert!(restored.contains("original") && restored.contains("mode: global"));
            }
        }
    }
}

#[tokio::test]
async fn removing_inactive_skips_reload_and_preserves_concurrent_cache_edits() {
    let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
    let h = &c.service.host;
    set_selected(h, "active");
    let cache = subscription::sub_yaml_path(h, "old").unwrap();
    for case in ["save failed", "changed", "success"] {
        crate::runtime::storage::atomic_write(&cache, "original").unwrap();
        let file = cache.clone();
        let writer = SaveSelection(move |id: String| {
            assert_eq!(id, "active");
            assert_eq!(fs::read_to_string(&file).unwrap(), "original");
            if case == "changed" {
                fs::write(&file, "external").unwrap();
            }
            (case == "save failed").then(|| case.to_owned())
        });
        let result = c
            .service
            .remove_subscription(
                "old".into(),
                "active".into(),
                vec!["active".into()],
                None,
                Box::new(writer),
            )
            .await;
        assert!(c.history().is_empty());
        assert_eq!(selected(h), "active");
        match case {
            "save failed" => {
                assert_eq!(result.unwrap_err().to_string(), case);
                assert_eq!(fs::read_to_string(&cache).unwrap(), "original");
            }
            "changed" => {
                assert!(result.unwrap().unwrap().contains("已被其他程序修改"));
                assert_eq!(fs::read_to_string(&cache).unwrap(), "external");
            }
            _ => {
                assert!(result.unwrap().is_none());
                assert!(!cache.exists());
            }
        }
    }
}

#[tokio::test]
async fn removal_requires_a_current_selection_and_a_valid_replacement() {
    let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
    let h = &c.service.host;
    set_selected(h, "old");
    let old = subscription::sub_yaml_path(h, "old").unwrap();
    let broken = subscription::sub_yaml_path(h, "broken").unwrap();
    crate::runtime::storage::atomic_write(&old, "proxies: [{name: original, type: ss}]").unwrap();
    fs::write(&broken, "proxies: [").unwrap();
    for (active, next) in [("other", "other"), ("old", "OLD"), ("old", "broken")] {
        let writer = SaveSelection(|_| panic!("rejected deletion cannot save preferences"));
        let result = c
            .service
            .remove_subscription(
                "old".into(),
                active.into(),
                vec![next.into()],
                None,
                Box::new(writer),
            )
            .await;
        assert!(result.is_err());
        assert!(old.exists() && broken.exists());
        assert!(c.history().is_empty());
    }
}

#[tokio::test]
async fn draft_replaces_active_only_after_the_core_stops() {
    for enabled in [true, false] {
        let c = Controller::launch(&json!({"tun":{"enable":enabled}}).to_string(), true).await;
        let h = &c.service.host;
        set_selected(h, "old");
        let cache = subscription::sub_yaml_path(h, "old").unwrap();
        crate::runtime::storage::atomic_write(&cache, "original").unwrap();
        let previous = c.history();
        let remove = || {
            c.service.remove_subscription(
                "old".into(),
                "old".into(),
                vec![],
                Some("draft".into()),
                Box::new(SaveSelection(|id: String| {
                    assert_eq!(id, "draft");
                    None
                })),
            )
        };
        assert!(c.service.current().running);
        assert!(remove().await.unwrap_err().to_string().contains("停止核心"));
        assert_eq!(fs::read_to_string(&cache).unwrap(), "original");
        life::reset_stopped_state(h);
        assert!(remove().await.unwrap().is_none());
        assert_eq!(selected(h), "draft");
        assert!(!cache.exists());
        assert_eq!(c.history(), previous);
    }
}

#[tokio::test]
async fn inactive_service_cannot_change_the_machine_or_use_downloads() {
    let temp = tempfile::tempdir().unwrap();
    let s = ProxyService::new(temp.path().display().to_string());
    for production in [false, true] {
        assert!(s.restore(production).await.is_err());
    }
    assert_eq!(host::id(&s.host), "com.litiantao.voidnix.native");
    assert!(s.perform(ProxyOperation::Download).await.is_err());
    assert!(s.perform(ProxyOperation::Enable).await.is_err());
    assert!(s.perform(ProxyOperation::Uninstall).await.is_err());
    assert!(s.listen(ProxyChannel::Traffic).is_err());
    assert!(s
        .update_subscription("id".into(), "https://example.invalid".into())
        .await
        .is_err());
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    for port in [0, 7892, 9090, 9091, 65536, 100000] {
        let cfg =
            json!({"mixedPort":7892,"controllerPort":port,"secret":"fake","tunConfirmed":true});
        std::fs::write(temp.path().join("config.json"), cfg.to_string()).unwrap();
        assert!(core::RunParams::read(&s.host).is_err());
    }
}

#[test]
fn committed_options_preserve_defaults_and_reject_invalid_runtime_fields() {
    let production = core::proxy_defaults(true);
    let preview = core::proxy_defaults(false);
    assert_eq!(
        (production.mixed_port, production.controller_port),
        (7890, 9090)
    );
    assert_eq!((preview.mixed_port, preview.controller_port), (7892, 9092));
    let temp = tempfile::tempdir().unwrap();
    let host = Session::new(temp.path().to_owned());
    let path = host.directory.join("config.json");
    let read = |config: &serde_json::Value| {
        fs::write(&path, config.to_string()).unwrap();
        core::RunParams::read(&host)
    };
    let old = json!({"mixedPort":7892,"controllerPort":9092,"secret":"fake","tunConfirmed":true});
    let params = read(&old).unwrap();
    assert!(params.tun && params.mode == "rule" && params.active_sub_id.is_empty());
    for (key, value) in [
        ("secret", json!(" ")),
        ("mode", json!("invalid")),
        ("activeSubscriptionId", json!("../other")),
        ("tunConfirmed", json!("true")),
        ("mixedPort", json!(9090)),
        ("controllerPort", json!(7890)),
        ("mixedPort", json!(7891)),
        ("controllerPort", json!(-1)),
    ] {
        let mut config = old.clone();
        config[key] = value;
        assert!(read(&config).is_err(), "{key}");
    }
    let mut config = old;
    config["activeSubscriptionId"] = json!("current");
    config["mode"] = json!("global");
    let params = read(&config).unwrap();
    assert_eq!(params.mode, "global");
    for id in ["current", "other"] {
        let file = subscription::sub_yaml_path(&host, id).unwrap();
        crate::runtime::storage::atomic_write(
            &file,
            &format!("proxies: [{{name: {id}, type: ss}}]"),
        )
        .unwrap();
    }
    let yaml = subscription::build_run_config(&host, &params).unwrap();
    assert!(yaml.contains("name: current") && !yaml.contains("name: other"));
    let target = temp.path().join("target");
    fs::rename(&path, &target).unwrap();
    std::os::unix::fs::symlink(&target, &path).unwrap();
    assert!(core::RunParams::read(&host).is_err());
}

#[tokio::test]
async fn unconfirmed_preferences_never_contact_the_controller() {
    let temp = tempfile::tempdir().unwrap();
    let service = ProxyService::new(temp.path().display().to_string());
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let path = service.host.directory.join("config.json");
    service.host.live.store(true, Ordering::Release);
    let mut data = json!({"mixedPort":7892,"controllerPort":socket.local_addr().unwrap().port(),"secret":"test"});
    for confirmed in [None, Some(false)] {
        if let Some(value) = confirmed {
            data["tunConfirmed"] = json!(value);
        }
        fs::write(&path, data.to_string()).unwrap();
        let error = service.perform(ProxyOperation::Enable).await.unwrap_err();
        assert_eq!(error.to_string(), "请先确认启用 TUN");
        life::resume_owned(&service.host).await;
        assert!(!service.current().running && !service.current().enabled);
    }
    assert!(timeout(Duration::from_millis(50), socket.accept())
        .await
        .is_err());
}

#[tokio::test]
async fn stopped_state_and_failure_are_published_together_once() {
    let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
    let service = &c.service;
    let previous = service.current().revision;
    life::reset_dead_state(&service.host, "disconnected");
    let update = service.current();
    assert_eq!(update.revision, previous + 1);
    assert_eq!(update.message_id, update.revision);
    assert!(!update.enabled && !update.running && update.failed);
    assert_eq!(update.message, "disconnected");
    host::refresh(&service.host);
    assert_eq!(service.current().message_id, update.message_id);
    host::status(&service.host, Ok("recovered"));
    assert!(!service.current().failed);
    assert!(service.current().message_id > update.message_id);
}

#[tokio::test]
async fn closing_while_monitor_sleeps_releases_the_whole_session() {
    let c = Controller::launch(r#"{"tun":{"enable":true}}"#, true).await;
    let weak = Arc::downgrade(&c.service.host);
    for _ in 0..8 {
        life::ensure_monitor(&c.service.host);
    }
    drop(c);
    timeout(Duration::from_millis(500), async {
        while weak.upgrade().is_some() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn reopening_a_feed_cancels_the_old_receiver_and_closes_every_socket() {
    const ROUNDS: usize = 24;
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let listener = tokio::spawn(async move {
        use futures_util::StreamExt;
        use tokio_tungstenite::{accept_async, tungstenite::Message};
        for index in 0..ROUNDS {
            let (io, _) = socket.accept().await.unwrap();
            let mut ws = accept_async(io).await.unwrap();
            ws.send(Message::Text(
                json!({"up":index,"down":100}).to_string().into(),
            ))
            .await
            .unwrap();
            let _ = ws.next().await;
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let s = ProxyService::new(temp.path().display().to_string());
    s.host.live.store(true, Ordering::Release);
    *s.host.state.run_params.lock().unwrap() = Some(core::RunParams {
        mixed_port: 7892,
        controller_port: port,
        secret: "fake-fixture".into(),
        active_sub_id: "".into(),
        mode: "rule".into(),
        tun: true,
    });
    let mut last: Option<diagnostics::ProxyFeed> = None;
    for index in 0..ROUNDS {
        let feed = s.listen(ProxyChannel::Traffic).unwrap();
        if let Some(previous) = last.take() {
            assert!(previous.next().await.is_none());
        }
        let frame = timeout(Duration::from_secs(2), feed.next()).await.unwrap();
        assert!(matches!(frame,Some(ProxyEvent::Traffic{up,down:100}) if up==index as u64));
        last = Some(feed);
    }
    s.close();
    assert!(last.unwrap().next().await.is_none());
    timeout(Duration::from_secs(2), listener)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn saturated_logs_drain_and_reopen_after_a_restart_without_toggle() {
    use tokio_tungstenite::{accept_async, tungstenite::Message};
    const FRAMES: usize = 800;
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    let listener = tokio::spawn(async move {
        for _ in 0..2 {
            let (io, _) = socket.accept().await.unwrap();
            let mut ws = accept_async(io).await.unwrap();
            for n in 0..FRAMES {
                let body = json!({"type":"info","payload":n.to_string()});
                if ws
                    .send(Message::Text(body.to_string().into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let service = ProxyService::new(temp.path().display().to_string());
    service.host.live.store(true, Ordering::Release);
    service.host.state.enabled.store(true, Ordering::Release);
    *service.host.state.run_params.lock().unwrap() = Some(core::RunParams {
        mixed_port: 7892,
        controller_port: port,
        secret: "only-in-tests".into(),
        active_sub_id: "".into(),
        mode: "rule".into(),
        tun: true,
    });
    let logs = || {
        service
            .listen(ProxyChannel::Logs {
                level: "debug".into(),
            })
            .unwrap()
    };
    let first = logs();
    timeout(Duration::from_secs(4), async {
        assert!(first.next().await.is_some());
        service.host.streams.cancel_all();
        assert!(first.next().await.is_none());
        let next = logs();
        listener.await.unwrap();
        for index in 0..FRAMES {
            assert!(matches!(next.next().await, Some(ProxyEvent::Log { text, .. }) if text == index.to_string()));
        }
        assert!(next.next().await.is_none());
    }).await.unwrap();
    service.close();
}

#[tokio::test]
async fn controller_encodes_one_path_segment_and_never_follows_redirects() {
    use axum::response::{IntoResponse, Redirect};
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    let router = Router::new().fallback(|req: Request| async move {
        if req.uri().path() == "/proxies/%E4%B8%AD%2Fa%3F%23%25/delay"
            && req.uri().query()
                == Some("url=https%3A%2F%2Fcp.cloudflare.com%2Fgenerate_204&timeout=5000")
        {
            Redirect::temporary("/followed").into_response()
        } else {
            r#"{"delay":123}"#.into_response()
        }
    });
    let task = tokio::spawn(async move { axum::serve(socket, router).await.unwrap() });
    let delay = controller::test_delay(&base, "only-in-tests", "中/a?#%")
        .await
        .unwrap();
    task.abort();
    assert_eq!(delay, 0);
}
