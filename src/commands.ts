// Tauri 命令名常量单一源（替换原 specta 生成的 bindings.ts）。
// 禁止裸 invoke('xxx')，统一走 CMD.xxx 通道；类型手写于 types/ 与各扩展。
// check:commands CI 对此文件与 Rust #[tauri::command] 集合作双向差集校验。
export const CMD = {
  // —— 窗口 / 应用（框架）——
  hideWindow: 'hide_window',
  showWindow: 'show_window',
  isAppActive: 'is_app_active',
  getHomeDir: 'get_home_dir',
  pickDirectory: 'pick_directory',
  pickFiles: 'pick_files',
  setMainFrame: 'set_main_frame',
  getWindowMaxHeight: 'get_window_max_height',
  getMainFrame: 'get_main_frame',
  isMainWindowVisible: 'is_main_window_visible',
  kickWebviewRender: 'kick_webview_render',
  setWindowAppearance: 'set_window_appearance',
  getCachedAppearance: 'get_cached_appearance',
  showToast: 'show_toast',
  openExternal: 'open_external',
  setMenubarVisible: 'set_menubar_visible',
  setUpdateVersion: 'set_update_version',
  httpGet: 'http_get',
  openExtensionSubview: 'open_extension_subview',
  quitApp: 'quit_app',
  revealInFinder: 'reveal_in_finder',
  openPrivacySettings: 'open_privacy_settings',
  showPermDragHint: 'show_perm_drag_hint',
  hidePermDragHint: 'hide_perm_drag_hint',
  // —— 自测模式（环境变量驱动，前端 main.ts 消费）——
  isSelfTestMode: 'is_self_test_mode',
  selfTestDiag: 'self_test_diag',

  // —— 开机自启（SMAppService Login Item，macOS 13+）——
  isAutostartEnabled: 'is_autostart_enabled',
  enableAutostart: 'enable_autostart',
  disableAutostart: 'disable_autostart',

  // —— 权限（框架）——
  checkAppNotarized: 'check_app_notarized',
  checkAccessibilityPermission: 'check_accessibility_permission',
  requestAccessibilityPermission: 'request_accessibility_permission',
  checkScreenRecordingPermission: 'check_screen_recording_permission',
  requestScreenRecordingPermission: 'request_screen_recording_permission',
  checkFullDiskAccessPermission: 'check_full_disk_access_permission',

  // —— 全局快捷键 / 录制（框架）——
  registerGlobalShortcut: 'register_global_shortcut',
  startShortcutRecording: 'start_shortcut_recording',
  stopShortcutRecording: 'stop_shortcut_recording',

  // —— clipboard ——
  getClipboardHistory: 'get_clipboard_history',
  pasteClipboardItem: 'paste_clipboard_item',
  pasteClipboardItems: 'paste_clipboard_items',
  deleteClipboardItems: 'delete_clipboard_items',
  toggleClipboardFavorite: 'toggle_clipboard_favorite',
  getClipboardImage: 'get_clipboard_image',
  getClipboardText: 'get_clipboard_text',
  updateClipboardText: 'update_clipboard_text',
  clearClipboardHistory: 'clear_clipboard_history',
  pasteboardWriteText: 'pasteboard_write_text',
  pasteboardPasteText: 'pasteboard_paste_text',
  setClipboardMaxDays: 'set_clipboard_max_days',

  // —— 语音朗读（框架，say CLI）——
  speakText: 'speak_text',
  stopSpeech: 'stop_speech',

  // —— screenshot ——
  // capture_screen / enter_screenshot_mode 仅 Rust 内部（快捷键路径），不暴露 IPC
  exitScreenshotMode: 'exit_screenshot_mode',
  saveScreenshot: 'save_screenshot',
  copyScreenshotToClipboard: 'copy_screenshot_to_clipboard',
  ocrImage: 'ocr_image',
  detectTextRegions: 'detect_text_regions',
  screenshotOverlayReady: 'screenshot_overlay_ready',
  readPickerImage: 'read_picker_image',
  saveLastSelection: 'save_last_selection',
  enterScrollCapture: 'enter_scroll_capture',
  exitScrollCapture: 'exit_scroll_capture',
  finishScrollCapture: 'finish_scroll_capture',
  saveScrollResult: 'save_scroll_result',
  copyScrollResultToClipboard: 'copy_scroll_result_to_clipboard',
  setScrollToolbarRect: 'set_scroll_toolbar_rect',
  pinImage: 'pin_image',
  pinImageData: 'pin_image_data',
  pinGlobalMouse: 'pin_global_mouse',
  setPinWindowOpacity: 'set_pin_window_opacity',
  scalePinWindow: 'scale_pin_window',
  restorePinFocus: 'restore_pin_focus',
  // —— screenshot 录屏（ScreenCaptureKit，选区复用截屏 overlay）——
  screenRecordStart: 'start_screen_recording',
  setScreenshotRecordConfig: 'set_screenshot_record_config',

  // —— awake ——
  setAwakeEnabled: 'set_awake_enabled',
  isAwakeEnabled: 'is_awake_enabled',
  setAwakeMenubarVisible: 'set_awake_menubar_visible',
  setAwakeScreenPolicy: 'set_awake_screen_policy',
  setAwakePrivacy: 'set_awake_privacy',
  isAwakePrivacy: 'is_awake_privacy',

  // —— clean-mode ——
  setCleanModeEnabled: 'set_clean_mode_enabled',
  isCleanModeEnabled: 'is_clean_mode_enabled',

  // —— window-manager ——
  setFrontmostWindowLayout: 'set_frontmost_window_layout',
  setWindowManagerPanels: 'set_window_manager_panels',
  setSnapSize: 'set_snap_size',
  // —— window-manager 窗口面板 ——
  hideWindowPanels: 'hide_window_panels',
  closeWindow: 'close_window',
  switchToWindow: 'switch_to_window',

  // —— finder-ext ——
  finderRunAction: 'finder_run_action',
  finderSelectedPaths: 'finder_selected_paths',
  finderOpenWithApps: 'finder_open_with_apps',

  // —— zsh-autosuggestions ——
  setZshAutosuggestionsEnabled: 'set_zsh_autosuggestions_enabled',

  // —— shell rc 注入清理（框架，卸载导向）——
  clearVoidnixInjections: 'clear_voidnix_injections',

  // —— translate ——
  getSelectedText: 'get_selected_text',
  getSelectedTextCached: 'get_selected_text_cached',
  translateAi: 'translate_ai',
  translateAiStream: 'translate_ai_stream',
  translateYoudao: 'translate_youdao',

  // —— agent ——
  agentRun: 'agent_run',
  agentAbort: 'agent_abort',
  agentApprove: 'agent_approve',
  agentClipboardFilePaths: 'agent_clipboard_file_paths',

  // —— ai-providers ——
  aiProvidersZhipuQuota: 'ai_providers_zhipu_quota',
  aiProvidersDeepseekBalance: 'ai_providers_deepseek_balance',

  // —— ai-gateway ——
  aiGatewaySync: 'ai_gateway_sync',
  aiGatewayStatus: 'ai_gateway_status',
  aiGatewayCcApply: 'ai_gateway_cc_apply',
  aiGatewayCcRemove: 'ai_gateway_cc_remove',

  // —— search ——
  searchApps: 'search_apps',
  getAppIcons: 'get_app_icons',
  searchFiles: 'search_files',
  searchUsageTick: 'search_usage_tick',
  launchApp: 'launch_app',
  getPathMetadata: 'get_path_metadata',

  // —— proxy ——
  setProxyEnabled: 'set_proxy_enabled',
  isProxyEnabled: 'is_proxy_enabled',
  setProxyMenubarVisible: 'set_proxy_menubar_visible',
  proxyCoreStatus: 'proxy_core_status',
  proxyEnsureCore: 'proxy_ensure_core',
  proxyCancelCoreDownload: 'proxy_cancel_core_download',
  proxyCheckUpdate: 'proxy_check_update',
  proxyUpdateCore: 'proxy_update_core',
  proxyUninstall: 'proxy_uninstall',
  proxyUpdateSubscription: 'proxy_update_subscription',
  proxyRemoveSubscription: 'proxy_remove_subscription',
  proxySetActiveSubscription: 'proxy_set_active_subscription',
  proxyGetProxies: 'proxy_get_proxies',
  proxyNodeDetails: 'proxy_node_details',
  proxySyncMenuState: 'proxy_sync_menu_state',
  proxySelectProxy: 'proxy_select_proxy',
  proxyTestGroupDelayStream: 'proxy_test_group_delay_stream',
  proxySetMode: 'proxy_set_mode',
  proxyReconnect: 'proxy_reconnect',
  proxyRestartCore: 'proxy_restart_core',
  proxyStopCore: 'proxy_stop_core',
  proxyGetRules: 'proxy_get_rules',
  proxyTrafficStream: 'proxy_traffic_stream',
  proxyConnectionsStream: 'proxy_connections_stream',
  proxyLogsStream: 'proxy_logs_stream',
  proxyStopStream: 'proxy_stop_stream',

  // —— system-status ——
  systemStaticInfo: 'system_static_info',
  systemSnapshot: 'system_snapshot',
  setSystemStatusMenubarVisible: 'set_system_status_menubar_visible',

  // —— video ——
  videoCoreStatus: 'video_core_status',
  videoEnsureCore: 'video_ensure_core',
  videoCancelCoreDownload: 'video_cancel_core_download',
  videoProbe: 'video_probe',
  videoRun: 'video_run',
  videoCancel: 'video_cancel',
  videoJobStatus: 'video_job_status',
  // —— video 剪辑（独立剪辑窗口 + 本地媒体预览）——
  videoClipOpen: 'video_clip_open',
  videoClipClose: 'video_clip_close',
  videoClipZoom: 'video_clip_zoom',
  videoClipTakeInputs: 'video_clip_take_inputs',
  videoClipProbe: 'video_clip_probe',
  videoClipTimeline: 'video_clip_timeline',
  videoClipAnalyze: 'video_clip_analyze',
  videoClipExport: 'video_clip_export',
  videoClipCancel: 'video_clip_cancel',
  videoMediaOpen: 'video_media_open',
  videoMediaClose: 'video_media_close',

  // —— archive ——
  archiveInspect: 'archive_inspect',
  archivePreview: 'archive_preview',
  archiveExtract: 'archive_extract',
  archiveCompress: 'archive_compress',
  archiveCancel: 'archive_cancel',

  // —— homebrew ——
  brewStatus: 'brew_status',
  brewRun: 'brew_run',
  brewRunState: 'brew_run_state',
  brewServices: 'brew_services',
  brewInfo: 'brew_info',

  // —— image ——
  imageRemoveBg: 'image_remove_bg',
  imageStitch: 'image_stitch',
  imageReadPreview: 'image_read_preview',
  imageProbe: 'image_probe',
  imageSaveResult: 'image_save_result',
  imageCopyToClipboard: 'image_copy_to_clipboard',
} as const
