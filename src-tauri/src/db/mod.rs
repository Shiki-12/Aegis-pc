//! Local SQLite persistence layer (`%APPDATA%\AegisPC\aegis.db`) using bundled `rusqlite`.
//! Configured with WAL journal mode and foreign keys enabled.
//! Tables:
//! - `telemetry_samples` (auto-pruned to latest 2,000 samples)
//! - `rollback_sessions` (permanent undo/rollback history + Restore Point metadata)
//! - `audit_logs` (append-only log for all Tier-1 / Tier-2 / Daemon executions)
//! - `action_plans` & `plan_items` (ready for autonomous AI Core sprint)

use crate::tools::denylist::sanitize_user_path;
use chrono::Local;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const MAX_TELEMETRY_ROWS: i64 = 2_000;

pub fn resolve_database_path() -> Option<PathBuf> {
    dirs::data_dir().map(|base| base.join("AegisPC").join("aegis.db"))
}

pub fn sqlite_runtime_version() -> &'static str {
    rusqlite::version()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRollbackSession {
    pub id: String,
    pub created_at: String,
    pub trigger_title: String,
    pub category: String,
    pub summary_before_after: String,
    pub saved_ram_mb: f64,
    pub saved_disk_mb: f64,
    pub actions_count: i64,
    pub snapshot_payload_json: String,
    pub restore_point_name: Option<String>,
    pub can_rollback: bool,
    pub rolled_back: bool,
    pub rolled_back_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NewRollbackSession {
    pub trigger_title: String,
    pub category: String,
    pub summary_before_after: String,
    pub saved_ram_mb: f64,
    pub saved_disk_mb: f64,
    pub actions_count: i64,
    pub snapshot_payload_json: String,
    pub restore_point_name: Option<String>,
    pub can_rollback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbAuditLog {
    pub id: String,
    pub created_at: String,
    pub actor: String,
    pub tool_name: String,
    pub tier: String,
    pub args_sanitized: String,
    pub result_summary: String,
    pub success: bool,
    pub duration_ms: i64,
}

#[derive(Clone)]
pub struct DbState {
    conn: Arc<Mutex<Option<Connection>>>,
    db_path_str: String,
}

impl Default for DbState {
    fn default() -> Self {
        Self::init_default()
    }
}

fn apply_pragmas_and_migrations(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS telemetry_samples (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            recorded_at TEXT NOT NULL,
            cpu_percent INTEGER NOT NULL,
            ram_percent INTEGER NOT NULL,
            disk_free_gb REAL NOT NULL,
            health_score INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_telemetry_recorded_at
            ON telemetry_samples(recorded_at);

        CREATE TABLE IF NOT EXISTS rollback_sessions (
            id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL,
            trigger_title TEXT NOT NULL,
            category TEXT NOT NULL,
            summary_before_after TEXT NOT NULL,
            saved_ram_mb REAL NOT NULL DEFAULT 0,
            saved_disk_mb REAL NOT NULL DEFAULT 0,
            actions_count INTEGER NOT NULL DEFAULT 1,
            snapshot_payload_json TEXT NOT NULL DEFAULT '{}',
            restore_point_name TEXT,
            can_rollback INTEGER NOT NULL DEFAULT 0,
            rolled_back INTEGER NOT NULL DEFAULT 0,
            rolled_back_at TEXT
        );

        CREATE TABLE IF NOT EXISTS audit_logs (
            id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL,
            actor TEXT NOT NULL,
            tool_name TEXT NOT NULL,
            tier TEXT NOT NULL,
            args_sanitized TEXT NOT NULL DEFAULT '{}',
            result_summary TEXT NOT NULL,
            success INTEGER NOT NULL DEFAULT 1,
            duration_ms INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS action_plans (
            id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL,
            trigger_title TEXT NOT NULL,
            plain_summary TEXT NOT NULL,
            root_cause TEXT NOT NULL,
            status TEXT NOT NULL,
            approval_token_hash TEXT,
            approved_at TEXT
        );

        CREATE TABLE IF NOT EXISTS plan_items (
            id TEXT PRIMARY KEY,
            plan_id TEXT NOT NULL,
            title TEXT NOT NULL,
            why_recommended TEXT NOT NULL,
            risk_level TEXT NOT NULL,
            tool_name TEXT NOT NULL,
            tool_args_json TEXT NOT NULL DEFAULT '{}',
            reversible INTEGER NOT NULL DEFAULT 0,
            selected INTEGER NOT NULL DEFAULT 1,
            status TEXT NOT NULL DEFAULT 'PENDING',
            FOREIGN KEY (plan_id) REFERENCES action_plans(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS fleet_nodes (
            node_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            ip_address TEXT NOT NULL,
            os_summary TEXT NOT NULL,
            hardware_json TEXT NOT NULL DEFAULT '{}',
            is_admin INTEGER NOT NULL DEFAULT 0,
            last_seen_at TEXT NOT NULL,
            last_status TEXT NOT NULL,
            last_health_score INTEGER NOT NULL DEFAULT 0
        );

        CREATE TABLE IF NOT EXISTS fleet_command_logs (
            id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL,
            node_id TEXT NOT NULL,
            node_name TEXT NOT NULL,
            action_type TEXT NOT NULL,
            target_label TEXT NOT NULL,
            reason TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL,
            result_message TEXT NOT NULL DEFAULT ''
        );
        ",
    )
}

impl DbState {
    pub fn init_default() -> Self {
        let Some(path) = resolve_database_path() else {
            return Self {
                conn: Arc::new(Mutex::new(None)),
                db_path_str: "unresolved".to_string(),
            };
        };

        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }

        let db_path_str = path.to_string_lossy().into_owned();
        let conn = Connection::open(&path).ok().and_then(|c| {
            apply_pragmas_and_migrations(&c).ok()?;
            Some(c)
        });

        Self {
            conn: Arc::new(Mutex::new(conn)),
            db_path_str,
        }
    }

    pub fn init_in_memory() -> rusqlite::Result<Self> {
        let c = Connection::open_in_memory()?;
        apply_pragmas_and_migrations(&c)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(Some(c))),
            db_path_str: ":memory:".to_string(),
        })
    }

    pub fn db_path(&self) -> &str {
        &self.db_path_str
    }

    pub fn record_telemetry_sample(
        &self,
        cpu_percent: u8,
        ram_percent: u8,
        disk_free_gb: f64,
        health_score: u8,
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        conn.execute(
            "INSERT INTO telemetry_samples (recorded_at, cpu_percent, ram_percent, disk_free_gb, health_score)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![now, i64::from(cpu_percent), i64::from(ram_percent), disk_free_gb, i64::from(health_score)],
        )
        .map_err(|e| format!("Gagal menyimpan telemetry sample: {e}"))?;

        // Auto-prune keeping only the newest MAX_TELEMETRY_ROWS entries
        conn.execute(
            "DELETE FROM telemetry_samples
             WHERE id <= (SELECT id FROM telemetry_samples ORDER BY id DESC LIMIT 1 OFFSET ?1)",
            params![MAX_TELEMETRY_ROWS],
        )
        .ok();
        Ok(())
    }

    pub fn count_telemetry_samples(&self) -> i64 {
        let Ok(guard) = self.conn.lock() else {
            return 0;
        };
        let Some(ref conn) = *guard else {
            return 0;
        };
        conn.query_row("SELECT COUNT(*) FROM telemetry_samples", [], |row| row.get(0))
            .unwrap_or(0)
    }

    pub fn insert_rollback_session(
        &self,
        new_session: NewRollbackSession,
    ) -> Result<DbRollbackSession, String> {
        let id = format!("sess-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let created_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let trigger_title = sanitize_user_path(&new_session.trigger_title);
        let summary_before_after = sanitize_user_path(&new_session.summary_before_after);
        let snapshot_payload_json = sanitize_user_path(&new_session.snapshot_payload_json);

        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Database lokal SQLite belum tersedia.".to_string());
        };

        conn.execute(
            "INSERT INTO rollback_sessions (
                id, created_at, trigger_title, category, summary_before_after,
                saved_ram_mb, saved_disk_mb, actions_count, snapshot_payload_json,
                restore_point_name, can_rollback, rolled_back, rolled_back_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, NULL)",
            params![
                id,
                created_at,
                trigger_title,
                new_session.category,
                summary_before_after,
                new_session.saved_ram_mb,
                new_session.saved_disk_mb,
                new_session.actions_count,
                snapshot_payload_json,
                new_session.restore_point_name,
                i32::from(new_session.can_rollback),
            ],
        )
        .map_err(|e| format!("Gagal menyimpan rollback session: {e}"))?;

        Ok(DbRollbackSession {
            id,
            created_at,
            trigger_title,
            category: new_session.category,
            summary_before_after,
            saved_ram_mb: new_session.saved_ram_mb,
            saved_disk_mb: new_session.saved_disk_mb,
            actions_count: new_session.actions_count,
            snapshot_payload_json,
            restore_point_name: new_session.restore_point_name,
            can_rollback: new_session.can_rollback,
            rolled_back: false,
            rolled_back_at: None,
        })
    }

    pub fn list_rollback_sessions(&self, limit: i64) -> Result<Vec<DbRollbackSession>, String> {
        let cap = limit.clamp(1, 200);
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(Vec::new());
        };

        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, trigger_title, category, summary_before_after,
                        saved_ram_mb, saved_disk_mb, actions_count, snapshot_payload_json,
                        restore_point_name, can_rollback, rolled_back, rolled_back_at
                 FROM rollback_sessions
                 ORDER BY rowid DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Query rollback_sessions gagal: {e}"))?;

        let rows = stmt
            .query_map(params![cap], |row| {
                Ok(DbRollbackSession {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    trigger_title: row.get(2)?,
                    category: row.get(3)?,
                    summary_before_after: row.get(4)?,
                    saved_ram_mb: row.get(5)?,
                    saved_disk_mb: row.get(6)?,
                    actions_count: row.get(7)?,
                    snapshot_payload_json: row.get(8)?,
                    restore_point_name: row.get(9)?,
                    can_rollback: row.get::<_, i32>(10)? != 0,
                    rolled_back: row.get::<_, i32>(11)? != 0,
                    rolled_back_at: row.get(12)?,
                })
            })
            .map_err(|e| format!("Membaca rollback_sessions gagal: {e}"))?;

        Ok(rows.flatten().collect())
    }

    pub fn get_rollback_session(&self, session_id: &str) -> Result<Option<DbRollbackSession>, String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(None);
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, trigger_title, category, summary_before_after,
                        saved_ram_mb, saved_disk_mb, actions_count, snapshot_payload_json,
                        restore_point_name, can_rollback, rolled_back, rolled_back_at
                 FROM rollback_sessions
                 WHERE id = ?1",
            )
            .map_err(|e| format!("Query rollback session gagal: {e}"))?;

        let mut rows = stmt
            .query(params![session_id])
            .map_err(|e| format!("Membaca rollback session gagal: {e}"))?;

        if let Some(row) = rows
            .next()
            .map_err(|e| format!("Iterasi rollback session gagal: {e}"))?
        {
            return Ok(Some(DbRollbackSession {
                id: row.get(0).unwrap_or_default(),
                created_at: row.get(1).unwrap_or_default(),
                trigger_title: row.get(2).unwrap_or_default(),
                category: row.get(3).unwrap_or_default(),
                summary_before_after: row.get(4).unwrap_or_default(),
                saved_ram_mb: row.get(5).unwrap_or(0.0),
                saved_disk_mb: row.get(6).unwrap_or(0.0),
                actions_count: row.get(7).unwrap_or(1),
                snapshot_payload_json: row.get(8).unwrap_or_else(|_| "{}".to_string()),
                restore_point_name: row.get(9).ok(),
                can_rollback: row.get::<_, i32>(10).unwrap_or(0) != 0,
                rolled_back: row.get::<_, i32>(11).unwrap_or(0) != 0,
                rolled_back_at: row.get(12).ok(),
            }));
        }
        Ok(None)
    }

    pub fn mark_session_rolled_back(&self, session_id: &str) -> Result<bool, String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Database lokal SQLite belum tersedia.".to_string());
        };
        let changed = conn
            .execute(
                "UPDATE rollback_sessions
                 SET rolled_back = 1, can_rollback = 0, rolled_back_at = ?2
                 WHERE id = ?1 AND rolled_back = 0",
                params![session_id, now],
            )
            .map_err(|e| format!("Gagal update rollback status: {e}"))?;
        Ok(changed > 0)
    }

    pub fn insert_audit_log(
        &self,
        actor: &str,
        tool_name: &str,
        tier: &str,
        args_raw: &str,
        result_raw: &str,
        success: bool,
        duration_ms: i64,
    ) -> Result<(), String> {
        let id = format!("aud-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let created_at = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let args_sanitized = sanitize_user_path(args_raw);
        let result_summary = sanitize_user_path(result_raw);

        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "INSERT INTO audit_logs (
                id, created_at, actor, tool_name, tier,
                args_sanitized, result_summary, success, duration_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                created_at,
                actor,
                tool_name,
                tier,
                args_sanitized,
                result_summary,
                i32::from(success),
                duration_ms,
            ],
        )
        .map_err(|e| format!("Gagal menulis audit log: {e}"))?;
        Ok(())
    }

    pub fn list_audit_logs(&self, limit: i64) -> Result<Vec<DbAuditLog>, String> {
        let cap = limit.clamp(1, 300);
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(Vec::new());
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, created_at, actor, tool_name, tier,
                        args_sanitized, result_summary, success, duration_ms
                 FROM audit_logs
                 ORDER BY rowid DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Query audit_logs gagal: {e}"))?;

        let rows = stmt
            .query_map(params![cap], |row| {
                Ok(DbAuditLog {
                    id: row.get(0)?,
                    created_at: row.get(1)?,
                    actor: row.get(2)?,
                    tool_name: row.get(3)?,
                    tier: row.get(4)?,
                    args_sanitized: row.get(5)?,
                    result_summary: row.get(6)?,
                    success: row.get::<_, i32>(7)? != 0,
                    duration_ms: row.get(8)?,
                })
            })
            .map_err(|e| format!("Membaca audit_logs gagal: {e}"))?;

        Ok(rows.flatten().collect())
    }

    pub fn upsert_fleet_node(
        &self,
        node_id: &str,
        display_name: &str,
        ip_address: &str,
        os_summary: &str,
        hardware_json: &str,
        is_admin: bool,
        last_status: &str,
        last_health_score: u8,
    ) -> Result<(), String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "INSERT INTO fleet_nodes (
                node_id, display_name, ip_address, os_summary, hardware_json,
                is_admin, last_seen_at, last_status, last_health_score
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(node_id) DO UPDATE SET
                display_name = excluded.display_name,
                ip_address = excluded.ip_address,
                os_summary = excluded.os_summary,
                hardware_json = excluded.hardware_json,
                is_admin = excluded.is_admin,
                last_seen_at = excluded.last_seen_at,
                last_status = excluded.last_status,
                last_health_score = excluded.last_health_score",
            params![
                node_id,
                display_name,
                ip_address,
                os_summary,
                hardware_json,
                i32::from(is_admin),
                now,
                last_status,
                i64::from(last_health_score),
            ],
        )
        .map_err(|e| format!("Failed to upsert fleet_node: {e}"))?;
        Ok(())
    }

    pub fn insert_fleet_command_log(
        &self,
        id: &str,
        node_id: &str,
        node_name: &str,
        action_type: &str,
        target_label: &str,
        reason: &str,
        status: &str,
        result_message: &str,
    ) -> Result<(), String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "INSERT INTO fleet_command_logs (
                id, created_at, node_id, node_name, action_type,
                target_label, reason, status, result_message
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
            ON CONFLICT(id) DO UPDATE SET
                status = excluded.status,
                result_message = excluded.result_message",
            params![
                id,
                now,
                node_id,
                node_name,
                action_type,
                target_label,
                sanitize_user_path(reason),
                status,
                sanitize_user_path(result_message),
            ],
        )
        .map_err(|e| format!("Failed to insert fleet_command_log: {e}"))?;
        Ok(())
    }
}

#[tauri::command]
pub async fn get_rollback_sessions(
    db: tauri::State<'_, DbState>,
    limit: Option<i64>,
) -> Result<Vec<DbRollbackSession>, String> {
    let cloned = db.inner().clone();
    let lim = limit.unwrap_or(50);
    tokio::task::spawn_blocking(move || cloned.list_rollback_sessions(lim))
        .await
        .map_err(|e| format!("Task rollback sessions gagal: {e}"))?
}

pub fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

pub fn format_audit_logs_csv(logs: &[DbAuditLog]) -> String {
    let mut out = String::from("id,created_at,actor,tool_name,tier,success,duration_ms,args_sanitized,result_summary\n");
    for l in logs {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{}\n",
            l.id,
            csv_escape(&l.created_at),
            csv_escape(&l.actor),
            csv_escape(&l.tool_name),
            csv_escape(&l.tier),
            l.success,
            l.duration_ms,
            csv_escape(&l.args_sanitized),
            csv_escape(&l.result_summary),
        ));
    }
    out
}

#[tauri::command]
pub async fn get_audit_logs(
    db: tauri::State<'_, DbState>,
    limit: Option<i64>,
) -> Result<Vec<DbAuditLog>, String> {
    let cloned = db.inner().clone();
    let lim = limit.unwrap_or(200);
    tokio::task::spawn_blocking(move || cloned.list_audit_logs(lim))
        .await
        .map_err(|e| format!("Task audit logs gagal: {e}"))?
}

#[tauri::command]
pub async fn export_audit_logs_file(
    db: tauri::State<'_, DbState>,
    format: String,
    limit: Option<i64>,
) -> Result<String, String> {
    let fmt = format.trim().to_ascii_lowercase();
    if fmt != "csv" && fmt != "json" {
        return Err("Unsupported export format. Use 'csv' or 'json'.".to_string());
    }
    let cloned = db.inner().clone();
    let lim = limit.unwrap_or(500).clamp(1, 2000);
    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let logs = cloned.list_audit_logs(lim)?;
        let content = if fmt == "csv" {
            format_audit_logs_csv(&logs)
        } else {
            serde_json::to_string_pretty(&logs)
                .map_err(|e| format!("Failed to serialize audit logs: {e}"))?
        };
        let dir = dirs::download_dir()
            .or_else(|| dirs::config_dir().map(|c| c.join("AegisPC").join("exports")))
            .ok_or_else(|| "Could not resolve Downloads directory.".to_string())?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create export folder: {e}"))?;
        let stamp = Local::now().format("%Y%m%d-%H%M%S");
        let path = dir.join(format!("aegispc-audit-logs-{stamp}.{fmt}"));
        std::fs::write(&path, content)
            .map_err(|e| format!("Failed to write export file: {e}"))?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("Export task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::{DbState, NewRollbackSession};

    #[test]
    fn initializes_in_memory_and_performs_crud() {
        let db = DbState::init_in_memory().expect("in-memory SQLite should init");

        // Record & count telemetry samples
        db.record_telemetry_sample(32, 61, 48.5, 82)
            .expect("telemetry insert should succeed");
        assert_eq!(db.count_telemetry_samples(), 1);

        // Insert, list, read, and mark rollback session
        let created = db
            .insert_rollback_session(NewRollbackSession {
                trigger_title: r"Ganti Power Plan dari C:\Users\Budi\app".to_string(),
                category: "power_plan".to_string(),
                summary_before_after: "Balanced -> High Performance".to_string(),
                saved_ram_mb: 0.0,
                saved_disk_mb: 0.0,
                actions_count: 1,
                snapshot_payload_json: r#"{"previousGuid":"381b4222-f694-41f0-9685-ff5bb260df2e"}"#
                    .to_string(),
                restore_point_name: None,
                can_rollback: true,
            })
            .expect("insert rollback session should succeed");

        assert!(created.trigger_title.contains("<USER>"));
        assert!(!created.trigger_title.contains("Budi"));

        let sessions = db.list_rollback_sessions(10).expect("list should succeed");
        assert_eq!(sessions.len(), 1);
        assert!(sessions[0].can_rollback);
        assert!(!sessions[0].rolled_back);

        let updated = db
            .mark_session_rolled_back(&created.id)
            .expect("mark rolled back should succeed");
        assert!(updated);

        let fetched = db
            .get_rollback_session(&created.id)
            .expect("get should succeed")
            .expect("session should exist");
        assert!(fetched.rolled_back);
        assert!(!fetched.can_rollback);
        assert!(fetched.rolled_back_at.is_some());

        // Audit log sanitizes user paths
        db.insert_audit_log(
            "USER",
            "clean_temp_cache",
            "TIER_2",
            r"targets=[C:\Users\Rina\AppData\Local\Temp]",
            "Freed 128 MB",
            true,
            145,
        )
        .expect("audit insert should succeed");
        let logs = db.list_audit_logs(10).expect("audit list should succeed");
        assert_eq!(logs.len(), 1);
        assert!(logs[0].args_sanitized.contains("<USER>"));
        assert!(!logs[0].args_sanitized.contains("Rina"));

        // CSV formatting escapes quotes/commas properly
        let csv = super::format_audit_logs_csv(&logs);
        assert!(csv.starts_with("id,created_at,actor,"));
        assert!(csv.contains("clean_temp_cache"));
        assert_eq!(super::csv_escape("a, \"b\""), "\"a, \"\"b\"\"\"");
    }
}
