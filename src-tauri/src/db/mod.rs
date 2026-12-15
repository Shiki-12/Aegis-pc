//! Local SQLite persistence placeholder (`%APPDATA%\AegisPC\aegis.db`) & Snapshots.

use std::path::PathBuf;

pub fn resolve_database_path() -> Option<PathBuf> {
    dirs::data_dir().map(|base| base.join("AegisPC").join("aegis.db"))
}

pub fn sqlite_runtime_version() -> &'static str {
    rusqlite::version()
}
