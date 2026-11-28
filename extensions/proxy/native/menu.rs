//! 代理菜单栏贡献：打开扩展 + 连接状态 CheckItem（可点切换连接）+「订阅 / 节点」子菜单
//!（标签直接展示当前选择）。显隐由 menubarVisible 常显开关控制（替代原「已连接才显示」
//! 逻辑），见 config.ts 与 set_proxy_menubar_visible。

use super::controller;
use super::core;
use super::lifecycle::{
    controller_endpoint, parse_node_menu, read_run_params, start_core, stop_core, tun_confirmed,
    MenuSubscription, NodeMenuSnapshot, ProxyState,
};
use crate::runtime::menubar::{MenuBarContribution, MenuEntry};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// 菜单栏连接进行中守卫：连接含提权安装等慢路径（密码弹窗期间用户可能重开菜单再点），
/// 二次点击直接忽略（镜像 awake 的 engaging 守卫，防 osascript 授权对话框叠加）。
static CONNECTING: AtomicBool = AtomicBool::new(false);

/// 菜单项 id 前缀：子菜单动态项（订阅 / 节点索引），与静态项（proxy_open 等）区分。
const SUB_PREFIX: &str = "proxy_sub:";
const NODE_PREFIX: &str = "proxy_node:";

/// 节点快照代次：每次成功刷新 `node_menu` 自增，写入菜单项 id（`proxy_node:<gen>:<idx>`），
/// 点击时与当前快照比对——菜单打开期间后台刷新替换快照后，旧菜单项索引不再对应当前
/// 列表，宁可丢弃点击也不选错节点（框架只跳过 NSMenu 重建，不阻止快照更新）。
static NODE_MENU_GEN: AtomicU64 = AtomicU64::new(0);

/// 拉取主分组快照刷新菜单（best-effort）：「节点」子菜单当前节点 + 列表。
/// 菜单栏贡献段隐藏时节点快照无消费者，直接跳过 `/proxies` 拉取与菜单重建；
/// 开启时由 `set_proxy_menubar_visible` 主动补一次刷新。
pub(crate) async fn refresh_proxy_menu(app: &AppHandle) {
    let state = app.state::<ProxyState>();
    if !state.menubar_visible.load(Ordering::Relaxed) {
        return;
    }
    if let Ok((base, secret)) = controller_endpoint(&state) {
        if let Ok(val) = controller::get_proxies(&base, &secret).await {
            let generation = NODE_MENU_GEN.fetch_add(1, Ordering::Relaxed) + 1;
            *crate::runtime::lock_or_recover(&state.node_menu) =
                parse_node_menu(&val).map(|mut snapshot| {
                    snapshot.generation = generation;
                    snapshot
                });
        }
    }
    crate::runtime::menubar::refresh(app);
}

/// 解析 config.json 的 subscriptions 字段（纯函数，便于单测）。id 缺失的条目跳过；
/// name / proxyCount 缺失回退空串 / 0（老配置或手动编辑不视为错误）。
fn parse_subscriptions(v: &Value) -> Vec<MenuSubscription> {
    v.get("subscriptions")
        .and_then(|s| s.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    let id = s.get("id").and_then(|x| x.as_str())?;
                    Some(MenuSubscription {
                        id: id.to_string(),
                        name: s
                            .get("name")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string(),
                        proxy_count: s.get("proxyCount").and_then(Value::as_u64).unwrap_or(0),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 前端首次同步前 / 同步失败时的启动兜底：读 config.json 订阅列表。
fn read_subscriptions(app: &AppHandle) -> Vec<MenuSubscription> {
    let Ok(dir) = crate::runtime::storage::ext_data_dir(app, "proxy") else {
        return vec![];
    };
    let Ok(text) = std::fs::read_to_string(dir.join("config.json")) else {
        return vec![];
    };
    serde_json::from_str::<Value>(&text)
        .map(|v| parse_subscriptions(&v))
        .unwrap_or_default()
}

/// 菜单快照：menubar_visible 开启时恒贡献「打开扩展」+ 连接状态 CheckItem（勾选态反映
/// enabled，点击切换连接；当前节点由节点子菜单标签承载）+ 多订阅时
/// 「订阅：<当前订阅名>」子菜单、已连接时「节点:<当前节点名>」子菜单；关闭时返回空段。
fn build_proxy(app: &AppHandle) -> Vec<MenuEntry> {
    let state = app.state::<ProxyState>();
    if !state.menubar_visible.load(Ordering::Relaxed) {
        return vec![];
    }
    let enabled = state.enabled.load(Ordering::Relaxed);
    let snapshot = crate::runtime::lock_or_recover(&state.node_menu).clone();
    let mut entries = vec![MenuEntry::Item {
        id: "proxy_open".into(),
        label: "打开扩展".into(),
        enabled: true,
    }];
    // 核心有新版时追加提示项（数据源 ProxyState.core_update，视图检查/启动静默检查写入）：
    // 点击打开扩展走现有「更新」按钮（更新涉及提权停内核，不从菜单路径直接发起）
    if let Some(latest) = crate::runtime::lock_or_recover(&state.core_update).clone() {
        entries.push(MenuEntry::Item {
            id: "proxy_core_update".into(),
            label: format!("更新内核（{latest}）"),
            enabled: true,
        });
    }
    // 连接状态置顶（开关是主操作）
    entries.push(MenuEntry::CheckItem {
        id: "proxy_toggle".into(),
        label: if enabled {
            "已连接".into()
        } else {
            "开启代理".into()
        },
        checked: enabled,
    });
    // 订阅子菜单：多订阅才有切换意义（单项勾选即当前态）。数据优先取前端 config 同步的
    // menu_state——config.json 落盘有 300ms 防抖，Rust 直读磁盘会在切换后短暂（核心未
    // 运行时直到下次刷新）展示旧激活订阅；启动早期前端尚未同步时回退读盘。仅展示有节点的
    // 订阅：订阅行对空订阅的回车语义是打开编辑，菜单不应提供绕过该守卫的激活入口。
    let menu_state = crate::runtime::lock_or_recover(&state.menu_state).clone();
    let (all_subs, active) = match menu_state {
        Some(m) => (m.subscriptions, m.active_sub_id),
        None => (
            read_subscriptions(app),
            read_run_params(app)
                .map(|p| p.active_sub_id)
                .unwrap_or_default(),
        ),
    };
    let subs: Vec<MenuSubscription> = all_subs.into_iter().filter(|s| s.proxy_count > 0).collect();
    if subs.len() > 1 {
        let label = match subs.iter().find(|s| s.id == active) {
            // 激活项可见但未命名（有节点、名称留空）：显式标「未命名订阅」
            Some(s) if s.name.is_empty() => "订阅：未命名订阅".to_string(),
            Some(s) => format!("订阅：{}", s.name),
            // 无激活 / 激活项是空草稿（已过滤）：不伪造名称
            None => "订阅".to_string(),
        };
        entries.push(MenuEntry::Submenu {
            label,
            items: subs
                .into_iter()
                .map(|s| MenuEntry::CheckItem {
                    id: format!("{SUB_PREFIX}{}", s.id),
                    label: if s.name.is_empty() {
                        "未命名订阅".into()
                    } else {
                        s.name
                    },
                    checked: s.id == active,
                })
                .collect(),
        });
    }
    // 节点子菜单：仅已连接（节点列表来自 controller 快照；未连接时无意义）。
    // 标签直接展示当前节点名（状态行不再单列「已连接：节点」）
    if enabled {
        if let Some(NodeMenuSnapshot {
            names,
            now,
            generation,
            ..
        }) = snapshot
        {
            if !names.is_empty() {
                entries.push(MenuEntry::Submenu {
                    label: now
                        .as_deref()
                        .filter(|n| !n.is_empty())
                        .map(|n| format!("节点：{n}"))
                        .unwrap_or_else(|| "节点".into()),
                    items: names
                        .into_iter()
                        .enumerate()
                        .map(|(i, name)| MenuEntry::CheckItem {
                            id: format!("{NODE_PREFIX}{generation}:{i}"),
                            label: name.clone(),
                            checked: now.as_deref() == Some(name.as_str()),
                        })
                        .collect(),
                });
            }
        }
    }
    entries
}

/// 解析节点菜单项 id（`proxy_node:<generation>:<index>`）。
fn parse_node_item_id(id: &str) -> Option<(u64, usize)> {
    let (generation, index) = id.strip_prefix(NODE_PREFIX)?.split_once(':')?;
    Some((generation.parse().ok()?, index.parse().ok()?))
}

/// 菜单点击：打开扩展（含「更新内核」提示项，更新动作在视图内完成）/ 切换连接 / 切换订阅 /
/// 切换节点。断开走 stop_core（热重载 idle）；连接走 start_core，未过首启流程（未确认
/// TUN 告知 / 核心未就绪 / 无运行参数）回退打开扩展走完整流程。
fn on_proxy_event(app: &AppHandle, id: &str) {
    if id == "proxy_open" || id == "proxy_core_update" {
        open_extension(app);
        return;
    }
    // 订阅切换：发事件回前端执行（写 config + proxy_set_active_subscription 热重载，
    // 与订阅二级界面 setActiveSubscription 同一链路）
    if let Some(sub_id) = id.strip_prefix(SUB_PREFIX) {
        if sub_id.is_empty() {
            return;
        }
        let _ = app.emit(
            "proxy-menubar-set-active-sub",
            serde_json::json!({ "id": sub_id }),
        );
        return;
    }
    // 节点切换：不经前端 config（节点选择是 mihomo 运行态，store-selected 持久化由内核
    // cache.db 承担），直接 PUT controller；完成后刷新菜单快照 + 通知前端刷新节点列表
    if let Some((generation, idx)) = parse_node_item_id(id) {
        let snapshot =
            crate::runtime::lock_or_recover(&app.state::<ProxyState>().node_menu).clone();
        let Some(NodeMenuSnapshot {
            group,
            names,
            generation: current_generation,
            ..
        }) = snapshot
        else {
            return;
        };
        // 菜单打开期间后台刷新替换了快照：旧代菜单项的索引已不对应新列表，丢弃点击
        // （框架只跳过 NSMenu 重建，不阻止快照更新）
        if generation != current_generation {
            return;
        }
        let Some(name) = names.get(idx).cloned() else {
            return;
        };
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<ProxyState>();
            let Ok((base, secret)) = controller_endpoint(&state) else {
                return;
            };
            if let Err(e) = controller::select_proxy(&base, &secret, &group, &name).await {
                let _ = app.emit(
                    "proxy-status",
                    super::lifecycle::ProxyStatus {
                        kind: "error".into(),
                        msg: e,
                    },
                );
                return;
            }
            refresh_proxy_menu(&app).await;
            // 字符串 payload：前端 listen<string>，与节点名一一对应（勿改回对象）
            let _ = app.emit("proxy-node-selected", name);
        });
        return;
    }
    if id == "proxy_toggle" {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = app.state::<ProxyState>();
            if state.enabled.load(Ordering::Relaxed) {
                if let Err(e) = stop_core(&app, &state).await {
                    // 经 proxy-status 事件反馈（前端面板监听显示 toast），不再只 eprintln 静默
                    let _ = app.emit(
                        "proxy-status",
                        super::lifecycle::ProxyStatus {
                            kind: "error".into(),
                            msg: e,
                        },
                    );
                    return;
                }
                let _ = app.emit("proxy-enabled", false);
                crate::runtime::menubar::refresh(&app);
                return;
            }
            if !tun_confirmed(&app) || !core::core_status(&app).downloaded {
                open_extension(&app);
                return;
            }
            let Some(params) = read_run_params(&app) else {
                open_extension(&app);
                return;
            };
            if CONNECTING.swap(true, Ordering::Relaxed) {
                return; // 连接进行中（提权弹窗等慢路径），忽略二次点击
            }
            // 与 set_proxy_enabled 开启路径对齐：start → refresh → emit → 拉节点名
            let result = start_core(&app, &state, params).await;
            CONNECTING.store(false, Ordering::Relaxed);
            if let Err(e) = result {
                let _ = app.emit(
                    "proxy-status",
                    super::lifecycle::ProxyStatus {
                        kind: "error".into(),
                        msg: e,
                    },
                );
                return;
            }
            crate::runtime::menubar::refresh(&app);
            let _ = app.emit("proxy-enabled", true);
            refresh_proxy_menu(&app).await;
        });
    }
}

/// emit open-extension 打开代理视图。show 由前端 listener 控制（wasVisible=false 时
/// setActiveExtension → rAF → showWindow），避免 Rust 立即 show 时 webview 仍为旧视图的闪现。
fn open_extension(app: &AppHandle) {
    let was_visible = crate::runtime::shortcut::is_window_visible();
    let _ = app.emit(
        "open-extension",
        serde_json::json!({ "id": "proxy", "wasVisible": was_visible }),
    );
}

/// setup 内注册菜单贡献段。
pub(crate) fn register() {
    crate::runtime::menubar::register(MenuBarContribution {
        title: "代理",
        order: 40,
        build: Arc::new(build_proxy),
        on_event: Arc::new(on_proxy_event),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_node_item_id_requires_generation_and_index() {
        assert_eq!(parse_node_item_id("proxy_node:7:2"), Some((7, 2)));
        assert_eq!(parse_node_item_id("proxy_node:0:0"), Some((0, 0)));
        assert_eq!(parse_node_item_id("proxy_node:7"), None);
        assert_eq!(parse_node_item_id("proxy_node:x:1"), None);
        assert_eq!(parse_node_item_id("proxy_node:1:x"), None);
        assert_eq!(parse_node_item_id("proxy_sub:abc"), None);
    }

    #[test]
    fn menu_subscription_deserializes_frontend_camel_case() {
        // proxy_sync_menu_state 的嵌套结构按 camelCase 接收；老配置缺字段用 default 兜底，
        // 不能让整个快照反序列化失败（否则菜单会一直停在旧状态）
        let s: MenuSubscription = serde_json::from_value(serde_json::json!({
            "id": "a",
            "name": "机场 A",
            "proxyCount": 7
        }))
        .unwrap();
        assert_eq!(s.proxy_count, 7);
        assert_eq!(s.name, "机场 A");

        let s: MenuSubscription = serde_json::from_value(serde_json::json!({ "id": "b" })).unwrap();
        assert_eq!(s.name, "");
        assert_eq!(s.proxy_count, 0);
    }

    #[test]
    fn parse_subscriptions_reads_name_and_proxy_count() {
        let v: Value = serde_json::from_str(
            r#"{"subscriptions":[
                {"id":"a","name":"机场 A","proxyCount":42},
                {"id":"b","name":"","proxyCount":0},
                {"name":"no-id","proxyCount":3}
            ]}"#,
        )
        .unwrap();
        let subs = parse_subscriptions(&v);
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].id, "a");
        assert_eq!(subs[0].name, "机场 A");
        assert_eq!(subs[0].proxy_count, 42);
        assert_eq!(subs[1].id, "b");
        assert_eq!(subs[1].proxy_count, 0);
        // 无 subscriptions / 非法结构 → 空
        assert!(parse_subscriptions(&serde_json::json!({})).is_empty());
    }
}
