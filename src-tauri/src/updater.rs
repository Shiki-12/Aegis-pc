//! Lightweight on-demand GitHub Releases version checker & uninstaller launcher.
//! Zero startup network traffic — runs strictly when user clicks "Cek Pembaruan" in Settings.

use crate::i18n::{tr, tr_owned};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/shiki-12/aegis-pc/releases/latest";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppVersionInfo {
    pub current_version: String,
    pub is_installed_build: bool,
    pub uninstaller_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateCheckResult {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub download_url: Option<String>,
    pub summary: String,
    pub checked_at: String,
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

fn find_sibling_uninstaller() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidate = dir.join("uninstall.exe");
    candidate.exists().then_some(candidate)
}

#[tauri::command]
pub fn get_app_version_info() -> AppVersionInfo {
    let uninstaller = find_sibling_uninstaller();
    AppVersionInfo {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        is_installed_build: uninstaller.is_some(),
        uninstaller_path: uninstaller.map(|p| p.to_string_lossy().into_owned()),
    }
}

#[tauri::command]
pub async fn check_for_app_update() -> Result<AppUpdateCheckResult, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let checked_at = Local::now().format("%H:%M:%S").to_string();

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("AegisPC/{current}"))
        .build()
        .map_err(|e| format!("Gagal menyiapkan HTTP client: {e}"))?;

    let resp = match client.get(GITHUB_LATEST_RELEASE_URL).send().await {
        Ok(r) => r,
        Err(_) => {
            return Ok(AppUpdateCheckResult {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                download_url: None,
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
            release_url: Some("https://github.com/shiki-12/aegis-pc/releases".to_string()),
            download_url: None,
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
            release_url: None,
            download_url: None,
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
        .map_err(|e| format!("Gagal membaca metadata rilis: {e}"))?;

    let tag = release.tag_name.unwrap_or_default();
    let clean_latest = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let update_available = !clean_latest.is_empty() && is_newer_version(&current, &tag);

    let exe_download = release
        .assets
        .unwrap_or_default()
        .into_iter()
        .find(|a| {
            a.name
                .as_deref()
                .map(|n| n.to_ascii_lowercase().ends_with("-setup.exe") || n.to_ascii_lowercase().ends_with(".exe"))
                .unwrap_or(false)
        })
        .and_then(|a| a.browser_download_url);

    let short_note = release
        .body
        .as_deref()
        .and_then(|b| b.lines().find(|l| !l.trim().is_empty()))
        .map(|l| l.trim().trim_start_matches('#').trim().chars().take(120).collect::<String>());

    let summary = if update_available {
        short_note
            .or(release.name)
            .unwrap_or_else(|| {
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
        release_url: release.html_url,
        download_url: exe_download,
        summary,
        checked_at,
    })
}

#[tauri::command]
pub async fn launch_uninstaller() -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::is_newer_version;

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
}
