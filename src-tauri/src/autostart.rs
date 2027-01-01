//! Dual-Registration Windows Auto-Start Engine:
//! 1. Visibility in Windows Task Manager -> Startup tab via `HKCU\...\Run\AegisPC`
//!    (`"<exe>" --minimized --startup-run`) + `StartupApproved\Run` (`0x02` Enabled)
//! 2. Silent Administrator elevation without UAC pop-up via Task Scheduler
//!    (`"AegisPC_AutoStart"`, `/SC ONLOGON /RL HIGHEST`, `"<exe>" --minimized --from-task`)
//! Respects if the user disables AegisPC from Task Manager Startup tab!

#[cfg(target_os = "windows")]
use crate::monitor::hidden_command;
#[cfg(not(target_os = "linux"))]
use crate::privilege::is_current_process_elevated;
use serde::Serialize;

pub const TASK_NAME: &str = "AegisPC_AutoStart";
#[cfg(target_os = "windows")]
const RUN_VALUE_NAME: &str = "AegisPC";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoStartStatus {
    pub enabled: bool,
    pub run_as_admin: bool,
    pub start_minimized: bool,
    pub exe_path: String,
    pub needs_admin_to_configure: bool,
    pub task_matches_current_exe: bool,
    pub visible_in_task_manager: bool,
}

pub fn build_launch_command(exe_path: &str, start_minimized: bool) -> String {
    if start_minimized {
        format!("\"{exe_path}\" --minimized")
    } else {
        format!("\"{exe_path}\"")
    }
}

pub fn build_startup_run_command(exe_path: &str, start_minimized: bool) -> String {
    if start_minimized {
        format!("\"{exe_path}\" --minimized --startup-run")
    } else {
        format!("\"{exe_path}\" --startup-run")
    }
}

pub fn build_task_command(exe_path: &str, start_minimized: bool) -> String {
    if start_minimized {
        format!("\"{exe_path}\" --minimized --from-task")
    } else {
        format!("\"{exe_path}\" --from-task")
    }
}

/// Evaluates Windows Task Manager `StartupApproved\Run` first byte.
/// Even bytes (`0x02`, `0x06`, etc.) indicate Enabled; odd bytes (`0x03`, `0x07`) indicate Disabled.
pub fn is_startup_approved_enabled(first_byte: u8) -> bool {
    first_byte % 2 == 0
}

pub fn current_exe_string() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn normalize_windows_path(path: &str) -> String {
    let trimmed = path.replace('/', "\\");
    let without_verbatim = trimmed
        .strip_prefix(r"\\?\")
        .unwrap_or(trimmed.as_str())
        .trim()
        .trim_end_matches('\\')
        .to_ascii_lowercase();
    without_verbatim
}

fn program_files_roots() -> Vec<String> {
    let mut roots = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Ok(val) = std::env::var(key) {
            let normalized = normalize_windows_path(&val);
            if !normalized.is_empty() && !roots.iter().any(|r| r == &normalized) {
                roots.push(normalized);
            }
        }
    }
    if roots.is_empty() {
        roots.push(r"c:\program files".to_string());
        roots.push(r"c:\program files (x86)".to_string());
    }
    roots
}

/// Admin auto-start is only safe when the running executable lives under Program Files.
/// Canonicalization also rejects junctions that redirect a Program Files path to a user-writable folder.
pub fn exe_path_allows_admin_autostart(exe_path: &str) -> bool {
    if exe_path.trim().is_empty() || exe_path.contains("..") {
        return false;
    }

    let resolved = std::fs::canonicalize(exe_path)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| exe_path.to_string());
    let exe_norm = normalize_windows_path(&resolved);
    if exe_norm.contains("..") {
        return false;
    }

    program_files_roots().into_iter().any(|root| {
        let root_resolved = std::fs::canonicalize(&root)
            .ok()
            .map(|p| normalize_windows_path(&p.to_string_lossy()))
            .unwrap_or(root);
        exe_norm == root_resolved || exe_norm.starts_with(&(root_resolved.clone() + "\\"))
    })
}

pub fn parse_task_details(stdout: &str, current_exe: &str) -> (bool, bool, bool) {
    let mut found_command: Option<String> = None;
    let mut run_highest = false;

    for line in stdout.lines() {
        let lower = line.to_ascii_lowercase();
        if (lower.starts_with("task to run:") || lower.starts_with("tugas yang dijalankan:"))
            && found_command.is_none()
        {
            if let Some((_, val)) = line.split_once(':') {
                found_command = Some(val.trim().to_string());
            }
        } else if lower.contains("highest") || lower.contains("tertinggi") {
            run_highest = true;
        }
    }

    if let Some(cmd) = found_command {
        let start_min = cmd.to_ascii_lowercase().contains("--minimized");
        let exe_matches = if current_exe.is_empty() {
            true
        } else {
            cmd.to_ascii_lowercase()
                .contains(&current_exe.to_ascii_lowercase())
        };
        (true, start_min, run_highest && exe_matches)
    } else {
        (false, false, false)
    }
}

#[cfg(target_os = "windows")]
pub fn is_disabled_in_task_manager_startup() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut data = [0u8; 16];
        let mut len = data.len() as u32;
        let ok = RegQueryValueExW(
            hkey,
            w!("AegisPC"),
            None,
            None,
            Some(data.as_mut_ptr()),
            Some(&mut len),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);

        if ok && len >= 1 {
            return !is_startup_approved_enabled(data[0]);
        }
    }
    false
}

#[cfg(target_os = "linux")]
pub fn is_disabled_in_task_manager_startup() -> bool {
    // XDG override may mark AegisPC's own autostart entry Hidden=true or disabled.
    crate::platform::xdg::read_aegis_autostart_entry()
        .map(|entry| !entry.enabled_for_current_desktop())
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn is_disabled_in_task_manager_startup() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn trigger_admin_autostart_task() -> bool {
    hidden_command("schtasks")
        .args(["/Run", "/TN", TASK_NAME])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub fn trigger_admin_autostart_task() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn has_admin_autostart_task() -> bool {
    let (exists, _, _) = query_scheduled_task(&current_exe_string());
    exists
}

#[cfg(not(target_os = "windows"))]
pub fn has_admin_autostart_task() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn query_scheduled_task(current_exe: &str) -> (bool, bool, bool) {
    let Ok(output) = hidden_command("schtasks")
        .args(["/Query", "/TN", TASK_NAME, "/V", "/FO", "LIST"])
        .output()
    else {
        return (false, false, false);
    };

    if !output.status.success() {
        return (false, false, false);
    }

    let text = String::from_utf8_lossy(&output.stdout);
    parse_task_details(&text, current_exe)
}

#[cfg(not(target_os = "windows"))]
fn query_scheduled_task(_current_exe: &str) -> (bool, bool, bool) {
    (false, false, false)
}

#[cfg(target_os = "windows")]
fn delete_scheduled_task() {
    let _ = hidden_command("schtasks")
        .args(["/Delete", "/F", "/TN", TASK_NAME])
        .output();
}

#[cfg(not(target_os = "windows"))]
fn delete_scheduled_task() {}

#[cfg(target_os = "windows")]
fn read_hkcu_run_value() -> Option<String> {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let mut vtype = REG_VALUE_TYPE::default();
        let mut buf = [0u16; 1024];
        let mut byte_len = (buf.len() * 2) as u32;
        let q = RegQueryValueExW(
            hkey,
            w!("AegisPC"),
            None,
            Some(&mut vtype),
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);

        if q.is_err() || vtype != REG_SZ {
            return None;
        }
        let char_len = (byte_len as usize / 2).min(buf.len());
        let val = String::from_utf16_lossy(&buf[..char_len])
            .trim_end_matches('\0')
            .trim()
            .to_string();
        if val.is_empty() {
            None
        } else {
            Some(val)
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn read_hkcu_run_value() -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
fn write_hkcu_run_and_enable_approved(command: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_BINARY, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    let mut wide: Vec<u16> = std::ffi::OsStr::new(command).encode_wide().collect();
    wide.push(0);
    let bytes: &[u8] =
        unsafe { std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2) };

    unsafe {
        let mut hkey = HKEY::default();
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
        .ok()
        .map_err(|e| format!("Failed to open Registry Run key: {e}"))?;

        let set_res = RegSetValueExW(
            hkey,
            PCWSTR(w!("AegisPC").as_ptr()),
            Some(0),
            REG_SZ,
            Some(bytes),
        );
        let _ = RegCloseKey(hkey);

        set_res
            .ok()
            .map_err(|e| format!("Failed to write Registry Run '{RUN_VALUE_NAME}': {e}"))?;

        // Ensure Task Manager StartupApproved\Run marks AegisPC as Enabled (0x02)
        let mut app_key = HKEY::default();
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut app_key,
            None,
        )
        .is_ok()
        {
            let enabled_blob: [u8; 12] = [0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            let _ = RegSetValueExW(
                app_key,
                PCWSTR(w!("AegisPC").as_ptr()),
                Some(0),
                REG_BINARY,
                Some(&enabled_blob),
            );
            let _ = RegCloseKey(app_key);
        }
    }
    Ok(())
}

#[cfg(not(target_os = "windows"))]
fn write_hkcu_run_and_enable_approved(_command: &str) -> Result<(), String> {
    Err("Supported on Windows only.".to_string())
}

#[cfg(target_os = "windows")]
fn delete_hkcu_run_value() {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, w!("AegisPC"));
            let _ = RegCloseKey(hkey);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn delete_hkcu_run_value() {}

#[cfg(target_os = "linux")]
pub fn collect_autostart_status() -> AutoStartStatus {
    let exe_path = current_exe_string();
    if let Some(entry) = crate::platform::xdg::read_aegis_autostart_entry() {
        let matches = exe_path.is_empty()
            || entry
                .exec
                .to_ascii_lowercase()
                .contains(&exe_path.to_ascii_lowercase());
        return AutoStartStatus {
            enabled: entry.enabled_for_current_desktop(),
            run_as_admin: false,
            start_minimized: entry.starts_minimized(),
            exe_path,
            needs_admin_to_configure: false,
            task_matches_current_exe: matches,
            visible_in_task_manager: false,
        };
    }

    AutoStartStatus {
        enabled: false,
        run_as_admin: false,
        start_minimized: true,
        exe_path,
        needs_admin_to_configure: false,
        task_matches_current_exe: true,
        visible_in_task_manager: false,
    }
}

#[cfg(not(target_os = "linux"))]
pub fn collect_autostart_status() -> AutoStartStatus {
    let exe_path = current_exe_string();
    let is_admin = is_current_process_elevated();
    let (task_exists, task_min, task_matches_highest) = query_scheduled_task(&exe_path);
    let run_value = read_hkcu_run_value();
    let visible_in_task_manager = run_value.is_some();

    if task_exists {
        return AutoStartStatus {
            enabled: !is_disabled_in_task_manager_startup(),
            run_as_admin: true,
            start_minimized: task_min,
            exe_path,
            needs_admin_to_configure: !is_admin,
            task_matches_current_exe: task_matches_highest,
            visible_in_task_manager,
        };
    }

    if let Some(run_cmd) = run_value {
        let start_min = run_cmd.to_ascii_lowercase().contains("--minimized");
        let matches = exe_path.is_empty()
            || run_cmd
                .to_ascii_lowercase()
                .contains(&exe_path.to_ascii_lowercase());
        return AutoStartStatus {
            enabled: !is_disabled_in_task_manager_startup(),
            run_as_admin: false,
            start_minimized: start_min,
            exe_path,
            needs_admin_to_configure: !is_admin,
            task_matches_current_exe: matches,
            visible_in_task_manager: true,
        };
    }

    AutoStartStatus {
        enabled: false,
        run_as_admin: false,
        start_minimized: true,
        exe_path,
        needs_admin_to_configure: !is_admin,
        task_matches_current_exe: true,
        visible_in_task_manager: false,
    }
}

#[cfg(target_os = "linux")]
pub fn apply_autostart(
    enabled: bool,
    _run_as_admin: bool,
    start_minimized: bool,
) -> Result<AutoStartStatus, String> {
    let user_dir = crate::platform::xdg::user_autostart_dir()
        .ok_or_else(|| "Could not resolve XDG autostart directory.".to_string())?;
    let filename = crate::platform::xdg::AEGIS_AUTOSTART_FILENAME;
    let entry_path = user_dir.join(filename);

    if !enabled {
        // Preserve the Exec line and mark the user override as Hidden=true.
        if entry_path.exists() {
            crate::platform::xdg::set_autostart_enabled(filename, false)?;
        }
        return Ok(collect_autostart_status());
    }

    let exe_path = current_exe_string();
    if exe_path.is_empty() {
        return Err("Unable to locate the current AegisPC executable path.".to_string());
    }
    let content = crate::platform::xdg::build_aegis_autostart_file(
        &exe_path,
        start_minimized,
        true,
    );
    crate::platform::paths::write_private_file(&entry_path, content.as_bytes())
        .map_err(|e| format!("Failed to write XDG autostart entry: {e}"))?;
    Ok(collect_autostart_status())
}

#[cfg(not(target_os = "linux"))]
pub fn apply_autostart(
    enabled: bool,
    run_as_admin: bool,
    start_minimized: bool,
) -> Result<AutoStartStatus, String> {
    if !enabled {
        delete_scheduled_task();
        delete_hkcu_run_value();
        return Ok(collect_autostart_status());
    }

    let exe_path = current_exe_string();
    if exe_path.is_empty() {
        return Err("Unable to locate the current AegisPC executable path.".to_string());
    }

    // Layer 1: Always register HKCU Run + StartupApproved so AegisPC appears in Task Manager Startup tab
    let run_cmd = build_startup_run_command(&exe_path, start_minimized);
    write_hkcu_run_and_enable_approved(&run_cmd)?;

    // Layer 2: Register Task Scheduler HighestAvailable for silent Admin auto-start (no UAC prompt)
    if run_as_admin {
        if !exe_path_allows_admin_autostart(&exe_path) {
            return Err(
                "Administrator Auto-Start requires AegisPC to be installed under Program Files. Reinstall with the machine-wide installer.".to_string(),
            );
        }
        if !is_current_process_elevated() {
            return Err(
                "Administrator Auto-Start requires elevated privileges. Click 'Elevate & Enable Admin Auto-Start'.".to_string(),
            );
        }

        let task_cmd = build_task_command(&exe_path, start_minimized);
        let output = hidden_command("schtasks")
            .args([
                "/Create",
                "/F",
                "/TN",
                TASK_NAME,
                "/SC",
                "ONLOGON",
                "/RL",
                "HIGHEST",
                "/TR",
                &task_cmd,
            ])
            .output()
            .map_err(|e| format!("Failed to run schtasks.exe: {e}"))?;

        if !output.status.success() {
            let err_text = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return Err(format!(
                "Failed to register Task Scheduler Auto-Start: {err_text}"
            ));
        }
    } else if is_current_process_elevated() {
        delete_scheduled_task();
    }

    Ok(collect_autostart_status())
}

#[tauri::command]
pub async fn get_autostart_status() -> Result<AutoStartStatus, String> {
    tokio::task::spawn_blocking(collect_autostart_status)
        .await
        .map_err(|e| format!("Autostart query error: {e}"))
}

#[tauri::command]
pub async fn set_autostart(
    enabled: bool,
    run_as_admin: bool,
    start_minimized: bool,
) -> Result<AutoStartStatus, String> {
    tokio::task::spawn_blocking(move || apply_autostart(enabled, run_as_admin, start_minimized))
        .await
        .map_err(|e| format!("Autostart update error: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::{
        build_launch_command, build_startup_run_command, build_task_command,
        exe_path_allows_admin_autostart, is_startup_approved_enabled, parse_task_details,
    };

    #[test]
    fn builds_launch_commands_with_coordination_flags() {
        assert_eq!(
            build_launch_command("C:\\Apps\\AegisPC.exe", true),
            "\"C:\\Apps\\AegisPC.exe\" --minimized"
        );
        assert_eq!(
            build_startup_run_command("C:\\Apps\\AegisPC.exe", true),
            "\"C:\\Apps\\AegisPC.exe\" --minimized --startup-run"
        );
        assert_eq!(
            build_task_command("C:\\Apps\\AegisPC.exe", true),
            "\"C:\\Apps\\AegisPC.exe\" --minimized --from-task"
        );
    }

    #[test]
    fn parses_startup_approved_enabled_and_disabled_bytes() {
        assert!(is_startup_approved_enabled(0x02));
        assert!(is_startup_approved_enabled(0x06));
        assert!(!is_startup_approved_enabled(0x03));
        assert!(!is_startup_approved_enabled(0x07));
    }

    #[test]
    fn parses_schtasks_output_for_minimized_and_highest() {
        let sample = r#"
TaskName:                             \AegisPC_AutoStart
Task To Run:                          "C:\Apps\AegisPC.exe" --minimized --from-task
Run Level:                            Highest
"#;
        let (exists, minimized, matches) = parse_task_details(sample, "C:\\Apps\\AegisPC.exe");
        assert!(exists);
        assert!(minimized);
        assert!(matches);

        let (exists_none, _, _) = parse_task_details("ERROR: cannot find", "C:\\Apps\\AegisPC.exe");
        assert!(!exists_none);
    }

    #[test]
    fn admin_autostart_requires_program_files_location() {
        assert!(!exe_path_allows_admin_autostart(
            r"C:\Users\Alice\AppData\Local\AegisPC\aegis-pc.exe"
        ));
        assert!(!exe_path_allows_admin_autostart(r"C:\Apps\AegisPC.exe"));
        assert!(!exe_path_allows_admin_autostart(
            r"C:\Program Files\..\Users\Alice\aegis-pc.exe"
        ));
        assert!(!exe_path_allows_admin_autostart(""));

        let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
        let allowed = format!(r"{program_files}\AegisPC\aegis-pc.exe");
        // Path may not exist on disk; the prefix check still applies after failed canonicalize.
        assert!(exe_path_allows_admin_autostart(&allowed));
    }
}
