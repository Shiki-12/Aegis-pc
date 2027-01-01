//! Cross-platform capability and runtime information.
//!
//! Windows remains the reference platform. Linux code reports honest capabilities so the
//! backend and UI can degrade gracefully instead of pretending Windows-only features exist.

#[cfg(target_os = "linux")]
pub mod argv;
#[cfg(target_os = "linux")]
pub(crate) mod dbus_blocking;
pub mod helper;
pub mod paths;
pub mod secret_service;
pub mod xdg;

use std::sync::atomic::{AtomicBool, Ordering};

// Linux tray/AppIndicator is optional and may be missing; start unavailable until init succeeds.
// Windows keeps the historical default of available until a failed init says otherwise.
static TRAY_READY: AtomicBool = AtomicBool::new(cfg!(not(target_os = "linux")));

/// Records whether the native tray/AppIndicator initialized successfully.
pub fn set_tray_ready(ready: bool) {
    TRAY_READY.store(ready, Ordering::Relaxed);
}

pub fn tray_is_available() -> bool {
    TRAY_READY.load(Ordering::Relaxed)
}

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub native_mica: bool,
    pub system_services: bool,
    pub winget: bool,
    pub windows_restore_points: bool,
    pub powershell_diagnostics: bool,
    pub ram_trim: bool,
    pub xdg_autostart: bool,
    pub task_manager_startup: bool,
    pub credential_storage: bool,
    pub global_hotkeys: bool,
    pub notifications: bool,
    pub tray: bool,
    #[serde(default)]
    pub crash_diagnostics: bool,
    #[serde(default)]
    pub hardware_diagnostics: bool,
    #[serde(default)]
    pub package_manager: bool,
    #[serde(default)]
    pub power_profiles: bool,
    #[serde(default)]
    pub package_mutations: bool,
    #[serde(default)]
    pub power_profile_mutations: bool,
    #[serde(default)]
    pub hardware_mutations: bool,
    #[serde(default)]
    pub cache_cleanup: bool,
    pub credential_storage_message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub platform: String,
    pub os_version: String,
    pub kernel_version: String,
    pub distro: String,
    pub session_type: String,
    pub desktop_environment: String,
    pub elevation_method: String,
    pub capabilities: PlatformCapabilities,
}

pub fn is_windows() -> bool {
    cfg!(target_os = "windows")
}

pub fn is_linux() -> bool {
    cfg!(target_os = "linux")
}

/// Human-readable OS label sent to Aegis Cloud for auth/device metadata and client attestation.
/// Windows keeps the historical `"Windows"` value; Linux reports its distro name for admin visibility.
pub fn client_os_label() -> String {
    if cfg!(target_os = "windows") {
        return "Windows".to_string();
    }
    if cfg!(target_os = "linux") {
        let distro = read_linux_distro();
        let trimmed = distro.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("linux") {
            return "Linux".to_string();
        }
        return format!("Linux ({trimmed})");
    }
    std::env::consts::OS.to_string()
}

#[cfg(target_os = "linux")]
fn read_linux_hostname() -> Option<String> {
    let from_proc = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    let from_env = std::env::var("HOSTNAME").ok();
    [from_proc, from_env]
        .into_iter()
        .flatten()
        .map(|s| s.trim().to_string())
        .find(|s| !s.is_empty())
}

/// Device name sent to Aegis Cloud auth endpoints. Preserves the Windows behavior exactly.
pub fn client_device_name() -> String {
    if cfg!(target_os = "windows") {
        return std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string());
    }
    if cfg!(target_os = "linux") {
        return read_linux_hostname().unwrap_or_else(|| "Linux PC".to_string());
    }
    "PC".to_string()
}

/// Parses the effective UID from a `/proc/*/status` dump.
pub fn parse_proc_status_euid(status: &str) -> Option<u32> {
    let uid_line = status.lines().find(|line| line.starts_with("Uid:"))?;
    let mut fields = uid_line.split_whitespace();
    fields.next()?; // "Uid:"
    fields.next()?; // real uid
    fields.next()?.parse::<u32>().ok()
}

/// Reads the effective UID without pulling in an extra native dependency.
/// On Linux `/proc/self/status` exposes real, effective, saved, and filesystem UIDs.
#[cfg(target_os = "linux")]
fn linux_effective_uid() -> Option<u32> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_proc_status_euid(&status)
}

#[cfg(target_os = "linux")]
pub fn is_effective_root() -> bool {
    linux_effective_uid() == Some(0)
}

#[cfg(not(target_os = "linux"))]
pub fn is_effective_root() -> bool {
    false
}

/// Parses `/etc/os-release` style content into a human-readable distro name.
pub fn parse_os_release_pretty(content: &str) -> Option<String> {
    let mut fallback_name: Option<String> = None;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let unquoted = value.trim().trim_matches('"').trim_matches('\'').to_string();
        if unquoted.is_empty() {
            continue;
        }
        match key.trim() {
            "PRETTY_NAME" => return Some(unquoted),
            "NAME" => fallback_name = Some(unquoted),
            _ => {}
        }
    }
    fallback_name
}

#[cfg(target_os = "linux")]
fn read_linux_distro() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|content| parse_os_release_pretty(&content))
        .unwrap_or_else(|| "Linux".to_string())
}

#[cfg(not(target_os = "linux"))]
fn read_linux_distro() -> String {
    String::new()
}

/// Classifies a Linux session from environment values without reading process state.
pub fn classify_linux_session_type(
    xdg_session_type: Option<&str>,
    wayland_display: Option<&str>,
    display: Option<&str>,
) -> String {
    if let Some(raw) = xdg_session_type {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    if wayland_display
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
    {
        return "wayland".to_string();
    }
    if display.map(|v| !v.trim().is_empty()).unwrap_or(false) {
        return "x11".to_string();
    }
    "tty".to_string()
}

fn detect_session_type() -> String {
    #[cfg(target_os = "linux")]
    {
        classify_linux_session_type(
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
            std::env::var("DISPLAY").ok().as_deref(),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        "desktop".to_string()
    }
}

fn detect_desktop_environment() -> String {
    #[cfg(target_os = "linux")]
    {
        std::env::var("XDG_CURRENT_DESKTOP")
            .or_else(|_| std::env::var("DESKTOP_SESSION"))
            .unwrap_or_default()
            .trim()
            .to_string()
    }
    #[cfg(not(target_os = "linux"))]
    {
        String::new()
    }
}

pub fn collect_platform_capabilities() -> PlatformCapabilities {
    if cfg!(target_os = "windows") {
        PlatformCapabilities {
            native_mica: true,
            system_services: true,
            winget: true,
            windows_restore_points: true,
            powershell_diagnostics: true,
            ram_trim: true,
            xdg_autostart: false,
            task_manager_startup: true,
            credential_storage: true,
            global_hotkeys: true,
            notifications: true,
            tray: tray_is_available(),
            crash_diagnostics: true,
            hardware_diagnostics: true,
            package_manager: true,
            power_profiles: true,
            package_mutations: true,
            power_profile_mutations: true,
            hardware_mutations: true,
            cache_cleanup: true,
            credential_storage_message: "Windows DPAPI credential protection is available."
                .to_string(),
        }
    } else {
        let helper_available = cfg!(target_os = "linux") && helper::probe_helper_status().available;
        let keyring_available = cfg!(target_os = "linux") && secret_service::is_secret_service_available();
        let cred_msg = if keyring_available {
            "Linux Secret Service keyring with AES-256-GCM envelope encryption is available."
                .to_string()
        } else {
            "No Secret Service keyring (org.freedesktop.secrets) is available. Account sign-in stays disabled; no insecure fallback is used."
                .to_string()
        };
        PlatformCapabilities {
            native_mica: false,
            system_services: helper_available,
            winget: false,
            windows_restore_points: false,
            powershell_diagnostics: false,
            ram_trim: false,
            xdg_autostart: true,
            task_manager_startup: false,
            credential_storage: keyring_available,
            global_hotkeys: cfg!(target_os = "linux") && crate::hotkeys::linux_x11_hotkeys_available(),
            notifications: true,
            tray: tray_is_available(),
            crash_diagnostics: cfg!(target_os = "linux"),
            hardware_diagnostics: cfg!(target_os = "linux"),
            package_manager: cfg!(target_os = "linux"),
            power_profiles: cfg!(target_os = "linux"),
            package_mutations: false,
            power_profile_mutations: helper_available,
            hardware_mutations: false,
            cache_cleanup: cfg!(target_os = "linux"),
            credential_storage_message: cred_msg,
        }
    }
}

pub fn collect_platform_info() -> PlatformInfo {
    let platform = std::env::consts::OS.to_string();
    let os_version = sysinfo::System::long_os_version().unwrap_or_else(|_| {
        if cfg!(target_os = "windows") {
            "Windows 10/11".to_string()
        } else {
            "Linux".to_string()
        }
    });
    let kernel_version = sysinfo::System::kernel_version().unwrap_or_default();
    let session_type = detect_session_type();
    let desktop_environment = detect_desktop_environment();
    let distro = if cfg!(target_os = "linux") {
        read_linux_distro()
    } else {
        String::new()
    };
    let elevation_method = helper::probe_helper_status().elevation_method;

    PlatformInfo {
        platform,
        os_version,
        kernel_version,
        distro,
        session_type,
        desktop_environment,
        elevation_method,
        capabilities: collect_platform_capabilities(),
    }
}

#[cfg(test)]
mod tests {
    use super::{client_device_name, client_os_label, parse_os_release_pretty};

    #[test]
    fn client_metadata_reports_the_current_platform() {
        let label = client_os_label();
        let device = client_device_name();
        assert!(!label.trim().is_empty());
        assert!(!device.trim().is_empty());
        if cfg!(target_os = "windows") {
            assert_eq!(label, "Windows");
        } else if cfg!(target_os = "linux") {
            assert!(label.starts_with("Linux"));
            assert!(!device.contains("Windows"));
        }
    }

    #[test]
    fn parses_quoted_and_unquoted_os_release_values() {
        let sample = r#"
NAME="Fedora Linux"
PRETTY_NAME="Fedora Linux 45 (Workstation Edition)"
ID=fedora
"#;
        assert_eq!(
            parse_os_release_pretty(sample).as_deref(),
            Some("Fedora Linux 45 (Workstation Edition)")
        );

        let fallback = "NAME='Test Linux'\nID=test\n";
        assert_eq!(parse_os_release_pretty(fallback).as_deref(), Some("Test Linux"));
        assert_eq!(parse_os_release_pretty(""), None);
        assert_eq!(parse_os_release_pretty("PRETTY_NAME=\nNAME=\nID=empty\n"), None);
        assert_eq!(
            parse_os_release_pretty("not-a-pair\nPRETTY_NAME=\"Quoted Distro\"\n").as_deref(),
            Some("Quoted Distro")
        );
        assert_eq!(
            parse_os_release_pretty("# comment\nNAME='Fallback OS'\nBROKEN").as_deref(),
            Some("Fallback OS")
        );
    }

    #[test]
    fn parses_effective_uid_and_rejects_malformed_proc_status() {
        let sample = "Name:\taegis-pc\nUid:\t1000\t1000\t1000\t1000\nGid:\t1000\t1000\t1000\t1000\n";
        assert_eq!(super::parse_proc_status_euid(sample), Some(1000));
        assert_eq!(super::parse_proc_status_euid("Uid:\t0\t0\t0\t0\n"), Some(0));
        assert_eq!(super::parse_proc_status_euid(""), None);
        assert_eq!(super::parse_proc_status_euid("Uid:\n"), None);
        assert_eq!(super::parse_proc_status_euid("Uid:\t1000\n"), None);
        assert_eq!(super::parse_proc_status_euid("Uid:\tabc\tdef\n"), None);
    }

    #[test]
    fn classifies_headless_wayland_and_x11_sessions() {
        assert_eq!(
            super::classify_linux_session_type(Some("wayland"), None, None),
            "wayland"
        );
        assert_eq!(
            super::classify_linux_session_type(Some(" x11 "), Some("wayland-0"), None),
            "x11"
        );
        assert_eq!(
            super::classify_linux_session_type(None, Some("wayland-1"), Some(":0")),
            "wayland"
        );
        assert_eq!(
            super::classify_linux_session_type(None, None, Some(":0")),
            "x11"
        );
        assert_eq!(
            super::classify_linux_session_type(Some("  "), Some(""), Some("")),
            "tty"
        );
        assert_eq!(super::classify_linux_session_type(None, None, None), "tty");
    }

    #[test]
    fn tray_capability_tracks_runtime_availability() {
        let previous = super::tray_is_available();
        super::set_tray_ready(false);
        assert!(!super::tray_is_available());
        assert!(!super::collect_platform_capabilities().tray);
        super::set_tray_ready(true);
        assert!(super::tray_is_available());
        assert!(super::collect_platform_capabilities().tray);
        super::set_tray_ready(previous);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn collect_platform_info_is_safe_from_tokio_blocking_pool() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
        runtime.block_on(async {
            let info = tokio::task::spawn_blocking(super::collect_platform_info)
                .await
                .expect("platform probe task");
            assert_eq!(info.platform, "linux");
        });
    }
}
