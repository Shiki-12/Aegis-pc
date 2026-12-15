pub mod agent;
pub mod daemon;
pub mod db;
pub mod tools;

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct BootstrapStatus {
    pub app: &'static str,
    pub state: agent::AgentState,
    pub daemon: daemon::DaemonStatus,
    pub simulation_mode: bool,
    pub db_path: String,
    pub tier1_tools: Vec<&'static str>,
}

#[tauri::command]
fn get_bootstrap_status() -> BootstrapStatus {
    let engine = agent::AgentEngine::default();
    let db_path = db::resolve_database_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "unresolved".to_string());

    BootstrapStatus {
        app: "AegisPC",
        state: engine.state,
        daemon: daemon::default_status(),
        simulation_mode: tools::simulation::is_simulation_enabled(),
        db_path,
        tier1_tools: tools::tier1_readonly::list_tier1_tools(),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = dotenvy::dotenv();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![get_bootstrap_status])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
