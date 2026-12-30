//! Startup Apps and system services.
//! - Windows: Registry Run/StartupApproved + Startup Folder and Win32 SCM services.
//! - Linux: XDG autostart entries (`~/.config/autostart`, `/etc/xdg/autostart`) with
//!   user-level Hidden overrides; systemd service listing/control is deferred (empty/read-only).

use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::sanitize_user_path;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupAppEntry {
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: String, // "HKCU Run" | "HKLM Run" | "Startup Folder"
    pub enabled: bool,
    pub impact_hint: String, // "High" | "Medium" | "Low"
    pub can_toggle: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsServiceEntry {
    pub service_name: String,
    pub display_name: String,
    pub status: String,     // "RUNNING" | "STOPPED" | "PAUSED" | "PENDING"
    pub start_type: String, // "Automatic" | "Manual" | "Disabled" | "System" | "Unknown"
    pub pid: Option<u32>,
    pub is_protected: bool,
    pub plain_purpose: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupServicesSnapshot {
    pub is_admin: bool,
    pub startup_apps: Vec<StartupAppEntry>,
    pub services: Vec<WindowsServiceEntry>,
    pub running_services_count: usize,
    pub enabled_startup_count: usize,
}

const PROTECTED_SERVICES: &[&str] = &[
    "rpcss",
    "dcomlaunch",
    "rpceptmapper",
    "lsm",
    "samss",
    "windefend",
    "sense",
    "mpssvc",
    "bfe",
    "dhcp",
    "dnscache",
    "nsi",
    "eventlog",
    "plugplay",
    "power",
    "profsvc",
    "brokerinfrastructure",
    "systemeventsbroker",
    "trustedinstaller",
    "wuauserv",
    "cryptsvc",
    "winmgmt",
    "schedule",
];

pub const PROTECTED_LINUX_UNITS: &[&str] = &[
    "systemd-journald.service",
    "systemd-logind.service",
    "systemd-udevd.service",
    "dbus.service",
    "dbus-broker.service",
    "polkit.service",
    "NetworkManager.service",
    "systemd-resolved.service",
    "sshd.service",
    "gdm.service",
    "sddm.service",
    "lightdm.service",
];

pub fn is_protected_service(service_name: &str) -> bool {
    let lower = service_name.trim().to_ascii_lowercase();
    PROTECTED_SERVICES.iter().any(|&s| s == lower)
        || PROTECTED_LINUX_UNITS
            .iter()
            .any(|&s| s.to_ascii_lowercase() == lower)
        || lower.ends_with(".mount")
        || lower == "-.mount"
}

pub fn collect_startup_and_services() -> StartupServicesSnapshot {
    let is_admin = is_current_process_elevated();
    let startup_apps = read_startup_apps(is_admin);
    let services = read_windows_services();

    let enabled_startup_count = startup_apps.iter().filter(|a| a.enabled).count();
    let running_services_count = services.iter().filter(|s| s.status == "RUNNING").count();

    StartupServicesSnapshot {
        is_admin,
        startup_apps,
        services,
        running_services_count,
        enabled_startup_count,
    }
}

#[cfg(target_os = "windows")]
fn read_startup_apps(is_admin: bool) -> Vec<StartupAppEntry> {
    use windows::core::w;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let mut items = Vec::new();
    let approved_hkcu = read_startup_approved_map(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
    );
    let approved_hklm = read_startup_approved_map(
        HKEY_LOCAL_MACHINE,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
    );

    for (name, command) in enum_run_key(
        HKEY_CURRENT_USER,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
    ) {
        let enabled = approved_hkcu.get(&name).copied().unwrap_or(true);
        let impact_hint = estimate_startup_impact(&name, &command);
        items.push(StartupAppEntry {
            id: format!("hkcu:{name}"),
            name,
            command: mask_user_path(&command),
            location: "HKCU Run".to_string(),
            enabled,
            impact_hint,
            can_toggle: true,
        });
    }

    for (name, command) in enum_run_key(
        HKEY_LOCAL_MACHINE,
        w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
    ) {
        let enabled = approved_hklm.get(&name).copied().unwrap_or(true);
        let impact_hint = estimate_startup_impact(&name, &command);
        items.push(StartupAppEntry {
            id: format!("hklm:{name}"),
            name,
            command: mask_user_path(&command),
            location: "HKLM Run".to_string(),
            enabled,
            impact_hint,
            can_toggle: is_admin,
        });
    }

    if let Some(app_data) = dirs::data_dir() {
        let startup_dir = app_data.join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
        if let Ok(entries) = std::fs::read_dir(startup_dir) {
            for entry in entries.flatten() {
                let file_name = entry.file_name().to_string_lossy().into_owned();
                if file_name.eq_ignore_ascii_case("desktop.ini") {
                    continue;
                }
                let display = file_name
                    .trim_end_matches(".lnk")
                    .trim_end_matches(".url")
                    .to_string();
                let path = mask_user_path(&entry.path().to_string_lossy());
                items.push(StartupAppEntry {
                    id: format!("folder:{file_name}"),
                    name: display.clone(),
                    command: path,
                    location: "Startup Folder".to_string(),
                    enabled: true,
                    impact_hint: estimate_startup_impact(&display, ""),
                    can_toggle: false,
                });
            }
        }
    }

    items
}

#[cfg(target_os = "linux")]
fn read_startup_apps(_is_admin: bool) -> Vec<StartupAppEntry> {
    crate::platform::xdg::list_autostart_entries()
        .into_iter()
        .map(|entry| {
            let location = if entry.is_user_override {
                "XDG Autostart (~/.config)".to_string()
            } else {
                "XDG Autostart (/etc/xdg)".to_string()
            };
            let command = sanitize_user_path(&entry.exec);
            let impact_hint = estimate_startup_impact(&entry.name, &command);
            StartupAppEntry {
                id: entry.filename.clone(),
                name: entry.name.clone(),
                command,
                location,
                enabled: entry.enabled_for_current_desktop(),
                impact_hint,
                can_toggle: true,
            }
        })
        .collect()
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_startup_apps(_is_admin: bool) -> Vec<StartupAppEntry> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn enum_run_key(
    root: windows::Win32::System::Registry::HKEY,
    subkey: windows::core::PCWSTR,
) -> Vec<(String, String)> {
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, KEY_READ, REG_SZ,
    };

    let mut entries = Vec::new();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, subkey, Some(0), KEY_READ, &mut hkey).is_err() {
            return entries;
        }

        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let mut value_type = 0u32;
            let mut data_buf = [0u8; 2048];
            let mut data_len = data_buf.len() as u32;

            let err = RegEnumValueW(
                hkey,
                index,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(&mut value_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            );
            if err == ERROR_NO_MORE_ITEMS || err.is_err() {
                break;
            }
            index += 1;

            let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            if value_type == REG_SZ.0 || value_type == 2 {
                let u16_count = (data_len as usize / 2).min(data_buf.len() / 2);
                let u16_slice: Vec<u16> = data_buf[..u16_count * 2]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let cmd = String::from_utf16_lossy(&u16_slice)
                    .trim_end_matches('\0')
                    .to_string();
                entries.push((name, cmd));
            }
        }
        let _ = RegCloseKey(hkey);
    }
    entries
}

#[cfg(target_os = "windows")]
fn read_startup_approved_map(
    root: windows::Win32::System::Registry::HKEY,
    subkey: windows::core::PCWSTR,
) -> std::collections::HashMap<String, bool> {
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows::Win32::System::Registry::{RegCloseKey, RegEnumValueW, RegOpenKeyExW, HKEY, KEY_READ};

    let mut map = std::collections::HashMap::new();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, subkey, Some(0), KEY_READ, &mut hkey).is_err() {
            return map;
        }
        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let mut data_buf = [0u8; 32];
            let mut data_len = data_buf.len() as u32;

            let err = RegEnumValueW(
                hkey,
                index,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            );
            if err == ERROR_NO_MORE_ITEMS || err.is_err() {
                break;
            }
            index += 1;

            if data_len >= 1 {
                let name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                // Windows Task Manager StartupApproved byte 0: 0x02/0x06 = Enabled, odd values = Disabled
                let enabled = data_buf[0] % 2 == 0;
                map.insert(name, enabled);
            }
        }
        let _ = RegCloseKey(hkey);
    }
    map
}

#[cfg(target_os = "windows")]
pub fn toggle_startup_app_impl(id: &str, enabled: bool) -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_BINARY, REG_OPTION_NON_VOLATILE,
    };

    let (root, key_name, scope_label) = if let Some(name) = id.strip_prefix("hkcu:") {
        (HKEY_CURRENT_USER, name, "HKCU")
    } else if let Some(name) = id.strip_prefix("hklm:") {
        if !is_current_process_elevated() {
            return Err("Modifying HKLM startup entries requires Administrator privileges.".to_string());
        }
        (HKEY_LOCAL_MACHINE, name, "HKLM")
    } else {
        return Err("Folder-based startup items do not support automatic registry toggling.".to_string());
    };

    let mut wide_name: Vec<u16> = std::ffi::OsStr::new(key_name).encode_wide().collect();
    wide_name.push(0);

    // Standard 12-byte StartupApproved\Run binary blob used by Windows Task Manager
    let status_byte: u8 = if enabled { 0x02 } else { 0x03 };
    let blob: [u8; 12] = [status_byte, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

    unsafe {
        let mut hkey = HKEY::default();
        let err = RegCreateKeyExW(
            root,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if err.is_err() {
            return Err(format!("Failed to open StartupApproved registry ({scope_label})."));
        }

        let set_err = RegSetValueExW(
            hkey,
            PCWSTR(wide_name.as_ptr()),
            Some(0),
            REG_BINARY,
            Some(&blob),
        );
        let _ = RegCloseKey(hkey);

        if set_err.is_err() {
            return Err(format!("Failed to update startup status for '{key_name}'."));
        }
    }

    Ok(format!(
        "Startup '{key_name}' ({scope_label}) {}.",
        if enabled { "enabled" } else { "disabled" }
    ))
}

#[cfg(target_os = "linux")]
pub fn toggle_startup_app_impl(id: &str, enabled: bool) -> Result<String, String> {
    crate::platform::xdg::set_autostart_enabled(id, enabled)?;
    Ok(format!(
        "Startup entry '{id}' {}.",
        if enabled { "enabled" } else { "disabled" }
    ))
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn toggle_startup_app_impl(_id: &str, _enabled: bool) -> Result<String, String> {
    Err("Supported on Windows and Linux desktop sessions only.".to_string())
}

#[cfg(target_os = "windows")]
fn read_windows_services() -> Vec<WindowsServiceEntry> {
    use windows::Win32::System::Services::{
        CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, OpenServiceW,
        QueryServiceConfigW, ENUM_SERVICE_STATUS_PROCESSW, QUERY_SERVICE_CONFIGW,
        SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_AUTO_START,
        SERVICE_BOOT_START, SERVICE_DEMAND_START, SERVICE_DISABLED, SERVICE_PAUSED,
        SERVICE_QUERY_CONFIG, SERVICE_RUNNING, SERVICE_STATE_ALL, SERVICE_STOPPED,
        SERVICE_SYSTEM_START, SERVICE_WIN32,
    };

    let mut list = Vec::new();
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else {
            return list;
        };

        let mut bytes_needed = 0u32;
        let mut services_returned = 0u32;
        let mut resume_handle = 0u32;

        let _ = EnumServicesStatusExW(
            scm,
            SC_ENUM_PROCESS_INFO,
            SERVICE_WIN32,
            SERVICE_STATE_ALL,
            None,
            &mut bytes_needed,
            &mut services_returned,
            Some(&mut resume_handle),
            None,
        );

        if bytes_needed > 0 {
            let mut buf = vec![0u8; bytes_needed as usize + 1024];
            let ok = EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(&mut buf),
                &mut bytes_needed,
                &mut services_returned,
                Some(&mut resume_handle),
                None,
            )
            .is_ok();

            if ok {
                let entries_ptr = buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
                let max_entries = buf.len() / std::mem::size_of::<ENUM_SERVICE_STATUS_PROCESSW>();
                let count = (services_returned as usize).min(max_entries);

                for idx in 0..count {
                    let item = &*entries_ptr.add(idx);
                    let service_name = pwstr_to_string(item.lpServiceName.0);
                    let display_name = pwstr_to_string(item.lpDisplayName.0);
                    let current_state = item.ServiceStatusProcess.dwCurrentState;
                    let pid = if item.ServiceStatusProcess.dwProcessId > 0 {
                        Some(item.ServiceStatusProcess.dwProcessId)
                    } else {
                        None
                    };

                    let status = if current_state == SERVICE_RUNNING {
                        "RUNNING"
                    } else if current_state == SERVICE_STOPPED {
                        "STOPPED"
                    } else if current_state == SERVICE_PAUSED {
                        "PAUSED"
                    } else {
                        "PENDING"
                    }
                    .to_string();

                    let mut start_type = "Unknown".to_string();
                    if let Ok(svc) = OpenServiceW(scm, item.lpServiceName, SERVICE_QUERY_CONFIG) {
                        let mut cfg_needed = 0u32;
                        let _ = QueryServiceConfigW(svc, None, 0, &mut cfg_needed);
                        if cfg_needed > 0 {
                            let mut cfg_buf = vec![0u8; cfg_needed as usize];
                            if QueryServiceConfigW(
                                svc,
                                Some(cfg_buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>()),
                                cfg_needed,
                                &mut cfg_needed,
                            )
                            .is_ok()
                            {
                                let cfg = &*(cfg_buf.as_ptr().cast::<QUERY_SERVICE_CONFIGW>());
                                start_type = if cfg.dwStartType == SERVICE_AUTO_START {
                                    "Automatic"
                                } else if cfg.dwStartType == SERVICE_DEMAND_START {
                                    "Manual"
                                } else if cfg.dwStartType == SERVICE_DISABLED {
                                    "Disabled"
                                } else if cfg.dwStartType == SERVICE_BOOT_START
                                    || cfg.dwStartType == SERVICE_SYSTEM_START
                                {
                                    "System"
                                } else {
                                    "Unknown"
                                }
                                .to_string();
                            }
                        }
                        let _ = CloseServiceHandle(svc);
                    }

                    let protected = is_protected_service(&service_name);
                    let plain_purpose = describe_service_plainly(&service_name, &display_name);

                    list.push(WindowsServiceEntry {
                        service_name,
                        display_name,
                        status,
                        start_type,
                        pid,
                        is_protected: protected,
                        plain_purpose,
                    });
                }
            }
        }

        let _ = CloseServiceHandle(scm);
    }

    list.sort_by(|a, b| {
        let rank_a = if a.status == "RUNNING" { 0 } else { 1 };
        let rank_b = if b.status == "RUNNING" { 0 } else { 1 };
        rank_a
            .cmp(&rank_b)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });
    list
}

#[cfg(target_os = "linux")]
fn read_windows_services() -> Vec<WindowsServiceEntry> {
    use std::collections::HashMap;

    #[derive(serde::Deserialize)]
    struct SystemdUnit {
        unit: Option<String>,
        active: Option<String>,
        sub: Option<String>,
        description: Option<String>,
    }
    #[derive(serde::Deserialize)]
    struct SystemdUnitFile {
        unit_file: Option<String>,
        state: Option<String>,
    }

    let output = super::hidden_command("systemctl")
        .args([
            "list-units",
            "--type=service",
            "--all",
            "--no-legend",
            "--no-pager",
            "--output=json",
        ])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let units: Vec<SystemdUnit> =
        serde_json::from_slice(&output.stdout).unwrap_or_default();
    let unit_files: Vec<SystemdUnitFile> = super::hidden_command("systemctl")
        .args([
            "list-unit-files",
            "--type=service",
            "--no-legend",
            "--no-pager",
            "--output=json",
        ])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| serde_json::from_slice(&out.stdout).ok())
        .unwrap_or_default();
    let file_states: HashMap<String, String> = unit_files
        .into_iter()
        .filter_map(|unit| Some((unit.unit_file?, unit.state.unwrap_or_default())))
        .collect();
    let main_pids: HashMap<String, u32> = super::hidden_command("systemctl")
        .args([
            "show",
            "--type=service",
            "--all",
            "--no-pager",
            "--property=Id",
            "--property=MainPID",
        ])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_systemd_main_pids(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default();

    let mut list: Vec<WindowsServiceEntry> = units
        .into_iter()
        .filter_map(|unit| {
            let service_name = unit.unit?;
            let active = unit.active.unwrap_or_default();
            let sub = unit.sub.unwrap_or_default();
            let status = if active == "active" && sub == "running" {
                "RUNNING"
            } else if active == "activating"
                || active == "deactivating"
                || active == "reloading"
            {
                "PENDING"
            } else {
                "STOPPED"
            }
            .to_string();
            let file_state = file_states.get(&service_name).map(String::as_str).unwrap_or("");
            let start_type = match file_state {
                "enabled" | "enabled-runtime" | "linked" | "linked-runtime" => "Automatic",
                "disabled" => "Disabled",
                "static" | "indirect" | "generated" | "alias" => "System",
                "masked" | "masked-runtime" => "Disabled",
                "transient" => "Manual",
                _ if active == "active" => "Manual",
                _ => "Unknown",
            }
            .to_string();
            let display_name = unit
                .description
                .filter(|description| !description.trim().is_empty())
                .unwrap_or_else(|| service_name.trim_end_matches(".service").to_string());
            let plain_purpose = describe_service_plainly(&service_name, &display_name);
            Some(WindowsServiceEntry {
                pid: main_pids.get(&service_name).copied().filter(|pid| *pid > 0),
                is_protected: is_protected_service(&service_name),
                service_name,
                display_name,
                status,
                start_type,
                plain_purpose,
            })
        })
        .collect();
    list.sort_by(|a, b| {
        (a.status != "RUNNING", a.display_name.to_lowercase())
            .cmp(&(b.status != "RUNNING", b.display_name.to_lowercase()))
    });
    list
}

#[cfg(target_os = "linux")]
fn parse_systemd_main_pids(raw: &str) -> std::collections::HashMap<String, u32> {
    let mut result = std::collections::HashMap::new();
    let mut current_unit: Option<String> = None;
    for line in raw.lines() {
        if line.trim().is_empty() {
            current_unit = None;
            continue;
        }
        if let Some(id) = line.strip_prefix("Id=") {
            current_unit = Some(id.to_string());
        } else if let Some(pid) = line.strip_prefix("MainPID=") {
            if let (Some(unit), Ok(pid)) = (current_unit.as_ref(), pid.parse::<u32>()) {
                if pid > 0 {
                    result.insert(unit.clone(), pid);
                }
            }
        }
    }
    result
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_windows_services() -> Vec<WindowsServiceEntry> {
    Vec::new()
}

#[cfg(target_os = "windows")]
pub fn control_windows_service_impl(service_name: &str, action: &str) -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::System::Services::{
        CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, StartServiceW,
        SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_START, SERVICE_STATUS, SERVICE_STOP,
    };

    if is_protected_service(service_name) {
        return Err(format!(
            "Ditolak: Layanan '{service_name}' termasuk layanan kritis sistem Windows."
        ));
    }

    if !is_current_process_elevated() {
        return Err(
            "Controlling Windows Services (Start/Stop/Restart) requires Administrator privileges. Use 'Restart as Administrator' in Settings."
                .to_string(),
        );
    }

    let normalized_action = action.trim().to_ascii_lowercase();
    if !matches!(normalized_action.as_str(), "start" | "stop" | "restart") {
        return Err(format!("Unknown service action: {action}"));
    }

    let mut wide_name: Vec<u16> = std::ffi::OsStr::new(service_name).encode_wide().collect();
    wide_name.push(0);

    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT)
            .map_err(|e| format!("Failed to open Service Control Manager: {e}"))?;
        let access = SERVICE_START | SERVICE_STOP;
        let svc = match OpenServiceW(scm, PCWSTR(wide_name.as_ptr()), access) {
            Ok(h) => h,
            Err(e) => {
                let _ = CloseServiceHandle(scm);
                return Err(format!("Failed to open service '{service_name}': {e}"));
            }
        };

        let result = match normalized_action.as_str() {
            "start" => StartServiceW(svc, None)
                .map(|_| format!("Service '{service_name}' started successfully."))
                .map_err(|e| format!("Failed to start '{service_name}': {e}")),
            "stop" => {
                let mut status = SERVICE_STATUS::default();
                ControlService(svc, SERVICE_CONTROL_STOP, &mut status)
                    .map(|_| format!("Service '{service_name}' stopped successfully."))
                    .map_err(|e| format!("Failed to stop '{service_name}': {e}"))
            }
            "restart" => {
                let mut status = SERVICE_STATUS::default();
                let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut status);
                std::thread::sleep(std::time::Duration::from_millis(650));
                StartServiceW(svc, None)
                    .map(|_| format!("Service '{service_name}' restarted successfully."))
                    .map_err(|e| format!("Failed to restart '{service_name}': {e}"))
            }
            _ => unreachable!(),
        };

        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
        result
    }
}

#[cfg(target_os = "linux")]
pub fn control_windows_service_impl(service_name: &str, action: &str) -> Result<String, String> {
    let unit = crate::platform::helper::validate_systemd_unit_name(service_name)?;
    let validated_action = crate::platform::helper::validate_systemd_action(action)?;
    let status = crate::platform::helper::probe_helper_status();
    if !status.available {
        return Err(crate::i18n::tr_owned(
            format!(
                "Controlling '{unit}' ({validated_action}) requires the AegisPC privileged helper and polkit policy ({}). Read-only monitoring works without root.",
                status.bus_name
            ),
            format!(
                "Mengontrol '{unit}' ({validated_action}) memerlukan helper istimewa AegisPC dan kebijakan polkit ({}). Pemantauan hanya-baca berfungsi tanpa root.",
                status.bus_name
            ),
        ));
    }
    Err(crate::i18n::tr(
        "The D-Bus client call to com.aegispc.Helper1 is not wired yet; service control remains disabled.",
        "Panggilan klien D-Bus ke com.aegispc.Helper1 belum terhubung; kontrol layanan tetap dinonaktifkan.",
    )
    .to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn control_windows_service_impl(_service_name: &str, _action: &str) -> Result<String, String> {
    Err("Supported on Windows only.".to_string())
}

unsafe fn pwstr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while *ptr.add(len) != 0 && len < 512 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn mask_user_path(raw: &str) -> String {
    sanitize_user_path(raw)
}

fn estimate_startup_impact(name: &str, command: &str) -> String {
    let combined = format!("{name} {command}").to_ascii_lowercase();
    if combined.contains("discord")
        || combined.contains("spotify")
        || combined.contains("steam")
        || combined.contains("teams")
        || combined.contains("adobe")
        || combined.contains("docker")
    {
        "High".to_string()
    } else if combined.contains("onedrive")
        || combined.contains("edge")
        || combined.contains("chrome")
        || combined.contains("update")
    {
        "Medium".to_string()
    } else {
        "Low".to_string()
    }
}

fn describe_service_plainly(service_name: &str, display_name: &str) -> String {
    let lower = service_name.to_ascii_lowercase();
    if lower.ends_with(".service") {
        return match lower.as_str() {
            "networkmanager.service" => "Manages Ethernet, Wi-Fi, and network connections.".to_string(),
            "systemd-resolved.service" => "Resolves internet domain names and caches DNS responses.".to_string(),
            "systemd-journald.service" => "Collects and stores system and application logs.".to_string(),
            "systemd-logind.service" => "Tracks user sessions, devices, and power events.".to_string(),
            "dbus.service" | "dbus-broker.service" => "Provides secure communication between desktop apps and services.".to_string(),
            "bluetooth.service" => "Manages Bluetooth adapters and device connections.".to_string(),
            "cups.service" => "Manages printers and print job queues.".to_string(),
            "sshd.service" => "Accepts encrypted remote terminal connections.".to_string(),
            "firewalld.service" | "ufw.service" => "Applies the system firewall policy.".to_string(),
            "polkit.service" => "Checks authorization for privileged system actions.".to_string(),
            "upower.service" => "Reports battery and power device information.".to_string(),
            "thermald.service" => "Helps control temperature through firmware cooling policy.".to_string(),
            "tuned.service" => "Applies the selected system performance and power profile.".to_string(),
            _ if !display_name.trim().is_empty() => display_name.to_string(),
            _ => "Systemd background service.".to_string(),
        };
    }
    match lower.as_str() {
        "wuauserv" => "Manages downloading and installing Windows Updates.".to_string(),
        "windefend" => "Built-in Microsoft Defender antivirus protection service.".to_string(),
        "spooler" => "Manages print and PDF job queues.".to_string(),
        "wsearch" => "Indexes files for fast File Explorer search.".to_string(),
        "audiosrv" | "audioendpointbuilder" => "Manages Windows audio devices and sound output.".to_string(),
        "dnscache" => "Caches internet domain lookups for faster connections.".to_string(),
        "dhcp" => "Automatically obtains IP addresses from your router/Wi-Fi.".to_string(),
        "sysmain" => "Preloads frequently used apps into RAM (can stress HDDs).".to_string(),
        "diagtrack" => "Windows diagnostic usage telemetry service.".to_string(),
        "bthserv" => "Manages Bluetooth device connections.".to_string(),
        "bits" => "Background file transfer service when network is idle.".to_string(),
        _ => format!("Windows Service: {display_name}."),
    }
}

#[cfg(test)]
mod tests {
    use super::is_protected_service;

    #[test]
    fn protects_critical_windows_services() {
        assert!(is_protected_service("RpcSs"));
        assert!(is_protected_service("WinDefend"));
        assert!(!is_protected_service("Spooler"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_systemd_show_pid_blocks() {
        let map = super::parse_systemd_main_pids(
            "Id=NetworkManager.service\nMainPID=912\n\nId=cups.service\nMainPID=0\n",
        );
        assert_eq!(map.get("NetworkManager.service"), Some(&912));
        assert!(!map.contains_key("cups.service"));
    }

    #[test]
    fn protects_critical_linux_units_and_mounts() {
        assert!(is_protected_service("systemd-logind.service"));
        assert!(is_protected_service("NetworkManager.service"));
        assert!(is_protected_service("-.mount"));
        assert!(is_protected_service("home.mount"));
        assert!(!is_protected_service("cups.service"));
    }
}
