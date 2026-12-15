//! Protected Windows System Process Denylist placeholder.
//! Prevents any mutating action from targeting critical OS processes.

pub const PROTECTED_WINDOWS_PROCESSES: &[&str] = &[
    "system",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "winlogon.exe",
    "svchost.exe",
    "explorer.exe",
];

pub fn is_protected_process(process_name: &str) -> bool {
    let normalized = process_name.trim().to_ascii_lowercase();
    PROTECTED_WINDOWS_PROCESSES
        .iter()
        .any(|&entry| entry == normalized)
}
