//! Protected OS process denylist and privacy path sanitizer.
//! - Prevents mutating actions from targeting critical Windows or Linux processes.
//! - Masks Windows usernames (`C:\Users\Budi\...` -> `C:\Users\<USER>\...`) and POSIX
//!   home/user-runtime paths (`/home/budi/...`, `/root/...`, `/run/user/1000/...`).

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

/// Critical Linux names (sysinfo may report either short `comm` or executable basename).
pub const PROTECTED_LINUX_PROCESSES: &[&str] = &[
    "systemd",
    "init",
    "kthreadd",
    "systemd-journald",
    "systemd-logind",
    "systemd-udevd",
    "systemd-user-sessions",
    "dbus-daemon",
    "dbus-broker",
    "polkitd",
    "auditd",
    "sshd",
    "networkmanager",
    "xorg",
    "xwayland",
    "gnome-shell",
    "gnome-session",
    "gnome-session-binary",
    "plasmashell",
    "ksmserver",
    "kwin_wayland",
    "kwin_x11",
    "xfce4-session",
    "sway",
    "hyprland",
    "pipewire",
    "pipewire-pulse",
    "pulseaudio",
    "wireplumber",
    "systemd --user",
    "aegis-pc",
];

pub fn is_protected_process(process_name: &str) -> bool {
    let normalized = process_name.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return false;
    }
    PROTECTED_WINDOWS_PROCESSES
        .iter()
        .chain(PROTECTED_LINUX_PROCESSES.iter())
        .any(|&entry| entry == normalized)
}

/// Core kernel/init PIDs differ by platform.
pub fn is_core_system_pid(pid: u32) -> bool {
    #[cfg(target_os = "windows")]
    {
        pid <= 4
    }
    #[cfg(target_os = "linux")]
    {
        // PID 1 is init/systemd, PID 2 is kthreadd (kernel threads).
        pid <= 2
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        pid <= 1
    }
}

fn should_mask_segment(segment: &str) -> bool {
    !segment.is_empty() && segment != "<USER>" && segment != "<UID>"
}

fn sanitize_posix_paths(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0usize;

    while i < len {
        // `/home/<user>/...` and `/var/home/<user>/...`
        let home_prefix = if input[i..].starts_with("/var/home/") {
            Some(10usize)
        } else if input[i..].starts_with("/home/") {
            Some(6usize)
        } else {
            None
        };
        if let Some(prefix_len) = home_prefix {
            let prefix_end = i + prefix_len;
            if prefix_end >= len || !bytes[prefix_end].is_ascii_alphabetic() && bytes[prefix_end] != b'~' && bytes[prefix_end] != b'.' {
                // Trailing `/home/` with no name: keep as-is.
                out.push_str(&input[i..prefix_end]);
                i = prefix_end;
                continue;
            }
            out.push_str(&input[i..prefix_end]);
            let mut j = prefix_end;
            while j < len {
                let b = bytes[j];
                if b == b'/'
                    || b == b'\\'
                    || b == b'"'
                    || b == b'\''
                    || b == b'\r'
                    || b == b'\n'
                    || b == b'\t'
                    || b == b','
                    || b == b';'
                    || b == b')'
                    || b == b']'
                    || b == b' '
                {
                    break;
                }
                j += 1;
            }
            let segment = &input[prefix_end..j];
            if should_mask_segment(segment) {
                out.push_str("<USER>");
            } else {
                out.push_str(segment);
            }
            i = j;
            continue;
        }

        // `/run/user/<uid>/...`
        if input[i..].starts_with("/run/user/") {
            let prefix_end = i + 10;
            out.push_str(&input[i..prefix_end]);
            let mut j = prefix_end;
            while j < len {
                let b = bytes[j];
                if b == b'/'
                    || b == b'\\'
                    || b == b'"'
                    || b == b'\''
                    || b == b'\r'
                    || b == b'\n'
                    || b == b'\t'
                    || b == b','
                    || b == b';'
                    || b == b')'
                    || b == b']'
                    || b == b' '
                {
                    break;
                }
                j += 1;
            }
            let segment = &input[prefix_end..j];
            if segment.chars().all(|c| c.is_ascii_digit()) && !segment.is_empty() {
                out.push_str("<UID>");
            } else if should_mask_segment(segment) && segment != "<UID>" {
                out.push_str("<UID>");
            } else {
                out.push_str(segment);
            }
            i = j;
            continue;
        }

        // `/root` or `/root/...`
        if input[i..].starts_with("/root") {
            let after_idx = i + 5;
            let next = bytes.get(after_idx).copied();
            let boundary_ok = match next {
                None => true,
                Some(b) => !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.'),
            };
            if boundary_ok {
                out.push_str("/<USER>");
                i = after_idx;
                continue;
            }
        }

        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out
}

/// Masks user profile folder names in any Windows or POSIX path/log string.
/// Preserves already-masked placeholders and Windows shared folders (`Public`, `Default`).
pub fn sanitize_user_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // Detect `<DRIVE>:\Users\` or `<DRIVE>:/Users/` (case-insensitive)
        if i + 9 <= len
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/')
            && i + 8 < len
            && bytes[i + 3..i + 8].eq_ignore_ascii_case(b"users")
            && (bytes[i + 8] == b'\\' || bytes[i + 8] == b'/')
        {
            let prefix_end = i + 9;
            out.push_str(&input[i..prefix_end]);

            // Scan username segment until separator, whitespace, quote, or end
            let mut j = prefix_end;
            while j < len {
                let b = bytes[j];
                if b == b'\\'
                    || b == b'/'
                    || b == b'"'
                    || b == b'\''
                    || b == b'\r'
                    || b == b'\n'
                    || b == b'\t'
                    || b == b','
                    || b == b';'
                    || b == b')'
                    || b == b']'
                {
                    break;
                }
                j += 1;
            }

            let segment = &input[prefix_end..j];
            let seg_lower = segment.to_ascii_lowercase();
            let should_keep = segment.is_empty()
                || segment == "<USER>"
                || seg_lower == "public"
                || seg_lower == "default"
                || seg_lower == "all users";

            if should_keep {
                out.push_str(segment);
            } else {
                out.push_str("<USER>");
            }
            i = j;
            continue;
        }

        // Advance one full UTF-8 character safely
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    sanitize_posix_paths(&out)
}

#[cfg(test)]
mod tests {
    use super::{is_core_system_pid, is_protected_process, sanitize_user_path};

    #[test]
    fn protects_critical_windows_processes_case_insensitively() {
        assert!(is_protected_process("LSASS.EXE"));
        assert!(is_protected_process(" svchost.exe "));
        assert!(is_protected_process("csrss.exe"));
        assert!(!is_protected_process("spotify.exe"));
    }

    #[test]
    fn protects_critical_linux_processes_case_insensitively() {
        assert!(is_protected_process("systemd"));
        assert!(is_protected_process("gnome-shell"));
        assert!(is_protected_process("kwin_wayland"));
        assert!(is_protected_process("dbus-daemon"));
        assert!(!is_protected_process("cargo"));
    }

    #[test]
    fn core_pid_threshold_matches_platform() {
        assert!(is_core_system_pid(1));
        #[cfg(target_os = "linux")]
        assert!(is_core_system_pid(2));
        assert!(!is_core_system_pid(4242));
    }

    #[test]
    fn sanitizes_windows_user_paths_without_breaking_shared_folders() {
        assert_eq!(
            sanitize_user_path(r"C:\Users\Budi\AppData\Local\Temp\crash.dmp"),
            r"C:\Users\<USER>\AppData\Local\Temp\crash.dmp"
        );
        assert_eq!(
            sanitize_user_path("Fault in d:/users/Rina Santoso/file.exe, line 1"),
            "Fault in d:/users/<USER>/file.exe, line 1"
        );
        assert_eq!(
            sanitize_user_path(r"C:\Users\Public\Documents\shared.txt"),
            r"C:\Users\Public\Documents\shared.txt"
        );
        assert_eq!(
            sanitize_user_path(r"C:\Users\<USER>\AppData\Local\Cache"),
            r"C:\Users\<USER>\AppData\Local\Cache"
        );
    }

    #[test]
    fn sanitizes_posix_user_paths() {
        assert_eq!(
            sanitize_user_path("/home/budi/.config/AegisPC/preferences.json"),
            "/home/<USER>/.config/AegisPC/preferences.json"
        );
        assert_eq!(sanitize_user_path("/root/.ssh/id_rsa"), "/<USER>/.ssh/id_rsa");
        assert_eq!(
            sanitize_user_path("/run/user/1000/bus"),
            "/run/user/<UID>/bus"
        );
        assert_eq!(
            sanitize_user_path("open /var/home/alice/Notes, line 2"),
            "open /var/home/<USER>/Notes, line 2"
        );
        assert_eq!(sanitize_user_path("/home/<USER>/file"), "/home/<USER>/file");
    }

    #[test]
    fn sanitizes_user_paths_without_slicing_inside_multibyte_chars() {
        // Drive-like prefixes followed by multi-byte text must never panic on UTF-8 boundaries.
        let tricky = "C:\\Us日本語ファイル\\notes.txt and C:\\Users\\太郎\\AppData\\Local\\Temp\\a.log";
        let sanitized = sanitize_user_path(tricky);
        assert!(sanitized.contains(r"C:\Users\<USER>\AppData\Local\Temp\a.log"));
        assert!(!sanitized.contains("太郎"));
        assert!(sanitized.contains("日本語ファイル"));

        let emoji_boundary = "A:\\xy😀zzzz and d:/users/名前/file.exe";
        let sanitized_emoji = sanitize_user_path(emoji_boundary);
        assert!(sanitized_emoji.contains("😀"));
        assert!(sanitized_emoji.contains("d:/users/<USER>/file.exe"));
        assert!(!sanitized_emoji.contains("名前"));
    }
}
