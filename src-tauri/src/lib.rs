mod extensions;
mod http;
mod platform;
mod runtime;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WKWebView 文本输入去 web 化：启动即落 app 域 defaults 关断智能引号/破折号/
    // 文本替换/自动改正（须在首个 webview 创建前，WebContent 进程启动时读取）。
    // 见 platform/input.rs。
    platform::input::disable_automatic_text_rewrites();

    // panic hook：持久化 panic 消息 + location 到 ~/Library/Logs/Voidnix/。
    // panic=abort 下默认仅打 stderr（常被 Popen PIPE 吞掉），macOS 崩溃报告对 stripped
    // binary 只有地址无符号。panic location 经 #[track_caller] 编译时嵌入，不受 strip 影响。
    std::panic::set_hook(Box::new(|info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "?".into());
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(|s| s.as_str()))
            .unwrap_or("<non-string panic>");
        let msg = format!("[panic] {loc} {payload}\n");
        eprint!("{msg}");
        if let Some(home) = dirs::home_dir() {
            let dir = home.join("Library/Logs/Voidnix");
            let _ = std::fs::create_dir_all(&dir);
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join("panic.log"))
                .and_then(|mut f| std::io::Write::write_all(&mut f, msg.as_bytes()));
            let _ = ts;
        }
    }));

    // 自定义 tokio 运行时：4 worker 覆盖启动器峰值异步负载（agent 流式 + translate +
    // 搜索 + IPC 并发）。CPU 密集任务走 spawn_blocking 独立线程池，不占 worker。
    // 默认按逻辑核心数（10+）开 worker，对 idle-first 启动器纯属浪费——每 worker
    // 常驻独立栈 + 任务队列 + 分配 arena，削减可线性降低基线内存。
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("Failed to build tokio runtime");
    tauri::async_runtime::set(runtime.handle().clone());
    std::mem::forget(runtime);

    let builder = tauri::Builder::default()
        // single-instance 回调在 tokio worker 执行；show_main 全链路是 NSWindow/
        // AppKit 主线程限定操作，直接调用会在 makeKeyWindow 触发主线程断言崩溃
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let app = app.clone();
            let _ = app.clone().run_on_main_thread(move || {
                crate::runtime::window::show_main(&app);
            });
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_process::init());

    let builder = extensions::configure_app!(builder);

    builder
        .setup(|app| {
            let boot_start = std::time::Instant::now();

            // 启动期统一清理 /tmp 残留（覆盖 voidnix_*、voidnix-icon-*、voidnix/picker.jpg）
            crate::runtime::storage::cleanup_all_voidnix_temps();

            // pre-bootstrap：框架级共享资源（串行，bootstrap 之前）。AX timeout 多扩展共享，
            // 不可下沉扩展 setup（concurrent bootstrap 无法保证时序）。
            #[cfg(target_os = "macos")]
            {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                crate::platform::selection::init_ax_timeout();
            }
            let t_pre = boot_start.elapsed();

            // register_all 由 sync-extensions 生成，与 .plugin() 同源，禁止手写扩展清单
            let registry = crate::extensions::register_all(
                crate::runtime::registry::ExtensionRegistry::new(),
            );
            let t_build = boot_start.elapsed();

            // block_on 探针：确认 setup 同步闭包内可安全 block_on（非 tokio worker 嵌套）。
            tauri::async_runtime::block_on(async {});

            crate::runtime::registry::bootstrap(app, registry)?;
            let t_boot = boot_start.elapsed();

            // 框架级主窗口配置（panel 转换 + 圆角）；扩展窗口配置由各扩展 setup 自管
            #[cfg(target_os = "macos")]
            crate::runtime::window::configure_main_window(app.handle());

            // 启动埋点：量化 pre-bootstrap(串行) + bootstrap(join_all concurrent) 耗时，
            // 验证 Rust bootstrap <100ms 目标。debug 构建打印，release 静默。
            // 注：block_on(join_all) 为单线程上的并发交错（cooperative），非多核并行；
            // 多数 setup 内部 spawn_blocking 委托，实际差异不大。
            if cfg!(debug_assertions) {
                let pre = t_pre.as_secs_f64() * 1000.0;
                let build = (t_build - t_pre).as_secs_f64() * 1000.0;
                let boot = (t_boot - t_build).as_secs_f64() * 1000.0;
                let total = t_boot.as_secs_f64() * 1000.0;
                eprintln!(
                    "[boot] pre-bootstrap={pre:.1}ms build-registry={build:.1}ms bootstrap(concurrent)={boot:.1}ms rust-total={total:.1}ms (target <100ms bootstrap: {})",
                    if boot < 100.0 { "PASS" } else { "OVER" }
                );
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building launcher")
        .run(|app, event| {
            // app 退出（quit_app / 系统退出）：执行扩展注册的退出钩子（如 proxy dev 变体
            // 清理 LaunchDaemon）。tauri dev 改码重载走 SIGKILL 不经此处，开发迭代不受提权弹框打扰。
            if let tauri::RunEvent::Exit = event {
                crate::runtime::exit::run_exit_hooks(app);
            }
        });
}
