use super::diagnostics::{ProxyChannel, ProxyEvent};
use super::*;
use axum::{extract::Request, http::StatusCode, Router};
use futures_util::SinkExt;
use serde_json::json;
use std::{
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
                        let data=axum::body::to_bytes(request.into_body(),16384).await.unwrap();
                        captured.lock().unwrap().push(String::from_utf8(data.to_vec()).unwrap());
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
    let params = life::read_run_params(&c.service.host).unwrap();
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
    let params = life::read_run_params(h).unwrap();
    life::enable_active(h, &h.state, &params).await.unwrap();
    assert!(h.state.enabled.load(Ordering::Relaxed));
    assert!(c.history()[1].contains("config-active.yaml"));
    s.perform(ProxyOperation::Disable).await.unwrap();
    assert!(!s.current().enabled && s.current().running);
    assert!(c.history()[2].contains("config.yaml"));
    assert_eq!(c.history().len(), 3);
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
        let cfg = json!({"mixedPort":7892,"controllerPort":port,"secret":"fake"});
        std::fs::write(temp.path().join("config.json"), cfg.to_string()).unwrap();
        assert!(life::read_run_params(&s.host).is_none());
    }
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
