//! AI 网关服务器:Anthropic Messages / Responses / Chat Completions 三协议直通反向代理。
//!
//! 路由 = 协议和归一化模型名 → 唯一提供商;每提供商多 Key 轮换(429/401/403/503/529 换下一把重发,
//! lastGood 粘性优先)。请求体整体缓冲以支持换 Key 重放,响应(SSE 流式)透传不落盘。
//! 本模块持有词汇(Protocol、路由表)与 Gateway 状态机、轮换策略、HTTP 骨架与 proxy
//! 主流程;请求体读改与错误语义翻译纯函数在 normalize,2xx 流守护与尾部哨兵在 guard,
//! 排障日志在 state。

use super::guard::{GuardCommit, GuardStream};
use super::normalize::{
    consumer_from_key, extract_model, norm_model, normalize_body, quota_exhausted, session_hash,
    too_long_rewrite, QUOTA_COOLDOWN,
};
use super::state::Event;
use crate::ai::{api_url, ProviderEndpoints, CHAT_PATH};
use crate::runtime::lock_or_recover;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use futures_util::StreamExt;
use reqwest::Url;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

/// 请求体缓冲上限:CC 长上下文请求可达数十 MB,128MB 兜底异常超大请求
const MAX_BODY_BYTES: usize = 128 * 1024 * 1024;

/// 轮换触发的上游状态码:容量满(429/503/529)、鉴权失效(401/403)——换 Key 常可恢复。
/// 529 为 Anthropic 生态过载语义,智谱同款。
/// 轮换判定(参考 magpie fallback 集):401-408(鉴权/欠费/模型权限/超时)与 429 可换 Key 重发,
/// 5xx 同理;全部 Key 失败后回放最后错误,请求级错误(如 400 参数)不会被误伤——不在此集
fn rotatable(status: u16) -> bool {
    matches!(status, 401..=408 | 429) || status >= 500
}

/// 上游错误体缓冲上限:轮换失败后回放最后一个错误响应给客户端(错误体很小,64KB 足够)
const MAX_ERROR_BODY: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayKey {
    pub label: String,
    pub api_key: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GatewayRoute {
    pub provider_id: String,
    pub name: String,
    pub endpoints: ProviderEndpoints,
    pub models: Vec<String>,
    pub keys: Vec<GatewayKey>,
}

/// 候选只存提供商下标，随整张路由表一起替换。模型展示仍沿用配置顺序。
#[derive(Default)]
pub(super) struct Routes {
    providers: Vec<GatewayRoute>,
    owners: HashMap<String, Vec<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum RouteError {
    Unknown,
    MissingEndpoint,
    Conflict,
}

impl From<Vec<GatewayRoute>> for Routes {
    fn from(mut providers: Vec<GatewayRoute>) -> Self {
        let mut owners: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, provider) in providers.iter_mut().enumerate() {
            // 同一提供商内的裸名和长上下文写法只列一次。
            provider.models.retain(|model| {
                let ids = owners.entry(norm_model(model).to_owned()).or_default();
                if ids.last() == Some(&index) {
                    return false;
                }
                ids.push(index);
                true
            });
        }
        Self { providers, owners }
    }
}

impl Routes {
    pub(super) fn resolve(&self, protocol: Protocol, model: &str) -> Result<usize, RouteError> {
        self.upstream(protocol, model).map(|(id, _)| id)
    }

    fn upstream(&self, protocol: Protocol, model: &str) -> Result<(usize, &Url), RouteError> {
        let Some(ids) = self.owners.get(norm_model(model)) else {
            return Err(RouteError::Unknown);
        };
        let mut matches = ids.iter().filter_map(|&id| {
            protocol
                .upstream_base(&self.providers[id])
                .map(|base| (id, base))
        });
        match (matches.next(), matches.next()) {
            (None, _) => Err(RouteError::MissingEndpoint),
            (Some(found), None) => Ok(found),
            _ => Err(RouteError::Conflict),
        }
    }

    pub(super) fn models(&self) -> impl Iterator<Item = (usize, &GatewayRoute, &str)> {
        self.providers
            .iter()
            .enumerate()
            .flat_map(|(id, route)| route.models.iter().map(move |m| (id, route, m.as_str())))
    }

    pub(super) fn available(
        &self,
        protocol: Protocol,
    ) -> impl Iterator<Item = (&GatewayRoute, &str)> {
        self.models()
            .filter(move |&(id, _, model)| self.resolve(protocol, model) == Ok(id))
            .map(|(_, route, model)| (route, model))
    }

    fn available_models(&self, protocol: Protocol) -> String {
        let names: Vec<_> = self
            .available(protocol)
            .map(|(_, model)| norm_model(model))
            .collect();
        if names.is_empty() {
            "（无可用模型）".to_owned()
        } else {
            names.join(", ")
        }
    }
}

#[derive(Debug, Clone)]
pub struct GatewayStatus {
    pub running: bool,
    pub port: u16,
    pub route_count: usize,
    pub bind_error: Option<String>,
}

// ─── 全局单例 ─────────────────────────────────────────────

pub struct Gateway {
    port: u16,
    /// 路由表快照:换表时整体替换 Arc,读侧 clone 一个 Arc 零深拷贝(表含全部 Key 字符串)
    routes: RwLock<Arc<Routes>>,
    /// 提供商 → 上次成功 Key 下标;粘性优先复用,避免每次都撞已满的 Key
    last_good: Mutex<HashMap<String, usize>>,
    /// 轮换失败的 Key 冷却表 (provider, idx) → 解禁时刻;冷却中的 Key 排队尾,
    /// 避免每个请求都为已知失败的 Key 白付一次往返(429 对齐上游 Retry-After)
    cooldowns: Mutex<HashMap<(String, usize), std::time::Instant>>,
    /// 会话亲和:会话指纹 → (提供商, Key 下标, 最近应答);上游 prompt cache 按 Key 隔离,
    /// 同一对话换 Key = 整个前缀 cache 作废全价重算,长会话代价远超粘性收益
    affinity: Mutex<HashMap<u64, (String, usize, std::time::Instant)>>,
    task: Mutex<Option<JoinHandle<()>>>,
    bind_error: RwLock<Option<String>>,
    /// 启停串行锁:bind 是 async,与并发的 sync 调用竞态会双 bind 撞自己端口
    lifecycle: tokio::sync::Mutex<()>,
    /// 未设置目录时跳过日志，同一把锁串行化目录更新、追加和轮转。
    pub(super) log_dir: Mutex<Option<PathBuf>>,
    /// 使用事件流(内存,重启清零;见 usage 模块)
    pub(super) usage: super::usage::UsageTable,
}

/// 会话亲和保持时长:上游 prompt cache 冷却约 5 分钟,
/// 24h 覆盖一个长工作会话的生命周期,过期条目在写入时惰性清理
const AFFINITY_KEEP: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// 轮换失败 Key 的默认冷却
const KEY_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(60);

/// 最后一 Key 原地重试的次数上限(瞬时 429/5xx 在网关内换气重打,CC 无感;
/// 超限回放让客户端自行决策)
const INPLACE_RETRIES: u32 = 2;

/// 原地重试的等待决策:仅瞬时压力类(429/5xx 且非配额耗尽)值得原地重打——配额型
/// 窗口内重试必然失败。等待 = 上游 Retry-After(超 8s 的长等待放弃重试,回放让
/// 客户端决策)或 1s 倍增;round 为已重试轮次(0 起),倍增后超 8s 同样放弃
fn inplace_retry_wait(
    status: u16,
    quota: bool,
    retry_after: Option<std::time::Duration>,
    round: u32,
) -> Option<std::time::Duration> {
    if quota || !(status == 429 || status >= 500) {
        return None;
    }
    let wait = match retry_after {
        Some(d) if d.as_secs() > 8 => return None,
        Some(d) => d * 2u32.pow(round),
        None => std::time::Duration::from_secs(1u64 << round),
    };
    (wait.as_secs() <= 8).then_some(wait)
}

impl Gateway {
    /// 更新与停止串行，快速切换不会留下第二个监听任务。
    pub async fn update(
        self: &Arc<Self>,
        enabled: bool,
        routes: Routes,
        dir: &Path,
    ) -> Result<(), String> {
        let _guard = self.lifecycle.lock().await;
        *lock_or_recover(&self.log_dir) = Some(dir.to_owned());
        // 换表才清按 (provider, idx) 记录的运行时状态:Key 增删/重排后同一 idx 指向
        // 不同 Key,冷却/亲和/粘性继续沿用会错位对象。同表重推(改开关/别名等无关
        // 配置触发的 sync)不清——亲和清空 = 活跃会话丢 Key 粘性,上游 prompt cache
        // 按 Key 隔离,换 Key 即前缀 cache 作废全价重算,代价远超一次成功请求。
        // usage 刻意不在清表之列:统计是历史事实,无 idx 错位语义
        if self.routes.read().unwrap().providers != routes.providers {
            self.cooldowns.lock().unwrap().clear();
            self.affinity.lock().unwrap().clear();
            self.last_good.lock().unwrap().clear();
        }
        *self.routes.write().unwrap() = Arc::new(routes);
        if enabled {
            self.ensure_server().await;
        } else {
            self.stop_server().await;
        }
        Ok(())
    }

    // 监听任务结束后，内核可能尚未释放端口。仅在地址被占用时短暂重试。
    pub(super) async fn bind_listener(&self) -> std::io::Result<TcpListener> {
        let address = ("127.0.0.1", self.port);
        for delay in [15, 40, 80] {
            match TcpListener::bind(address).await {
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                    tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
                }
                result => return result,
            }
        }
        TcpListener::bind(address).await
    }

    async fn ensure_server(self: &Arc<Self>) {
        if self
            .task
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|t| !t.is_finished())
        {
            *self.bind_error.write().unwrap() = None;
            return;
        }
        let port = self.port;
        match self.bind_listener().await {
            Ok(listener) => {
                *self.bind_error.write().unwrap() = None;
                let handle = tokio::spawn(serve_until_exit(listener, Arc::clone(self)));
                *self.task.lock().unwrap() = Some(handle);
                log::info!("[ai-gateway] 网关已启动: 127.0.0.1:{port}");
            }
            Err(e) => {
                *self.bind_error.write().unwrap() =
                    Some(format!("端口 {port} 绑定失败: {e}(被其它进程占用)"));
            }
        }
    }

    pub(super) async fn shutdown(&self) {
        let _guard = self.lifecycle.lock().await;
        *self.routes.write().unwrap() = Arc::default();
        self.stop_server().await;
    }
    async fn stop_server(&self) {
        let task = self.task.lock().unwrap().take();
        if let Some(handle) = task {
            handle.abort();
            let _ = handle.await;
            log::info!("[ai-gateway] 网关已停止");
        }
        *self.bind_error.write().unwrap() = None;
    }

    /// 读侧快照:clone Arc 零深拷贝
    fn routes_snapshot(&self) -> Arc<Routes> {
        Arc::clone(&self.routes.read().unwrap())
    }

    pub fn status(&self) -> GatewayStatus {
        GatewayStatus {
            running: self
                .task
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|h| !h.is_finished()),
            port: self.port,
            route_count: self.routes_snapshot().providers.len(),
            bind_error: self.bind_error.read().unwrap().clone(),
        }
    }

    /// Key 尝试顺序:会话亲和(粘住该会话上次应答的 Key,保上游 prompt cache) >
    /// lastGood 粘性 > 配置序;冷却中的 Key 整体排到队尾(段内保持相对顺序)
    fn key_order(&self, route: &GatewayRoute, session: Option<u64>) -> Vec<usize> {
        let mut order: Vec<usize> = (0..route.keys.len()).collect();
        let sticky = session
            .and_then(|s| {
                let aff = self.affinity.lock().unwrap();
                aff.get(&s)
                    .filter(|(pid, idx, at)| {
                        pid == &route.provider_id
                            && *idx < route.keys.len()
                            && at.elapsed() < AFFINITY_KEEP
                    })
                    .map(|(_, idx, _)| *idx)
            })
            .or_else(|| {
                self.last_good
                    .lock()
                    .unwrap()
                    .get(&route.provider_id)
                    .copied()
                    .filter(|&lg| lg < route.keys.len())
            });
        if let Some(s) = sticky {
            order.retain(|&i| i != s);
            order.insert(0, s);
        }
        // 冷却段排尾:非冷却段(粘性序) + 冷却段(同相对序),全部冷却时退化为原序
        let now = std::time::Instant::now();
        let cooling: std::collections::HashSet<usize> = self
            .cooldowns
            .lock()
            .unwrap()
            .iter()
            .filter(|((pid, _), until)| pid == &route.provider_id && **until > now)
            .map(|((_, idx), _)| *idx)
            .collect();
        if !cooling.is_empty() && cooling.len() < order.len() {
            let (hot, cold): (Vec<_>, Vec<_>) =
                order.into_iter().partition(|i| !cooling.contains(i));
            order = [hot, cold].concat();
        }
        order
    }

    /// 供 guard 的 GuardCommit 回写(lastGood 粘性)
    pub(super) fn mark_good(&self, provider_id: &str, idx: Option<usize>) {
        let mut map = self.last_good.lock().unwrap();
        match idx {
            Some(i) => {
                map.insert(provider_id.to_string(), i);
            }
            None => {
                map.remove(provider_id);
            }
        }
    }

    /// 轮换失败的 Key 进冷却(429 对齐上游 Retry-After,上限默认值)
    fn mark_cool(&self, provider_id: &str, idx: usize, until: std::time::Instant) {
        self.cooldowns
            .lock()
            .unwrap()
            .insert((provider_id.to_string(), idx), until);
    }

    /// 会话应答成功:绑定亲和并顺带清理过期条目(低频写入,全扫成本可忽略)。
    /// 供 guard 的 GuardCommit 回写
    pub(super) fn bind_session(&self, session: u64, provider_id: &str, idx: usize) {
        let mut aff = self.affinity.lock().unwrap();
        aff.retain(|_, (_, _, at)| at.elapsed() < AFFINITY_KEEP);
        aff.insert(
            session,
            (provider_id.to_string(), idx, std::time::Instant::now()),
        );
    }

    /// 测试专用:脱离全局单例构造(不 bind 端口、不落盘)
    #[cfg(test)]
    pub(super) fn bare() -> Gateway {
        Self::new(0)
    }

    pub(super) fn new(port: u16) -> Self {
        Gateway {
            port,
            routes: RwLock::default(),
            last_good: Mutex::new(HashMap::new()),
            cooldowns: Mutex::new(HashMap::new()),
            affinity: Mutex::new(HashMap::new()),
            task: Mutex::new(None),
            bind_error: RwLock::new(None),
            lifecycle: tokio::sync::Mutex::new(()),
            log_dir: Mutex::new(None),
            usage: super::usage::UsageTable::default(),
        }
    }

    /// 测试专用:会话是否已有亲和绑定(guard 断言用)
    #[cfg(test)]
    pub(super) fn affinity_has(&self, session: u64) -> bool {
        self.affinity.lock().unwrap().contains_key(&session)
    }

    /// 测试专用:lastGood 粘性断言用
    #[cfg(test)]
    pub(super) fn last_good_of(&self, provider_id: &str) -> Option<usize> {
        self.last_good.lock().unwrap().get(provider_id).copied()
    }
}

// ─── 服务器 ───────────────────────────────────────────────

async fn serve_until_exit(listener: TcpListener, gateway: Arc<Gateway>) {
    let app = Router::new()
        .route("/v1/messages", post(proxy_anthropic))
        // CC 上下文核算调用同协议透传(请求体含 model,路由逻辑一致)
        .route("/v1/messages/count_tokens", post(proxy_anthropic))
        .route("/v1/responses", post(proxy_responses))
        .route("/responses", post(proxy_responses))
        .route("/v1/chat/completions", post(proxy_chat))
        .route(CHAT_PATH, post(proxy_chat))
        // 部分客户端在发起请求前先列出可用模型。
        .route("/v1/models", get(list_models))
        .route("/health", get(health))
        .with_state(Arc::clone(&gateway));
    if let Err(e) = axum::serve(listener, app).await {
        *gateway.bind_error.write().unwrap() = Some(format!("服务器异常退出: {e}"));
    }
}

async fn health(State(g): State<Arc<Gateway>>) -> Response {
    let routes = g.routes_snapshot();
    let body = format!(
        "ok (providers: {}, models: {})",
        routes.providers.len(),
        routes.models().count()
    );
    plain_response(StatusCode::OK, body)
}

/// 跨协议并集。只列出至少有一个协议能唯一指向该提供商的模型。
async fn list_models(State(g): State<Arc<Gateway>>) -> Response {
    let routes = g.routes_snapshot();
    let data: Vec<_> = routes.models()
        .filter(|&(id, _, model)| {
            [Protocol::Anthropic, Protocol::Chat, Protocol::Responses].into_iter()
                .any(|protocol| routes.resolve(protocol, model) == Ok(id))
        })
        .map(|(_, route, model)| {
            serde_json::json!({ "id": norm_model(model), "object": "model", "owned_by": route.name })
        })
        .collect();
    json_response(
        StatusCode::OK,
        serde_json::json!({ "object": "list", "data": data }),
    )
}

async fn proxy_anthropic(State(g): State<Arc<Gateway>>, req: Request) -> Response {
    proxy(g, Protocol::Anthropic, req).await
}

async fn proxy_responses(State(g): State<Arc<Gateway>>, req: Request) -> Response {
    proxy(g, Protocol::Responses, req).await
}

async fn proxy_chat(State(g): State<Arc<Gateway>>, req: Request) -> Response {
    proxy(g, Protocol::Chat, req).await
}

/// 三协议线协议族词汇(normalize 归一判定复用)
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Protocol {
    Anthropic,
    Responses,
    Chat,
}

impl Protocol {
    /// 线协议面名(使用事件的消费者归并键,前端据此区分 Claude Code 与其它工具)
    fn wire(self) -> &'static str {
        match self {
            Protocol::Anthropic => "anthropic",
            Protocol::Responses => "responses",
            Protocol::Chat => "chat",
        }
    }

    fn upstream_base(self, route: &GatewayRoute) -> Option<&Url> {
        match self {
            Protocol::Anthropic => route.endpoints.anthropic.as_ref(),
            Protocol::Responses => route.endpoints.responses.as_ref(),
            Protocol::Chat => route.endpoints.chat.as_ref(),
        }
    }

    /// 上游鉴权头族:Anthropic 端点双头(x-api-key + Bearer,智谱/DeepSeek 兼容端点实测接受);
    /// Chat 和 Responses 只发送 Bearer，避免上游拒绝多余的鉴权头。
    fn dual_auth(self) -> bool {
        matches!(self, Protocol::Anthropic)
    }
}

/// 路由只接受注册过的路径。保留 Anthropic 的 /v1，其他协议使用提供商的版本前缀。
fn join_upstream_url(protocol: Protocol, base: &Url, uri: &Uri) -> Url {
    let path = uri.path();
    let path = match protocol {
        Protocol::Anthropic if !base.path().trim_end_matches('/').ends_with("/v1") => path,
        _ => path.strip_prefix("/v1").unwrap_or(path),
    };
    let mut url = api_url(base, path);
    if let Some(query) = uri.query() {
        if let Some(existing) = base.query().filter(|q| !q.is_empty()) {
            url.set_query(Some(&format!("{existing}&{query}")));
        } else {
            url.set_query(Some(query));
        }
    }
    url
}

pub(super) async fn proxy(g: Arc<Gateway>, protocol: Protocol, req: Request) -> Response {
    let (parts, body_raw) = req.into_parts();
    // 请求体整体缓冲:换 Key 重放需要完整 body(SSE 是响应侧流式,不受影响)
    let body = match axum::body::to_bytes(body_raw, MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(e) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                "invalid_request_error",
                &format!("请求体读取失败: {e}"),
                protocol,
            )
        }
    };

    let Some(model) = extract_model(&body) else {
        g.log_gateway(Event::MissingModel);
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request_error",
            "请求缺少 model 字段,网关无法路由",
            protocol,
        );
    };

    let routes = g.routes_snapshot();
    let (id, base) = match routes.upstream(protocol, &model) {
        Ok(found) => found,
        Err(failure) => {
            let (event, status, message) = match failure {
                RouteError::Unknown => (
                    Event::UnknownModel,
                    StatusCode::NOT_FOUND,
                    format!(
                        "未知模型 {model}，网关可用模型为 {}",
                        routes.available_models(protocol)
                    ),
                ),
                RouteError::MissingEndpoint => (
                    Event::MissingEndpoint,
                    StatusCode::NOT_FOUND,
                    format!("模型 {model} 未配置 {} 协议端点", protocol.wire()),
                ),
                RouteError::Conflict => (
                    Event::ModelConflict,
                    StatusCode::CONFLICT,
                    format!(
                        "模型 {model} 在多个提供商的 {} 协议中重名，请在 AI 提供商中消除冲突",
                        protocol.wire()
                    ),
                ),
            };
            g.log_gateway(event);
            return error_response(status, "invalid_request_error", &message, protocol);
        }
    };
    let route = &routes.providers[id];
    let session = session_hash(&body);
    let body = normalize_body(protocol, &model, body);

    let url = join_upstream_url(protocol, base, &parts.uri);
    let headers = forward_headers(&parts.headers, body.len());

    let order = g.key_order(route, session);
    let mut last_error: Option<(u16, Bytes)> = None;
    // 游标式循环:最后一 Key 的瞬时失败原地重打(不前进),轮换语义不变
    let mut i = 0usize;
    let mut retry_round: u32 = 0;
    while i < order.len() {
        let idx = order[i];
        let key = &route.keys[idx];
        let mut req = crate::http::stream_client()
            .post(url.clone())
            .headers(headers.clone())
            .bearer_auth(&key.api_key);
        if protocol.dual_auth() {
            req = req.header("x-api-key", &key.api_key);
        }
        let resp = req.body(body.clone()).send().await;
        match resp {
            Err(_) => {
                log::warn!("[ai-gateway] 网络错误");
                g.log_gateway(Event::Network);
                i += 1;
                continue;
            }
            Ok(r) => {
                let status = r.status().as_u16();
                if rotatable(status) {
                    // 缓存错误响应兜底(全部 Key 失败时回放给客户端)
                    let retry_after = r
                        .headers()
                        .get(axum::http::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|s| s.trim().parse::<u64>().ok())
                        .map(std::time::Duration::from_secs);
                    let cached = read_capped(r, MAX_ERROR_BODY).await.ok();
                    if let Some(buf) = &cached {
                        last_error = Some((status, buf.clone()));
                    }
                    // 配额耗尽型(计费/配额/余额文案)长冷却:速率限制的 60s 对配额耗尽
                    // 是必然失败的空转,日/周窗口内重试无意义
                    let quota = cached.as_deref().is_some_and(quota_exhausted);
                    let cooldown = retry_after
                        .map_or(if quota { QUOTA_COOLDOWN } else { KEY_COOLDOWN }, |d| {
                            d.max(if quota { QUOTA_COOLDOWN } else { KEY_COOLDOWN })
                        });
                    g.log_gateway(Event::Upstream { status, quota });
                    // 无下家可换时的原地重试(冷却前:重试成功则 Key 无罪,不进冷却)
                    if i + 1 == order.len() && retry_round < INPLACE_RETRIES {
                        if let Some(wait) =
                            inplace_retry_wait(status, quota, retry_after, retry_round)
                        {
                            g.log_gateway(Event::Retry {
                                status,
                                round: retry_round + 1,
                                wait_secs: wait.as_secs(),
                            });
                            tokio::time::sleep(wait).await;
                            retry_round += 1;
                            continue;
                        }
                    }
                    log::warn!("[ai-gateway] 上游返回 {status}，轮换 Key");
                    g.mark_good(&route.provider_id, None);
                    g.mark_cool(
                        &route.provider_id,
                        idx,
                        std::time::Instant::now() + cooldown,
                    );
                    i += 1;
                    continue;
                }
                if status < 400 {
                    // 2xx:使用事件即时记(响应头到达 = 该模型已被使用;归一裸名合并
                    // [Nm] 后缀变体,见 usage 模块),粘性/亲和的提交移交流守护——
                    // 收到响应头 ≠ 应答成功,流中途断开(哨兵判异常/传输错误)不提交,
                    // 客户端重试走其它 Key
                    g.record_usage(
                        norm_model(&model),
                        &route.name,
                        protocol.wire(),
                        consumer_from_key(&parts.headers),
                    );
                    let commit = GuardCommit {
                        g: Arc::clone(&g),
                        provider_id: route.provider_id.clone(),
                        idx,
                        session,
                    };
                    return stream_response(r, commit, protocol);
                }
                // 非轮换错误(如模型名 400)回传客户端:Key 本身没坏不轮换,但必须落
                // 日志——CC 报 unavailable 而网关日志为空的盲区即此处。错误体很小,
                // 即时提交粘性/亲和(4xx 结构化错误证明 Key 存活)
                g.mark_good(&route.provider_id, Some(idx));
                if let Some(s) = session {
                    g.bind_session(s, &route.provider_id, idx);
                }
                let content_type = r
                    .headers()
                    .get(axum::http::header::CONTENT_TYPE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("application/json")
                    .to_string();
                let buf = read_capped(r, MAX_ERROR_BODY).await.unwrap_or_default();
                g.log_gateway(Event::Forward(status));
                // 上下文超长语义翻译:命中厂商超长文案(尤其中文)改写为协议标准错误,
                // CC 识别后自动 compact;原文案 CC 认不了,直接报错停会话
                if let Some((status, payload)) = too_long_rewrite(protocol, &buf) {
                    g.log_gateway(Event::TooLong);
                    return json_response(status, payload);
                }
                return Response::builder()
                    .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
                    .header(axum::http::header::CONTENT_TYPE, content_type)
                    .body(Body::from(buf))
                    .unwrap_or_else(|_| empty_error());
            }
        }
    }

    if let Some((status, buf)) = last_error {
        // 回放最后一个上游错误(429 等),客户端能看到真实原因
        g.log_gateway(Event::Replay(status));
        return Response::builder()
            .status(StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY))
            .header(axum::http::header::CONTENT_TYPE, "application/json")
            .body(Body::from(buf))
            .unwrap_or_else(|_| empty_error());
    }
    g.log_gateway(Event::Exhausted);
    error_response(
        StatusCode::BAD_GATEWAY,
        "api_error",
        &format!(
            "提供商 {} 的全部 Key 均不可用(网络错误或额度耗尽)",
            route.name
        ),
        protocol,
    )
}

/// 成功响应透传状态、头和数据流，仅 Anthropic SSE 检查流尾。
fn stream_response(
    upstream: reqwest::Response,
    commit: GuardCommit,
    protocol: Protocol,
) -> Response {
    let status = upstream.status();
    // 上游响应头原样透传(content-type 区分 JSON/SSE,request-id 等客户端依赖;
    // 此前遗漏透传致全部头丢失——SSE 客户端宽松解析无感,非流式 JSON 客户端解析失败)
    let mut builder = Response::builder().status(status);
    for (name, value) in upstream.headers() {
        if !is_hop_by_hop(name.as_str()) {
            builder = builder.header(name, value);
        }
    }
    let is_sse = upstream
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("text/event-stream"));
    let stream = GuardStream::new(
        upstream.bytes_stream(),
        commit,
        protocol == Protocol::Anthropic && is_sse,
    );
    builder
        // hyper 对无 content-length 的流式体自动 chunked,与上游传输语义一致
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| empty_error())
}

/// 读取响应体并截断到上限(轮换失败的错误体缓存用;正常路径不走这里)
async fn read_capped(resp: reqwest::Response, cap: usize) -> Result<Bytes, ()> {
    let mut buf: Vec<u8> = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ())?;
        if buf.len() + chunk.len() > cap {
            buf.extend_from_slice(&chunk[..cap - buf.len()]);
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf.into())
}

/// 构造转发头:透传客户端头,剥 host/鉴权/逐跳与长度相关头(长度按缓冲后的 body 重算)
fn forward_headers(src: &HeaderMap, body_len: usize) -> HeaderMap {
    let mut out = HeaderMap::new();
    for (name, value) in src {
        let n = name.as_str();
        if is_hop_by_hop(n)
            || n == "host"
            || n == "authorization"
            || n == "x-api-key"
            || n == "content-length"
        {
            continue;
        }
        // append 而非 insert:多值头(如逐行发送的多条 anthropic-beta)在迭代中逐值
        // 产出,insert 会整体替换只剩最后一个值
        out.append(name.clone(), value.clone());
    }
    if body_len > 0 {
        if let Ok(v) = axum::http::HeaderValue::from_str(&body_len.to_string()) {
            out.insert(axum::http::header::CONTENT_LENGTH, v);
        }
    }
    out
}

fn is_hop_by_hop(name: &str) -> bool {
    matches!(
        name,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
    )
}

// ─── 响应构造 ─────────────────────────────────────────────

fn error_response(status: StatusCode, kind: &str, message: &str, protocol: Protocol) -> Response {
    let payload = match protocol {
        Protocol::Anthropic => serde_json::json!({
            "type": "error",
            "error": { "type": kind, "message": message },
        }),
        Protocol::Chat | Protocol::Responses => serde_json::json!({
            "error": { "type": kind, "message": message },
        }),
    };
    json_response(status, payload)
}

/// JSON 载荷 → Response 的统一构造(超长翻译等已产载荷的路径复用)
fn json_response(status: StatusCode, payload: serde_json::Value) -> Response {
    Response::builder()
        .status(status)
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(Body::from(payload.to_string()))
        .unwrap_or_else(|_| empty_error())
}

fn plain_response(status: StatusCode, text: String) -> Response {
    Response::builder()
        .status(status)
        .header(
            axum::http::header::CONTENT_TYPE,
            "text/plain; charset=utf-8",
        )
        .body(Body::from(text))
        .unwrap_or_else(|_| empty_error())
}

/// Response::builder 失败的兜底(理论不可达:合法 status + 合法 body)
fn empty_error() -> Response {
    let mut r = Response::new(Body::empty());
    *r.status_mut() = StatusCode::BAD_GATEWAY;
    r
}

// ─── 单元测试 ─────────────────────────────────────────────

// pub(super):state/usage 模块的测试复用本模块工厂与 mock 上游基建
#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::extensions::ai_gateway::state::LOG_NAME;

    pub(in crate::extensions::ai_gateway) fn route(
        id: &str,
        anthropic: &str,
        models: &[&str],
    ) -> GatewayRoute {
        GatewayRoute {
            provider_id: id.to_string(),
            name: id.to_string(),
            endpoints: ProviderEndpoints {
                anthropic: (!anthropic.is_empty()).then(|| Url::parse(anthropic).unwrap()),
                ..Default::default()
            },
            models: models.iter().map(|s| s.to_string()).collect(),
            keys: vec![GatewayKey {
                label: "k1".into(),
                api_key: "sk-1".into(),
            }],
        }
    }

    #[test]
    fn find_route_matches_with_1m_tolerance() {
        let routes = Routes::from(vec![route(
            "zhipu",
            "https://x.cn/api/anthropic",
            &["glm-5.3[1m]"],
        )]);
        let find = |name| routes.resolve(Protocol::Anthropic, name);
        assert_eq!(find("glm-5.3"), Ok(0));
        assert_eq!(find("glm-5.3[1m]"), Ok(0));
        assert_eq!(find("glm-5.3-flash"), Err(RouteError::Unknown));
    }

    #[test]
    fn upstream_base_selects_per_protocol() {
        let r = GatewayRoute {
            endpoints: ProviderEndpoints {
                anthropic: Some(Url::parse("https://a").unwrap()),
                responses: Some(Url::parse("https://r").unwrap()),
                chat: Some(Url::parse("https://c").unwrap()),
            },
            ..route("x", "", &[])
        };
        assert_eq!(
            Protocol::Anthropic.upstream_base(&r),
            Some(&Url::parse("https://a").unwrap())
        );
        assert_eq!(
            Protocol::Responses.upstream_base(&r),
            Some(&Url::parse("https://r").unwrap())
        );
        assert_eq!(
            Protocol::Chat.upstream_base(&r),
            Some(&Url::parse("https://c").unwrap())
        );
    }

    fn upstream_url(protocol: Protocol, base: &str, path: &str) -> String {
        join_upstream_url(
            protocol,
            &crate::http::validate_endpoint_url(base).unwrap(),
            &path.parse().unwrap(),
        )
        .into()
    }

    #[test]
    fn upstream_path_avoids_duplicate_v1() {
        // Chat/Responses 端点自带 /v1:客户端 /v1/chat/completions → 端点 + /chat/completions
        assert_eq!(
            upstream_url(
                Protocol::Chat,
                "https://api.example.com/v1",
                "/v1/chat/completions?x=1"
            ),
            "https://api.example.com/v1/chat/completions?x=1"
        );
        // 客户端路径不带 /v1(base_url 已含)同样正确
        assert_eq!(
            upstream_url(
                Protocol::Chat,
                "https://api.example.com/v1",
                "/chat/completions"
            ),
            "https://api.example.com/v1/chat/completions"
        );
    }

    #[test]
    fn upstream_queries_preserve_both_sides_and_the_encoded_path() {
        assert_eq!(
            upstream_url(
                Protocol::Anthropic,
                "http://[::1]:8070/api%2Fv1/v1/?project=a%2Bb#ignore",
                "/v1/messages/count_tokens?beta=x&beta=y"
            ),
            "http://[::1]:8070/api%2Fv1/v1/messages/count_tokens?project=a%2Bb&beta=x&beta=y"
        );
        assert_eq!(
            upstream_url(
                Protocol::Chat,
                "https://api.example.com:443/v1/chat/completions/?v=1",
                "/chat/completions"
            ),
            "https://api.example.com/v1/chat/completions?v=1"
        );
    }

    #[test]
    fn join_upstream_url_dedups_endpoint_suffixes() {
        // 表单示例是完整端点:基目录拼接会双路径,防重剥掉端点尾部
        assert_eq!(
            upstream_url(
                Protocol::Responses,
                "https://api.example.com/v1/responses",
                "/v1/responses"
            ),
            "https://api.example.com/v1/responses"
        );
        assert_eq!(
            upstream_url(
                Protocol::Chat,
                "https://x.com/v1/chat/completions",
                "/v1/chat/completions"
            ),
            "https://x.com/v1/chat/completions"
        );
        // Anthropic 端点带 /v1 的自然写法:剥掉防 /v1/v1/messages
        assert_eq!(
            upstream_url(
                Protocol::Anthropic,
                "https://api.anthropic.com/v1",
                "/v1/messages"
            ),
            "https://api.anthropic.com/v1/messages"
        );
        // 常规基目录不受影响
        assert_eq!(
            upstream_url(
                Protocol::Anthropic,
                "https://open.bigmodel.cn/api/anthropic",
                "/v1/messages"
            ),
            "https://open.bigmodel.cn/api/anthropic/v1/messages"
        );
    }

    #[test]
    fn forward_headers_strips_auth_host_length() {
        let mut src = HeaderMap::new();
        src.insert("host", "127.0.0.1:8788".parse().unwrap());
        src.insert("authorization", "Bearer old".parse().unwrap());
        src.insert("x-api-key", "old".parse().unwrap());
        src.insert("content-type", "application/json".parse().unwrap());
        src.insert("anthropic-version", "2023-06-01".parse().unwrap());
        let out = forward_headers(&src, 42);
        assert!(out.get("host").is_none());
        assert!(out.get("authorization").is_none());
        assert!(out.get("x-api-key").is_none());
        assert_eq!(out.get("content-type").unwrap(), "application/json");
        assert_eq!(out.get("anthropic-version").unwrap(), "2023-06-01");
        assert_eq!(out.get("content-length").unwrap(), "42");
    }

    #[test]
    fn forward_headers_preserves_multi_value_headers() {
        // 客户端逐行发送多条 anthropic-beta(context-1m 等能力开关)必须全量到达上游,
        // 迭代逐值产出 + insert 整体替换会只剩最后一个值
        let mut src = HeaderMap::new();
        src.append("anthropic-beta", "context-1m-2025-08-07".parse().unwrap());
        src.append("anthropic-beta", "oauth-2025-04-20".parse().unwrap());
        let out = forward_headers(&src, 1);
        let betas: Vec<&str> = out
            .get_all("anthropic-beta")
            .iter()
            .map(|v| v.to_str().unwrap())
            .collect();
        assert_eq!(betas, vec!["context-1m-2025-08-07", "oauth-2025-04-20"]);
    }

    #[test]
    fn key_order_prefers_last_good() {
        let g = Gateway::bare();
        let r = route("zhipu", "", &[]);
        let order = g.key_order(&r, None);
        assert_eq!(order, vec![0]);

        // 多 Key:粘性置首
        let multi = GatewayRoute {
            keys: vec![
                GatewayKey {
                    label: "a".into(),
                    api_key: "1".into(),
                },
                GatewayKey {
                    label: "b".into(),
                    api_key: "2".into(),
                },
                GatewayKey {
                    label: "c".into(),
                    api_key: "3".into(),
                },
            ],
            ..route("zhipu2", "", &[])
        };
        g.mark_good("zhipu2", Some(2));
        assert_eq!(g.key_order(&multi, None), vec![2, 0, 1]);
        g.mark_good("zhipu2", None);
        assert_eq!(g.key_order(&multi, None), vec![0, 1, 2]);

        // lastGood 越界(删 Key 后)回退配置序
        g.mark_good("zhipu2", Some(9));
        assert_eq!(g.key_order(&multi, None), vec![0, 1, 2]);
    }

    #[test]
    fn key_order_affinity_and_cooldown() {
        let g = Arc::new(Gateway::bare());
        let multi = GatewayRoute {
            keys: vec![
                GatewayKey {
                    label: "a".into(),
                    api_key: "1".into(),
                },
                GatewayKey {
                    label: "b".into(),
                    api_key: "2".into(),
                },
                GatewayKey {
                    label: "c".into(),
                    api_key: "3".into(),
                },
            ],
            ..route("zhipu", "", &[])
        };
        // 会话亲和优先于 lastGood:会话绑 Key 1(置首),其余按配置序
        g.bind_session(42, "zhipu", 1);
        g.mark_good("zhipu", Some(2));
        assert_eq!(g.key_order(&multi, Some(42)), vec![1, 0, 2]);
        // 非本提供商的亲和不影响
        assert_eq!(g.key_order(&multi, Some(7)), vec![2, 0, 1]);
        // 冷却的 Key 排队尾(粘性 Key 1 冷却 → 让位给下一位)
        g.mark_cool("zhipu", 1, std::time::Instant::now() + KEY_COOLDOWN);
        let order = g.key_order(&multi, Some(42));
        assert_eq!(order.last(), Some(&1));
        // 全部冷却退化为粘性序(仍可服务)
        for i in 0..3 {
            g.mark_cool("zhipu", i, std::time::Instant::now() + KEY_COOLDOWN);
        }
        assert_eq!(g.key_order(&multi, None).len(), 3);
    }

    #[test]
    fn inplace_retry_wait_decides_transient_pressure_only() {
        use std::time::Duration;
        // 瞬时 429/5xx:1s 起倍增
        assert_eq!(
            inplace_retry_wait(429, false, None, 0),
            Some(Duration::from_secs(1))
        );
        assert_eq!(
            inplace_retry_wait(503, false, None, 1),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            inplace_retry_wait(429, false, None, 2),
            Some(Duration::from_secs(4))
        );
        // Retry-After 优先;倍增后超 8s 放弃
        assert_eq!(
            inplace_retry_wait(429, false, Some(Duration::from_secs(5)), 0),
            Some(Duration::from_secs(5))
        );
        assert_eq!(
            inplace_retry_wait(429, false, Some(Duration::from_secs(5)), 1),
            None
        );
        // Retry-After 本身超 8s:长等待不值得占住,回放让客户端决策
        assert_eq!(
            inplace_retry_wait(429, false, Some(Duration::from_secs(30)), 0),
            None
        );
        // 配额耗尽型(窗口内必然失败)与鉴权类失败(换 Key 才有意义)不原地重试
        assert_eq!(inplace_retry_wait(429, true, None, 0), None);
        assert_eq!(inplace_retry_wait(401, false, None, 0), None);
        assert_eq!(inplace_retry_wait(403, false, None, 0), None);
    }

    #[test]
    fn rotatable_covers_auth_quota_timeout_and_5xx() {
        for s in [401u16, 402, 403, 404, 408, 429, 500, 502, 503, 504, 529] {
            assert!(rotatable(s), "{s} 应可轮换");
        }
        // 请求级错误不轮换(400 参数错误)
        assert!(!rotatable(400));
    }

    /// 同表重推(改开关/别名等无关 sync)保留冷却/亲和/粘性;换表才清(idx 错位防线)。
    /// enabled=false 不触端口 bind,测试可与其它用例并存
    #[tokio::test]
    async fn update_preserves_runtime_state_when_routes_unchanged() {
        let dir = std::env::temp_dir().join(format!("voidnix-gw-keep-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let g = Arc::new(Gateway::bare());
        let multi = GatewayRoute {
            keys: vec![
                GatewayKey {
                    label: "a".into(),
                    api_key: "1".into(),
                },
                GatewayKey {
                    label: "b".into(),
                    api_key: "2".into(),
                },
            ],
            ..route("zhipu", "", &[])
        };
        g.update(false, vec![multi.clone()].into(), &dir)
            .await
            .unwrap();
        g.bind_session(42, "zhipu", 1);
        g.update(false, vec![multi.clone()].into(), &dir)
            .await
            .unwrap();
        assert_eq!(
            g.key_order(&multi, Some(42)),
            vec![1, 0],
            "同表重推不清亲和"
        );
        // 换表(头部插一把 Key,idx 语义变化)即清:亲和失效回配置序;usage 是历史
        // 事实无 idx 语义,换表同样保留(与冷却/亲和的清形成对照)
        g.record_usage("glm-5.3", "zhipu", "anthropic", None);
        let mut changed = multi.clone();
        changed.keys.insert(
            0,
            GatewayKey {
                label: "x".into(),
                api_key: "9".into(),
            },
        );
        g.update(false, vec![changed].into(), &dir).await.unwrap();
        assert_eq!(g.key_order(&multi, Some(42)), vec![0, 1], "换表清亲和");
        assert_eq!(g.usage_snapshot().len(), 1, "换表保留使用统计");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ─── 端到端 proxy(mock 上游)────────────────────────

    /// 临时上游 mock(127.0.0.1:0 临时端口):逐次记录到达的原始请求体,恒按脚本
    /// 应答。fallback 接任意路径(测试不必关心 join_upstream_url 的路径整形),
    /// tests 直调 proxy() 端到端,网关侧无需 socket
    pub(in crate::extensions::ai_gateway) async fn spawn_upstream(
        status: u16,
        body: &'static [u8],
        headers: Vec<(&'static str, String)>,
        seen: Arc<Mutex<Vec<Bytes>>>,
    ) -> String {
        let app = Router::new().fallback(post(move |req: Request| {
            let seen = Arc::clone(&seen);
            async move {
                let bytes = axum::body::to_bytes(req.into_body(), 1024 * 1024)
                    .await
                    .unwrap();
                seen.lock().unwrap().push(bytes);
                let mut resp = Response::builder().status(status);
                for (k, v) in &headers {
                    resp = resp.header(*k, v);
                }
                resp.body(Body::from(body)).unwrap()
            }
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    /// 裸 Gateway 直写路由表(proxy 的最小装配,不经 update 的持久化副作用)
    pub(in crate::extensions::ai_gateway) fn gateway_with(
        routes: Vec<GatewayRoute>,
    ) -> Arc<Gateway> {
        let g = Arc::new(Gateway::bare());
        *g.routes.write().unwrap() = Arc::new(routes.into());
        g
    }

    pub(in crate::extensions::ai_gateway) fn anthropic_post(body: &str) -> Request {
        Request::builder()
            .method("POST")
            .uri("/v1/messages")
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    }

    #[tokio::test]
    async fn same_name_routes_by_protocol_and_rejects_ambiguity_after_reload() {
        let dir = tempfile::tempdir().unwrap();
        let a = Arc::default();
        let b = Arc::default();
        let chat = spawn_upstream(200, b"{}", vec![], Arc::clone(&a)).await;
        let messages = spawn_upstream(200, b"{}", vec![], Arc::clone(&b)).await;
        let mut first = route("A", "", &["shared", "shared[1m]"]);
        first.endpoints.chat = Some(Url::parse(&chat).unwrap());
        let second = route("B", &messages, &["shared[2m]", "unique"]);
        let gateway = gateway_with(vec![first.clone(), second.clone()]);
        let post = || anthropic_post(r#"{"model":"shared[1m]","messages":[]}"#);
        let send = || proxy(gateway.clone(), Protocol::Anthropic, post());
        assert_eq!(send().await.status(), StatusCode::OK);
        assert!(a.lock().unwrap().is_empty());
        let received = b.lock().unwrap().pop().unwrap();
        assert_eq!(extract_model(&received).as_deref(), Some("shared"));

        let list = list_models(State(gateway.clone())).await;
        let bytes = axum::body::to_bytes(list.into_body(), MAX_BODY_BYTES)
            .await
            .unwrap();
        let list: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let items = list["data"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0]["owned_by"], "A");
        assert_eq!(items[1]["owned_by"], "B");

        first.endpoints.anthropic = first.endpoints.chat.clone();
        let mut providers = vec![first, second];
        for _ in 0..2 {
            providers.reverse();
            gateway
                .update(false, providers.clone().into(), dir.path())
                .await
                .unwrap();
            let response = send().await;
            assert_eq!(response.status(), StatusCode::CONFLICT);
            let bytes = axum::body::to_bytes(response.into_body(), MAX_ERROR_BODY)
                .await
                .unwrap();
            let error: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(error["type"], "error");
            assert!(error["error"]["message"].as_str().unwrap().contains("重名"));
            let routes = gateway.routes_snapshot();
            assert_eq!(routes.available_models(Protocol::Anthropic), "unique");
            assert_eq!(routes.available_models(Protocol::Chat), "shared");
        }
        assert!(a.lock().unwrap().is_empty() && b.lock().unwrap().is_empty());
        assert_eq!(gateway.usage_snapshot().len(), 1);
        let log = std::fs::read_to_string(dir.path().join(LOG_NAME)).unwrap();
        assert_eq!(log.lines().count(), 2);
        assert!(log
            .lines()
            .all(|line| line.ends_with("] route model_conflict")));
    }

    /// 配额文案 → 30min 长冷却 + 禁原地重试(轮换策略端到端接线:词表判定在
    /// normalize 单测覆盖,此处验证 proxy 主流程消费判定结果)
    #[tokio::test]
    async fn quota_wording_gets_long_cooldown_without_inplace_retry() {
        let quota_body: &'static [u8] =
            r#"{"error":{"message":"已达到今日额度上限,今日额度已用完 PRIVATE-echo"}}"#.as_bytes();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_upstream(
            429,
            quota_body,
            vec![("retry-after", "0".to_string())],
            Arc::clone(&seen),
        )
        .await;
        let dir = tempfile::tempdir().unwrap();
        let mut provider = route("plain", &base, &["glm-5.3"]);
        provider.name = "PRIVATE-provider".into();
        provider.keys[0].label = "PRIVATE-label".into();
        let g = gateway_with(vec![]);
        g.update(false, vec![provider].into(), dir.path())
            .await
            .unwrap();
        let resp = proxy(
            Arc::clone(&g),
            Protocol::Anthropic,
            anthropic_post(r#"{"model":"glm-5.3","messages":[{"role":"user","content":"hi"}]}"#),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
        let body = axum::body::to_bytes(resp.into_body(), MAX_ERROR_BODY)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), quota_body);
        let log = std::fs::read_to_string(dir.path().join(LOG_NAME)).unwrap();
        assert!(log.contains("upstream 429 quota=true") && log.contains("replay 429"));
        assert!(
            !log.contains("PRIVATE-") && !log.contains("glm-5.3"),
            "{log}"
        );
        assert_eq!(seen.lock().unwrap().len(), 1, "配额型不做原地重试");
        let cooled = g
            .cooldowns
            .lock()
            .unwrap()
            .get(&("plain".to_string(), 0))
            .copied()
            .expect("配额型落冷却");
        let remain = cooled
            .saturating_duration_since(std::time::Instant::now())
            .as_secs();
        assert!(remain >= 1700, "30min 配额长冷却(remain={remain})");
    }

    #[tokio::test]
    async fn unavailable_log_does_not_change_rotation_retries_or_replay() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(LOG_NAME)).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let base = spawn_upstream(
            503,
            b"PRIVATE-response",
            vec![("retry-after", "0".into())],
            Arc::clone(&seen),
        )
        .await;
        let mut provider = route("plain", &base, &["test"]);
        provider.keys.push(GatewayKey {
            label: "k2".into(),
            api_key: "sk-2".into(),
        });
        let g = gateway_with(vec![]);
        g.update(false, vec![provider].into(), dir.path())
            .await
            .unwrap();
        let resp = proxy(
            Arc::clone(&g),
            Protocol::Anthropic,
            anthropic_post(r#"{"model":"test"}"#),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
        let body = axum::body::to_bytes(resp.into_body(), MAX_ERROR_BODY)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), b"PRIVATE-response");
        assert_eq!(g.cooldowns.lock().unwrap().len(), 2);
        assert_eq!(seen.lock().unwrap().len(), 2 + INPLACE_RETRIES as usize);
    }
}
