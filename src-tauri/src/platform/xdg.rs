//! Minimal XDG autostart (`.desktop`) parsing and user-override helpers.
//!
//! Read-only listing scans `$XDG_CONFIG_HOME/autostart` and `/etc/xdg/autostart`.
//! Enabling/disabling writes only user-owned files under `$XDG_CONFIG_HOME/autostart`;
//! no root privileges or helper process are required.

use crate::platform::paths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const AEGIS_AUTOSTART_FILENAME: &str = "com.aegispc.app.desktop";

#[derive(Debug, Clone)]
pub struct DesktopEntry {
    pub filename: String,
    pub name: String,
    pub exec: String,
    pub hidden: bool,
    pub autostart_enabled: bool,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    pub raw: String,
    pub source_path: PathBuf,
    pub is_user_override: bool,
}

impl DesktopEntry {
    pub fn enabled_for_current_desktop(&self) -> bool {
        !self.hidden && self.autostart_enabled && self.desktop_allowed()
    }

    pub fn desktop_allowed(&self) -> bool {
        let current_desktops = current_desktop_tokens();
        if current_desktops.is_empty() {
            return true;
        }
        if !self.only_show_in.is_empty()
            && !self
                .only_show_in
                .iter()
                .any(|d| current_desktops.iter().any(|c| c.eq_ignore_ascii_case(d)))
        {
            return false;
        }
        if self
            .not_show_in
            .iter()
            .any(|d| current_desktops.iter().any(|c| c.eq_ignore_ascii_case(d)))
        {
            return false;
        }
        true
    }

    pub fn starts_minimized(&self) -> bool {
        self.exec
            .split_whitespace()
            .any(|part| part.trim_matches('"') == "--minimized")
    }
}

fn current_desktop_tokens() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .or_else(|_| std::env::var("DESKTOP_SESSION"))
        .unwrap_or_default()
        .split([':', ';', ','])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn split_desktop_list(value: &str) -> Vec<String> {
    value
        .split([';', ',', ':'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn parse_desktop_entry(filename: &str, raw: &str, path: PathBuf, is_user: bool) -> Option<DesktopEntry> {
    let mut in_desktop_section = false;
    let mut saw_desktop_section = false;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut hidden = false;
    let mut autostart_enabled = true;
    let mut only_show_in = Vec::new();
    let mut not_show_in = Vec::new();

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_section = line == "[Desktop Entry]";
            if in_desktop_section {
                saw_desktop_section = true;
            }
            continue;
        }
        if !in_desktop_section {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Name" if name.is_none() => name = Some(value.to_string()),
            "Name" => {
                if name.as_deref().unwrap_or("").is_empty() {
                    name = Some(value.to_string());
                }
            }
            "Exec" => exec = Some(value.to_string()),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "X-GNOME-Autostart-enabled" => {
                autostart_enabled = !value.eq_ignore_ascii_case("false")
            }
            "OnlyShowIn" => only_show_in = split_desktop_list(value),
            "NotShowIn" => not_show_in = split_desktop_list(value),
            _ => {}
        }
    }

    if !saw_desktop_section {
        return None;
    }

    let command = exec?;
    let display_name = name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| filename.trim_end_matches(".desktop").to_string());

    Some(DesktopEntry {
        filename: filename.to_string(),
        name: display_name,
        exec: command,
        hidden,
        autostart_enabled,
        only_show_in,
        not_show_in,
        raw: raw.to_string(),
        source_path: path,
        is_user_override: is_user,
    })
}

pub fn user_autostart_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("autostart"))
}

pub fn system_autostart_dirs() -> Vec<PathBuf> {
    let raw = std::env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".to_string());
    let mut dirs: Vec<PathBuf> = raw
        .split(':')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|base| PathBuf::from(base).join("autostart"))
        .collect();
    if dirs.is_empty() {
        dirs.push(PathBuf::from("/etc/xdg/autostart"));
    }
    dirs
}

fn read_desktop_dir(dir: &Path, is_user: bool, out: &mut BTreeMap<String, DesktopEntry>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let filename = entry.file_name().to_string_lossy().into_owned();
        if !filename.ends_with(".desktop") {
            continue;
        }
        let path = entry.path();
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(parsed) = parse_desktop_entry(&filename, &raw, path, is_user) {
            if is_user {
                out.insert(filename, parsed);
            } else {
                out.entry(filename).or_insert(parsed);
            }
        }
    }
}

/// Returns effective autostart entries after applying user overrides on top of system entries.
pub fn list_autostart_entries() -> Vec<DesktopEntry> {
    let mut entries = BTreeMap::new();
    for system_dir in system_autostart_dirs().into_iter().rev() {
        read_desktop_dir(&system_dir, false, &mut entries);
    }
    if let Some(user_dir) = user_autostart_dir() {
        read_desktop_dir(&user_dir, true, &mut entries);
    }
    entries.into_values().collect()
}

pub fn count_enabled_autostart_entries() -> usize {
    list_autostart_entries()
        .iter()
        .filter(|entry| entry.enabled_for_current_desktop())
        .count()
}

fn set_desktop_keys(raw: &str, updates: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = raw.lines().map(|line| line.to_string()).collect();
    let mut desktop_start: Option<usize> = None;
    let mut desktop_end = lines.len();

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == "[Desktop Entry]" {
            desktop_start = Some(idx);
            continue;
        }
        if desktop_start.is_some()
            && trimmed.starts_with('[')
            && trimmed.ends_with(']')
            && trimmed != "[Desktop Entry]"
        {
            desktop_end = idx;
            break;
        }
    }

    if let Some(start) = desktop_start {
        let keys_to_replace: Vec<&str> = updates.iter().map(|(k, _)| *k).collect();
        let mut rebuilt: Vec<String> = Vec::with_capacity(lines.len() + updates.len());
        rebuilt.extend(lines.drain(..=start));
        let body: Vec<String> = lines
            .drain(..)
            .take(desktop_end.saturating_sub(start + 1))
            .collect();
        for line in body {
            let key = line
                .trim()
                .split_once('=')
                .map(|(k, _)| k.trim())
                .unwrap_or("");
            if keys_to_replace.iter().any(|k| k.eq_ignore_ascii_case(key)) {
                continue;
            }
            rebuilt.push(line);
        }
        for (key, value) in updates {
            rebuilt.push(format!("{key}={value}"));
        }
        rebuilt.extend(lines);
        lines = rebuilt;
    } else {
        let mut rebuilt = String::from("[Desktop Entry]");
        for (key, value) in updates {
            rebuilt.push_str(&format!("\n{key}={value}"));
        }
        if !raw.is_empty() {
            rebuilt.push('\n');
            rebuilt.push_str(raw);
        }
        return rebuilt;
    }

    let mut output = lines.join("\n");
    if !output.ends_with('\n') {
        output.push('\n');
    }
    output
}

fn validate_desktop_filename(filename: &str) -> Result<(), String> {
    if !filename.ends_with(".desktop")
        || filename.contains('/')
        || filename.contains('\\')
        || filename.contains("..")
        || filename.trim().is_empty()
    {
        return Err("Invalid XDG autostart entry identifier.".to_string());
    }
    Ok(())
}

/// Enables or disables an XDG autostart entry by writing a user-level override.
pub fn set_autostart_enabled(filename: &str, enabled: bool) -> Result<(), String> {
    validate_desktop_filename(filename)?;
    let user_dir = user_autostart_dir().ok_or_else(|| "Could not resolve XDG config directory.".to_string())?;
    let user_path = user_dir.join(filename);

    let base_raw = if user_path.exists() {
        std::fs::read_to_string(&user_path)
            .map_err(|e| format!("Failed to read user autostart entry: {e}"))?
    } else if let Some(system_path) = find_system_desktop_file(filename) {
        std::fs::read_to_string(&system_path)
            .map_err(|e| format!("Failed to read system autostart entry: {e}"))?
    } else {
        return Err(format!("Autostart entry '{filename}' was not found."));
    };

    let hidden = if enabled { "false" } else { "true" };
    let gnome_enabled = if enabled { "true" } else { "false" };
    let updated = set_desktop_keys(
        &base_raw,
        &[
            ("Hidden", hidden),
            ("X-GNOME-Autostart-enabled", gnome_enabled),
        ],
    );

    paths::write_private_file(&user_path, updated.as_bytes())
        .map_err(|e| format!("Failed to write XDG autostart override: {e}"))
}

fn find_system_desktop_file(filename: &str) -> Option<PathBuf> {
    for dir in system_autostart_dirs() {
        let candidate = dir.join(filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn desktop_exec_quote(path: &str) -> String {
    let escaped = path.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub fn build_aegis_autostart_file(exe_path: &str, start_minimized: bool, enabled: bool) -> String {
    let mut command = desktop_exec_quote(exe_path);
    if start_minimized {
        command.push_str(" --minimized");
    }
    command.push_str(" --startup-run");
    format!(
        "[Desktop Entry]\nType=Application\nName=AegisPC\nComment=AegisPC system monitor and safe maintenance agent\nExec={command}\nTerminal=false\nHidden={}\nX-GNOME-Autostart-enabled={}\n",
        if enabled { "false" } else { "true" },
        if enabled { "true" } else { "false" },
    )
}

pub fn read_aegis_autostart_entry() -> Option<DesktopEntry> {
    let path = user_autostart_dir()?.join(AEGIS_AUTOSTART_FILENAME);
    let raw = std::fs::read_to_string(&path).ok()?;
    parse_desktop_entry(AEGIS_AUTOSTART_FILENAME, &raw, path, true)
}

#[cfg(test)]
mod tests {
    use super::{
        build_aegis_autostart_file, parse_desktop_entry, read_desktop_dir, set_desktop_keys,
    };
    use std::collections::BTreeMap;

    #[test]
    fn parses_basic_xdg_autostart_entry() {
        let raw = "[Desktop Entry]\nType=Application\nName=Example App\nExec=/usr/bin/example --flag\nHidden=false\nX-GNOME-Autostart-enabled=true\n";
        let parsed = parse_desktop_entry(
            "example.desktop",
            raw,
            std::path::PathBuf::from("/tmp/example.desktop"),
            false,
        )
        .expect("entry");
        assert_eq!(parsed.name, "Example App");
        assert_eq!(parsed.exec, "/usr/bin/example --flag");
        assert!(parsed.enabled_for_current_desktop());
    }

    #[test]
    fn disabled_entries_are_reported_disabled() {
        let raw = "[Desktop Entry]\nName=Hidden App\nExec=foo\nHidden=true\n";
        let parsed = parse_desktop_entry(
            "hidden.desktop",
            raw,
            std::path::PathBuf::from("/tmp/hidden.desktop"),
            false,
        )
        .expect("entry");
        assert!(!parsed.enabled_for_current_desktop());
    }

    #[test]
    fn updates_hidden_keys_idempotently() {
        let raw = "[Desktop Entry]\nName=Example\nExec=example\nHidden=false\nX-GNOME-Autostart-enabled=true\n";
        let updated = set_desktop_keys(raw, &[("Hidden", "true"), ("X-GNOME-Autostart-enabled", "false")]);
        assert!(updated.contains("Hidden=true"));
        assert!(updated.contains("X-GNOME-Autostart-enabled=false"));
        assert!(!updated.contains("Hidden=false"));
    }

    #[test]
    fn builds_aegis_desktop_file_with_minimized_flag() {
        let content = build_aegis_autostart_file("/opt/Aegis PC/aegis-pc", true, true);
        assert!(content.contains("Exec=\"/opt/Aegis PC/aegis-pc\" --minimized --startup-run"));
        assert!(content.contains("Hidden=false"));
        assert!(content.contains("X-GNOME-Autostart-enabled=true"));
    }

    #[test]
    fn ignores_malformed_desktop_entries() {
        assert!(parse_desktop_entry(
            "broken.desktop",
            "Name=No Section\nExec=foo\n",
            std::path::PathBuf::from("/tmp/broken.desktop"),
            false,
        )
        .is_none());
        let parsed = parse_desktop_entry(
            "odd.desktop",
            "[Desktop Entry]\nName\n=dangling\nExec=/usr/bin/odd\nHidden=maybe\n",
            std::path::PathBuf::from("/tmp/odd.desktop"),
            true,
        )
        .expect("partial entry");
        assert_eq!(parsed.exec, "/usr/bin/odd");
    }

    #[test]
    fn missing_autostart_directories_are_ignored() {
        let mut entries = BTreeMap::new();
        read_desktop_dir(
            std::path::Path::new("/tmp/aegis-missing-autostart-dir"),
            true,
            &mut entries,
        );
        assert!(entries.is_empty());
    }
}
