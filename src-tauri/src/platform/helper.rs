//! Privileged Linux helper boundary (`com.aegispc.Helper1`).
//!
//! Security model:
//! - The AegisPC GUI always runs as the unprivileged desktop user.
//! - System-level operations (systemd unit control, power profile switching,
//!   DMI memory reads, DNS flush) are routed through a small, typed D-Bus helper
//!   gated by polkit. There is intentionally NO generic shell/command RPC.
//! - All arguments are validated before any D-Bus request is issued, and the
//!   helper itself must independently re-validate caller UID, polkit auth, and inputs.

use serde::Serialize;

pub const HELPER_BUS_NAME: &str = "com.aegispc.Helper1";
pub const HELPER_OBJECT_PATH: &str = "/com/aegispc/Helper1";
pub const HELPER_INTERFACE: &str = "com.aegispc.Helper1";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperStatus {
    pub available: bool,
    pub bus_name: String,
    pub elevation_method: String,
    pub message: String,
}

pub fn probe_helper_status() -> HelperStatus {
    if cfg!(target_os = "windows") {
        return HelperStatus {
            available: false,
            bus_name: String::new(),
            elevation_method: "uac".to_string(),
            message: "Windows uses UAC elevation.".to_string(),
        };
    }

    let policy_installed =
        std::path::Path::new("/usr/share/polkit-1/actions/com.aegispc.helper.policy").exists();
    let binary_installed = std::path::Path::new("/usr/libexec/aegispc-helper").exists();
    let available = policy_installed && binary_installed;

    let (elevation_method, message) = if available {
        (
            "polkit-helper".to_string(),
            "AegisPC privileged helper and polkit policy are installed.".to_string(),
        )
    } else {
        (
            "polkit-helper-pending".to_string(),
            "AegisPC privileged helper is not installed; user-owned actions remain available without root."
                .to_string(),
        )
    };

    HelperStatus {
        available,
        bus_name: HELPER_BUS_NAME.to_string(),
        elevation_method,
        message,
    }
}

/// Validates a systemd service unit name for typed helper calls.
/// Rejects path traversal, shell characters, non-service units, and protected system units.
pub fn validate_systemd_unit_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("Invalid systemd unit name.".to_string());
    }
    if trimmed.starts_with('-') || trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        return Err("Systemd unit name contains forbidden characters.".to_string());
    }
    if !trimmed.ends_with(".service") {
        return Err("Only explicit '.service' units may be controlled through the helper.".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '@' | ':'))
    {
        return Err("Systemd unit name contains disallowed characters.".to_string());
    }
    if crate::monitor::startup_services::is_protected_service(trimmed) {
        return Err(format!(
            "System unit '{trimmed}' is protected and cannot be modified."
        ));
    }
    Ok(trimmed.to_string())
}

/// Strictly allowlists systemd unit actions.
pub fn validate_systemd_action(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "start" => Ok("start"),
        "stop" => Ok("stop"),
        "restart" => Ok("restart"),
        _ => Err("Allowed systemd actions are: start, stop, restart.".to_string()),
    }
}

/// Validates a Linux power profile identifier (e.g. `power-saver`, `balanced`, `performance`,
/// or a `tuned-adm` profile name like `throughput-performance`).
pub fn validate_power_profile_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("Invalid power profile name.".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Power profile name cannot start with '-'.".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err("Power profile name contains disallowed characters.".to_string());
    }
    Ok(trimmed.to_string())
}

/// Strictly allowlists cache cleanup target IDs.
pub fn validate_cache_target_id(raw: &str) -> Result<&'static str, String> {
    match raw.trim() {
        "user_temp" => Ok("user_temp"),
        "browser_cache" => Ok("browser_cache"),
        "shader_cache" => Ok("shader_cache"),
        "thumbnail_cache" => Ok("thumbnail_cache"),
        "recycle_bin" => Ok("recycle_bin"),
        "aegis_cache" => Ok("aegis_cache"),
        other => Err(format!("Unsupported cache target '{other}'.")),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        validate_cache_target_id, validate_power_profile_name, validate_systemd_action,
        validate_systemd_unit_name,
    };

    #[test]
    fn validates_systemd_units_and_blocks_protected_or_malicious_names() {
        assert_eq!(validate_systemd_unit_name("cups.service").unwrap(), "cups.service");
        assert_eq!(
            validate_systemd_unit_name("bluetooth.service").unwrap(),
            "bluetooth.service"
        );
        assert_eq!(
            validate_systemd_unit_name("container@app1.service").unwrap(),
            "container@app1.service"
        );

        // Protected core units must be rejected
        assert!(validate_systemd_unit_name("systemd-journald.service").is_err());
        assert!(validate_systemd_unit_name("NetworkManager.service").is_err());
        assert!(validate_systemd_unit_name("sshd.service").is_err());
        assert!(validate_systemd_unit_name("polkit.service").is_err());
        assert!(validate_systemd_unit_name("dbus.service").is_err());

        // Non-service and injection vectors must be rejected
        assert!(validate_systemd_unit_name("-.mount").is_err());
        assert!(validate_systemd_unit_name("../evil.service").is_err());
        assert!(validate_systemd_unit_name("cups.service;id").is_err());
        assert!(validate_systemd_unit_name("--system.service").is_err());
        assert!(validate_systemd_unit_name("cups").is_err());
    }

    #[test]
    fn validates_systemd_actions_strictly() {
        assert_eq!(validate_systemd_action("start").unwrap(), "start");
        assert_eq!(validate_systemd_action("STOP").unwrap(), "stop");
        assert_eq!(validate_systemd_action(" restart ").unwrap(), "restart");
        assert!(validate_systemd_action("mask").is_err());
        assert!(validate_systemd_action("disable").is_err());
        assert!(validate_systemd_action("poweroff").is_err());
    }

    #[test]
    fn validates_power_profiles_strictly() {
        assert_eq!(validate_power_profile_name("balanced").unwrap(), "balanced");
        assert_eq!(
            validate_power_profile_name("throughput-performance").unwrap(),
            "throughput-performance"
        );
        assert_eq!(validate_power_profile_name("power_saver").unwrap(), "power_saver");
        assert!(validate_power_profile_name("-evil").is_err());
        assert!(validate_power_profile_name("balanced;rm -rf /").is_err());
        assert!(validate_power_profile_name("").is_err());
    }

    #[test]
    fn validates_cache_target_ids_strictly() {
        assert_eq!(validate_cache_target_id("browser_cache").unwrap(), "browser_cache");
        assert_eq!(validate_cache_target_id("recycle_bin").unwrap(), "recycle_bin");
        assert!(validate_cache_target_id("windows_temp").is_err());
        assert!(validate_cache_target_id("../ssh").is_err());
    }
}
