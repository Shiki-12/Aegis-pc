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

        CREATE TABLE IF NOT EXISTS hardware_snapshots (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            updated_at TEXT NOT NULL,
            profile_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS chat_sessions (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            message_count INTEGER NOT NULL DEFAULT 0,
            last_preview TEXT NOT NULL DEFAULT ''
        );

        CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL,
            role TEXT NOT NULL,
            content TEXT NOT NULL,
            tool_calls_json TEXT,
            action_plan_id TEXT,
            action_plan_json TEXT,
            attachments_json TEXT,
            created_at TEXT NOT NULL,
            FOREIGN KEY (session_id) REFERENCES chat_sessions(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_chat_messages_session
            ON chat_messages(session_id, created_at);

        CREATE TABLE IF NOT EXISTS relay_messages (
            message_id TEXT PRIMARY KEY,
            direction TEXT NOT NULL,
            mobile_device_id TEXT NOT NULL,
            sender_name TEXT NOT NULL,
            title TEXT NOT NULL,
            body TEXT NOT NULL,
            urgent INTEGER NOT NULL DEFAULT 0,
            timestamp_ms INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_relay_messages_ts
            ON relay_messages(timestamp_ms DESC);
        ",
    )?;

    // Safe additive migration for existing DBs created before multimodal attachments
    let has_attachments_col: bool = {
        let mut stmt = conn.prepare("PRAGMA table_info(chat_messages)")?;
        let mut cols = stmt.query([])?;
        let mut found = false;
        while let Some(row) = cols.next()? {
            let name: String = row.get(1)?;
            if name == "attachments_json" {
                found = true;
                break;
            }
        }
        found
    };
    if !has_attachments_col {
        conn.execute(
            "ALTER TABLE chat_messages ADD COLUMN attachments_json TEXT",
            [],
        )?;
    }

    ensure_column(conn, "chat_sessions", "target_device_id", "TEXT")?;
    ensure_column(conn, "chat_sessions", "status", "TEXT NOT NULL DEFAULT 'idle'")?;
    ensure_column(conn, "chat_sessions", "pending_task_json", "TEXT")?;
    ensure_column(conn, "chat_sessions", "origin_device_id", "TEXT")?;
    ensure_column(conn, "chat_sessions", "cloud_synced_seq", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "chat_sessions", "deleted_at", "TEXT")?;
    ensure_column(conn, "chat_messages", "origin_device_id", "TEXT")?;
    ensure_column(conn, "chat_messages", "cloud_seq", "INTEGER NOT NULL DEFAULT 0")?;
    Ok(())
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut cols = stmt.query([])?;
    while let Some(row) = cols.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(());
        }
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"),
        [],
    )?;
    Ok(())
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
        .map_err(|e| format!("Failed to save telemetry sample: {e}"))?;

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
            return Err("Local SQLite database is not initialized yet.".to_string());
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
        .map_err(|e| format!("Failed to save rollback session: {e}"))?;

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
            .map_err(|e| format!("rollback_sessions query failed: {e}"))?;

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
            .map_err(|e| format!("Failed to read rollback_sessions: {e}"))?;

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
            .map_err(|e| format!("rollback_session query failed: {e}"))?;

        let mut rows = stmt
            .query(params![session_id])
            .map_err(|e| format!("Failed to read rollback_session: {e}"))?;

        if let Some(row) = rows
            .next()
            .map_err(|e| format!("Failed to iterate rollback_session: {e}"))?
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
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        let changed = conn
            .execute(
                "UPDATE rollback_sessions
                 SET rolled_back = 1, can_rollback = 0, rolled_back_at = ?2
                 WHERE id = ?1 AND rolled_back = 0",
                params![session_id, now],
            )
            .map_err(|e| format!("Failed to update rollback status: {e}"))?;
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
        .map_err(|e| format!("Failed to write audit log: {e}"))?;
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
            .map_err(|e| format!("audit_logs query failed: {e}"))?;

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
            .map_err(|e| format!("Failed to read audit_logs: {e}"))?;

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

    pub fn save_action_plan(
        &self,
        plan_id: &str,
        trigger_title: &str,
        plain_summary: &str,
        root_cause: &str,
        status: &str,
        items: &[(String, String, String, String, String, String, bool, bool)],
    ) -> Result<(), String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "INSERT INTO action_plans (
                id, created_at, trigger_title, plain_summary, root_cause, status
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            ON CONFLICT(id) DO UPDATE SET
                status = CASE
                    WHEN action_plans.status IN ('COMPLETED', 'REJECTED', 'EXECUTING')
                    THEN action_plans.status
                    ELSE excluded.status
                END",
            params![
                plan_id,
                now,
                sanitize_user_path(trigger_title),
                sanitize_user_path(plain_summary),
                sanitize_user_path(root_cause),
                status,
            ],
        )
        .map_err(|e| format!("Failed to save action_plan: {e}"))?;

        for (item_id, title, why, risk, tool_name, args_json, reversible, selected) in items {
            conn.execute(
                "INSERT INTO plan_items (
                    id, plan_id, title, why_recommended, risk_level,
                    tool_name, tool_args_json, reversible, selected, status
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'PENDING')
                ON CONFLICT(id) DO UPDATE SET
                    selected = excluded.selected",
                params![
                    item_id,
                    plan_id,
                    sanitize_user_path(title),
                    sanitize_user_path(why),
                    risk,
                    tool_name,
                    sanitize_user_path(args_json),
                    i32::from(*reversible),
                    i32::from(*selected),
                ],
            )
            .map_err(|e| format!("Failed to save plan_item: {e}"))?;
        }
        Ok(())
    }

    /// Atomically claims a plan for execution so a completed/rejected plan cannot be replayed.
    pub fn claim_action_plan_for_execution(&self, plan_id: &str) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        let changed = conn
            .execute(
                "UPDATE action_plans SET status = 'EXECUTING' WHERE id = ?1 AND status = 'AWAITING_HUMAN_APPROVAL'",
                params![plan_id],
            )
            .map_err(|e| format!("Failed to claim action_plan for execution: {e}"))?;
        if changed == 1 {
            return Ok(());
        }
        let status: Option<String> = conn
            .query_row(
                "SELECT status FROM action_plans WHERE id = ?1",
                params![plan_id],
                |row| row.get(0),
            )
            .ok();
        match status.as_deref() {
            Some(s) => Err(format!(
                "This Action Plan cannot be executed again (status: {s})."
            )),
            None => Ok(()),
        }
    }

    pub fn update_action_plan_status(
        &self,
        plan_id: &str,
        status: &str,
        approval_token_hash: Option<&str>,
    ) -> Result<(), String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        if let Some(hash) = approval_token_hash {
            conn.execute(
                "UPDATE action_plans SET status = ?2, approval_token_hash = ?3, approved_at = ?4 WHERE id = ?1",
                params![plan_id, status, hash, now],
            )
            .map_err(|e| format!("Failed to update action_plan approval: {e}"))?;
        } else {
            conn.execute(
                "UPDATE action_plans SET status = ?2 WHERE id = ?1",
                params![plan_id, status],
            )
            .map_err(|e| format!("Failed to update action_plan status: {e}"))?;
        }
        Ok(())
    }

    pub fn update_plan_item_status(&self, item_id: &str, status: &str) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "UPDATE plan_items SET status = ?2 WHERE id = ?1",
            params![item_id, status],
        )
        .map_err(|e| format!("Failed to update plan_item status: {e}"))?;
        Ok(())
    }

    pub fn save_hardware_snapshot(&self, profile_json: &str) -> Result<(), String> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(());
        };
        conn.execute(
            "INSERT INTO hardware_snapshots (id, updated_at, profile_json)
             VALUES (1, ?1, ?2)
             ON CONFLICT(id) DO UPDATE SET updated_at = excluded.updated_at, profile_json = excluded.profile_json",
            params![now, sanitize_user_path(profile_json)],
        )
        .map_err(|e| format!("Failed to save hardware snapshot: {e}"))?;
        Ok(())
    }

    pub fn create_chat_session(&self, title: &str) -> Result<ChatSessionRow, String> {
        let id = format!("chat-{}", Uuid::new_v4().simple());
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let clean_title: String = sanitize_user_path(title.trim()).chars().take(80).collect();
        let final_title = if clean_title.is_empty() {
            "New Chat".to_string()
        } else {
            clean_title
        };
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        conn.execute(
            "INSERT INTO chat_sessions (id, title, created_at, updated_at, message_count, last_preview)
             VALUES (?1, ?2, ?3, ?3, 0, '')",
            params![id, final_title, now],
        )
        .map_err(|e| format!("Failed to create chat session: {e}"))?;
        Ok(ChatSessionRow {
            id,
            title: final_title,
            created_at: now.clone(),
            updated_at: now,
            message_count: 0,
            last_preview: String::new(),
        })
    }

    pub fn list_chat_sessions(&self, limit: i64) -> Result<Vec<ChatSessionRow>, String> {
        let cap = limit.clamp(1, 200);
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(Vec::new());
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, title, created_at, updated_at, message_count, last_preview
                 FROM chat_sessions
                 ORDER BY updated_at DESC, rowid DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Failed to prepare chat_sessions query: {e}"))?;
        let rows = stmt
            .query_map(params![cap], |row| {
                Ok(ChatSessionRow {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    created_at: row.get(2)?,
                    updated_at: row.get(3)?,
                    message_count: row.get(4)?,
                    last_preview: row.get(5)?,
                })
            })
            .map_err(|e| format!("Failed to read chat_sessions: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn rename_chat_session(&self, session_id: &str, title: &str) -> Result<bool, String> {
        let clean: String = sanitize_user_path(title.trim()).chars().take(80).collect();
        if clean.is_empty() {
            return Err("Session title cannot be empty.".to_string());
        }
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        let changed = conn
            .execute(
                "UPDATE chat_sessions SET title = ?2 WHERE id = ?1",
                params![session_id, clean],
            )
            .map_err(|e| format!("Failed to rename chat session: {e}"))?;
        Ok(changed > 0)
    }

    pub fn delete_chat_session(&self, session_id: &str) -> Result<bool, String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        let changed = conn
            .execute("DELETE FROM chat_sessions WHERE id = ?1", params![session_id])
            .map_err(|e| format!("Failed to delete chat session: {e}"))?;
        Ok(changed > 0)
    }

    pub fn insert_chat_message(
        &self,
        session_id: &str,
        role: &str,
        content: &str,
        tool_calls_json: Option<&str>,
        action_plan_id: Option<&str>,
        action_plan_json: Option<&str>,
        attachments_json: Option<&str>,
    ) -> Result<ChatMessageRow, String> {
        let id = format!("msg-{}", Uuid::new_v4().simple());
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let clean_content = sanitize_user_path(content);
        let raw_preview: String = clean_content
            .replace('\n', " ")
            .trim()
            .chars()
            .take(100)
            .collect();
        let preview = if raw_preview.is_empty() && attachments_json.is_some() {
            "[Attachment]".to_string()
        } else {
            raw_preview
        };

        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };

        conn.execute(
            "INSERT INTO chat_messages (
                id, session_id, role, content, tool_calls_json,
                action_plan_id, action_plan_json, attachments_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                session_id,
                role,
                clean_content,
                tool_calls_json,
                action_plan_id,
                action_plan_json,
                attachments_json,
                now,
            ],
        )
        .map_err(|e| format!("Failed to insert chat message: {e}"))?;

        conn.execute(
            "UPDATE chat_sessions
             SET updated_at = ?2,
                 message_count = message_count + 1,
                 last_preview = ?3
             WHERE id = ?1",
            params![session_id, now, preview],
        )
        .ok();

        Ok(ChatMessageRow {
            id,
            session_id: session_id.to_string(),
            role: role.to_string(),
            content: clean_content,
            tool_calls_json: tool_calls_json.map(|s| s.to_string()),
            action_plan_id: action_plan_id.map(|s| s.to_string()),
            action_plan_json: action_plan_json.map(|s| s.to_string()),
            attachments_json: attachments_json.map(|s| s.to_string()),
            created_at: now,
        })
    }

    pub fn get_chat_messages(&self, session_id: &str) -> Result<Vec<ChatMessageRow>, String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Ok(Vec::new());
        };
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, role, content, tool_calls_json,
                        action_plan_id, action_plan_json, attachments_json, created_at
                 FROM chat_messages
                 WHERE session_id = ?1
                 ORDER BY rowid ASC",
            )
            .map_err(|e| format!("Failed to prepare chat_messages query: {e}"))?;
        let rows = stmt
            .query_map(params![session_id], |row| {
                Ok(ChatMessageRow {
                    id: row.get(0)?,
                    session_id: row.get(1)?,
                    role: row.get(2)?,
                    content: row.get(3)?,
                    tool_calls_json: row.get(4)?,
                    action_plan_id: row.get(5)?,
                    action_plan_json: row.get(6)?,
                    attachments_json: row.get(7)?,
                    created_at: row.get(8)?,
                })
            })
            .map_err(|e| format!("Failed to read chat_messages: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn upsert_synced_chat_session(
        &self,
        id: &str,
        title: &str,
        created_at: &str,
        updated_at: &str,
        target_device_id: Option<&str>,
        status: &str,
        pending_task_json: Option<&str>,
        origin_device_id: Option<&str>,
        deleted_at: Option<&str>,
    ) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        if deleted_at.is_some() {
            conn.execute("DELETE FROM chat_sessions WHERE id = ?1", params![id])
                .map_err(|e| format!("Failed to apply remote chat delete: {e}"))?;
            return Ok(());
        }
        let clean_title: String = sanitize_user_path(title.trim()).chars().take(80).collect();
        let final_title = if clean_title.is_empty() {
            "New Chat".to_string()
        } else {
            clean_title
        };
        conn.execute(
            "INSERT INTO chat_sessions (
                id, title, created_at, updated_at, message_count, last_preview,
                target_device_id, status, pending_task_json, origin_device_id, deleted_at
            ) VALUES (?1, ?2, ?3, ?4, 0, '', ?5, ?6, ?7, ?8, NULL)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                updated_at = excluded.updated_at,
                target_device_id = excluded.target_device_id,
                status = excluded.status,
                pending_task_json = excluded.pending_task_json,
                origin_device_id = COALESCE(excluded.origin_device_id, chat_sessions.origin_device_id)",
            params![
                id,
                final_title,
                created_at,
                updated_at,
                target_device_id,
                status,
                pending_task_json,
                origin_device_id
            ],
        )
        .map_err(|e| format!("Failed to upsert synced chat session: {e}"))?;
        Ok(())
    }

    pub fn insert_synced_chat_message_if_absent(
        &self,
        id: &str,
        session_id: &str,
        role: &str,
        content: &str,
        created_at: &str,
        origin_device_id: Option<&str>,
        cloud_seq: i64,
        metadata_json: Option<&str>,
    ) -> Result<bool, String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(1) FROM chat_messages WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap_or(0);
        if exists > 0 {
            return Ok(false);
        }
        let clean_content = sanitize_user_path(content);
        conn.execute(
            "INSERT INTO chat_messages (
                id, session_id, role, content, attachments_json, created_at, origin_device_id, cloud_seq
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                session_id,
                role,
                clean_content,
                metadata_json,
                created_at,
                origin_device_id,
                cloud_seq
            ],
        )
        .map_err(|e| format!("Failed to insert synced chat message: {e}"))?;
        let preview: String = clean_content.replace('\n', " ").chars().take(100).collect();
        conn.execute(
            "UPDATE chat_sessions
             SET message_count = (SELECT COUNT(1) FROM chat_messages WHERE session_id = ?1),
                 last_preview = ?2,
                 cloud_synced_seq = CASE WHEN ?3 > cloud_synced_seq THEN ?3 ELSE cloud_synced_seq END
             WHERE id = ?1",
            params![session_id, preview, cloud_seq],
        )
        .ok();
        Ok(true)
    }

    pub fn chat_session_sync_seq(&self, session_id: &str) -> i64 {
        let Ok(guard) = self.conn.lock() else {
            return 0;
        };
        let Some(ref conn) = *guard else {
            return 0;
        };
        conn.query_row(
            "SELECT cloud_synced_seq FROM chat_sessions WHERE id = ?1",
            params![session_id],
            |row| row.get(0),
        )
        .unwrap_or(0)
    }

    pub fn list_chat_messages_for_sync(&self, session_id: &str) -> Result<Vec<ChatMessageRow>, String> {
        self.get_chat_messages(session_id)
    }

    pub fn update_chat_message_plan(
        &self,
        message_id: &str,
        action_plan_json: &str,
    ) -> Result<bool, String> {
        let guard = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let Some(ref conn) = *guard else {
            return Err("Local SQLite database is not initialized yet.".to_string());
        };
        let changed = conn
            .execute(
                "UPDATE chat_messages SET action_plan_json = ?2 WHERE id = ?1",
                params![message_id, action_plan_json],
            )
            .map_err(|e| format!("Failed to update chat message plan: {e}"))?;
        Ok(changed > 0)
    }

    pub fn insert_relay_message(&self, msg: &DbRelayMessage) -> Result<(), String> {
        let guard = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let Some(ref conn) = *guard else {
            return Err("Database unavailable".to_string());
        };
        conn.execute(
            "INSERT OR REPLACE INTO relay_messages (
                message_id, direction, mobile_device_id, sender_name, title, body, urgent, timestamp_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                msg.message_id,
                msg.direction,
                msg.mobile_device_id,
                msg.sender_name,
                msg.title,
                msg.body,
                if msg.urgent { 1 } else { 0 },
                msg.timestamp_ms,
            ],
        )
        .map_err(|e| format!("Failed to store relay message: {e}"))?;

        let _ = conn.execute(
            "DELETE FROM relay_messages WHERE message_id NOT IN (
                SELECT message_id FROM relay_messages ORDER BY timestamp_ms DESC LIMIT 50
            )",
            [],
        );
        Ok(())
    }

    pub fn list_relay_messages(&self, limit: usize) -> Result<Vec<DbRelayMessage>, String> {
        let guard = self.conn.lock().map_err(|_| "DB lock poisoned".to_string())?;
        let Some(ref conn) = *guard else {
            return Ok(Vec::new());
        };
        let lim = (limit.clamp(1, 50)) as i64;
        let mut stmt = conn
            .prepare(
                "SELECT message_id, direction, mobile_device_id, sender_name, title, body, urgent, timestamp_ms
                 FROM relay_messages
                 ORDER BY timestamp_ms DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Failed to prepare relay_messages query: {e}"))?;
        let rows = stmt
            .query_map(params![lim], |row| {
                let urgent_int: i64 = row.get(6)?;
                Ok(DbRelayMessage {
                    message_id: row.get(0)?,
                    direction: row.get(1)?,
                    mobile_device_id: row.get(2)?,
                    sender_name: row.get(3)?,
                    title: row.get(4)?,
                    body: row.get(5)?,
                    urgent: urgent_int != 0,
                    timestamp_ms: row.get(7)?,
                })
            })
            .map_err(|e| format!("Failed to query relay_messages: {e}"))?;

        let mut out = Vec::new();
        for row in rows.flatten() {
            out.push(row);
        }
        Ok(out)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRelayMessage {
    pub message_id: String,
    pub direction: String,
    pub mobile_device_id: String,
    pub sender_name: String,
    pub title: String,
    pub body: String,
    pub urgent: bool,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionRow {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: i64,
    pub last_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageRow {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub tool_calls_json: Option<String>,
    pub action_plan_id: Option<String>,
    pub action_plan_json: Option<String>,
    pub attachments_json: Option<String>,
    pub created_at: String,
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
        .map_err(|e| format!("Rollback sessions task failed: {e}"))?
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
        .map_err(|e| format!("Audit logs task failed: {e}"))?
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

    #[test]
    fn manages_chat_sessions_messages_and_cascade_delete() {
        let db = DbState::init_in_memory().expect("in-memory SQLite should init");

        let s1 = db
            .create_chat_session("My Slow Laptop")
            .expect("create session");
        assert_eq!(s1.title, "My Slow Laptop");
        assert_eq!(s1.message_count, 0);

        let _u1 = db
            .insert_chat_message(
                &s1.id,
                "user",
                r"Check C:\Users\Alice\AppData\Local\Temp",
                None,
                None,
                None,
                Some(r#"[{"id":"att-1","kind":"image","fileName":"shot.png","mimeType":"image/jpeg","sizeBytes":1024}]"#),
            )
            .expect("insert user msg");
        assert!(_u1.content.contains("<USER>"));
        assert!(!_u1.content.contains("Alice"));
        assert!(_u1.attachments_json.as_deref().unwrap_or("").contains("shot.png"));

        let plan_json = r#"{"id":"plan-abc","triggerTitle":"Clean Temp","items":[]}"#;
        let a1 = db
            .insert_chat_message(
                &s1.id,
                "assistant",
                "I prepared a safe cleanup plan.",
                Some(r#"[{"toolName":"scan_reclaimable_cache"}]"#),
                Some("plan-abc"),
                Some(plan_json),
                None,
            )
            .expect("insert assistant msg");

        let msgs = db.get_chat_messages(&s1.id).expect("get messages");
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].role, "user");
        assert_eq!(msgs[1].role, "assistant");
        assert_eq!(msgs[1].action_plan_id.as_deref(), Some("plan-abc"));
        assert_eq!(msgs[1].action_plan_json.as_deref(), Some(plan_json));

        let updated_plan = r#"{"id":"plan-abc","triggerTitle":"Clean Temp","status":"COMPLETED"}"#;
        assert!(db
            .update_chat_message_plan(&a1.id, updated_plan)
            .expect("update plan json"));
        let msgs_after = db.get_chat_messages(&s1.id).expect("get messages after");
        assert!(msgs_after[1]
            .action_plan_json
            .as_deref()
            .unwrap_or("")
            .contains("COMPLETED"));

        assert!(db.rename_chat_session(&s1.id, "Temp Cleanup").expect("rename"));
        let sessions = db.list_chat_sessions(10).expect("list sessions");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].title, "Temp Cleanup");
        assert_eq!(sessions[0].message_count, 2);

        assert!(db.delete_chat_session(&s1.id).expect("delete cascade"));
        assert!(db.list_chat_sessions(10).expect("list empty").is_empty());
        assert!(db.get_chat_messages(&s1.id).expect("msgs cascaded").is_empty());
    }
}
