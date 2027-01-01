//! Protected Windows System Process Denylist & Privacy Path Sanitizer.
//! - Prevents any mutating action from targeting critical OS processes.
//! - Masks Windows usernames in paths (`C:\Users\Budi\...` -> `C:\Users\<USER>\...`)
//!   before storing logs or displaying/sending diagnostics.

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

/// Masks Windows user profile folder names in any path or log string:
/// e.g. `C:\Users\Budi\AppData\Local\...` -> `C:\Users\<USER>\AppData\Local\...`
/// Preserves already-masked `<USER>` and built-in shared folders (`Public`, `Default`).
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

    out
}

#[cfg(test)]
mod tests {
    use super::{is_protected_process, sanitize_user_path};

    #[test]
    fn protects_critical_windows_processes_case_insensitively() {
        assert!(is_protected_process("LSASS.EXE"));
        assert!(is_protected_process(" svchost.exe "));
        assert!(is_protected_process("csrss.exe"));
        assert!(!is_protected_process("spotify.exe"));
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
