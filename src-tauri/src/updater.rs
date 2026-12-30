//! Hybrid in-app auto-updater powered by `tauri-plugin-updater` + `tauri-plugin-process`
//! with graceful fallback to GitHub Releases API when signing keys or `latest.json` are absent.

use crate::fleet::FleetState;
use crate::i18n::{tr, tr_owned};
use crate::remote::RemoteMonitorState;
use crate::window_shell::WindowShellState;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/shiki-12/aegis-pc/releases/latest";
pub const EVENT_UPDATE_PROGRESS: &str = "aegis://update-progress";

#[derive(Default)]
pub struct PendingUpdateState {
    pub pending: Mutex<Option<Update>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    pub current_version: String,
    pub is_installed_build: bool,
    pub uninstaller_path: Option<String>,
    pub auto_updater_configured: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub can_auto_install: bool,
    pub source: String,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub notes: Option<String>,
    pub summary: String,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub percent: u8,
    pub phase: String,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: Option<String>,
    browser_download_url: Option<String>,
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: Option<String>,
    html_url: Option<String>,
    name: Option<String>,
    body: Option<String>,
    assets: Option<Vec<GitHubAsset>>,
}

fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+'])
        .next()
        .unwrap_or("")
        .trim();
    let mut parts = trimmed.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` when `candidate` is strictly newer than `current` using semver comparison.
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn is_updater_pubkey_string_configured(raw: Option<&str>) -> bool {
    raw.map(|s| {
        let trimmed = s.trim();
        !trimmed.is_empty() && !trimmed.contains("REPLACE_WITH") && trimmed.len() >= 16
    })
    .unwrap_or(false)
}

pub fn calc_download_percent(downloaded: u64, total: Option<u64>) -> u8 {
    match total {
        Some(t) if t > 0 => ((downloaded.saturating_mul(100)) / t).min(100) as u8,
        _ => 0,
    }
}

fn is_updater_configured(app: &AppHandle) -> bool {
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str());
    is_updater_pubkey_string_configured(pubkey)
}

fn find_sibling_uninstaller() -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        let candidate = dir.join("uninstall.exe");
        return candidate.exists().then_some(candidate);
    }
    None
}

fn detect_installed_build(uninstaller: &Option<PathBuf>) -> bool {
    if uninstaller.is_some() {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_some() {
            return true;
        }
        if let Ok(exe) = std::env::current_exe() {
            let p = exe.to_string_lossy();
            if p.starts_with("/usr/") || p.starts_with("/opt/") {
                return true;
            }
        }
    }
    false
}

fn select_release_asset_url(assets: &[GitHubAsset], is_linux: bool) -> Option<String> {
    if is_linux {
        let prefer_appimage = std::env::var_os("APPIMAGE").is_some();
        let suffixes: &[&str] = if prefer_appimage {
            &[".appimage", ".rpm", ".deb"]
        } else {
            &[".rpm", ".deb", ".appimage"]
        };
        for suffix in suffixes {
            if let Some(url) = assets.iter().find_map(|a| {
                let name = a.name.as_deref()?.to_ascii_lowercase();
                if name.ends_with(suffix) && !name.ends_with(".sig") {
                    a.browser_download_url.clone()
                } else {
                    None
                }
            }) {
                return Some(url);
            }
        }
        return None;
    }
    assets.iter().find_map(|a| {
        let name = a.name.as_deref()?.to_ascii_lowercase();
        if name.ends_with("-setup.exe") || name.ends_with(".exe") {
            a.browser_download_url.clone()
        } else {
            None
        }
    })
}

fn emit_progress(app: &AppHandle, downloaded_bytes: u64, total_bytes: Option<u64>, phase: &str) {
    let percent = if phase == "verifying" || phase == "installing" || phase == "restarting" {
        100
    } else {
        calc_download_percent(downloaded_bytes, total_bytes)
    };
    let _ = app.emit(
        EVENT_UPDATE_PROGRESS,
        AppUpdateProgress {
            downloaded_bytes,
            total_bytes,
            percent,
            phase: phase.to_string(),
        },
    );
}

#[tauri::command]
pub fn get_app_version_info(app: AppHandle) -> AppVersionInfo {
    let uninstaller = find_sibling_uninstaller();
    let is_installed = detect_installed_build(&uninstaller);
    AppVersionInfo {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        is_installed_build: is_installed,
        uninstaller_path: uninstaller.map(|p| p.to_string_lossy().into_owned()),
        auto_updater_configured: is_updater_configured(&app),
    }
}

async fn check_via_github_api(current: String, checked_at: String) -> Result<AppUpdateCheckResult, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("AegisPC/{current}"))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = match client.get(GITHUB_LATEST_RELEASE_URL).send().await {
        Ok(r) => r,
        Err(_) => {
            return Ok(AppUpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                can_auto_install: false,
                source: "none".to_string(),
                release_url: None,
                download_url: None,
                notes: None,
                summary: tr(
                    "Unable to reach GitHub Releases. Please check your internet connection.",
                    "Tidak dapat terhubung ke GitHub Releases. Periksa koneksi internet Anda.",
                )
                .to_string(),
                checked_at,
            });
        }
    };

    if resp.status().as_u16() == 404 {
        return Ok(AppUpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            can_auto_install: false,
            source: "github_api".to_string(),
            release_url: Some("https://github.com/shiki-12/aegis-pc/releases".to_string()),
            download_url: None,
            notes: None,
            summary: tr(
                "No public release has been published on GitHub Releases yet.",
                "Belum ada rilis publik yang diterbitkan di GitHub Releases.",
            )
            .to_string(),
            checked_at,
        });
    }

    if !resp.status().is_success() {
        return Ok(AppUpdateCheckResult {
            current_version: current,
            latest_version: None,
            update_available: false,
            can_auto_install: false,
            source: "github_api".to_string(),
            release_url: None,
            download_url: None,
            notes: None,
            summary: tr_owned(
                format!("GitHub returned status {}. Please try again later.", resp.status()),
                format!("GitHub mengembalikan status {}. Coba lagi beberapa saat.", resp.status()),
            ),
            checked_at,
        });
    }

    let release: GitHubRelease = resp
        .json()
        .await
        .map_err(|e| format!("Failed to parse release metadata: {e}"))?;

    let tag = release.tag_name.unwrap_or_default();
    let clean_latest = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let update_available = !clean_latest.is_empty() && is_newer_version(&current, &tag);

    let assets = release.assets.unwrap_or_default();
    let exe_download = select_release_asset_url(&assets, cfg!(target_os = "linux"));

    let notes = release
        .body
        .as_deref()
        .map(|b| b.trim().chars().take(600).collect::<String>())
        .filter(|s| !s.is_empty());

    let short_note = release
        .body
        .as_deref()
        .and_then(|b| b.lines().find(|l| !l.trim().is_empty()))
        .map(|l| l.trim().trim_start_matches('#').trim().chars().take(120).collect::<String>());

    let summary = if update_available {
        short_note.or(release.name).unwrap_or_else(|| {
            tr_owned(
                format!("Version {tag} is ready to download."),
                format!("Versi terbaru {tag} siap diunduh."),
            )
        })
    } else {
        tr_owned(
            format!("You are up to date (v{current})."),
            format!("Anda sudah menggunakan versi terbaru (v{current})."),
        )
    };

    Ok(AppUpdateCheckResult {
        current_version: current,
        latest_version: (!clean_latest.is_empty()).then_some(clean_latest),
        update_available,
        can_auto_install: false,
        source: "github_api".to_string(),
        release_url: release.html_url,
        download_url: exe_download,
        notes,
        summary,
        checked_at,
    })
}

/// Checks `latest.json` via official `tauri-plugin-updater` first; gracefully falls back to
/// GitHub Releases REST API when signing keys are unset (dev builds) or `latest.json` is absent.
#[tauri::command]
pub async fn check_and_prepare_update(
    app: AppHandle,
    pending_state: State<'_, PendingUpdateState>,
) -> Result<AppUpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let checked_at = Local::now().format("%H:%M:%S").to_string();

    if is_updater_configured(&app) {
        if let Ok(updater) = app.updater() {
            match updater.check().await {
                Ok(Some(update)) => {
                    let latest = update.version.trim().trim_start_matches(['v', 'V']).to_string();
                    let notes = update
                        .body
                        .as_deref()
                        .map(|b| b.trim().chars().take(600).collect::<String>())
                        .filter(|s| !s.is_empty());
                    let summary = notes
                        .as_deref()
                        .and_then(|b| b.lines().find(|l| !l.trim().is_empty()))
                        .map(|l| l.trim().trim_start_matches('#').trim().chars().take(120).collect::<String>())
                        .unwrap_or_else(|| {
                            tr_owned(
                                format!("Signed update v{latest} is ready to install."),
                                format!("Update terverifikasi v{latest} siap dipasang."),
                            )
                        });
                    if let Ok(mut guard) = pending_state.pending.lock() {
                        *guard = Some(update);
                    }
                    return Ok(AppUpdateCheckResult {
                        current_version: current,
                        latest_version: Some(latest),
                        update_available: true,
                        can_auto_install: true,
                        source: "updater_plugin".to_string(),
                        release_url: Some("https://github.com/shiki-12/aegis-pc/releases/latest".to_string()),
                        download_url: None,
                        notes,
                        summary,
                        checked_at,
                    });
                }
                Ok(None) => {
                    if let Ok(mut guard) = pending_state.pending.lock() {
                        *guard = None;
                    }
                    return Ok(AppUpdateCheckResult {
                        current_version: current.clone(),
                        latest_version: Some(current.clone()),
                        update_available: false,
                        can_auto_install: false,
                        source: "updater_plugin".to_string(),
                        release_url: Some("https://github.com/shiki-12/aegis-pc/releases".to_string()),
                        download_url: None,
                        notes: None,
                        summary: tr_owned(
                            format!("You are up to date (v{current})."),
                            format!("Anda sudah menggunakan versi terbaru (v{current})."),
                        ),
                        checked_at,
                    });
                }
                Err(_) => {
                    // Fall back silently to GitHub Releases API (e.g., `latest.json` not uploaded yet)
                }
            }
        }
    }

    check_via_github_api(current, checked_at).await
}

#[tauri::command]
pub async fn check_for_app_update(
    app: AppHandle,
    pending_state: State<'_, PendingUpdateState>,
) -> Result<AppUpdateCheckResult, String> {
    check_and_prepare_update(app, pending_state).await
}

/// Downloads the signed updater package with throttled progress events, shuts down active
/// subsystems cleanly to prevent locked ports/files, installs passively, and restarts AegisPC.
#[tauri::command]
pub async fn download_and_install_update(
    app: AppHandle,
    pending_state: State<'_, PendingUpdateState>,
    shell_state: State<'_, WindowShellState>,
    remote_state: State<'_, RemoteMonitorState>,
    fleet_state: State<'_, FleetState>,
) -> Result<(), String> {
    if !is_updater_configured(&app) {
        return Err(tr(
            "In-app auto-update signing key is not configured in this build.",
            "Public key auto-update belum dikonfigurasi pada build ini.",
        )
        .to_string());
    }

    let cached_update = pending_state
        .pending
        .lock()
        .ok()
        .and_then(|mut g| g.take());

    let update = match cached_update {
        Some(u) => u,
        None => app
            .updater()
            .map_err(|e| format!("Updater init failed: {e}"))?
            .check()
            .await
            .map_err(|e| format!("Update check failed: {e}"))?
            .ok_or_else(|| {
                tr(
                    "No newer update is currently available.",
                    "Tidak ada Update baru yang tersedia saat ini.",
                )
                .to_string()
            })?,
    };

    emit_progress(&app, 0, None, "downloading");

    let app_for_chunk = app.clone();
    let app_for_finish = app.clone();
    let downloaded_acc = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let last_emit_bytes = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let dl_chunk = downloaded_acc.clone();
    let dl_finish = downloaded_acc.clone();
    let last_clone = last_emit_bytes.clone();

    let bytes = update
        .download(
            move |chunk_len, content_len| {
                let total_dl = dl_chunk.fetch_add(chunk_len as u64, Ordering::Relaxed) + chunk_len as u64;
                let prev = last_clone.load(Ordering::Relaxed);
                let reached_end = content_len.map(|t| total_dl >= t).unwrap_or(false);
                if reached_end || total_dl.saturating_sub(prev) >= 64 * 1024 {
                    last_clone.store(total_dl, Ordering::Relaxed);
                    emit_progress(&app_for_chunk, total_dl, content_len, "downloading");
                }
            },
            move || {
                emit_progress(&app_for_finish, dl_finish.load(Ordering::Relaxed), None, "verifying");
            },
        )
        .await
        .map_err(|e| format!("Download failed: {e}"))?;

    emit_progress(&app, bytes.len() as u64, Some(bytes.len() as u64), "installing");

    // Cleanly stop active subsystems so no ports or handles block the passive installer.
    crate::hotkeys::stop_global_hotkeys();
    crate::pill_window::destroy_floating_pill(&app);
    remote_state.shutdown_cleanly();
    fleet_state.shutdown_cleanly();
    shell_state.is_quitting.store(true, Ordering::SeqCst);

    if let Err(err) = update.install(bytes) {
        shell_state.is_quitting.store(false, Ordering::SeqCst);
        return Err(format!("Install failed: {err}"));
    }

    emit_progress(&app, 100, Some(100), "restarting");

    let wants_admin = cfg!(target_os = "windows")
        && (crate::privilege::is_current_process_elevated()
            || crate::preferences::load_preferences().default_admin);
    let app_restart = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(350)).await;
        if wants_admin && crate::privilege::launch_elevated_instance().is_ok() {
            app_restart.exit(0);
            return;
        }
        app_restart.restart();
    });

    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_uninstall_instructions() -> String {
    if std::env::var_os("APPIMAGE").is_some() {
        return tr(
            "AegisPC is running as an AppImage. Close AegisPC and delete the .AppImage file to uninstall it. If you installed the optional helper, run: sudo /path/to/uninstall-helper.sh",
            "AegisPC berjalan sebagai AppImage. Tutup AegisPC lalu hapus file .AppImage untuk meng-uninstall. Jika helper opsional terpasang, jalankan: sudo /path/to/uninstall-helper.sh",
        )
        .to_string();
    }
    tr(
        "Remove AegisPC using your package manager: 'sudo dnf remove aegis-pc' (Fedora) or 'sudo apt remove aegis-pc' (Ubuntu/Debian). User data lives in ~/.config/com.aegispc.app and ~/.local/share/com.aegispc.app.",
        "Hapus AegisPC melalui package manager Anda: 'sudo dnf remove aegis-pc' (Fedora) atau 'sudo apt remove aegis-pc' (Ubuntu/Debian). Data pengguna tersimpan di ~/.config/com.aegispc.app dan ~/.local/share/com.aegispc.app.",
    )
    .to_string()
}

#[tauri::command]
pub async fn launch_uninstaller() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        Err(linux_uninstall_instructions())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let Some(uninstaller) = find_sibling_uninstaller() else {
            return Err(tr(
                "Uninstaller is only available for installed builds of AegisPC.",
                "Uninstall hanya tersedia pada build AegisPC yang terinstal.",
            )
            .to_string());
        };
        std::process::Command::new(uninstaller)
            .spawn()
            .map_err(|e| format!("Failed to launch uninstall.exe: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{calc_download_percent, is_newer_version, is_updater_pubkey_string_configured};

    #[test]
    fn compares_semver_release_tags_accurately() {
        assert!(is_newer_version("0.3.0", "v0.3.1"));
        assert!(is_newer_version("0.3.0", "0.4.0"));
        assert!(is_newer_version("0.3.9", "v1.0.0"));
        assert!(!is_newer_version("0.3.0", "v0.3.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
        assert!(!is_newer_version("0.3.0", "invalid"));
        assert!(is_newer_version("0.3.0", "v0.3.1-beta.1"));
    }

    #[test]
    fn validates_pubkey_and_download_percent() {
        assert!(!is_updater_pubkey_string_configured(None));
        assert!(!is_updater_pubkey_string_configured(Some("")));
        assert!(!is_updater_pubkey_string_configured(Some("REPLACE_WITH_PUBKEY")));
        assert!(is_updater_pubkey_string_configured(Some(
            "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk="
        )));

        assert_eq!(calc_download_percent(0, None), 0);
        assert_eq!(calc_download_percent(50, Some(0)), 0);
        assert_eq!(calc_download_percent(50, Some(200)), 25);
        assert_eq!(calc_download_percent(300, Some(200)), 100);
    }

    #[test]
    fn selects_platform_appropriate_release_assets() {
        let assets = vec![
            super::GitHubAsset {
                name: Some("AegisPC_1.1.0_x64-setup.exe".to_string()),
                browser_download_url: Some("https://example.invalid/setup.exe".to_string()),
            },
            super::GitHubAsset {
                name: Some("AegisPC_1.1.0_amd64.AppImage.sig".to_string()),
                browser_download_url: Some("https://example.invalid/app.AppImage.sig".to_string()),
            },
            super::GitHubAsset {
                name: Some("AegisPC_1.1.0_amd64.AppImage".to_string()),
                browser_download_url: Some("https://example.invalid/app.AppImage".to_string()),
            },
            super::GitHubAsset {
                name: Some("AegisPC-1.1.0-1.x86_64.rpm".to_string()),
                browser_download_url: Some("https://example.invalid/app.rpm".to_string()),
            },
        ];

        assert_eq!(
            super::select_release_asset_url(&assets, false).as_deref(),
            Some("https://example.invalid/setup.exe")
        );
        let linux_url = super::select_release_asset_url(&assets, true).expect("linux asset");
        assert!(linux_url.ends_with(".rpm") || linux_url.ends_with(".AppImage"));
        assert!(!linux_url.ends_with(".sig"));
        assert!(!linux_url.ends_with(".exe"));
    }
}
