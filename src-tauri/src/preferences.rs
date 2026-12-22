//! Cross-privilege persistent preferences stored in `%APPDATA%\AegisPC\preferences.json`.
//! Shared identically between Standard and Administrator WebView2 profiles so First-Run
//! TOS consent and Default Admin choices never get lost across elevation handovers.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const CURRENT_TOS_VERSION: &str = "1.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPreferences {
    pub tos_accepted: bool,
    pub tos_version: String,
    pub default_admin: bool,
    pub auto_start_requested: bool,
    pub start_minimized: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            tos_accepted: false,
            tos_version: CURRENT_TOS_VERSION.to_string(),
            default_admin: true,
            auto_start_requested: true,
            start_minimized: true,
        }
    }
}

pub fn resolve_preferences_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("preferences.json"))
}

pub fn load_preferences_from_path(path: &std::path::Path) -> AppPreferences {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AppPreferences>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_preferences_to_path(
    path: &std::path::Path,
    prefs: &AppPreferences,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder preferensi AegisPC: {e}"))?;
    }
    let json = serde_json::to_string_pretty(prefs)
        .map_err(|e| format!("Gagal menyerialisasi preferensi: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Gagal menyimpan preferensi: {e}"))
}

pub fn load_preferences() -> AppPreferences {
    resolve_preferences_path()
        .map(|p| load_preferences_from_path(&p))
        .unwrap_or_default()
}

pub fn save_preferences(prefs: &AppPreferences) -> Result<AppPreferences, String> {
    let path = resolve_preferences_path()
        .ok_or_else(|| "Folder %APPDATA% tidak dapat ditemukan.".to_string())?;
    save_preferences_to_path(&path, prefs)?;
    Ok(prefs.clone())
}

#[tauri::command]
pub async fn get_app_preferences() -> Result<AppPreferences, String> {
    tokio::task::spawn_blocking(load_preferences)
        .await
        .map_err(|e| format!("Gagal membaca preferensi: {e}"))
}

#[tauri::command]
pub async fn save_app_preferences(prefs: AppPreferences) -> Result<AppPreferences, String> {
    tokio::task::spawn_blocking(move || save_preferences(&prefs))
        .await
        .map_err(|e| format!("Gagal menyimpan preferensi: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::{load_preferences_from_path, save_preferences_to_path, AppPreferences};

    #[test]
    fn roundtrips_preferences_json_safely() {
        let dir = std::env::temp_dir().join(format!("aegis_prefs_test_{}", uuid::Uuid::new_v4()));
        let file = dir.join("preferences.json");

        // Missing file falls back to safe default (`tos_accepted = false`)
        let default_loaded = load_preferences_from_path(&file);
        assert!(!default_loaded.tos_accepted);
        assert!(default_loaded.default_admin);

        let custom = AppPreferences {
            tos_accepted: true,
            tos_version: "1.0".to_string(),
            default_admin: true,
            auto_start_requested: true,
            start_minimized: true,
        };
        save_preferences_to_path(&file, &custom).expect("should write preferences.json");
        let loaded = load_preferences_from_path(&file);
        assert_eq!(loaded, custom);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
