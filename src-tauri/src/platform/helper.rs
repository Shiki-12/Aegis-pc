//! Privileged Linux helper boundary (`com.aegispc.Helper1`).
//!
//! Security model:
//! - The AegisPC GUI always runs as the unprivileged desktop user.
//! - System-level operations (systemd unit control, power profile switching,
//!   DMI memory reads, DNS flush) are routed through the small, typed D-Bus helper
//!   binary (`aegispc-helper`) gated by polkit. There is intentionally NO generic
//!   shell/command RPC.
//! - All arguments are validated before any D-Bus request is issued, and the
//!   helper itself independently re-validates caller UID, polkit authorization,
//!   and every argument.

use serde::Serialize;

pub const HELPER_BUS_NAME: &str = "com.aegispc.Helper1";
pub const HELPER_OBJECT_PATH: &str = "/com/aegispc/Helper1";
pub const HELPER_INTERFACE: &str = "com.aegispc.Helper1";

pub const POLKIT_ACTION_READ_DMI: &str = "com.aegispc.helper.read-dmi-memory";
pub const POLKIT_ACTION_SET_POWER_PROFILE: &str = "com.aegispc.helper.set-power-profile";
pub const POLKIT_ACTION_CONTROL_SERVICE: &str = "com.aegispc.helper.control-service";
pub const POLKIT_ACTION_FLUSH_DNS: &str = "com.aegispc.helper.flush-dns";

pub const HELPER_POLICY_PATH: &str = "/usr/share/polkit-1/actions/com.aegispc.helper.policy";
pub const HELPER_BINARY_PATH: &str = "/usr/libexec/aegispc-helper";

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

    helper_status_from_paths(
        std::path::Path::new(HELPER_POLICY_PATH),
        std::path::Path::new(HELPER_BINARY_PATH),
    )
}

/// Builds helper availability from explicit policy/binary paths so tests can
/// cover missing helper or missing polkit policy without touching the host.
pub fn helper_status_from_paths(
    policy_path: &std::path::Path,
    binary_path: &std::path::Path,
) -> HelperStatus {
    if cfg!(target_os = "windows") {
        return HelperStatus {
            available: false,
            bus_name: String::new(),
            elevation_method: "uac".to_string(),
            message: "Windows uses UAC elevation.".to_string(),
        };
    }

    let policy_installed = policy_path.is_file();
    let binary_installed = binary_path.is_file();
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

/// Maps helper/D-Bus/polkit failures into a stable client error without panicking
/// on truncated, non-UTF8, or unexpected response text.
pub fn describe_helper_failure(operation: &str, raw: &str) -> String {
    let collapsed = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let snippet = if collapsed.is_empty() {
        "no additional detail".to_string()
    } else if collapsed.len() <= 240 {
        collapsed
    } else {
        let mut end = 240;
        while end > 0 && !collapsed.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}...", &collapsed[..end])
    };
    format!("{operation} failed: {snippet}")
}

/// Validates a systemd service unit name for typed helper calls.
/// Rejects path traversal, shell characters, non-service units, and protected system units.
pub fn validate_systemd_unit_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return Err("Invalid systemd unit name.".to_string());
    }
    if trimmed.starts_with('-')
        || trimmed.contains("..")
        || trimmed.contains('/')
        || trimmed.contains('\\')
    {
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

/// Verifies a requested sysfs profile/governor appears verbatim in the kernel's choices list.
pub fn validate_value_in_allowlist(raw: &str, allowed_whitespace_list: &str) -> Result<String, String> {
    let clean = validate_power_profile_name(raw)?;
    if allowed_whitespace_list
        .split_whitespace()
        .any(|choice| choice == clean)
    {
        Ok(clean)
    } else {
        Err(format!("Value '{clean}' is not supported by the kernel on this host."))
    }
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

/// Resolves a requested profile ID or normalized mode alias (`power_saver`,
/// `high_performance`, `balanced`, `saver`, `performance`) against discovered plans.
pub fn resolve_power_plan_target<'a>(
    plans: &'a [crate::tools::tier1_readonly::PowerPlanInfo],
    requested: &str,
) -> Option<&'a crate::tools::tier1_readonly::PowerPlanInfo> {
    let key = requested.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }
    if let Some(exact) = plans
        .iter()
        .find(|p| p.guid.to_ascii_lowercase() == key || p.raw_name.to_ascii_lowercase() == key)
    {
        return Some(exact);
    }
    let normalized_mode = match key.as_str() {
        "saver" | "power_saver" | "powersaver" | "power-saver" | "low-power" => "saver",
        "performance" | "high_performance" | "highperformance" | "highperf" | "high-performance" => {
            "performance"
        }
        "balanced" => "balanced",
        _ => key.as_str(),
    };
    plans.iter().find(|p| p.mode_key == normalized_mode)
}

/// Picks the first existing absolute executable path from a fixed list (never uses `$PATH`).
pub fn resolve_existing_abs_path<'a>(candidates: &'a [&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .copied()
        .find(|path| path.starts_with('/') && std::path::Path::new(path).is_file())
}

#[cfg(target_os = "linux")]
fn ensure_helper_available() -> Result<(), String> {
    let status = probe_helper_status();
    if status.available {
        Ok(())
    } else {
        Err(crate::i18n::tr_owned(
            format!(
                "This action requires the AegisPC privileged helper and polkit policy ({}). Read-only monitoring and user-owned actions remain available without root.",
                status.bus_name
            ),
            format!(
                "Tindakan ini memerlukan helper istimewa AegisPC dan kebijakan polkit ({}). Pemantauan hanya-baca dan tindakan milik pengguna tetap tersedia tanpa root.",
                status.bus_name
            ),
        ))
    }
}

#[cfg(target_os = "linux")]
fn connect_system_bus() -> Result<zbus::blocking::Connection, String> {
    zbus::blocking::connection::Builder::system()
        .map_err(|e| format!("Failed to resolve system D-Bus address for {HELPER_BUS_NAME}: {e}"))?
        .method_timeout(std::time::Duration::from_secs(120))
        .build()
        .map_err(|e| format!("Failed to connect to system D-Bus for {HELPER_BUS_NAME}: {e}"))
}

#[cfg(target_os = "linux")]
pub fn call_read_dmi_memory(interactive: bool) -> Result<(String, String), String> {
    crate::platform::dbus_blocking::run("helper-read-dmi", move || {
        ensure_helper_available()?;
        let conn = connect_system_bus()?;
        let reply = conn
            .call_method(
                Some(HELPER_BUS_NAME),
                HELPER_OBJECT_PATH,
                Some(HELPER_INTERFACE),
                "ReadDmiMemory",
                &(interactive,),
            )
            .map_err(|e| describe_helper_failure("Privileged DMI memory read", &e.to_string()))?;
        reply
            .body()
            .deserialize::<(String, String)>()
            .map_err(|e| describe_helper_failure("Invalid ReadDmiMemory response", &e.to_string()))
    })?
}

#[cfg(target_os = "linux")]
pub fn call_set_power_profile(profile: &str) -> Result<String, String> {
    let validated = validate_power_profile_name(profile)?;
    crate::platform::dbus_blocking::run("helper-set-power", move || {
        ensure_helper_available()?;
        let conn = connect_system_bus()?;
        let reply = conn
            .call_method(
                Some(HELPER_BUS_NAME),
                HELPER_OBJECT_PATH,
                Some(HELPER_INTERFACE),
                "SetPowerProfile",
                &(validated.as_str(),),
            )
            .map_err(|e| describe_helper_failure("Privileged power profile switch", &e.to_string()))?;
        reply
            .body()
            .deserialize::<String>()
            .map_err(|e| describe_helper_failure("Invalid SetPowerProfile response", &e.to_string()))
    })?
}

#[cfg(target_os = "linux")]
pub fn call_control_service(unit: &str, action: &str) -> Result<String, String> {
    let validated_unit = validate_systemd_unit_name(unit)?;
    let validated_action = validate_systemd_action(action)?;
    crate::platform::dbus_blocking::run("helper-control-service", move || {
        ensure_helper_available()?;
        let conn = connect_system_bus()?;
        let reply = conn
            .call_method(
                Some(HELPER_BUS_NAME),
                HELPER_OBJECT_PATH,
                Some(HELPER_INTERFACE),
                "ControlService",
                &(validated_unit.as_str(), validated_action),
            )
            .map_err(|e| {
                describe_helper_failure(
                    &format!("Privileged service control for '{validated_unit}'"),
                    &e.to_string(),
                )
            })?;
        reply
            .body()
            .deserialize::<String>()
            .map_err(|e| describe_helper_failure("Invalid ControlService response", &e.to_string()))
    })?
}

#[cfg(target_os = "linux")]
pub fn call_flush_dns() -> Result<String, String> {
    crate::platform::dbus_blocking::run("helper-flush-dns", || {
        ensure_helper_available()?;
        let conn = connect_system_bus()?;
        let reply = conn
            .call_method(
                Some(HELPER_BUS_NAME),
                HELPER_OBJECT_PATH,
                Some(HELPER_INTERFACE),
                "FlushDns",
                &(),
            )
            .map_err(|e| describe_helper_failure("Privileged DNS flush", &e.to_string()))?;
        reply
            .body()
            .deserialize::<String>()
            .map_err(|e| describe_helper_failure("Invalid FlushDns response", &e.to_string()))
    })?
}

#[cfg(not(target_os = "linux"))]
pub fn call_read_dmi_memory(_interactive: bool) -> Result<(String, String), String> {
    Err("Privileged DMI helper is supported on Linux only.".to_string())
}

#[cfg(not(target_os = "linux"))]
pub fn call_set_power_profile(_profile: &str) -> Result<String, String> {
    Err("Privileged power profile helper is supported on Linux only.".to_string())
}

#[cfg(not(target_os = "linux"))]
pub fn call_control_service(_unit: &str, _action: &str) -> Result<String, String> {
    Err("Privileged service control helper is supported on Linux only.".to_string())
}

#[cfg(not(target_os = "linux"))]
pub fn call_flush_dns() -> Result<String, String> {
    Err("Privileged DNS flush helper is supported on Linux only.".to_string())
}

#[cfg(test)]
mod tests {
    use super::{
        describe_helper_failure, helper_status_from_paths, resolve_existing_abs_path,
        resolve_power_plan_target, validate_cache_target_id, validate_power_profile_name,
        validate_systemd_action, validate_systemd_unit_name, validate_value_in_allowlist,
    };
    use crate::tools::tier1_readonly::PowerPlanInfo;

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
    fn validates_sysfs_allowlist_entries() {
        assert_eq!(
            validate_value_in_allowlist("balanced", "low-power balanced performance").unwrap(),
            "balanced"
        );
        assert!(
            validate_value_in_allowlist("turbo-evil", "low-power balanced performance").is_err()
        );
        assert!(
            validate_value_in_allowlist("balanced\nperformance", "balanced performance").is_err()
        );
    }

    #[test]
    fn resolves_power_plan_aliases_against_native_profiles() {
        let plans = vec![
            PowerPlanInfo {
                guid: "powersave".to_string(),
                raw_name: "powersave".to_string(),
                friendly_name: "Power Saver".to_string(),
                mode_key: "saver".to_string(),
                active: false,
            },
            PowerPlanInfo {
                guid: "balanced".to_string(),
                raw_name: "balanced".to_string(),
                friendly_name: "Balanced".to_string(),
                mode_key: "balanced".to_string(),
                active: true,
            },
            PowerPlanInfo {
                guid: "throughput-performance".to_string(),
                raw_name: "throughput-performance".to_string(),
                friendly_name: "High Performance".to_string(),
                mode_key: "performance".to_string(),
                active: false,
            },
        ];

        assert_eq!(
            resolve_power_plan_target(&plans, "power_saver").unwrap().guid,
            "powersave"
        );
        assert_eq!(
            resolve_power_plan_target(&plans, "HighPerformance").unwrap().guid,
            "throughput-performance"
        );
        assert_eq!(
            resolve_power_plan_target(&plans, "throughput-performance").unwrap().guid,
            "throughput-performance"
        );
        assert!(resolve_power_plan_target(&plans, "nonexistent").is_none());
    }

    #[test]
    fn validates_cache_target_ids_strictly() {
        assert_eq!(validate_cache_target_id("browser_cache").unwrap(), "browser_cache");
        assert_eq!(validate_cache_target_id("recycle_bin").unwrap(), "recycle_bin");
        assert!(validate_cache_target_id("windows_temp").is_err());
        assert!(validate_cache_target_id("../ssh").is_err());
    }

    #[test]
    fn rejects_additional_protected_units_and_argument_injection() {
        for unit in [
            "systemd-resolved.service",
            "dbus-broker.service",
            "gdm.service",
            "sddm.service",
            "lightdm.service",
            "aegispc-helper.service",
        ] {
            assert!(
                validate_systemd_unit_name(unit).is_err(),
                "expected protected unit rejection for {unit}"
            );
        }
        assert!(validate_systemd_unit_name("cups.service --force").is_err());
        assert!(validate_systemd_unit_name("cups.service\nreboot.service").is_err());
        assert!(validate_systemd_unit_name("cups.socket").is_err());
        assert!(validate_systemd_action("reload").is_err());
        assert!(validate_systemd_action("kill").is_err());
        assert!(validate_power_profile_name("balanced performance").is_err());
        assert!(validate_power_profile_name(&"a".repeat(65)).is_err());
        assert!(validate_value_in_allowlist("performance", "").is_err());
    }

    #[test]
    fn reports_missing_helper_or_policy_as_capability_downgrade() {
        let missing = helper_status_from_paths(
            std::path::Path::new("/tmp/aegis-missing-helper.policy"),
            std::path::Path::new("/tmp/aegis-missing-helper-bin"),
        );
        if cfg!(target_os = "windows") {
            assert!(!missing.available);
            assert_eq!(missing.elevation_method, "uac");
        } else {
            assert!(!missing.available);
            assert_eq!(missing.elevation_method, "polkit-helper-pending");
            assert!(missing.message.to_ascii_lowercase().contains("not installed"));
        }

        let policy_only = helper_status_from_paths(
            std::path::Path::new(file!()),
            std::path::Path::new("/tmp/aegis-missing-helper-bin"),
        );
        if !cfg!(target_os = "windows") {
            assert!(!policy_only.available);
        }
    }

    #[test]
    fn describes_malformed_helper_and_polkit_failures_without_panicking() {
        let denied = describe_helper_failure(
            "Privileged DNS flush",
            "org.freedesktop.DBus.Error.AccessDenied: Caller UID 1000 is not authorized",
        );
        assert!(denied.contains("Privileged DNS flush failed"));
        assert!(denied.contains("AccessDenied"));

        let noisy = describe_helper_failure("ReadDmiMemory", "bad\n\0response\twith   spaces");
        assert!(!noisy.contains('\n'));
        assert!(noisy.contains("bad"));

        let empty = describe_helper_failure("SetPowerProfile", "   ");
        assert!(empty.contains("no additional detail"));

        let long = describe_helper_failure("ControlService", &"x".repeat(400));
        assert!(long.ends_with("..."));
    }

    #[test]
    fn resolve_existing_abs_path_requires_a_regular_file() {
        assert!(resolve_existing_abs_path(&["relative/systemctl"]).is_none());
        assert!(resolve_existing_abs_path(&["/tmp"]).is_none());
        if std::path::Path::new("/usr/bin/systemctl").is_file() {
            assert_eq!(
                resolve_existing_abs_path(&["/no/such/systemctl", "/usr/bin/systemctl"]),
                Some("/usr/bin/systemctl")
            );
        }
    }
}
