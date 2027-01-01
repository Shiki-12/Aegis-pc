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

fn default_glass_theme() -> String {
    "dark".to_string()
}

fn default_auto_sync() -> bool {
    true
}

fn default_device_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub const DEFAULT_AEGIS_CLOUD_URL: &str = "https://api.aegispc.web.id";

fn default_cloud_url() -> String {
    option_env!("AEGIS_CLOUD_URL")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::env::var("AEGIS_CLOUD_URL")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| DEFAULT_AEGIS_CLOUD_URL.to_string())
}

fn default_auto_check_updates() -> bool {
    true
}

fn default_performance_preset() -> String {
    "balanced".to_string()
}

fn default_glass_blur_mode() -> String {
    "overlays_only".to_string()
}

fn default_animations_enabled() -> bool {
    true
}

fn default_telemetry_speed() -> String {
    "balanced".to_string()
}

fn default_extract_exe_icons() -> bool {
    true
}

fn default_max_chart_points() -> u32 {
    35
}

pub fn normalize_performance_preferences(prefs: &mut AppPreferences) {
    match prefs.performance_preset.as_str() {
        "ultra_light" | "balanced" | "full_visual" | "custom" => {}
        _ => prefs.performance_preset = default_performance_preset(),
    }
    match prefs.glass_blur_mode.as_str() {
        "off" | "overlays_only" | "full" => {}
        _ => prefs.glass_blur_mode = default_glass_blur_mode(),
    }
    match prefs.telemetry_speed.as_str() {
        "eco" | "balanced" | "realtime" => {}
        _ => prefs.telemetry_speed = default_telemetry_speed(),
    }
    if !matches!(prefs.max_chart_points, 20 | 35 | 60) {
        prefs.max_chart_points = default_max_chart_points();
    }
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
    #[serde(default = "default_glass_theme")]
    pub glass_theme: String,
    #[serde(default = "default_device_id")]
    pub device_id: String,
    #[serde(default)]
    pub cloud_url: String,
    #[serde(default = "default_auto_sync")]
    pub auto_sync: bool,
    /// Set after the guided feature tour is finished or skipped. New installs start false.
    #[serde(default)]
    pub has_completed_tour: bool,
    #[serde(default = "default_performance_preset")]
    pub performance_preset: String,
    #[serde(default = "default_glass_blur_mode")]
    pub glass_blur_mode: String,
    #[serde(default = "default_animations_enabled")]
    pub animations_enabled: bool,
    #[serde(default = "default_telemetry_speed")]
    pub telemetry_speed: String,
    #[serde(default = "default_extract_exe_icons")]
    pub extract_exe_icons: bool,
    #[serde(default = "default_max_chart_points")]
    pub max_chart_points: u32,
    #[serde(default)]
    pub cloud_remote_enabled: bool,
    #[serde(default)]
    pub allow_remote_control: bool,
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
            glass_theme: default_glass_theme(),
            device_id: default_device_id(),
            cloud_url: default_cloud_url(),
            auto_sync: default_auto_sync(),
            has_completed_tour: false,
            performance_preset: default_performance_preset(),
            glass_blur_mode: default_glass_blur_mode(),
            animations_enabled: default_animations_enabled(),
            telemetry_speed: default_telemetry_speed(),
            extract_exe_icons: default_extract_exe_icons(),
            max_chart_points: default_max_chart_points(),
            cloud_remote_enabled: false,
            allow_remote_control: false,
        }
    }
}

pub fn resolve_cloud_url() -> Option<String> {
    let prefs = load_preferences();
    let from_prefs = prefs.cloud_url.trim().trim_end_matches('/');
    if !from_prefs.is_empty() {
        return Some(from_prefs.to_string());
    }
    if let Ok(env_url) = std::env::var("AEGIS_CLOUD_URL") {
        let trimmed = env_url.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    if let Some(compiled) = option_env!("AEGIS_CLOUD_URL")
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
    {
        return Some(compiled);
    }
    Some(DEFAULT_AEGIS_CLOUD_URL.to_string())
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
    normalize_performance_preferences(&mut prefs);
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
    normalize_performance_preferences(&mut normalized);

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

        // Missing file falls back to safe default (`tos_accepted = false`, `language = "en"`, `glass_theme = "dark"`)
        let default_loaded = load_preferences_from_path(&file);
        assert!(!default_loaded.tos_accepted);
        assert!(default_loaded.default_admin);
        assert_eq!(default_loaded.language, "en");
        assert_eq!(default_loaded.glass_theme, "dark");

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
        assert_eq!(legacy.glass_theme, "dark");
        assert_eq!(legacy.performance_preset, "balanced");
        assert_eq!(legacy.glass_blur_mode, "overlays_only");
        assert!(legacy.animations_enabled);
        assert_eq!(legacy.telemetry_speed, "balanced");
        assert!(legacy.extract_exe_icons);
        assert_eq!(legacy.max_chart_points, 35);

        let defaults = AppPreferences::default();
        assert_eq!(defaults.performance_preset, "balanced");
        assert_eq!(defaults.glass_blur_mode, "overlays_only");
        assert_eq!(defaults.max_chart_points, 35);

        let custom = AppPreferences {
            tos_accepted: true,
            tos_version: "1.0".to_string(),
            default_admin: true,
            auto_start_requested: true,
            start_minimized: true,
            language: "id".to_string(),
            fleet_watchlist: vec!["roblox".to_string(), "steam".to_string()],
            auto_check_updates: false,
            glass_theme: "light".to_string(),
            device_id: "test-device-uuid".to_string(),
            cloud_url: "https://api.example.com".to_string(),
            auto_sync: false,
            has_completed_tour: false,
            performance_preset: "full_visual".to_string(),
            glass_blur_mode: "full".to_string(),
            animations_enabled: true,
            telemetry_speed: "realtime".to_string(),
            extract_exe_icons: true,
            max_chart_points: 60,
            cloud_remote_enabled: false,
            allow_remote_control: false,
        };
        save_preferences_to_path(&file, &custom).expect("should write preferences.json");
        let loaded = load_preferences_from_path(&file);
        assert_eq!(loaded, custom);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
