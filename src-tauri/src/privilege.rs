//! Platform privilege inspection and safe self-elevation.
//! Windows uses `TokenElevation` and `ShellExecuteW "runas"` (UAC).
//! Linux reports real/effective root status for diagnostics but never restarts the GUI as root.

use crate::platform::{self, PlatformCapabilities, PlatformInfo};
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
    pub platform: String,
    pub distro: String,
    pub session_type: String,
    pub elevation_method: String,
    pub capabilities: PlatformCapabilities,
    pub platform_info: PlatformInfo,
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
    // Report effective UID 0 truthfully, but Linux UI/actions must not use this to
    // advertise a root GUI restart. Privileged actions go through a helper (Phase 3).
    platform::is_effective_root()
}

#[cfg(target_os = "windows")]
fn default_masked_hostname() -> &'static str {
    "WIN-PC-***"
}

#[cfg(target_os = "linux")]
fn default_masked_hostname() -> &'static str {
    "LINUX-***"
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn default_masked_hostname() -> &'static str {
    "HOST-***"
}

fn mask_computer_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return default_masked_hostname().to_string();
    }
    let prefix: String = trimmed.chars().take(3).collect();
    format!("{prefix}-***")
}

pub fn collect_privilege_status() -> PrivilegeStatus {
    let platform_info = platform::collect_platform_info();
    let capabilities = platform_info.capabilities.clone();
    let raw_host = sysinfo::System::host_name().unwrap_or_default();
    let os_name = if platform_info.os_version.trim().is_empty() {
        if cfg!(target_os = "windows") {
            "Windows 10/11".to_string()
        } else {
            "Linux".to_string()
        }
    } else {
        platform_info.os_version.clone()
    };

    let win11 = is_windows_11();
    PrivilegeStatus {
        is_admin: is_current_process_elevated(),
        os_version: os_name,
        computer_name_masked: mask_computer_name(&raw_host),
        supports_native_mica: win11,
        is_windows_11: win11,
        platform: platform_info.platform.clone(),
        distro: platform_info.distro.clone(),
        session_type: platform_info.session_type.clone(),
        elevation_method: platform_info.elevation_method.clone(),
        capabilities,
        platform_info,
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
    Err(crate::i18n::tr(
        "AegisPC does not restart the desktop app as root on Linux. Privileged actions will use a narrow helper in a later release.",
        "AegisPC tidak menjalankan ulang aplikasi desktop sebagai root di Linux. Tindakan istimewa akan memakai helper khusus pada rilis berikutnya.",
    )
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::mask_computer_name;

    #[test]
    fn masks_computer_name_safely() {
        assert_eq!(mask_computer_name("DESKTOP-AEGIS01"), "DES-***");
        let expected_empty = if cfg!(target_os = "windows") {
            "WIN-PC-***"
        } else if cfg!(target_os = "linux") {
            "LINUX-***"
        } else {
            "HOST-***"
        };
        assert_eq!(mask_computer_name(""), expected_empty);
    }
}
