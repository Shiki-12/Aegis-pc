pub mod account;
pub mod agent;
pub mod autostart;
pub mod daemon;
pub mod db;
pub mod fleet;
pub mod hotkeys;
pub mod i18n;
pub mod monitor;
pub(crate) mod net_guard;
pub mod pill_window;
pub mod platform;
pub mod preferences;
pub mod privilege;
pub mod remote;
pub mod tools;
pub mod updater;
pub mod window_shell;

use daemon::{LiveTelemetrySnapshot, ProcessEntry, TelemetryState};
use monitor::MonitorState;
use pill_window::{destroy_floating_pill, PillWindowState};
use privilege::{collect_privilege_status, launch_elevated_instance, PrivilegeStatus};
use remote::RemoteMonitorState;
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, RunEvent, State};
use window_shell::{
    apply_native_appearance, attach_close_to_tray_handler, init_system_tray, is_windows_11,
    update_stored_appearance, AppearanceConfig, GlassTheme, SurfaceContrast, WindowMaterial,
    WindowShellState, EVENT_APPEARANCE_CHANGED, MAIN_WINDOW_LABEL,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapStatus {
    pub app: &'static str,
    pub state: agent::AgentState,
    pub daemon: daemon::DaemonStatus,
    pub simulation_mode: bool,
    pub db_path: String,
    pub tier1_tools: Vec<&'static str>,
    pub appearance: AppearanceConfig,
    pub platform: platform::PlatformInfo,
}

#[tauri::command]
fn get_bootstrap_status(shell_state: State<'_, WindowShellState>) -> BootstrapStatus {
    let engine = agent::AgentEngine::default();
    let db_path = db::resolve_database_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unresolved".to_string());
    let appearance = shell_state
        .appearance
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default();

    BootstrapStatus {
        app: "AegisPC",
        state: engine.state,
        daemon: daemon::default_status(),
        simulation_mode: tools::simulation::is_simulation_enabled(),
        db_path,
        tier1_tools: tools::tier1_readonly::list_tier1_tools(),
        appearance,
        platform: platform::collect_platform_info(),
    }
}

#[tauri::command]
async fn set_window_appearance(
    app: AppHandle,
    shell_state: State<'_, WindowShellState>,
    material: String,
    opacity: u8,
    contrast: String,
    glass_theme: Option<String>,
) -> Result<AppearanceConfig, String> {
    let parsed_material = WindowMaterial::parse(&material)?;
    let parsed_contrast = SurfaceContrast::parse(&contrast)?;
    let parsed_theme = match glass_theme {
        Some(raw) => GlassTheme::parse(&raw)?,
        None => GlassTheme::Dark,
    };

    let win11 = is_windows_11();
    let requested = AppearanceConfig {
        material: parsed_material,
        opacity: opacity.clamp(15, 95),
        contrast: parsed_contrast,
        glass_theme: parsed_theme,
        supports_native_mica: win11,
        is_windows_11: win11,
    };

    let effective = if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        apply_native_appearance(&window, &requested)
    } else {
        requested
    };

    if let Ok(mut guard) = shell_state.appearance.lock() {
        *guard = effective.clone();
    }

    let _ = app.emit(EVENT_APPEARANCE_CHANGED, effective.clone());
    Ok(effective)
}

#[tauri::command]
fn get_window_appearance(shell_state: State<'_, WindowShellState>) -> AppearanceConfig {
    shell_state
        .appearance
        .lock()
        .map(|c| c.clone())
        .unwrap_or_default()
}

#[tauri::command]
async fn get_live_telemetry(
    telemetry_state: State<'_, TelemetryState>,
) -> Result<LiveTelemetrySnapshot, String> {
    let cloned = telemetry_state.inner().clone();
    tokio::task::spawn_blocking(move || cloned.get_latest())
        .await
        .map_err(|e| format!("Telemetry task error: {e}"))
}

#[tauri::command]
async fn refresh_hygiene_scan(
    telemetry_state: State<'_, TelemetryState>,
) -> Result<LiveTelemetrySnapshot, String> {
    let cloned = telemetry_state.inner().clone();
    tokio::task::spawn_blocking(move || cloned.refresh_hygiene_now())
        .await
        .map_err(|e| format!("Hygiene scan task error: {e}"))
}

#[tauri::command]
async fn get_top_processes(
    telemetry_state: State<'_, TelemetryState>,
    limit: Option<usize>,
) -> Result<Vec<ProcessEntry>, String> {
    let cloned = telemetry_state.inner().clone();
    let lim = limit.unwrap_or(5);
    tokio::task::spawn_blocking(move || cloned.get_top_processes(lim))
        .await
        .map_err(|e| format!("Top processes task error: {e}"))
}

#[tauri::command]
fn update_daemon_settings(
    telemetry_state: State<'_, TelemetryState>,
    poll_interval_secs: u64,
    ram_threshold_percent: u8,
    disk_threshold_gb: u64,
) {
    telemetry_state
        .active_interval_secs
        .store(poll_interval_secs.clamp(1, 10), Ordering::Relaxed);
    telemetry_state
        .ram_threshold_percent
        .store(ram_threshold_percent.clamp(50, 98), Ordering::Relaxed);
    telemetry_state
        .disk_threshold_gb
        .store(disk_threshold_gb.clamp(2, 100), Ordering::Relaxed);
}

#[tauri::command]
async fn get_privilege_status() -> Result<PrivilegeStatus, String> {
    tokio::task::spawn_blocking(collect_privilege_status)
        .await
        .map_err(|e| format!("Privilege status task error: {e}"))
}

#[tauri::command]
fn get_standard_fallback_status(shell_state: State<'_, WindowShellState>) -> bool {
    shell_state.standard_fallback_active.load(Ordering::SeqCst)
}

#[tauri::command]
async fn restart_as_admin(
    app: AppHandle,
    shell_state: State<'_, WindowShellState>,
    remote_state: State<'_, RemoteMonitorState>,
    fleet_state: State<'_, fleet::FleetState>,
) -> Result<(), String> {
    launch_elevated_instance()?;
    hotkeys::stop_global_hotkeys();
    destroy_floating_pill(&app);
    remote_state.shutdown_cleanly();
    fleet_state.shutdown_cleanly();
    shell_state.is_quitting.store(true, Ordering::SeqCst);
    app.exit(0);
    Ok(())
}

#[tauri::command]
async fn close_to_tray(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        window.destroy().map_err(|err| err.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn consume_pending_deep_audit(shell_state: State<'_, WindowShellState>) -> bool {
    shell_state
        .pending_deep_audit
        .swap(false, Ordering::SeqCst)
}

#[cfg(target_os = "windows")]
struct SingleInstanceGuard(windows::Win32::Foundation::HANDLE);

#[cfg(target_os = "windows")]
impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn acquire_single_instance_or_focus(is_handover: bool) -> Option<SingleInstanceGuard> {
    use windows::core::w;
    use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    let attempts = if is_handover { 40 } else { 1 };
    for _ in 0..attempts {
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\AegisPC_SingleInstance_Mutex")) };
        let Ok(h) = handle else {
            return None;
        };
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(h);
            }
            if is_handover {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
            // Focus existing AegisPC window if visible
            unsafe {
                if let Ok(existing_hwnd) = FindWindowW(None, w!("AegisPC")) {
                    if !existing_hwnd.is_invalid() {
                        let _ = ShowWindow(existing_hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(existing_hwnd);
                    }
                }
            }
            return None;
        }
        return Some(SingleInstanceGuard(h));
    }
    None
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Release builds must never load `.env` from the current working directory.
    #[cfg(debug_assertions)]
    {
        let _ = dotenvy::dotenv();
        if dotenvy::from_filename("../.env").is_err() {
            // Fallback already attempted cwd `.env`
        }
    }
    let args: Vec<String> = std::env::args().collect();
    let start_minimized = args.iter().any(|a| a == "--minimized");
    let is_handover = args.iter().any(|a| a == "--elevated-handover");
    let is_from_task = args.iter().any(|a| a == "--from-task");
    let is_startup_run = args.iter().any(|a| a == "--startup-run");
    #[cfg(target_os = "windows")]
    let is_standard_fallback_arg = args.iter().any(|a| a == "--standard-fallback");

    // 1. Respect user disabling AegisPC in Windows Task Manager -> Startup tab
    if (is_from_task || is_startup_run) && autostart::is_disabled_in_task_manager_startup() {
        return;
    }

    // 2. Load cross-privilege preferences (`%APPDATA%\AegisPC\preferences.json`) and initialize language
    let prefs = preferences::load_preferences();
    i18n::set_active_lang(i18n::Lang::parse(&prefs.language).unwrap_or(i18n::Lang::En));
    #[cfg(target_os = "windows")]
    let standard_fallback_active = {
        let mut fallback = false;
        // 3. Coordinate HKCU\Run (`--startup-run`) -> prefer elevated Task Scheduler task if present
        if is_startup_run
            && !privilege::is_current_process_elevated()
            && autostart::has_admin_autostart_task()
        {
            if autostart::trigger_admin_autostart_task() {
                return;
            }
        }

        // 4. Default Always-Admin auto-elevation after TOS consent (release builds only so `tauri dev`
        // stays attached to its console/Vite parent; users can still elevate manually from Settings or
        // run the dev terminal as Administrator).
        if !cfg!(debug_assertions)
            && prefs.tos_accepted
            && prefs.default_admin
            && !privilege::is_current_process_elevated()
            && !is_handover
            && !is_standard_fallback_arg
            && !is_startup_run
        {
            if launch_elevated_instance().is_ok() {
                return;
            }
            // User declined UAC or elevation failed -> continue safely in Standard Mode
            fallback = true;
        }
        fallback
    };
    // Linux never restarts the GUI as root; privileged actions will use a helper in a later phase.
    #[cfg(not(target_os = "windows"))]
    let standard_fallback_active = false;

    #[cfg(target_os = "windows")]
    let _single_instance_guard = match acquire_single_instance_or_focus(is_handover) {
        Some(guard) => guard,
        None => return,
    };

    let shell_state = WindowShellState::default();
    shell_state
        .standard_fallback_active
        .store(standard_fallback_active, Ordering::SeqCst);

    let mut builder = tauri::Builder::default();
    if !is_handover {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let _ = window_shell::ensure_main_window(app);
        }));
    }

    let app = builder
        .manage(shell_state)
        .manage(db::DbState::default())
        .manage(TelemetryState::default())
        .manage(MonitorState::default())
        .manage(RemoteMonitorState::default())
        .manage(fleet::FleetState::default())
        .manage(updater::PendingUpdateState::default())
        .manage(PillWindowState::default())
        .manage(agent::AgentStateStore::default())
        .manage(agent::chat::ChatRuntimeState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            let handle = app.handle();
            if let Err(err) = init_system_tray(handle) {
                if cfg!(target_os = "linux") {
                    eprintln!("AegisPC tray initialization failed; continuing without tray: {err}");
                    platform::set_tray_ready(false);
                } else {
                    return Err(err.into());
                }
            }
            hotkeys::start_global_hotkeys(handle.clone());

            // Auto-sync autostart registration if user accepted TOS with auto-start enabled.
            // Windows task registration requires elevation; Linux XDG autostart is user-owned.
            if prefs.tos_accepted
                && prefs.auto_start_requested
                && (privilege::is_current_process_elevated() || !platform::is_windows())
            {
                let start_min = prefs.start_minimized;
                tauri::async_runtime::spawn(async move {
                    let _ = tokio::task::spawn_blocking(move || {
                        autostart::apply_autostart(true, true, start_min)
                    })
                    .await;
                });
            }

            if let Some(telemetry_state) = app.try_state::<TelemetryState>() {
                telemetry_state.start_background_loop(handle.clone());
            }

            if let Some(main_window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                attach_close_to_tray_handler(&main_window);
                if start_minimized {
                    let _ = main_window.destroy();
                } else {
                    let effective =
                        apply_native_appearance(&main_window, &AppearanceConfig::default());
                    update_stored_appearance(handle, effective);
                }
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_bootstrap_status,
            set_window_appearance,
            get_window_appearance,
            get_live_telemetry,
            refresh_hygiene_scan,
            get_top_processes,
            update_daemon_settings,
            get_privilege_status,
            get_standard_fallback_status,
            restart_as_admin,
            close_to_tray,
            consume_pending_deep_audit,
            preferences::get_app_preferences,
            preferences::save_app_preferences,
            preferences::get_app_language,
            preferences::set_app_language,
            monitor::get_details_performance,
            monitor::get_details_processes,
            monitor::get_details_network,
            monitor::get_details_thermal,
            monitor::get_details_startup_services,
            monitor::open_process_location,
            monitor::terminate_process_safe,
            monitor::terminate_app_group,
            monitor::restart_process_safe,
            monitor::toggle_startup_app,
            monitor::control_windows_service,
            monitor::get_grouped_heavy_processes,
            monitor::run_safe_ram_trim,
            monitor::get_app_network_leaderboard,
            monitor::get_sensor_diagnostics,
            monitor::get_app_icons_batch,
            monitor::get_perf_diagnostics,
            autostart::get_autostart_status,
            autostart::set_autostart,
            remote::start_remote_monitor,
            remote::stop_remote_monitor,
            remote::get_remote_monitor_status,
            remote::regenerate_remote_pin,
            remote::sync_remote_agent_state,
            remote::set_remote_control_enabled,
            pill_window::toggle_floating_pill,
            pill_window::get_pill_status,
            pill_window::get_pill_config,
            pill_window::update_pill_config,
            pill_window::set_pill_expanded,
            pill_window::open_main_window_to_tab,
            db::get_rollback_sessions,
            db::get_audit_logs,
            db::export_audit_logs_file,
            tools::tier1_readonly::scan_reclaimable_cache,
            tools::tier1_readonly::read_windows_event_logs,
            tools::tier1_readonly::check_driver_health,
            tools::tier1_readonly::check_windows_driver_updates,
            tools::tier1_readonly::check_winget_packages,
            tools::tier1_readonly::get_power_plans,
            tools::tier2_mutating::clean_temp_cache,
            tools::tier2_mutating::restart_problem_device,
            tools::tier2_mutating::rescan_hardware_devices,
            tools::tier2_mutating::open_windows_update_optional_drivers,
            tools::tier2_mutating::winget_upgrade_package,
            tools::tier2_mutating::winget_repair_package,
            tools::tier2_mutating::set_power_profile,
            tools::tier2_mutating::create_windows_restore_point,
            tools::tier2_mutating::execute_rollback_session,
            updater::get_app_version_info,
            updater::check_for_app_update,
            updater::check_and_prepare_update,
            updater::download_and_install_update,
            updater::launch_uninstaller,
            monitor::hardware::get_hardware_profile,
            monitor::hardware::refresh_hardware_profile,
            fleet::get_fleet_status,
            fleet::start_fleet_server,
            fleet::stop_fleet_server,
            fleet::regenerate_fleet_join_code,
            fleet::set_fleet_preview_mode,
            fleet::update_fleet_watchlist,
            fleet::remove_fleet_node,
            fleet::dispatch_fleet_command,
            fleet::dispatch_fleet_bulk_command,
            fleet::approve_fleet_join_request,
            fleet::reject_fleet_join_request,
            fleet::block_fleet_client,
            fleet::unblock_fleet_client,
            fleet::set_fleet_auto_rotate,
            fleet::discover_fleet_servers,
            fleet::connect_fleet_client,
            fleet::disconnect_fleet_client,
            account::get_account_status,
            account::save_google_oauth_config,
            account::sign_in_with_google,
            account::cancel_google_sign_in,
            account::sign_out_account,
            account::sync_account_cloud,
            account::export_local_profile_json,
            account::import_local_profile_json,
            account::save_cloud_server_url,
            account::get_cloud_devices,
            account::remove_cloud_device,
            account::delete_cloud_account,
            account::register_with_email,
            account::verify_email_otp,
            account::resend_email_otp,
            account::sign_in_with_email,
            account::request_password_reset,
            account::confirm_password_reset,
            account::get_ai_quota_status,
            agent::client::get_ai_provider_config,
            agent::client::save_ai_provider_config,
            agent::client::test_ai_connection,
            agent::client::fetch_custom_ai_models,
            agent::get_agent_session_state,
            agent::start_agent_audit,
            agent::approve_and_execute_plan,
            agent::reject_action_plan,
            agent::chat::list_chat_sessions,
            agent::chat::create_chat_session,
            agent::chat::get_chat_messages,
            agent::chat::rename_chat_session,
            agent::chat::delete_chat_session,
            agent::chat::send_chat_message,
            agent::chat::cancel_chat_generation,
            agent::chat::approve_chat_action_plan,
            agent::chat::reject_chat_action_plan,
            agent::attachments::extract_chat_document
        ])
        .build(tauri::generate_context!())
        .expect("error while building AegisPC application");

    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { api, .. } => {
            let is_quitting = app_handle
                .try_state::<WindowShellState>()
                .map(|s| s.is_quitting.load(Ordering::SeqCst))
                .unwrap_or(false);

            if !is_quitting {
                api.prevent_exit();
            } else {
                hotkeys::stop_global_hotkeys();
                destroy_floating_pill(app_handle);
                if let Some(remote_state) = app_handle.try_state::<RemoteMonitorState>() {
                    remote_state.shutdown_cleanly();
                }
                if let Some(fleet_state) = app_handle.try_state::<fleet::FleetState>() {
                    fleet_state.shutdown_cleanly();
                }
            }
        }
        RunEvent::Exit => {
            hotkeys::stop_global_hotkeys();
            destroy_floating_pill(app_handle);
            if let Some(remote_state) = app_handle.try_state::<RemoteMonitorState>() {
                remote_state.shutdown_cleanly();
            }
            if let Some(fleet_state) = app_handle.try_state::<fleet::FleetState>() {
                fleet_state.shutdown_cleanly();
            }
        }
        _ => {}
    });
}
