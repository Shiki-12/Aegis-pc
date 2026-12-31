//! SQLite persistence layer (`WAL` mode + `foreign_keys = ON`).
//! Tables: `users`, `email_otp_codes`, `user_sync_profiles`, `user_devices`, `ai_usage_logs`.
//! Includes zero-data-loss migration from legacy Google-only `users` tables (`google_sub NOT NULL`).

use chrono::{Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRecord {
    pub id: String,
    pub google_sub: Option<String>,
    pub email: String,
    pub name: String,
    pub picture: Option<String>,
    pub plan_tier: String,
    #[serde(skip_serializing)]
    pub password_hash: Option<String>,
    pub email_verified: bool,
    pub auth_provider: String,
    pub created_at: String,
    pub last_login_at: String,
    pub is_suspended: bool,
    pub suspended_reason: Option<String>,
    pub quota_blocked_until: Option<String>,
    pub quota_block_reason: Option<String>,
    pub custom_daily_limit: Option<i64>,
    pub quota_reset_at: Option<String>,
    pub quota_reset_date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct EmailOtpRecord {
    pub id: String,
    pub email: String,
    pub purpose: String,
    pub code_hash: String,
    pub attempts: i64,
    pub expires_at: String,
    pub consumed_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDeviceRecord {
    pub id: String,
    pub user_id: String,
    pub device_name: String,
    pub os_version: String,
    pub app_version: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProfileRecord {
    pub preferences: Value,
    pub history: Vec<Value>,
    pub revision: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaStatus {
    pub tier: String, // "guest" | "verified"
    pub daily_limit: i64,
    pub used_today: i64,
    pub remaining_today: i64,
}

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
}

fn migrate_users_table_if_needed(conn: &Connection) -> rusqlite::Result<()> {
    let mut table_exists = false;
    let mut google_sub_not_null = false;
    let mut has_password_hash = false;
    let mut has_email_verified = false;
    let mut has_auth_provider = false;

    {
        let mut stmt = conn.prepare("PRAGMA table_info(users)")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            table_exists = true;
            let name: String = row.get(1)?;
            let notnull: i64 = row.get(3)?;
            match name.as_str() {
                "google_sub" if notnull != 0 => google_sub_not_null = true,
                "password_hash" => has_password_hash = true,
                "email_verified" => has_email_verified = true,
                "auth_provider" => has_auth_provider = true,
                _ => {}
            }
        }
    }

    if !table_exists {
        conn.execute_batch(
            "
            CREATE TABLE users (
                id TEXT PRIMARY KEY,
                google_sub TEXT UNIQUE,
                email TEXT NOT NULL,
                name TEXT NOT NULL,
                picture TEXT,
                plan_tier TEXT NOT NULL DEFAULT 'free',
                password_hash TEXT,
                email_verified INTEGER NOT NULL DEFAULT 0,
                auth_provider TEXT NOT NULL DEFAULT 'google',
                created_at TEXT NOT NULL,
                last_login_at TEXT NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_lower ON users(LOWER(email));
            ",
        )?;
        return Ok(());
    }

    if google_sub_not_null || !has_password_hash || !has_email_verified || !has_auth_provider {
        let copy_password_expr = if has_password_hash { "password_hash" } else { "NULL" };
        let copy_verified_expr = if has_email_verified { "email_verified" } else { "1" };
        let copy_provider_expr = if has_auth_provider { "auth_provider" } else { "'google'" };

        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
        let migrate_sql = format!(
            "
            BEGIN TRANSACTION;
            CREATE TABLE users_new (
                id TEXT PRIMARY KEY,
                google_sub TEXT UNIQUE,
                email TEXT NOT NULL,
                name TEXT NOT NULL,
                picture TEXT,
                plan_tier TEXT NOT NULL DEFAULT 'free',
                password_hash TEXT,
                email_verified INTEGER NOT NULL DEFAULT 0,
                auth_provider TEXT NOT NULL DEFAULT 'google',
                created_at TEXT NOT NULL,
                last_login_at TEXT NOT NULL
            );
            INSERT INTO users_new (
                id, google_sub, email, name, picture, plan_tier,
                password_hash, email_verified, auth_provider, created_at, last_login_at
            )
            SELECT
                id, google_sub, LOWER(TRIM(email)), name, picture, plan_tier,
                {copy_password_expr}, {copy_verified_expr}, {copy_provider_expr}, created_at, last_login_at
            FROM users;
            DROP TABLE users;
            ALTER TABLE users_new RENAME TO users;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_lower ON users(LOWER(email));
            COMMIT;
            "
        );
        let res = conn.execute_batch(&migrate_sql);
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
        res?;
    } else {
        conn.execute_batch(
            "CREATE UNIQUE INDEX IF NOT EXISTS idx_users_email_lower ON users(LOWER(email));",
        )?;
    }

    Ok(())
}

fn table_columns(conn: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let mut rows = stmt.query([])?;
    let mut cols = Vec::new();
    while let Some(row) = rows.next()? {
        cols.push(row.get::<_, String>(1)?);
    }
    Ok(cols)
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> rusqlite::Result<()> {
    let cols = table_columns(conn, table)?;
    if cols.iter().any(|c| c == column) {
        return Ok(());
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"),
        [],
    )?;
    Ok(())
}

fn apply_admin_migrations(conn: &Connection) -> rusqlite::Result<()> {
    ensure_column(conn, "users", "is_suspended", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "users", "suspended_reason", "TEXT")?;
    ensure_column(conn, "users", "quota_blocked_until", "TEXT")?;
    ensure_column(conn, "users", "quota_block_reason", "TEXT")?;
    ensure_column(conn, "users", "custom_daily_limit", "INTEGER")?;
    ensure_column(conn, "users", "quota_reset_at", "TEXT")?;
    ensure_column(conn, "users", "quota_reset_date", "TEXT")?;
    ensure_column(
        conn,
        "ai_usage_logs",
        "quota_exempt",
        "INTEGER NOT NULL DEFAULT 0",
    )?;

    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS system_settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            updated_by TEXT
        );

        CREATE TABLE IF NOT EXISTS ip_rules (
            ip TEXT PRIMARY KEY,
            rule_type TEXT NOT NULL,
            reason TEXT,
            expires_at TEXT,
            created_at TEXT NOT NULL,
            created_by TEXT
        );

        CREATE TABLE IF NOT EXISTS traffic_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            event_type TEXT NOT NULL,
            user_id TEXT,
            device_id TEXT,
            ip TEXT,
            http_status INTEGER,
            model TEXT,
            latency_ms INTEGER,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_traffic_events_created
            ON traffic_events(created_at);
        CREATE INDEX IF NOT EXISTS idx_traffic_events_type_created
            ON traffic_events(event_type, created_at);
        CREATE INDEX IF NOT EXISTS idx_traffic_events_ip_created
            ON traffic_events(ip, created_at);

        CREATE TABLE IF NOT EXISTS admin_audit_logs (
            id TEXT PRIMARY KEY,
            admin_email TEXT NOT NULL,
            action TEXT NOT NULL,
            target_type TEXT NOT NULL,
            target_id TEXT,
            reason TEXT,
            details_json TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_admin_audit_created
            ON admin_audit_logs(created_at);
        CREATE INDEX IF NOT EXISTS idx_admin_audit_action
            ON admin_audit_logs(action, created_at);
        ",
    )?;

    prune_traffic_events_locked(conn)?;
    Ok(())
}

fn prune_traffic_events_locked(conn: &Connection) -> rusqlite::Result<usize> {
    let cutoff = (Utc::now() - Duration::days(30)).to_rfc3339();
    conn.execute(
        "DELETE FROM traffic_events WHERE created_at < ?1",
        params![cutoff],
    )
}

fn apply_migrations(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        ",
    )?;

    migrate_users_table_if_needed(conn)?;

    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS email_otp_codes (
            id TEXT PRIMARY KEY,
            email TEXT NOT NULL,
            purpose TEXT NOT NULL,
            code_hash TEXT NOT NULL,
            attempts INTEGER NOT NULL DEFAULT 0,
            expires_at TEXT NOT NULL,
            consumed_at TEXT,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_email_otp_lookup
            ON email_otp_codes(email, purpose, created_at);

        CREATE TABLE IF NOT EXISTS user_sync_profiles (
            user_id TEXT PRIMARY KEY,
            preferences_json TEXT NOT NULL DEFAULT '{}',
            history_json TEXT NOT NULL DEFAULT '[]',
            revision INTEGER NOT NULL DEFAULT 1,
            updated_at TEXT NOT NULL,
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE TABLE IF NOT EXISTS user_devices (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            device_name TEXT NOT NULL,
            os_version TEXT NOT NULL DEFAULT '',
            app_version TEXT NOT NULL DEFAULT '',
            last_seen_at TEXT NOT NULL,
            FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
        );

        CREATE INDEX IF NOT EXISTS idx_user_devices_user_id
            ON user_devices(user_id);

        CREATE TABLE IF NOT EXISTS ai_usage_logs (
            id TEXT PRIMARY KEY,
            subject_key TEXT NOT NULL,
            model TEXT NOT NULL,
            prompt_tokens INTEGER NOT NULL DEFAULT 0,
            completion_tokens INTEGER NOT NULL DEFAULT 0,
            status_code INTEGER NOT NULL,
            latency_ms INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_ai_usage_subject_created
            ON ai_usage_logs(subject_key, created_at);
        ",
    )?;

    apply_admin_migrations(conn)
}

fn map_user_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<UserRecord> {
    Ok(UserRecord {
        id: row.get(0)?,
        google_sub: row.get(1)?,
        email: row.get(2)?,
        name: row.get(3)?,
        picture: row.get(4)?,
        plan_tier: row.get(5)?,
        password_hash: row.get(6)?,
        email_verified: row.get::<_, i64>(7)? != 0,
        auth_provider: row.get(8)?,
        created_at: row.get(9)?,
        last_login_at: row.get(10)?,
        is_suspended: row.get::<_, i64>(11)? != 0,
        suspended_reason: row.get(12)?,
        quota_blocked_until: row.get(13)?,
        quota_block_reason: row.get(14)?,
        custom_daily_limit: row.get(15)?,
        quota_reset_at: row.get(16)?,
        quota_reset_date: row.get(17)?,
    })
}

const USER_SELECT_COLS: &str =
    "id, google_sub, email, name, picture, plan_tier, password_hash, email_verified, auth_provider, created_at, last_login_at, is_suspended, suspended_reason, quota_blocked_until, quota_block_reason, custom_daily_limit, quota_reset_at, quota_reset_date";

impl Db {
    pub fn open(path: &str) -> Result<Self, String> {
        let p = Path::new(path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create database directory: {e}"))?;
            }
        }
        let conn = Connection::open(p).map_err(|e| format!("Failed to open SQLite DB: {e}"))?;
        apply_migrations(&conn).map_err(|e| format!("Failed to run DB migrations: {e}"))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("Failed to open in-memory SQLite DB: {e}"))?;
        apply_migrations(&conn).map_err(|e| format!("Failed to run DB migrations: {e}"))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    #[cfg(test)]
    pub fn open_from_connection_migrated(conn: Connection) -> Result<Self, String> {
        apply_migrations(&conn).map_err(|e| format!("Failed to run DB migrations: {e}"))?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Upserts a Google OAuth user with automatic account linking by `LOWER(email)`.
    /// If an Email+Password user already exists with the same email, links `google_sub`
    /// and promotes `auth_provider` to `'both'` with zero duplicates.
    pub fn upsert_google_user(
        &self,
        google_sub: &str,
        email: &str,
        name: &str,
        picture: Option<&str>,
    ) -> Result<UserRecord, String> {
        let clean_email = email.trim().to_ascii_lowercase();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;

        let by_sub: Option<UserRecord> = conn
            .query_row(
                &format!("SELECT {USER_SELECT_COLS} FROM users WHERE google_sub = ?1"),
                params![google_sub],
                map_user_row,
            )
            .optional()
            .map_err(|e| format!("Query user by google_sub error: {e}"))?;

        if let Some(existing) = by_sub {
            conn.execute(
                "UPDATE users
                 SET email = ?2, name = ?3, picture = COALESCE(?4, picture),
                     email_verified = 1, last_login_at = ?5
                 WHERE id = ?1",
                params![existing.id, clean_email, name, picture, now],
            )
            .map_err(|e| format!("Update google user error: {e}"))?;
            return Ok(UserRecord {
                email: clean_email,
                name: name.to_string(),
                picture: picture.map(|s| s.to_string()).or(existing.picture),
                email_verified: true,
                last_login_at: now,
                ..existing
            });
        }

        let by_email: Option<UserRecord> = conn
            .query_row(
                &format!("SELECT {USER_SELECT_COLS} FROM users WHERE LOWER(email) = LOWER(?1)"),
                params![clean_email],
                map_user_row,
            )
            .optional()
            .map_err(|e| format!("Query user by email error: {e}"))?;

        if let Some(existing) = by_email {
            let next_provider = if existing.password_hash.is_some() {
                "both"
            } else {
                "google"
            };
            conn.execute(
                "UPDATE users
                 SET google_sub = ?2, name = ?3, picture = COALESCE(?4, picture),
                     email_verified = 1, auth_provider = ?5, last_login_at = ?6
                 WHERE id = ?1",
                params![existing.id, google_sub, name, picture, next_provider, now],
            )
            .map_err(|e| format!("Link google account error: {e}"))?;
            return Ok(UserRecord {
                google_sub: Some(google_sub.to_string()),
                name: name.to_string(),
                picture: picture.map(|s| s.to_string()).or(existing.picture),
                email_verified: true,
                auth_provider: next_provider.to_string(),
                last_login_at: now,
                ..existing
            });
        }

        let uid = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO users (
                id, google_sub, email, name, picture, plan_tier,
                password_hash, email_verified, auth_provider, created_at, last_login_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, 'free', NULL, 1, 'google', ?6, ?6)",
            params![uid, google_sub, clean_email, name, picture, now],
        )
        .map_err(|e| format!("Insert google user error: {e}"))?;

        Ok(UserRecord {
            id: uid,
            google_sub: Some(google_sub.to_string()),
            email: clean_email,
            name: name.to_string(),
            picture: picture.map(|s| s.to_string()),
            plan_tier: "free".to_string(),
            password_hash: None,
            email_verified: true,
            auth_provider: "google".to_string(),
            created_at: now.clone(),
            last_login_at: now,
            is_suspended: false,
            suspended_reason: None,
            quota_blocked_until: None,
            quota_block_reason: None,
            custom_daily_limit: None,
            quota_reset_at: None,
            quota_reset_date: None,
        })
    }

    pub fn get_user_by_id(&self, user_id: &str) -> Result<Option<UserRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            &format!("SELECT {USER_SELECT_COLS} FROM users WHERE id = ?1"),
            params![user_id],
            map_user_row,
        )
        .optional()
        .map_err(|e| format!("Fetch user error: {e}"))
    }

    pub fn get_user_by_email_lower(&self, email: &str) -> Result<Option<UserRecord>, String> {
        let clean = email.trim().to_ascii_lowercase();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            &format!("SELECT {USER_SELECT_COLS} FROM users WHERE LOWER(email) = LOWER(?1)"),
            params![clean],
            map_user_row,
        )
        .optional()
        .map_err(|e| format!("Fetch user by email error: {e}"))
    }

    pub fn create_email_user(
        &self,
        name: &str,
        email: &str,
        password_hash: &str,
    ) -> Result<UserRecord, String> {
        let uid = Uuid::new_v4().to_string();
        let clean_email = email.trim().to_ascii_lowercase();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO users (
                id, google_sub, email, name, picture, plan_tier,
                password_hash, email_verified, auth_provider, created_at, last_login_at
             ) VALUES (?1, NULL, ?2, ?3, NULL, 'free', ?4, 0, 'email', ?5, ?5)",
            params![uid, clean_email, name.trim(), password_hash, now],
        )
        .map_err(|e| format!("Insert email user error: {e}"))?;

        Ok(UserRecord {
            id: uid,
            google_sub: None,
            email: clean_email,
            name: name.trim().to_string(),
            picture: None,
            plan_tier: "free".to_string(),
            password_hash: Some(password_hash.to_string()),
            email_verified: false,
            auth_provider: "email".to_string(),
            created_at: now.clone(),
            last_login_at: now,
            is_suspended: false,
            suspended_reason: None,
            quota_blocked_until: None,
            quota_block_reason: None,
            custom_daily_limit: None,
            quota_reset_at: None,
            quota_reset_date: None,
        })
    }

    pub fn update_unverified_email_user(
        &self,
        user_id: &str,
        name: &str,
        password_hash: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users SET name = ?2, password_hash = ?3 WHERE id = ?1 AND email_verified = 0",
            params![user_id, name.trim(), password_hash],
        )
        .map_err(|e| format!("Update unverified user error: {e}"))?;
        Ok(())
    }

    pub fn mark_user_verified_and_login(&self, user_id: &str) -> Result<Option<UserRecord>, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users SET email_verified = 1, last_login_at = ?2 WHERE id = ?1",
            params![user_id, now],
        )
        .map_err(|e| format!("Mark user verified error: {e}"))?;
        conn.query_row(
            &format!("SELECT {USER_SELECT_COLS} FROM users WHERE id = ?1"),
            params![user_id],
            map_user_row,
        )
        .optional()
        .map_err(|e| format!("Reload verified user error: {e}"))
    }

    pub fn touch_user_login(&self, user_id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users SET last_login_at = ?2 WHERE id = ?1",
            params![user_id, now],
        )
        .map_err(|e| format!("Touch login error: {e}"))?;
        Ok(())
    }

    pub fn update_user_password_and_verify(
        &self,
        user_id: &str,
        password_hash: &str,
        has_google_sub: bool,
    ) -> Result<(), String> {
        let next_provider = if has_google_sub { "both" } else { "email" };
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users
             SET password_hash = ?2, email_verified = 1, auth_provider = ?3
             WHERE id = ?1",
            params![user_id, password_hash, next_provider],
        )
        .map_err(|e| format!("Update password error: {e}"))?;
        Ok(())
    }

    pub fn invalidate_pending_otps(&self, email: &str, purpose: &str) -> Result<(), String> {
        let clean_email = email.trim().to_ascii_lowercase();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE email_otp_codes SET consumed_at = ?3
             WHERE email = ?1 AND purpose = ?2 AND consumed_at IS NULL",
            params![clean_email, purpose, now],
        )
        .map_err(|e| format!("Invalidate OTP error: {e}"))?;
        Ok(())
    }

    pub fn create_email_otp(
        &self,
        email: &str,
        purpose: &str,
        code_hash: &str,
        ttl_minutes: i64,
    ) -> Result<EmailOtpRecord, String> {
        let id = Uuid::new_v4().to_string();
        let clean_email = email.trim().to_ascii_lowercase();
        let now = Utc::now();
        let created_at = now.to_rfc3339();
        let expires_at = (now + Duration::minutes(ttl_minutes.max(1))).to_rfc3339();
        let prune_before = (now - Duration::hours(24)).to_rfc3339();

        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        // Opportunistic DB hygiene: remove expired OTP records older than 24h
        let _ = conn.execute(
            "DELETE FROM email_otp_codes WHERE expires_at < ?1",
            params![prune_before],
        );

        conn.execute(
            "INSERT INTO email_otp_codes (id, email, purpose, code_hash, attempts, expires_at, consumed_at, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, NULL, ?6)",
            params![id, clean_email, purpose, code_hash, expires_at, created_at],
        )
        .map_err(|e| format!("Insert OTP error: {e}"))?;

        Ok(EmailOtpRecord {
            id,
            email: clean_email,
            purpose: purpose.to_string(),
            code_hash: code_hash.to_string(),
            attempts: 0,
            expires_at,
            consumed_at: None,
            created_at,
        })
    }

    pub fn count_recent_otps_for_email(&self, email: &str, window_minutes: i64) -> Result<i64, String> {
        let clean_email = email.trim().to_ascii_lowercase();
        let cutoff = (Utc::now() - Duration::minutes(window_minutes.max(1))).to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT COUNT(*) FROM email_otp_codes
             WHERE email = ?1 AND created_at >= ?2",
            params![clean_email, cutoff],
            |row| row.get(0),
        )
        .map_err(|e| format!("Count recent OTPs error: {e}"))
    }

    pub fn delete_user_by_id(&self, user_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute("DELETE FROM users WHERE id = ?1", params![user_id])
            .map_err(|e| format!("Delete user error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn get_latest_pending_otp(
        &self,
        email: &str,
        purpose: &str,
    ) -> Result<Option<EmailOtpRecord>, String> {
        let clean_email = email.trim().to_ascii_lowercase();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT id, email, purpose, code_hash, attempts, expires_at, consumed_at, created_at
             FROM email_otp_codes
             WHERE email = ?1 AND purpose = ?2 AND consumed_at IS NULL
             ORDER BY created_at DESC, rowid DESC
             LIMIT 1",
            params![clean_email, purpose],
            |row| {
                Ok(EmailOtpRecord {
                    id: row.get(0)?,
                    email: row.get(1)?,
                    purpose: row.get(2)?,
                    code_hash: row.get(3)?,
                    attempts: row.get(4)?,
                    expires_at: row.get(5)?,
                    consumed_at: row.get(6)?,
                    created_at: row.get(7)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("Get pending OTP error: {e}"))
    }

    pub fn get_latest_otp_created_at(
        &self,
        email: &str,
        purpose: &str,
    ) -> Result<Option<String>, String> {
        let clean_email = email.trim().to_ascii_lowercase();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT created_at FROM email_otp_codes
             WHERE email = ?1 AND purpose = ?2
             ORDER BY created_at DESC, rowid DESC
             LIMIT 1",
            params![clean_email, purpose],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Query OTP cooldown error: {e}"))
    }

    pub fn increment_otp_attempts(&self, otp_id: &str) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE email_otp_codes SET attempts = attempts + 1 WHERE id = ?1",
            params![otp_id],
        )
        .map_err(|e| format!("Increment OTP attempts error: {e}"))?;
        let next: i64 = conn
            .query_row(
                "SELECT attempts FROM email_otp_codes WHERE id = ?1",
                params![otp_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("Read OTP attempts error: {e}"))?;
        Ok(next)
    }

    pub fn consume_otp(&self, otp_id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE email_otp_codes SET consumed_at = ?2 WHERE id = ?1",
            params![otp_id, now],
        )
        .map_err(|e| format!("Consume OTP error: {e}"))?;
        Ok(())
    }

    pub fn upsert_device(
        &self,
        user_id: &str,
        device_id: &str,
        device_name: &str,
        os_version: &str,
        app_version: &str,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO user_devices (id, user_id, device_name, os_version, app_version, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                user_id = excluded.user_id,
                device_name = excluded.device_name,
                os_version = excluded.os_version,
                app_version = excluded.app_version,
                last_seen_at = excluded.last_seen_at",
            params![device_id, user_id, device_name, os_version, app_version, now],
        )
        .map_err(|e| format!("Upsert device error: {e}"))?;
        Ok(())
    }

    pub fn list_devices(&self, user_id: &str) -> Result<Vec<UserDeviceRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, user_id, device_name, os_version, app_version, last_seen_at
                 FROM user_devices WHERE user_id = ?1 ORDER BY last_seen_at DESC",
            )
            .map_err(|e| format!("Prepare devices error: {e}"))?;

        let rows = stmt
            .query_map(params![user_id], |row| {
                Ok(UserDeviceRecord {
                    id: row.get(0)?,
                    user_id: row.get(1)?,
                    device_name: row.get(2)?,
                    os_version: row.get(3)?,
                    app_version: row.get(4)?,
                    last_seen_at: row.get(5)?,
                })
            })
            .map_err(|e| format!("Read devices error: {e}"))?;

        Ok(rows.flatten().collect())
    }

    pub fn delete_device(&self, user_id: &str, device_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "DELETE FROM user_devices WHERE id = ?1 AND user_id = ?2",
                params![device_id, user_id],
            )
            .map_err(|e| format!("Delete device error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn get_sync_profile(&self, user_id: &str) -> Result<Option<SyncProfileRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let row: Option<(String, String, i64, String)> = conn
            .query_row(
                "SELECT preferences_json, history_json, revision, updated_at
                 FROM user_sync_profiles WHERE user_id = ?1",
                params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(|e| format!("Get sync profile error: {e}"))?;

        Ok(row.map(|(prefs_str, hist_str, revision, updated_at)| {
            let preferences = serde_json::from_str::<Value>(&prefs_str).unwrap_or_else(|_| json!({}));
            let history = serde_json::from_str::<Vec<Value>>(&hist_str).unwrap_or_default();
            SyncProfileRecord {
                preferences,
                history,
                revision,
                updated_at,
            }
        }))
    }

    pub fn upsert_sync_profile(
        &self,
        user_id: &str,
        preferences: &Value,
        history: &[Value],
    ) -> Result<(i64, String), String> {
        let now = Utc::now().to_rfc3339();
        let prefs_json =
            serde_json::to_string(preferences).map_err(|e| format!("Serialize prefs error: {e}"))?;
        let capped_history: Vec<&Value> = history.iter().take(50).collect();
        let history_json = serde_json::to_string(&capped_history)
            .map_err(|e| format!("Serialize history error: {e}"))?;

        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let existing_rev: Option<i64> = conn
            .query_row(
                "SELECT revision FROM user_sync_profiles WHERE user_id = ?1",
                params![user_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Check sync revision error: {e}"))?;

        let next_rev = existing_rev.map(|r| r + 1).unwrap_or(1);
        conn.execute(
            "INSERT INTO user_sync_profiles (user_id, preferences_json, history_json, revision, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(user_id) DO UPDATE SET
                preferences_json = excluded.preferences_json,
                history_json = excluded.history_json,
                revision = excluded.revision,
                updated_at = excluded.updated_at",
            params![user_id, prefs_json, history_json, next_rev, now],
        )
        .map_err(|e| format!("Upsert sync profile error: {e}"))?;

        Ok((next_rev, now))
    }

    pub fn get_daily_usage_count(&self, subject_key: &str) -> Result<i64, String> {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let day_prefix = format!("{today}%");
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;

        let reset_at: Option<String> = if let Some(user_id) = subject_key.strip_prefix("user:") {
            conn.query_row(
                "SELECT quota_reset_at, quota_reset_date FROM users WHERE id = ?1",
                params![user_id],
                |row| {
                    let reset_at: Option<String> = row.get(0)?;
                    let reset_date: Option<String> = row.get(1)?;
                    Ok(match (reset_at, reset_date) {
                        (Some(at), Some(date)) if date == today => Some(at),
                        (Some(at), None) if at.starts_with(&today) => Some(at),
                        _ => None,
                    })
                },
            )
            .optional()
            .map_err(|e| format!("Read quota reset error: {e}"))?
            .flatten()
        } else {
            None
        };

        if let Some(reset_at) = reset_at {
            conn.query_row(
                "SELECT COUNT(*) FROM ai_usage_logs
                 WHERE subject_key = ?1 AND created_at LIKE ?2
                   AND status_code >= 200 AND status_code < 400
                   AND COALESCE(quota_exempt, 0) = 0
                   AND created_at > ?3",
                params![subject_key, day_prefix, reset_at],
                |row| row.get(0),
            )
            .map_err(|e| format!("Count usage error: {e}"))
        } else {
            conn.query_row(
                "SELECT COUNT(*) FROM ai_usage_logs
                 WHERE subject_key = ?1 AND created_at LIKE ?2
                   AND status_code >= 200 AND status_code < 400
                   AND COALESCE(quota_exempt, 0) = 0",
                params![subject_key, day_prefix],
                |row| row.get(0),
            )
            .map_err(|e| format!("Count usage error: {e}"))
        }
    }

    pub fn compute_quota(&self, subject_key: &str, daily_limit: i64) -> Result<QuotaStatus, String> {
        let tier = if subject_key.starts_with("user:") {
            "verified"
        } else {
            "guest"
        };
        let used = self.get_daily_usage_count(subject_key)?;
        Ok(QuotaStatus {
            tier: tier.to_string(),
            daily_limit,
            used_today: used,
            remaining_today: (daily_limit - used).max(0),
        })
    }

    pub fn record_ai_usage(
        &self,
        subject_key: &str,
        model: &str,
        prompt_tokens: i64,
        completion_tokens: i64,
        status_code: i64,
        latency_ms: i64,
    ) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO ai_usage_logs (
                id, subject_key, model, prompt_tokens, completion_tokens,
                status_code, latency_ms, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                subject_key,
                model,
                prompt_tokens,
                completion_tokens,
                status_code,
                latency_ms,
                now
            ],
        )
        .map_err(|e| format!("Insert usage log error: {e}"))?;
        Ok(())
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT value FROM system_settings WHERE key = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Read setting error: {e}"))
    }

    pub fn upsert_setting(&self, key: &str, value: &str, updated_by: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO system_settings (key, value, updated_at, updated_by)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET
                value = excluded.value,
                updated_at = excluded.updated_at,
                updated_by = excluded.updated_by",
            params![key, value, now, updated_by],
        )
        .map_err(|e| format!("Upsert setting error: {e}"))?;
        Ok(())
    }

    pub fn runtime_controls(&self, config: &crate::config::AppConfig) -> RuntimeControls {
        let guest_ai_enabled = self
            .get_setting("guest_ai_enabled")
            .ok()
            .flatten()
            .map(|v| v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        let active_ai_model = self
            .get_setting("active_ai_model")
            .ok()
            .flatten()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| config.xkiro_model.clone());
        let guest_daily_limit = self
            .get_setting("guest_daily_limit")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| n >= 0)
            .unwrap_or(config.anon_daily_ai_limit);
        let verified_daily_limit = self
            .get_setting("verified_daily_limit")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| n >= 0)
            .unwrap_or(config.free_daily_ai_limit);
        let anon_ip_daily_limit = self
            .get_setting("anon_ip_daily_limit")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(config.ai_anon_ip_daily_limit);

        RuntimeControls {
            guest_ai_enabled,
            active_ai_model,
            guest_daily_limit,
            verified_daily_limit,
            anon_ip_daily_limit,
        }
    }

    pub fn record_traffic_event(
        &self,
        event_type: &str,
        user_id: Option<&str>,
        device_id: Option<&str>,
        ip: Option<&str>,
        http_status: Option<i64>,
        model: Option<&str>,
        latency_ms: Option<i64>,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO traffic_events (
                event_type, user_id, device_id, ip, http_status, model, latency_ms, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                event_type,
                user_id,
                device_id,
                ip,
                http_status,
                model,
                latency_ms,
                now
            ],
        )
        .map_err(|e| format!("Insert traffic event error: {e}"))?;
        let _ = prune_traffic_events_locked(&conn);
        Ok(())
    }

    pub fn insert_audit_log(
        &self,
        admin_email: &str,
        action: &str,
        target_type: &str,
        target_id: Option<&str>,
        reason: Option<&str>,
        details_json: Option<&str>,
    ) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO admin_audit_logs (
                id, admin_email, action, target_type, target_id, reason, details_json, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                admin_email,
                action,
                target_type,
                target_id,
                reason,
                details_json,
                now
            ],
        )
        .map_err(|e| format!("Insert audit log error: {e}"))?;
        Ok(())
    }

    pub fn active_ip_rule(&self, ip: &str) -> Result<Option<IpRuleRecord>, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let rule = conn
            .query_row(
                "SELECT ip, rule_type, reason, expires_at, created_at, created_by
                 FROM ip_rules WHERE ip = ?1",
                params![ip],
                map_ip_rule_row,
            )
            .optional()
            .map_err(|e| format!("Read IP rule error: {e}"))?;
        Ok(rule.filter(|r| ip_rule_is_active(r, &now)))
    }

    pub fn list_ip_rules(&self) -> Result<Vec<IpRuleRecord>, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT ip, rule_type, reason, expires_at, created_at, created_by
                 FROM ip_rules ORDER BY created_at DESC",
            )
            .map_err(|e| format!("Prepare IP rules error: {e}"))?;
        let rows = stmt
            .query_map([], map_ip_rule_row)
            .map_err(|e| format!("Read IP rules error: {e}"))?;
        Ok(rows
            .flatten()
            .filter(|r| ip_rule_is_active(r, &now))
            .collect())
    }

    pub fn upsert_ip_rule(
        &self,
        ip: &str,
        rule_type: &str,
        reason: Option<&str>,
        expires_at: Option<&str>,
        created_by: &str,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO ip_rules (ip, rule_type, reason, expires_at, created_at, created_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(ip) DO UPDATE SET
                rule_type = excluded.rule_type,
                reason = excluded.reason,
                expires_at = excluded.expires_at,
                created_at = excluded.created_at,
                created_by = excluded.created_by",
            params![ip, rule_type, reason, expires_at, now, created_by],
        )
        .map_err(|e| format!("Upsert IP rule error: {e}"))?;
        Ok(())
    }

    pub fn delete_ip_rule(&self, ip: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute("DELETE FROM ip_rules WHERE ip = ?1", params![ip])
            .map_err(|e| format!("Delete IP rule error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn reset_user_quota_today(&self, user_id: &str) -> Result<i64, String> {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let now = Utc::now().to_rfc3339();
        let subject = format!("user:{user_id}");
        let day_prefix = format!("{today}%");
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let marked = conn
            .execute(
                "UPDATE ai_usage_logs
                 SET quota_exempt = 1
                 WHERE subject_key = ?1 AND created_at LIKE ?2
                   AND status_code >= 200 AND status_code < 400
                   AND COALESCE(quota_exempt, 0) = 0",
                params![subject, day_prefix],
            )
            .map_err(|e| format!("Exempt quota usage error: {e}"))? as i64;
        conn.execute(
            "UPDATE users SET quota_reset_at = ?2, quota_reset_date = ?3 WHERE id = ?1",
            params![user_id, now, today],
        )
        .map_err(|e| format!("Set quota reset timestamp error: {e}"))?;
        Ok(marked)
    }

    pub fn count_analytics_usage_today(&self, subject_key: &str) -> Result<i64, String> {
        let day_prefix = format!("{}%", Utc::now().format("%Y-%m-%d"));
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT COUNT(*) FROM ai_usage_logs
             WHERE subject_key = ?1 AND created_at LIKE ?2
               AND status_code >= 200 AND status_code < 400",
            params![subject_key, day_prefix],
            |row| row.get(0),
        )
        .map_err(|e| format!("Count analytics usage error: {e}"))
    }

    pub fn set_user_suspended(
        &self,
        user_id: &str,
        suspended: bool,
        reason: Option<&str>,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE users SET is_suspended = ?2, suspended_reason = ?3 WHERE id = ?1",
                params![user_id, if suspended { 1 } else { 0 }, reason],
            )
            .map_err(|e| format!("Set suspended error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn set_user_quota_block(
        &self,
        user_id: &str,
        blocked_until: Option<&str>,
        reason: Option<&str>,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE users SET quota_blocked_until = ?2, quota_block_reason = ?3 WHERE id = ?1",
                params![user_id, blocked_until, reason],
            )
            .map_err(|e| format!("Set quota block error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn set_user_custom_quota(
        &self,
        user_id: &str,
        custom_daily_limit: Option<i64>,
        plan_tier: Option<&str>,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = if let Some(tier) = plan_tier {
            conn.execute(
                "UPDATE users SET custom_daily_limit = ?2, plan_tier = ?3 WHERE id = ?1",
                params![user_id, custom_daily_limit, tier],
            )
        } else {
            conn.execute(
                "UPDATE users SET custom_daily_limit = ?2 WHERE id = ?1",
                params![user_id, custom_daily_limit],
            )
        }
        .map_err(|e| format!("Set custom quota error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn force_verify_email(&self, user_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE users SET email_verified = 1 WHERE id = ?1",
                params![user_id],
            )
            .map_err(|e| format!("Force verify email error: {e}"))?;
        Ok(affected > 0)
    }

}

#[derive(Debug, Clone)]
pub struct RuntimeControls {
    pub guest_ai_enabled: bool,
    pub active_ai_model: String,
    pub guest_daily_limit: i64,
    pub verified_daily_limit: i64,
    pub anon_ip_daily_limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpRuleRecord {
    pub ip: String,
    pub rule_type: String,
    pub reason: Option<String>,
    pub expires_at: Option<String>,
    pub created_at: String,
    pub created_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficEventRecord {
    pub id: i64,
    pub event_type: String,
    pub user_id: Option<String>,
    pub device_id: Option<String>,
    pub ip: Option<String>,
    pub http_status: Option<i64>,
    pub model: Option<String>,
    pub latency_ms: Option<i64>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditLogRecord {
    pub id: String,
    pub admin_email: String,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub reason: Option<String>,
    pub details_json: Option<String>,
    pub created_at: String,
}

fn map_ip_rule_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<IpRuleRecord> {
    Ok(IpRuleRecord {
        ip: row.get(0)?,
        rule_type: row.get(1)?,
        reason: row.get(2)?,
        expires_at: row.get(3)?,
        created_at: row.get(4)?,
        created_by: row.get(5)?,
    })
}

fn ip_rule_is_active(rule: &IpRuleRecord, now: &str) -> bool {
    match rule.expires_at.as_deref() {
        None | Some("") => true,
        Some(exp) => exp > now,
    }
}

pub fn quota_block_is_active(blocked_until: Option<&str>) -> bool {
    let Some(until) = blocked_until.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if until.eq_ignore_ascii_case("permanent") {
        return true;
    }
    until > Utc::now().to_rfc3339().as_str()
}

pub fn effective_daily_limit(user: &UserRecord, verified_daily_limit: i64) -> i64 {
    user.custom_daily_limit
        .filter(|&n| n >= 0)
        .unwrap_or(verified_daily_limit)
}

impl Db {
    pub fn list_admin_users(
        &self,
        search: &str,
        filter: &str,
        page: i64,
        limit: i64,
        verified_daily_limit: i64,
    ) -> Result<(Vec<AdminUserRow>, i64), String> {
        let page = page.max(1);
        let limit = limit.clamp(1, 100);
        let offset = (page - 1) * limit;
        let like = format!("%{}%", search.trim().to_ascii_lowercase());
        let now = Utc::now().to_rfc3339();
        let today_prefix = format!("{}%", Utc::now().format("%Y-%m-%d"));

        let filter_sql = match filter {
            "verified" => "AND u.email_verified = 1",
            "unverified" => "AND u.email_verified = 0",
            "quota_blocked" => {
                "AND u.quota_blocked_until IS NOT NULL AND (LOWER(u.quota_blocked_until) = 'permanent' OR u.quota_blocked_until > ?2)"
            }
            "suspended" => "AND u.is_suspended = 1",
            "custom_quota" => "AND u.custom_daily_limit IS NOT NULL",
            _ => "",
        };

        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let count_sql = format!(
            "SELECT COUNT(*) FROM users u
             WHERE (?1 = '%%' OR LOWER(u.email) LIKE ?1 OR LOWER(u.name) LIKE ?1)
             {filter_sql}"
        );
        let list_filter_sql = match filter {
            "quota_blocked" => {
                "AND u.quota_blocked_until IS NOT NULL AND (LOWER(u.quota_blocked_until) = 'permanent' OR u.quota_blocked_until > ?4)"
            }
            other => match other {
                "verified" => "AND u.email_verified = 1",
                "unverified" => "AND u.email_verified = 0",
                "suspended" => "AND u.is_suspended = 1",
                "custom_quota" => "AND u.custom_daily_limit IS NOT NULL",
                _ => "",
            },
        };

        let total: i64 = if filter == "quota_blocked" {
            conn.query_row(&count_sql, params![like, now], |row| row.get(0))
        } else {
            conn.query_row(&count_sql, params![like], |row| row.get(0))
        }
        .map_err(|e| format!("Count admin users error: {e}"))?;

        let list_sql = format!(
            "SELECT {USER_SELECT_COLS},
                    (SELECT COUNT(*) FROM user_devices d WHERE d.user_id = u.id) AS device_count
             FROM users u
             WHERE (?1 = '%%' OR LOWER(u.email) LIKE ?1 OR LOWER(u.name) LIKE ?1)
             {list_filter_sql}
             ORDER BY u.created_at DESC
             LIMIT ?2 OFFSET ?3"
        );

        let mut stmt = conn
            .prepare(&list_sql)
            .map_err(|e| format!("Prepare admin users error: {e}"))?;

        let map_row = |row: &rusqlite::Row<'_>| -> rusqlite::Result<(UserRecord, i64)> {
            Ok((map_user_row(row)?, row.get(18)?))
        };

        let rows: Vec<(UserRecord, i64)> = if filter == "quota_blocked" {
            stmt.query_map(params![like, limit, offset, now], map_row)
                .map_err(|e| format!("Query admin users error: {e}"))?
                .flatten()
                .collect()
        } else {
            stmt.query_map(params![like, limit, offset], map_row)
                .map_err(|e| format!("Query admin users error: {e}"))?
                .flatten()
                .collect()
        };
        drop(stmt);

        let mut out = Vec::with_capacity(rows.len());
        for (user, device_count) in rows {
            let subject = format!("user:{}", user.id);
            let used_today: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE subject_key = ?1 AND created_at LIKE ?2
                       AND status_code >= 200 AND status_code < 400
                       AND COALESCE(quota_exempt, 0) = 0
                       AND (?3 IS NULL OR created_at > ?3)",
                    params![
                        subject,
                        today_prefix,
                        user.quota_reset_at.as_ref().filter(|_| {
                            user.quota_reset_date.as_deref()
                                == Some(Utc::now().format("%Y-%m-%d").to_string().as_str())
                                || user
                                    .quota_reset_at
                                    .as_deref()
                                    .map(|s| s.starts_with(&Utc::now().format("%Y-%m-%d").to_string()))
                                    .unwrap_or(false)
                        })
                    ],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            out.push(AdminUserRow {
                effective_daily_limit: effective_daily_limit(&user, verified_daily_limit),
                used_today,
                device_count,
                user,
            });
        }
        Ok((out, total))
    }

    pub fn recent_traffic_for_user(
        &self,
        user_id: &str,
        limit: i64,
    ) -> Result<Vec<TrafficEventRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, event_type, user_id, device_id, ip, http_status, model, latency_ms, created_at
                 FROM traffic_events WHERE user_id = ?1
                 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )
            .map_err(|e| format!("Prepare user traffic error: {e}"))?;
        let rows = stmt
            .query_map(params![user_id, limit], map_traffic_row)
            .map_err(|e| format!("Read user traffic error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn audit_logs_for_target(
        &self,
        target_id: &str,
        limit: i64,
    ) -> Result<Vec<AuditLogRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, admin_email, action, target_type, target_id, reason, details_json, created_at
                 FROM admin_audit_logs WHERE target_id = ?1
                 ORDER BY created_at DESC LIMIT ?2",
            )
            .map_err(|e| format!("Prepare target audit error: {e}"))?;
        let rows = stmt
            .query_map(params![target_id, limit], map_audit_row)
            .map_err(|e| format!("Read target audit error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn list_audit_logs(
        &self,
        action: Option<&str>,
        page: i64,
        limit: i64,
    ) -> Result<(Vec<AuditLogRecord>, i64), String> {
        let page = page.max(1);
        let limit = limit.clamp(1, 200);
        let offset = (page - 1) * limit;
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let (total, rows) = if let Some(action) = action.filter(|s| !s.is_empty()) {
            let total: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM admin_audit_logs WHERE action = ?1",
                    params![action],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Count audit logs error: {e}"))?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, admin_email, action, target_type, target_id, reason, details_json, created_at
                     FROM admin_audit_logs WHERE action = ?1
                     ORDER BY created_at DESC LIMIT ?2 OFFSET ?3",
                )
                .map_err(|e| format!("Prepare audit logs error: {e}"))?;
            let rows = stmt
                .query_map(params![action, limit, offset], map_audit_row)
                .map_err(|e| format!("Read audit logs error: {e}"))?
                .flatten()
                .collect::<Vec<_>>();
            (total, rows)
        } else {
            let total: i64 = conn
                .query_row("SELECT COUNT(*) FROM admin_audit_logs", [], |row| row.get(0))
                .map_err(|e| format!("Count audit logs error: {e}"))?;
            let mut stmt = conn
                .prepare(
                    "SELECT id, admin_email, action, target_type, target_id, reason, details_json, created_at
                     FROM admin_audit_logs
                     ORDER BY created_at DESC LIMIT ?1 OFFSET ?2",
                )
                .map_err(|e| format!("Prepare audit logs error: {e}"))?;
            let rows = stmt
                .query_map(params![limit, offset], map_audit_row)
                .map_err(|e| format!("Read audit logs error: {e}"))?
                .flatten()
                .collect::<Vec<_>>();
            (total, rows)
        };
        Ok((rows, total))
    }

    pub fn top_ai_subjects_today(
        &self,
        prefix: &str,
        limit: i64,
    ) -> Result<Vec<(String, i64)>, String> {
        let day_prefix = format!("{}%", Utc::now().format("%Y-%m-%d"));
        let like = format!("{prefix}%");
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT subject_key, COUNT(*) AS cnt FROM ai_usage_logs
                 WHERE subject_key LIKE ?1 AND created_at LIKE ?2
                   AND status_code >= 200 AND status_code < 400
                 GROUP BY subject_key
                 ORDER BY cnt DESC
                 LIMIT ?3",
            )
            .map_err(|e| format!("Prepare top subjects error: {e}"))?;
        let rows = stmt
            .query_map(params![like, day_prefix, limit], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("Read top subjects error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn top_rate_limited_ips(&self, limit: i64) -> Result<Vec<(String, i64)>, String> {
        let cutoff = (Utc::now() - Duration::hours(24)).to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT ip, COUNT(*) AS cnt FROM traffic_events
                 WHERE ip IS NOT NULL AND created_at >= ?1
                   AND event_type IN ('ai_429', 'auth_fail')
                 GROUP BY ip
                 ORDER BY cnt DESC
                 LIMIT ?2",
            )
            .map_err(|e| format!("Prepare top rate-limited IPs error: {e}"))?;
        let rows = stmt
            .query_map(params![cutoff, limit], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })
            .map_err(|e| format!("Read top rate-limited IPs error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn list_all_devices_recent(&self, limit: i64) -> Result<Vec<AdminDeviceRow>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT d.id, d.user_id, d.device_name, d.os_version, d.app_version, d.last_seen_at,
                        u.email, u.name
                 FROM user_devices d
                 LEFT JOIN users u ON u.id = d.user_id
                 ORDER BY d.last_seen_at DESC
                 LIMIT ?1",
            )
            .map_err(|e| format!("Prepare recent devices error: {e}"))?;
        let rows = stmt
            .query_map(params![limit], |row| {
                Ok(AdminDeviceRow {
                    id: row.get(0)?,
                    user_id: row.get(1)?,
                    device_name: row.get(2)?,
                    os_version: row.get(3)?,
                    app_version: row.get(4)?,
                    last_seen_at: row.get(5)?,
                    owner_email: row.get(6)?,
                    owner_name: row.get(7)?,
                })
            })
            .map_err(|e| format!("Read recent devices error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn device_version_and_os_counts(&self) -> Result<(Vec<(String, i64)>, Vec<(String, String, i64)>, i64), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM user_devices", [], |row| row.get(0))
            .map_err(|e| format!("Count devices error: {e}"))?;

        let mut vstmt = conn
            .prepare(
                "SELECT COALESCE(NULLIF(app_version, ''), 'unknown') AS v, COUNT(*)
                 FROM user_devices GROUP BY v ORDER BY COUNT(*) DESC",
            )
            .map_err(|e| format!("Prepare version adoption error: {e}"))?;
        let versions = vstmt
            .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
            .map_err(|e| format!("Read version adoption error: {e}"))?
            .flatten()
            .collect();

        let mut ostmt = conn
            .prepare("SELECT os_version FROM user_devices")
            .map_err(|e| format!("Prepare OS breakdown error: {e}"))?;
        let os_rows = ostmt
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(|e| format!("Read OS breakdown error: {e}"))?;
        let mut buckets: std::collections::BTreeMap<(String, String), i64> =
            std::collections::BTreeMap::new();
        for os in os_rows.flatten() {
            let (family, version) = split_os_family(&os);
            *buckets.entry((family, version)).or_insert(0) += 1;
        }
        let os = buckets
            .into_iter()
            .map(|((family, version), count)| (family, version, count))
            .collect();
        Ok((versions, os, total))
    }

    pub fn overview_counts(&self) -> Result<OverviewCounts, String> {
        let now = Utc::now();
        let today_prefix = format!("{}%", now.format("%Y-%m-%d"));
        let day_ago = (now - Duration::hours(24)).to_rfc3339();
        let week_ago = (now - Duration::days(7)).to_rfc3339();
        let rfc_now = now.to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;

        let q = |sql: &str| -> Result<i64, String> {
            conn.query_row(sql, [], |row| row.get(0))
                .map_err(|e| format!("Overview count error: {e}"))
        };

        Ok(OverviewCounts {
            total_users: q("SELECT COUNT(*) FROM users")?,
            verified_users: q("SELECT COUNT(*) FROM users WHERE email_verified = 1")?,
            unverified_users: q("SELECT COUNT(*) FROM users WHERE email_verified = 0")?,
            suspended_users: q("SELECT COUNT(*) FROM users WHERE is_suspended = 1")?,
            quota_blocked_users: conn
                .query_row(
                    "SELECT COUNT(*) FROM users
                     WHERE quota_blocked_until IS NOT NULL
                       AND (LOWER(quota_blocked_until) = 'permanent' OR quota_blocked_until > ?1)",
                    params![rfc_now],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview quota blocked error: {e}"))?,
            custom_quota_users: q("SELECT COUNT(*) FROM users WHERE custom_daily_limit IS NOT NULL")?,
            active_users_24h: conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE last_login_at >= ?1",
                    params![day_ago],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview active 24h error: {e}"))?,
            active_users_7d: conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE last_login_at >= ?1",
                    params![week_ago],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview active 7d error: {e}"))?,
            total_devices: q("SELECT COUNT(*) FROM user_devices")?,
            ai_requests_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview AI today error: {e}"))?,
            ai_verified_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400
                       AND subject_key LIKE 'user:%'",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview AI verified today error: {e}"))?,
            ai_guest_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400
                       AND subject_key LIKE 'anon:%'",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview AI guest today error: {e}"))?,
            ai_errors_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events
                     WHERE created_at LIKE ?1 AND event_type IN ('ai_5xx', 'ai_blocked')",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview AI errors today error: {e}"))?,
            rate_limit_hits_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events
                     WHERE created_at LIKE ?1 AND event_type = 'ai_429'",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview 429 today error: {e}"))?,
            otp_sent_today: conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events
                     WHERE created_at LIKE ?1 AND event_type = 'otp_sent'",
                    params![today_prefix],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview OTP today error: {e}"))?,
            otp_sent_last_7d: conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events
                     WHERE created_at >= ?1 AND event_type = 'otp_sent'",
                    params![week_ago],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Overview OTP 7d error: {e}"))?,
            total_audit_logs: q("SELECT COUNT(*) FROM admin_audit_logs")?,
            total_traffic_events: q("SELECT COUNT(*) FROM traffic_events")?,
        })
    }

    pub fn overview_trends(&self, days: i64) -> Result<Vec<TrendDay>, String> {
        let days = if days >= 30 { 30 } else { 7 };
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut out = Vec::new();
        for i in (0..days).rev() {
            let date = (Utc::now() - Duration::days(i)).format("%Y-%m-%d").to_string();
            let prefix = format!("{date}%");
            let signups: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE created_at LIKE ?1",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let ai_requests: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let ai_verified: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400
                       AND subject_key LIKE 'user:%'",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let ai_guest: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM ai_usage_logs
                     WHERE created_at LIKE ?1 AND status_code >= 200 AND status_code < 400
                       AND subject_key LIKE 'anon:%'",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let errors_429: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events WHERE created_at LIKE ?1 AND event_type = 'ai_429'",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let errors_5xx: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events WHERE created_at LIKE ?1 AND event_type = 'ai_5xx'",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            let otp_sent: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM traffic_events WHERE created_at LIKE ?1 AND event_type = 'otp_sent'",
                    params![prefix],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            out.push(TrendDay {
                date,
                signups,
                ai_requests,
                ai_verified,
                ai_guest,
                errors_429,
                errors_5xx,
                otp_sent,
            });
        }
        Ok(out)
    }
}

#[derive(Debug, Clone)]
pub struct AdminUserRow {
    pub user: UserRecord,
    pub used_today: i64,
    pub device_count: i64,
    pub effective_daily_limit: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminDeviceRow {
    pub id: String,
    pub user_id: String,
    pub device_name: String,
    pub os_version: String,
    pub app_version: String,
    pub last_seen_at: String,
    pub owner_email: Option<String>,
    pub owner_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OverviewCounts {
    pub total_users: i64,
    pub verified_users: i64,
    pub unverified_users: i64,
    pub suspended_users: i64,
    pub quota_blocked_users: i64,
    pub custom_quota_users: i64,
    pub active_users_24h: i64,
    pub active_users_7d: i64,
    pub total_devices: i64,
    pub ai_requests_today: i64,
    pub ai_verified_today: i64,
    pub ai_guest_today: i64,
    pub ai_errors_today: i64,
    pub rate_limit_hits_today: i64,
    pub otp_sent_today: i64,
    pub otp_sent_last_7d: i64,
    pub total_audit_logs: i64,
    pub total_traffic_events: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendDay {
    pub date: String,
    pub signups: i64,
    pub ai_requests: i64,
    pub ai_verified: i64,
    pub ai_guest: i64,
    pub errors_429: i64,
    pub errors_5xx: i64,
    pub otp_sent: i64,
}

fn map_traffic_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrafficEventRecord> {
    Ok(TrafficEventRecord {
        id: row.get(0)?,
        event_type: row.get(1)?,
        user_id: row.get(2)?,
        device_id: row.get(3)?,
        ip: row.get(4)?,
        http_status: row.get(5)?,
        model: row.get(6)?,
        latency_ms: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_audit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditLogRecord> {
    Ok(AuditLogRecord {
        id: row.get(0)?,
        admin_email: row.get(1)?,
        action: row.get(2)?,
        target_type: row.get(3)?,
        target_id: row.get(4)?,
        reason: row.get(5)?,
        details_json: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn split_os_family(os_version: &str) -> (String, String) {
    let raw = os_version.trim();
    if raw.is_empty() {
        return ("unknown".to_string(), "unknown".to_string());
    }
    let lower = raw.to_ascii_lowercase();
    let family = if lower.contains("windows") {
        "windows"
    } else if lower.contains("mac") || lower.contains("darwin") {
        "macos"
    } else if lower.contains("linux") {
        "linux"
    } else {
        "other"
    };
    (family.to_string(), raw.to_string())
}
