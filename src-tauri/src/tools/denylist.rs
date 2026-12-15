//! Protected Windows System Process Denylist.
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

#[cfg(test)]
mod tests {
    use super::is_protected_process;

    #[test]
    fn protects_critical_windows_processes_case_insensitively() {
        assert!(is_protected_process("LSASS.EXE"));
        assert!(is_protected_process(" svchost.exe "));
        assert!(is_protected_process("csrss.exe"));
        assert!(!is_protected_process("spotify.exe"));
    }
}
