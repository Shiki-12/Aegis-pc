pub mod agent;
pub mod daemon;
pub mod db;
pub mod monitor;
pub mod privilege;
pub mod tools;
pub mod window_shell;

use daemon::{LiveTelemetrySnapshot, ProcessEntry, TelemetryState};
use monitor::MonitorState;
use privilege::{collect_privilege_status, launch_elevated_instance, PrivilegeStatus};
use serde::Serialize;
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Manager, RunEvent, State};
use window_shell::{
    apply_native_appearance, attach_close_to_tray_handler, init_system_tray, is_windows_11,
    update_stored_appearance, AppearanceConfig, GlassTheme, SurfaceContrast, WindowMaterial,
    WindowShellState, MAIN_WINDOW_LABEL,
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
fn set_window_appearance(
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

    let requested = AppearanceConfig {
        material: parsed_material,
        opacity: opacity.clamp(15, 95),
        contrast: parsed_contrast,
        glass_theme: parsed_theme,
        supports_native_mica: is_windows_11(),
    };

    let effective = if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        apply_native_appearance(&window, &requested)
    } else {
        requested
    };

    if let Ok(mut guard) = shell_state.appearance.lock() {
        *guard = effective.clone();
    }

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
fn get_live_telemetry(telemetry_state: State<'_, TelemetryState>) -> LiveTelemetrySnapshot {
    telemetry_state.get_latest()
}

#[tauri::command]
fn refresh_hygiene_scan(telemetry_state: State<'_, TelemetryState>) -> LiveTelemetrySnapshot {
    telemetry_state.refresh_hygiene_now()
}

#[tauri::command]
fn get_top_processes(
    telemetry_state: State<'_, TelemetryState>,
    limit: Option<usize>,
) -> Vec<ProcessEntry> {
    telemetry_state.get_top_processes(limit.unwrap_or(5))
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
fn get_privilege_status() -> PrivilegeStatus {
    collect_privilege_status()
}

#[tauri::command]
fn restart_as_admin(
    app: AppHandle,
    shell_state: State<'_, WindowShellState>,
) -> Result<(), String> {
    launch_elevated_instance()?;
    shell_state.is_quitting.store(true, Ordering::SeqCst);
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn close_to_tray(app: AppHandle) -> Result<(), String> {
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = dotenvy::dotenv();

    let app = tauri::Builder::default()
        .manage(WindowShellState::default())
        .manage(TelemetryState::default())
        .manage(MonitorState::default())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let handle = app.handle();
            init_system_tray(handle)?;

            if let Some(telemetry_state) = app.try_state::<TelemetryState>() {
                telemetry_state.start_background_loop(handle.clone());
            }

            if let Some(main_window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                attach_close_to_tray_handler(&main_window);
                let effective =
                    apply_native_appearance(&main_window, &AppearanceConfig::default());
                update_stored_appearance(handle, effective);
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
            monitor::control_windows_service
        ])
        .build(tauri::generate_context!())
        .expect("error while building AegisPC application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let is_quitting = app_handle
                .try_state::<WindowShellState>()
                .map(|s| s.is_quitting.load(Ordering::SeqCst))
                .unwrap_or(false);

            if !is_quitting {
                api.prevent_exit();
            }
        }
    });
}
