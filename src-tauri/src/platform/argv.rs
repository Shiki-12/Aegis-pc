//! Linux diagnostic command resolution using fixed absolute paths.
//!
//! User-level probes still run as the desktop user, but resolving well-known
//! binaries from `/usr/bin` and `/bin` avoids a poisoned `PATH` redirecting
//! `journalctl`, `systemctl`, or similar tools. Unknown names keep the original
//! program string so optional tools continue to fail the same way when absent.

/// Resolves a known Linux diagnostic binary to an absolute path when present.
/// Absolute or relative paths that already contain `/` are returned unchanged.
pub fn resolve_linux_program(program: &str) -> String {
    let trimmed = program.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return trimmed.to_string();
    }
    known_linux_bin(trimmed)
        .map(str::to_string)
        .unwrap_or_else(|| trimmed.to_string())
}

/// Returns true when a known diagnostic binary exists at a fixed absolute path
/// or, for unknown names, anywhere on `PATH`.
pub fn linux_program_exists(program: &str) -> bool {
    let trimmed = program.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.contains('/') {
        return std::path::Path::new(trimmed).is_file();
    }
    if known_linux_bin(trimmed).is_some() {
        return true;
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|path| path.join(trimmed).is_file()))
        .unwrap_or(false)
}

fn known_linux_bin(name: &str) -> Option<&'static str> {
    let candidates: &[&str] = match name {
        "journalctl" => &["/usr/bin/journalctl", "/bin/journalctl"],
        "systemctl" => &["/usr/bin/systemctl", "/bin/systemctl"],
        "ss" => &["/usr/bin/ss", "/bin/ss", "/usr/sbin/ss"],
        "dmidecode" => &["/usr/sbin/dmidecode", "/sbin/dmidecode", "/usr/bin/dmidecode"],
        "lspci" => &["/usr/bin/lspci", "/usr/sbin/lspci", "/bin/lspci"],
        "fwupdmgr" => &["/usr/bin/fwupdmgr"],
        "tuned-adm" => &["/usr/sbin/tuned-adm", "/usr/bin/tuned-adm"],
        "powerprofilesctl" => &["/usr/bin/powerprofilesctl"],
        "loginctl" => &["/usr/bin/loginctl", "/bin/loginctl"],
        "xdg-open" => &["/usr/bin/xdg-open", "/bin/xdg-open"],
        "dnf" => &["/usr/bin/dnf"],
        "apt" => &["/usr/bin/apt"],
        "pacman" => &["/usr/bin/pacman"],
        "zypper" => &["/usr/bin/zypper"],
        "flatpak" => &["/usr/bin/flatpak"],
        "nvidia-smi" => &["/usr/bin/nvidia-smi"],
        "smartctl" => &["/usr/sbin/smartctl", "/usr/bin/smartctl"],
        "lscpu" => &["/usr/bin/lscpu", "/bin/lscpu"],
        "cloudflared" => &["/usr/bin/cloudflared", "/usr/local/bin/cloudflared"],
        _ => return None,
    };
    candidates
        .iter()
        .copied()
        .find(|path| path.starts_with('/') && std::path::Path::new(path).is_file())
}

#[cfg(test)]
mod tests {
    use super::{linux_program_exists, resolve_linux_program};

    #[test]
    fn leaves_explicit_paths_unchanged() {
        assert_eq!(
            resolve_linux_program("/opt/custom/tool"),
            "/opt/custom/tool"
        );
        assert_eq!(resolve_linux_program(""), "");
    }

    #[test]
    fn resolves_known_system_binaries_to_absolute_paths_when_present() {
        let resolved = resolve_linux_program("systemctl");
        if std::path::Path::new("/usr/bin/systemctl").is_file()
            || std::path::Path::new("/bin/systemctl").is_file()
        {
            assert!(resolved.starts_with('/'), "resolved={resolved}");
            assert!(resolved.ends_with("systemctl"));
            assert!(linux_program_exists("systemctl"));
        } else {
            assert_eq!(resolved, "systemctl");
        }
    }

    #[test]
    fn unknown_programs_keep_the_original_name() {
        assert_eq!(
            resolve_linux_program("aegis-definitely-missing-bin"),
            "aegis-definitely-missing-bin"
        );
        assert!(!linux_program_exists("aegis-definitely-missing-bin"));
    }
}
