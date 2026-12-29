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
    )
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
    })
}

const USER_SELECT_COLS: &str =
    "id, google_sub, email, name, picture, plan_tier, password_hash, email_verified, auth_provider, created_at, last_login_at";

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
        let day_prefix = format!("{}%", Utc::now().format("%Y-%m-%d"));
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT COUNT(*) FROM ai_usage_logs
             WHERE subject_key = ?1 AND created_at LIKE ?2 AND status_code >= 200 AND status_code < 400",
            params![subject_key, day_prefix],
            |row| row.get(0),
        )
        .map_err(|e| format!("Count usage error: {e}"))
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
}
