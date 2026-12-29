//! Windows UAC privilege inspection (`TokenElevation`) and safe self-elevation (`ShellExecuteW "runas"`).

use crate::window_shell::is_windows_11;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivilegeStatus {
    pub is_admin: bool,
    pub os_version: String,
    pub computer_name_masked: String,
    pub supports_native_mica: bool,
    pub is_windows_11: bool,
}

#[cfg(target_os = "windows")]
pub fn is_current_process_elevated() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }

        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned_len = 0u32;
        let result = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned_len,
        );
        let _ = CloseHandle(token);

        result.is_ok() && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_current_process_elevated() -> bool {
    false
}

fn mask_computer_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "WIN-PC-***".to_string();
    }
    let prefix: String = trimmed.chars().take(3).collect();
    format!("{prefix}-***")
}

pub fn collect_privilege_status() -> PrivilegeStatus {
    let raw_host = sysinfo::System::host_name().unwrap_or_else(|_| "WIN-PC".to_string());
    let os_name =
        sysinfo::System::long_os_version().unwrap_or_else(|_| "Windows 10/11".to_string());

    let win11 = is_windows_11();
    PrivilegeStatus {
        is_admin: is_current_process_elevated(),
        os_version: os_name,
        computer_name_masked: mask_computer_name(&raw_host),
        supports_native_mica: win11,
        is_windows_11: win11,
    }
}

#[cfg(target_os = "windows")]
pub fn launch_elevated_instance() -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe_path = std::env::current_exe().map_err(|e| format!("Failed to read executable path: {e}"))?;
    let mut wide_path: Vec<u16> = exe_path.as_os_str().encode_wide().collect();
    wide_path.push(0);

    // Pass `--elevated-handover` so the newly elevated instance waits briefly for this
    // process to exit before acquiring the single-instance mutex.
    let mut wide_args: Vec<u16> = std::ffi::OsStr::new("--elevated-handover")
        .encode_wide()
        .collect();
    wide_args.push(0);

    // SAFETY: `wide_path` and `wide_args` are null-terminated UTF-16 and live across the call.
    let instance = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(wide_path.as_ptr()),
            PCWSTR(wide_args.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if (instance.0 as isize) <= 32 {
        return Err(crate::i18n::tr(
            "Administrator elevation was canceled or denied by UAC.",
            "Elevasi Administrator dibatalkan atau ditolak oleh UAC.",
        )
        .to_string());
    }

    Ok(())
}

#[cfg(not(target_os = "windows"))]
pub fn launch_elevated_instance() -> Result<(), String> {
    Err("UAC elevation is supported on Windows only.".to_string())
}

#[cfg(test)]
mod tests {
    use super::mask_computer_name;

    #[test]
    fn masks_computer_name_safely() {
        assert_eq!(mask_computer_name("DESKTOP-AEGIS01"), "DES-***");
        assert_eq!(mask_computer_name(""), "WIN-PC-***");
    }
}
