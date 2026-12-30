//! Application path resolution and private file permissions.
//!
//! On Linux, config lives in `$XDG_CONFIG_HOME/AegisPC` (`~/.config/AegisPC`), data in
//! `$XDG_DATA_HOME/AegisPC` (`~/.local/share/AegisPC`), and cache in `~/.cache/AegisPC`.
//! Application directories are restricted to `0700` and private files to `0600`.

use std::fs;
use std::io;
use std::path::Path;

pub fn config_dir() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC"))
}

pub fn data_dir() -> Option<std::path::PathBuf> {
    dirs::data_dir().map(|base| base.join("AegisPC"))
}

pub fn cache_dir() -> Option<std::path::PathBuf> {
    dirs::cache_dir().map(|base| base.join("AegisPC"))
}

#[cfg(unix)]
fn restrict_mode(path: &Path, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
}

#[cfg(not(unix))]
fn restrict_mode(_path: &Path, _mode: u32) -> io::Result<()> {
    Ok(())
}

/// Creates an application-owned directory and restricts it to the current user on Unix.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    restrict_mode(path, 0o700)
}

/// Restricts an existing file to owner read/write on Unix. No-op on Windows.
pub fn restrict_file_permissions(path: &Path) -> io::Result<()> {
    restrict_mode(path, 0o600)
}

/// Writes a file inside an application-owned directory using private permissions.
pub fn write_private_file(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    fs::write(path, content)?;
    restrict_file_permissions(path)
}

pub fn private_file_mode_enabled() -> bool {
    cfg!(unix)
}

#[cfg(test)]
mod tests {
    use super::{ensure_private_dir, write_private_file};

    #[test]
    fn private_directory_and_file_require_restricted_modes() {
        let root = std::env::temp_dir().join(format!("aegis_paths_test_{}", uuid::Uuid::new_v4()));
        let file = root.join("preferences.json");
        write_private_file(&file, b"{}").expect("write private file");
        assert!(file.exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir_mode = std::fs::metadata(&root).unwrap().permissions().mode() & 0o777;
            let file_mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
            assert_eq!(file_mode, 0o600);
        }

        ensure_private_dir(&root).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }
}
