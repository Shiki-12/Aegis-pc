//! Cross-privilege persistent preferences stored in `%APPDATA%\AegisPC\preferences.json`.
//! Shared identically between Standard and Administrator WebView2 profiles so First-Run
//! TOS consent, language (`en` default / `id`), and Default Admin choices stay synchronized.

use crate::i18n::{active_lang, set_active_lang, Lang};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter};

pub const CURRENT_TOS_VERSION: &str = "1.0";
pub const EVENT_LANGUAGE_CHANGED: &str = "aegis://language-changed";

fn default_language() -> String {
    "en".to_string()
}

fn default_auto_check_updates() -> bool {
    true
}

fn default_fleet_watchlist() -> Vec<String> {
    vec![
        "valorant".to_string(),
        "riotclient".to_string(),
        "steam".to_string(),
        "roblox".to_string(),
        "minecraft".to_string(),
        "genshin".to_string(),
        "dota2".to_string(),
        "cs2".to_string(),
        "epicgames".to_string(),
        "gta".to_string(),
        "pubg".to_string(),
        "fortnite".to_string(),
        "leagueclient".to_string(),
        "bluestacks".to_string(),
        "ldplayer".to_string(),
        "qbittorrent".to_string(),
        "utorrent".to_string(),
        "cheatengine".to_string(),
    ]
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPreferences {
    pub tos_accepted: bool,
    pub tos_version: String,
    pub default_admin: bool,
    pub auto_start_requested: bool,
    pub start_minimized: bool,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_fleet_watchlist")]
    pub fleet_watchlist: Vec<String>,
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            tos_accepted: false,
            tos_version: CURRENT_TOS_VERSION.to_string(),
            default_admin: true,
            auto_start_requested: true,
            start_minimized: true,
            language: default_language(),
            fleet_watchlist: default_fleet_watchlist(),
            auto_check_updates: default_auto_check_updates(),
        }
    }
}

pub fn resolve_preferences_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("preferences.json"))
}

pub fn load_preferences_from_path(path: &std::path::Path) -> AppPreferences {
    let mut prefs = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<AppPreferences>(&raw).ok())
        .unwrap_or_default();
    if Lang::parse(&prefs.language).is_err() {
        prefs.language = default_language();
    } else {
        prefs.language = Lang::parse(&prefs.language).unwrap().code().to_string();
    }
    prefs
}

pub fn save_preferences_to_path(
    path: &std::path::Path,
    prefs: &AppPreferences,
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create AegisPC preferences directory: {e}"))?;
    }
    let json = serde_json::to_string_pretty(prefs)
        .map_err(|e| format!("Failed to serialize preferences: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to save preferences: {e}"))
}

pub fn load_preferences() -> AppPreferences {
    resolve_preferences_path()
        .map(|p| load_preferences_from_path(&p))
        .unwrap_or_default()
}

pub fn save_preferences(prefs: &AppPreferences) -> Result<AppPreferences, String> {
    let path = resolve_preferences_path()
        .ok_or_else(|| "Could not resolve %APPDATA% directory.".to_string())?;
    save_preferences_to_path(&path, prefs)?;
    Ok(prefs.clone())
}

#[tauri::command]
pub async fn get_app_preferences() -> Result<AppPreferences, String> {
    tokio::task::spawn_blocking(load_preferences)
        .await
        .map_err(|e| format!("Failed to read preferences: {e}"))
}

#[tauri::command]
pub async fn save_app_preferences(
    app: AppHandle,
    prefs: AppPreferences,
) -> Result<AppPreferences, String> {
    let mut normalized = prefs;
    let parsed_lang = Lang::parse(&normalized.language).unwrap_or(Lang::En);
    normalized.language = parsed_lang.code().to_string();

    let saved = tokio::task::spawn_blocking(move || save_preferences(&normalized))
        .await
        .map_err(|e| format!("Failed to save preferences: {e}"))??;

    set_active_lang(parsed_lang);
    crate::window_shell::rebuild_tray_menu_labels(&app);
    let _ = app.emit(EVENT_LANGUAGE_CHANGED, parsed_lang.code());
    Ok(saved)
}

#[tauri::command]
pub fn get_app_language() -> String {
    active_lang().code().to_string()
}

#[tauri::command]
pub async fn set_app_language(app: AppHandle, language: String) -> Result<String, String> {
    let parsed = Lang::parse(&language)?;
    let code = parsed.code().to_string();

    let code_clone = code.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let mut prefs = load_preferences();
        prefs.language = code_clone;
        save_preferences(&prefs)?;
        Ok(())
    })
    .await
    .map_err(|e| format!("Failed to persist language: {e}"))??;

    set_active_lang(parsed);
    crate::window_shell::rebuild_tray_menu_labels(&app);
    let _ = app.emit(EVENT_LANGUAGE_CHANGED, &code);
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::{load_preferences_from_path, save_preferences_to_path, AppPreferences};

    #[test]
    fn roundtrips_preferences_json_safely() {
        let dir = std::env::temp_dir().join(format!("aegis_prefs_test_{}", uuid::Uuid::new_v4()));
        let file = dir.join("preferences.json");

        // Missing file falls back to safe default (`tos_accepted = false`, `language = "en"`)
        let default_loaded = load_preferences_from_path(&file);
        assert!(!default_loaded.tos_accepted);
        assert!(default_loaded.default_admin);
        assert_eq!(default_loaded.language, "en");

        // Backward compatibility: legacy JSON without `language` defaults to `"en"`
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            &file,
            r#"{"tosAccepted":true,"tosVersion":"1.0","defaultAdmin":true,"autoStartRequested":false,"startMinimized":true}"#,
        )
        .unwrap();
        let legacy = load_preferences_from_path(&file);
        assert!(legacy.tos_accepted);
        assert_eq!(legacy.language, "en");

        let custom = AppPreferences {
            tos_accepted: true,
            tos_version: "1.0".to_string(),
            default_admin: true,
            auto_start_requested: true,
            start_minimized: true,
            language: "id".to_string(),
            fleet_watchlist: vec!["roblox".to_string(), "steam".to_string()],
            auto_check_updates: false,
        };
        save_preferences_to_path(&file, &custom).expect("should write preferences.json");
        let loaded = load_preferences_from_path(&file);
        assert_eq!(loaded, custom);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
