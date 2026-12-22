pub mod agent;
pub mod autostart;
pub mod daemon;
pub mod db;
pub mod monitor;
pub mod pill_window;
pub mod privilege;
pub mod remote;
pub mod tools;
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
        None => GlassTheme::Light,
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
async fn restart_as_admin(
    app: AppHandle,
    shell_state: State<'_, WindowShellState>,
    remote_state: State<'_, RemoteMonitorState>,
) -> Result<(), String> {
    launch_elevated_instance()?;
    destroy_floating_pill(&app);
    remote_state.shutdown_cleanly();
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
    let _ = dotenvy::dotenv();
    let args: Vec<String> = std::env::args().collect();
    let start_minimized = args.iter().any(|a| a == "--minimized");
    let is_handover = args.iter().any(|a| a == "--elevated-handover");

    #[cfg(target_os = "windows")]
    let _single_instance_guard = match acquire_single_instance_or_focus(is_handover) {
        Some(guard) => guard,
        None => return,
    };

    let app = tauri::Builder::default()
        .manage(WindowShellState::default())
        .manage(TelemetryState::default())
        .manage(MonitorState::default())
        .manage(RemoteMonitorState::default())
        .manage(PillWindowState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(move |app| {
            let handle = app.handle();
            init_system_tray(handle)?;

            if let Some(telemetry_state) = app.try_state::<TelemetryState>() {
                telemetry_state.start_background_loop(handle.clone());
            }

            if let Some(main_window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                attach_close_to_tray_handler(&main_window);
                if start_minimized {
                    // Destroy main WebView on silent boot so idle RAM stays minimal in System Tray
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
            restart_as_admin,
            close_to_tray,
            consume_pending_deep_audit,
            monitor::get_details_performance,
            monitor::get_details_processes,
            monitor::get_details_network,
            monitor::get_details_thermal,
            monitor::get_details_startup_services,
            monitor::open_process_location,
            monitor::terminate_process_safe,
            monitor::toggle_startup_app,
            monitor::control_windows_service,
            monitor::get_grouped_heavy_processes,
            monitor::run_safe_ram_trim,
            monitor::get_app_network_leaderboard,
            monitor::get_sensor_diagnostics,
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
            pill_window::open_main_window_to_tab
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
                destroy_floating_pill(app_handle);
                if let Some(remote_state) = app_handle.try_state::<RemoteMonitorState>() {
                    remote_state.shutdown_cleanly();
                }
            }
        }
        RunEvent::Exit => {
            destroy_floating_pill(app_handle);
            if let Some(remote_state) = app_handle.try_state::<RemoteMonitorState>() {
                remote_state.shutdown_cleanly();
            }
        }
        _ => {}
    });
}
