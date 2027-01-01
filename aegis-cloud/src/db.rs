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
    // JWTs issued before this Unix timestamp are rejected (password reset signs every session out).
    ensure_column(conn, "users", "sessions_valid_after", "INTEGER NOT NULL DEFAULT 0")?;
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
    apply_ai_gateway_migrations(conn)?;
    Ok(())
}

fn apply_ai_gateway_migrations(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS ai_providers (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            adapter_type TEXT NOT NULL,
            base_url TEXT NOT NULL,
            api_key_encrypted TEXT NOT NULL,
            api_key_hint TEXT NOT NULL,
            custom_headers_json TEXT,
            enabled INTEGER NOT NULL DEFAULT 1,
            priority INTEGER NOT NULL DEFAULT 100,
            weight INTEGER NOT NULL DEFAULT 100,
            health_status TEXT NOT NULL DEFAULT 'unknown',
            last_latency_ms INTEGER,
            last_error TEXT,
            consecutive_failures INTEGER NOT NULL DEFAULT 0,
            cooldown_until TEXT,
            last_checked_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS ai_models (
            id TEXT PRIMARY KEY,
            provider_id TEXT NOT NULL REFERENCES ai_providers(id) ON DELETE CASCADE,
            remote_model_id TEXT NOT NULL,
            display_name TEXT NOT NULL,
            owned_by TEXT,
            context_window INTEGER,
            supports_vision INTEGER NOT NULL DEFAULT 0,
            supports_tools INTEGER NOT NULL DEFAULT 1,
            enabled INTEGER NOT NULL DEFAULT 1,
            probe_status TEXT NOT NULL DEFAULT 'untested',
            last_probe_latency_ms INTEGER,
            last_probe_error TEXT,
            last_checked_at TEXT,
            created_at TEXT NOT NULL,
            UNIQUE(provider_id, remote_model_id)
        );

        CREATE TABLE IF NOT EXISTS ai_route_targets (
            id TEXT PRIMARY KEY,
            route_name TEXT NOT NULL DEFAULT 'aegis-auto',
            provider_id TEXT NOT NULL REFERENCES ai_providers(id) ON DELETE CASCADE,
            model_id TEXT NOT NULL REFERENCES ai_models(id) ON DELETE CASCADE,
            priority INTEGER NOT NULL DEFAULT 100,
            weight INTEGER NOT NULL DEFAULT 100,
            enabled INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL,
            UNIQUE(route_name, model_id)
        );

        CREATE TABLE IF NOT EXISTS client_attestations (
            device_id TEXT PRIMARY KEY,
            secret_encrypted TEXT NOT NULL,
            app_version TEXT,
            os_info TEXT,
            revoked INTEGER NOT NULL DEFAULT 0,
            revoked_reason TEXT,
            first_seen_at TEXT NOT NULL,
            last_seen_at TEXT NOT NULL,
            request_count INTEGER NOT NULL DEFAULT 0
        );

        CREATE INDEX IF NOT EXISTS idx_ai_models_provider
            ON ai_models(provider_id);
        CREATE INDEX IF NOT EXISTS idx_ai_route_targets_route
            ON ai_route_targets(route_name, enabled);

        INSERT OR IGNORE INTO system_settings (key, value, updated_at, updated_by)
        VALUES
            ('auto_routing_strategy', 'failover', datetime('now'), 'system'),
            ('ai_gateway_enabled', 'true', datetime('now'), 'system'),
            ('circuit_breaker_threshold', '3', datetime('now'), 'system'),
            ('circuit_breaker_cooldown_secs', '120', datetime('now'), 'system');

        -- Client attestation is permanently strict; the old toggle no longer exists.
        DELETE FROM system_settings WHERE key = 'strict_client_signing';
        ",
    )
}

fn prune_traffic_events_locked(conn: &Connection) -> rusqlite::Result<usize> {
    let cutoff = (Utc::now() - Duration::days(30)).to_rfc3339();
    conn.execute(
        "DELETE FROM traffic_events WHERE created_at < ?1",
        params![cutoff],
    )
}

/// The database holds account and provider data; only the service user may read it.
fn restrict_db_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for suffix in ["", "-wal", "-shm"] {
            let file = if suffix.is_empty() {
                path.to_path_buf()
            } else {
                let mut name = path.as_os_str().to_os_string();
                name.push(suffix);
                std::path::PathBuf::from(name)
            };
            if file.exists() {
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
            }
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn apply_migrations(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 5000;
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

    apply_admin_migrations(conn)?;
    apply_relay_migrations(conn)
}

fn apply_relay_migrations(conn: &Connection) -> rusqlite::Result<()> {
    ensure_column(
        conn,
        "user_devices",
        "device_type",
        "TEXT NOT NULL DEFAULT 'desktop_windows'",
    )?;
    ensure_column(conn, "user_devices", "os_info", "TEXT")?;
    ensure_column(conn, "user_devices", "public_key_x25519", "TEXT")?;
    ensure_column(
        conn,
        "user_devices",
        "cloud_remote_enabled",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        conn,
        "user_devices",
        "allow_remote_control",
        "INTEGER NOT NULL DEFAULT 0",
    )?;
    ensure_column(
        conn,
        "user_devices",
        "created_at",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    conn.execute(
        "UPDATE user_devices SET created_at = last_seen_at WHERE created_at = '' OR created_at IS NULL",
        [],
    )?;
    conn.execute(
        "UPDATE user_devices SET os_info = os_version WHERE os_info IS NULL OR os_info = ''",
        [],
    )?;
    ensure_column(
        conn,
        "client_attestations",
        "platform",
        "TEXT NOT NULL DEFAULT 'windows'",
    )?;

    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS relay_pairings (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            desktop_device_id TEXT NOT NULL REFERENCES user_devices(id) ON DELETE CASCADE,
            mobile_device_id TEXT NOT NULL REFERENCES user_devices(id) ON DELETE CASCADE,
            desktop_public_key TEXT NOT NULL,
            mobile_public_key TEXT NOT NULL,
            created_at TEXT NOT NULL,
            revoked_at TEXT,
            UNIQUE(desktop_device_id, mobile_device_id)
        );
        CREATE INDEX IF NOT EXISTS idx_relay_pairings_user
            ON relay_pairings(user_id, revoked_at);

        CREATE TABLE IF NOT EXISTS relay_pair_codes (
            code TEXT PRIMARY KEY,
            user_id TEXT NOT NULL,
            desktop_device_id TEXT NOT NULL,
            desktop_public_key TEXT NOT NULL,
            expires_at TEXT NOT NULL,
            used_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_relay_pair_codes_user
            ON relay_pair_codes(user_id, expires_at);

        CREATE TABLE IF NOT EXISTS chat_sessions (
            id TEXT PRIMARY KEY,
            user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            title_encrypted TEXT NOT NULL,
            target_device_id TEXT,
            status TEXT NOT NULL DEFAULT 'idle',
            pending_task_encrypted TEXT,
            origin_device_id TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            deleted_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_chat_sessions_user_updated
            ON chat_sessions(user_id, updated_at);

        CREATE TABLE IF NOT EXISTS chat_messages (
            id TEXT PRIMARY KEY,
            session_id TEXT NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
            user_id TEXT NOT NULL,
            role TEXT NOT NULL,
            content_encrypted TEXT NOT NULL,
            metadata_encrypted TEXT,
            origin_device_id TEXT,
            seq INTEGER NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_chat_messages_session_seq
            ON chat_messages(session_id, seq);

        INSERT OR IGNORE INTO system_settings (key, value, updated_at, updated_by)
        VALUES ('cloud_relay_enabled', 'true', datetime('now'), 'system');
        ",
    )?;
    Ok(())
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
        restrict_db_file_permissions(p);
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Drops traffic events older than the 30-day retention window.
    pub fn prune_traffic_events(&self) -> Result<usize, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        prune_traffic_events_locked(&conn).map_err(|e| format!("Prune traffic error: {e}"))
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
            // An unverified password account may have been pre-created by someone else. Google has
            // proven the real owner, so that unproven password is discarded.
            let drop_password = !existing.email_verified && existing.password_hash.is_some();
            let next_provider = if drop_password { "google" } else { next_provider };
            conn.execute(
                "UPDATE users
                 SET google_sub = ?2, name = ?3, picture = COALESCE(?4, picture),
                     email_verified = 1, auth_provider = ?5, last_login_at = ?6,
                     password_hash = CASE WHEN ?7 THEN NULL ELSE password_hash END
                 WHERE id = ?1",
                params![existing.id, google_sub, name, picture, next_provider, now, drop_password],
            )
            .map_err(|e| format!("Link google account error: {e}"))?;
            return Ok(UserRecord {
                google_sub: Some(google_sub.to_string()),
                name: name.to_string(),
                picture: picture.map(|s| s.to_string()).or(existing.picture),
                email_verified: true,
                auth_provider: next_provider.to_string(),
                last_login_at: now,
                password_hash: if drop_password { None } else { existing.password_hash.clone() },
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

    /// Re-registering an unverified email never replaces the stored password: whoever controls the
    /// inbox proves ownership with the OTP, and a stranger cannot lock the real owner out.
    pub fn update_unverified_email_user(&self, user_id: &str, name: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users SET name = ?2 WHERE id = ?1 AND email_verified = 0",
            params![user_id, name.trim()],
        )
        .map_err(|e| format!("Update unverified user error: {e}"))?;
        Ok(())
    }

    pub fn sessions_valid_after(&self, user_id: &str) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT sessions_valid_after FROM users WHERE id = ?1",
            params![user_id],
            |row| row.get(0),
        )
        .optional()
        .map(|v| v.unwrap_or(i64::MAX))
        .map_err(|e| format!("Read session cutoff error: {e}"))
    }

    /// Signs out every existing session of this user.
    pub fn invalidate_user_sessions(&self, user_id: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE users SET sessions_valid_after = ?2 WHERE id = ?1",
            params![user_id, Utc::now().timestamp()],
        )
        .map_err(|e| format!("Invalidate sessions error: {e}"))?;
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
                device_name = excluded.device_name,
                os_version = excluded.os_version,
                app_version = excluded.app_version,
                last_seen_at = excluded.last_seen_at
             WHERE user_devices.user_id = excluded.user_id",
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

    /// Writes every setting plus its audit row in one transaction: either all of it is live, or none.
    pub fn apply_settings_with_audit(
        &self,
        changes: &[(&str, String)],
        admin_email: &str,
        action: &str,
        reason: Option<&str>,
        details_json: &str,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Begin settings tx error: {e}"))?;
        for (key, value) in changes {
            tx.execute(
                "INSERT INTO system_settings (key, value, updated_at, updated_by)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(key) DO UPDATE SET
                    value = excluded.value,
                    updated_at = excluded.updated_at,
                    updated_by = excluded.updated_by",
                params![key, value, now, admin_email],
            )
            .map_err(|e| format!("Upsert setting error: {e}"))?;
        }
        tx.execute(
            "INSERT INTO admin_audit_logs (
                id, admin_email, action, target_type, target_id, reason, details_json, created_at
             ) VALUES (?1, ?2, ?3, 'settings', NULL, ?4, ?5, ?6)",
            params![
                Uuid::new_v4().to_string(),
                admin_email,
                action,
                reason,
                details_json,
                now
            ],
        )
        .map_err(|e| format!("Insert audit log error: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Commit settings tx error: {e}"))
    }

    /// Kill-switches default to ON when never set, but fail closed if SQLite cannot be read.
    fn switch_enabled(&self, key: &str) -> bool {
        match self.get_setting(key) {
            Ok(Some(v)) => v.trim().eq_ignore_ascii_case("true"),
            Ok(None) => true,
            Err(e) => {
                tracing::error!("Cannot read kill-switch {key}, treating it as OFF: {e}");
                false
            }
        }
    }

    pub fn runtime_controls(&self, config: &crate::config::AppConfig) -> RuntimeControls {
        let ai_gateway_enabled = self.switch_enabled("ai_gateway_enabled");
        let guest_ai_enabled = self.switch_enabled("guest_ai_enabled");
        let active_ai_model = self
            .get_setting("active_ai_model")
            .ok()
            .flatten()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_default();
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
        let auto_routing_strategy = self
            .get_setting("auto_routing_strategy")
            .ok()
            .flatten()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| v == "weighted" || v == "failover")
            .unwrap_or_else(|| "failover".to_string());
        let circuit_breaker_threshold = self
            .get_setting("circuit_breaker_threshold")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(3);
        let circuit_breaker_cooldown_secs = self
            .get_setting("circuit_breaker_cooldown_secs")
            .ok()
            .flatten()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(120);

        RuntimeControls {
            ai_gateway_enabled,
            guest_ai_enabled,
            active_ai_model,
            guest_daily_limit,
            verified_daily_limit,
            anon_ip_daily_limit,
            auto_routing_strategy,
            circuit_breaker_threshold,
            circuit_breaker_cooldown_secs,
            cloud_relay_enabled: self.switch_enabled("cloud_relay_enabled"),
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
    pub ai_gateway_enabled: bool,
    pub guest_ai_enabled: bool,
    pub active_ai_model: String,
    pub guest_daily_limit: i64,
    pub verified_daily_limit: i64,
    pub anon_ip_daily_limit: u32,
    pub auto_routing_strategy: String,
    pub circuit_breaker_threshold: u32,
    pub circuit_breaker_cooldown_secs: u64,
    pub cloud_relay_enabled: bool,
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

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderRecord {
    pub id: String,
    pub name: String,
    pub adapter_type: String,
    pub base_url: String,
    #[serde(skip_serializing)]
    pub api_key_encrypted: String,
    pub api_key_hint: String,
    pub custom_headers_json: Option<String>,
    pub enabled: bool,
    pub priority: i64,
    pub weight: i64,
    pub health_status: String,
    pub last_latency_ms: Option<i64>,
    pub last_error: Option<String>,
    pub consecutive_failures: i64,
    pub cooldown_until: Option<String>,
    pub last_checked_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiModelRecord {
    pub id: String,
    pub provider_id: String,
    pub remote_model_id: String,
    pub display_name: String,
    pub owned_by: Option<String>,
    pub context_window: Option<i64>,
    pub supports_vision: bool,
    pub supports_tools: bool,
    pub enabled: bool,
    pub probe_status: String,
    pub last_probe_latency_ms: Option<i64>,
    pub last_probe_error: Option<String>,
    pub last_checked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct AiRouteTarget {
    pub id: String,
    pub route_name: String,
    pub provider_id: String,
    pub model_id: String,
    pub priority: i64,
    pub weight: i64,
    pub enabled: bool,
    pub provider_name: String,
    pub adapter_type: String,
    pub base_url: String,
    pub api_key_encrypted: String,
    pub custom_headers_json: Option<String>,
    pub remote_model_id: String,
    pub display_name: String,
    pub provider_priority: i64,
    pub health_status: String,
    pub cooldown_until: Option<String>,
    pub consecutive_failures: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientAttestationRecord {
    pub device_id: String,
    #[serde(skip_serializing)]
    pub secret_encrypted: String,
    pub app_version: Option<String>,
    pub os_info: Option<String>,
    pub platform: String,
    pub revoked: bool,
    pub revoked_reason: Option<String>,
    pub first_seen_at: String,
    pub last_seen_at: String,
    pub request_count: i64,
}

fn map_provider_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiProviderRecord> {
    Ok(AiProviderRecord {
        id: row.get(0)?,
        name: row.get(1)?,
        adapter_type: row.get(2)?,
        base_url: row.get(3)?,
        api_key_encrypted: row.get(4)?,
        api_key_hint: row.get(5)?,
        custom_headers_json: row.get(6)?,
        enabled: row.get::<_, i64>(7)? != 0,
        priority: row.get(8)?,
        weight: row.get(9)?,
        health_status: row.get(10)?,
        last_latency_ms: row.get(11)?,
        last_error: row.get(12)?,
        consecutive_failures: row.get(13)?,
        cooldown_until: row.get(14)?,
        last_checked_at: row.get(15)?,
        created_at: row.get(16)?,
        updated_at: row.get(17)?,
    })
}

const PROVIDER_COLS: &str = "id, name, adapter_type, base_url, api_key_encrypted, api_key_hint, custom_headers_json, enabled, priority, weight, health_status, last_latency_ms, last_error, consecutive_failures, cooldown_until, last_checked_at, created_at, updated_at";

fn map_model_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AiModelRecord> {
    Ok(AiModelRecord {
        id: row.get(0)?,
        provider_id: row.get(1)?,
        remote_model_id: row.get(2)?,
        display_name: row.get(3)?,
        owned_by: row.get(4)?,
        context_window: row.get(5)?,
        supports_vision: row.get::<_, i64>(6)? != 0,
        supports_tools: row.get::<_, i64>(7)? != 0,
        enabled: row.get::<_, i64>(8)? != 0,
        probe_status: row.get(9)?,
        last_probe_latency_ms: row.get(10)?,
        last_probe_error: row.get(11)?,
        last_checked_at: row.get(12)?,
        created_at: row.get(13)?,
    })
}

const MODEL_COLS: &str = "id, provider_id, remote_model_id, display_name, owned_by, context_window, supports_vision, supports_tools, enabled, probe_status, last_probe_latency_ms, last_probe_error, last_checked_at, created_at";

impl Db {
    pub fn count_ai_providers(&self) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row("SELECT COUNT(*) FROM ai_providers", [], |row| row.get(0))
            .map_err(|e| format!("Count providers error: {e}"))
    }

    pub fn list_ai_providers(&self) -> Result<Vec<AiProviderRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {PROVIDER_COLS} FROM ai_providers ORDER BY priority ASC, name ASC"
            ))
            .map_err(|e| format!("Prepare providers error: {e}"))?;
        let rows = stmt
            .query_map([], map_provider_row)
            .map_err(|e| format!("Read providers error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn get_ai_provider(&self, id: &str) -> Result<Option<AiProviderRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            &format!("SELECT {PROVIDER_COLS} FROM ai_providers WHERE id = ?1"),
            params![id],
            map_provider_row,
        )
        .optional()
        .map_err(|e| format!("Get provider error: {e}"))
    }

    pub fn insert_ai_provider(&self, provider: &AiProviderRecord) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO ai_providers (
                id, name, adapter_type, base_url, api_key_encrypted, api_key_hint,
                custom_headers_json, enabled, priority, weight, health_status,
                last_latency_ms, last_error, consecutive_failures, cooldown_until,
                last_checked_at, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                provider.id,
                provider.name,
                provider.adapter_type,
                provider.base_url,
                provider.api_key_encrypted,
                provider.api_key_hint,
                provider.custom_headers_json,
                if provider.enabled { 1 } else { 0 },
                provider.priority,
                provider.weight,
                provider.health_status,
                provider.last_latency_ms,
                provider.last_error,
                provider.consecutive_failures,
                provider.cooldown_until,
                provider.last_checked_at,
                provider.created_at,
                provider.updated_at
            ],
        )
        .map_err(|e| format!("Insert provider error: {e}"))?;
        Ok(())
    }

    pub fn update_ai_provider(&self, provider: &AiProviderRecord) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE ai_providers SET
                    name = ?2, adapter_type = ?3, base_url = ?4, api_key_encrypted = ?5,
                    api_key_hint = ?6, custom_headers_json = ?7, enabled = ?8, priority = ?9,
                    weight = ?10, updated_at = ?11
                 WHERE id = ?1",
                params![
                    provider.id,
                    provider.name,
                    provider.adapter_type,
                    provider.base_url,
                    provider.api_key_encrypted,
                    provider.api_key_hint,
                    provider.custom_headers_json,
                    if provider.enabled { 1 } else { 0 },
                    provider.priority,
                    provider.weight,
                    provider.updated_at
                ],
            )
            .map_err(|e| format!("Update provider error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn delete_ai_provider(&self, id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute("DELETE FROM ai_providers WHERE id = ?1", params![id])
            .map_err(|e| format!("Delete provider error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn update_provider_health(
        &self,
        id: &str,
        health_status: &str,
        last_latency_ms: Option<i64>,
        last_error: Option<&str>,
        consecutive_failures: i64,
        cooldown_until: Option<&str>,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE ai_providers SET
                health_status = ?2, last_latency_ms = ?3, last_error = ?4,
                consecutive_failures = ?5, cooldown_until = ?6, last_checked_at = ?7, updated_at = ?7
             WHERE id = ?1",
            params![
                id,
                health_status,
                last_latency_ms,
                last_error,
                consecutive_failures,
                cooldown_until,
                now
            ],
        )
        .map_err(|e| format!("Update provider health error: {e}"))?;
        Ok(())
    }

    pub fn reset_provider_cooldown(&self, id: &str) -> Result<bool, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE ai_providers SET
                    health_status = 'unknown', consecutive_failures = 0,
                    cooldown_until = NULL, last_error = NULL, updated_at = ?2
                 WHERE id = ?1",
                params![id, now],
            )
            .map_err(|e| format!("Reset provider cooldown error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn record_provider_success(&self, id: &str, latency_ms: i64) -> Result<(), String> {
        self.update_provider_health(id, "healthy", Some(latency_ms), None, 0, None)
    }

    pub fn record_provider_failure(
        &self,
        id: &str,
        error: &str,
        threshold: u32,
        cooldown_secs: u64,
    ) -> Result<(), String> {
        let provider = self
            .get_ai_provider(id)?
            .ok_or_else(|| "Provider not found.".to_string())?;
        let failures = provider.consecutive_failures + 1;
        let (status, cooldown) = if failures >= threshold as i64 {
            let until = (Utc::now() + Duration::seconds(cooldown_secs as i64)).to_rfc3339();
            ("cooldown", Some(until))
        } else {
            ("degraded", None)
        };
        self.update_provider_health(
            id,
            status,
            provider.last_latency_ms,
            Some(error),
            failures,
            cooldown.as_deref(),
        )
    }

    /// Stores (or clears) the dashboard error without touching health status or the circuit breaker.
    pub fn set_provider_last_error(&self, id: &str, error: Option<&str>) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE ai_providers SET last_error = ?2, last_checked_at = ?3 WHERE id = ?1",
            params![id, error, now],
        )
        .map_err(|e| format!("Set provider last_error error: {e}"))?;
        Ok(())
    }

    pub fn list_ai_models(
        &self,
        provider_id: &str,
        search: &str,
    ) -> Result<Vec<AiModelRecord>, String> {
        let like = format!("%{}%", search.trim().to_ascii_lowercase());
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {MODEL_COLS} FROM ai_models
                 WHERE provider_id = ?1
                   AND (?2 = '%%' OR LOWER(remote_model_id) LIKE ?2 OR LOWER(display_name) LIKE ?2)
                 ORDER BY display_name ASC"
            ))
            .map_err(|e| format!("Prepare models error: {e}"))?;
        let rows = stmt
            .query_map(params![provider_id, like], map_model_row)
            .map_err(|e| format!("Read models error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn get_ai_model(&self, id: &str) -> Result<Option<AiModelRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            &format!("SELECT {MODEL_COLS} FROM ai_models WHERE id = ?1"),
            params![id],
            map_model_row,
        )
        .optional()
        .map_err(|e| format!("Get model error: {e}"))
    }

    pub fn upsert_ai_model(&self, model: &AiModelRecord) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM ai_models WHERE provider_id = ?1 AND remote_model_id = ?2",
                params![model.provider_id, model.remote_model_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Lookup model error: {e}"))?;
        if let Some(id) = existing {
            conn.execute(
                "UPDATE ai_models SET
                    display_name = ?2, owned_by = ?3, context_window = ?4,
                    supports_vision = CASE WHEN supports_vision = 1 THEN 1 ELSE ?5 END,
                    supports_tools = CASE WHEN supports_tools = 1 THEN 1 ELSE ?6 END
                 WHERE id = ?1",
                params![
                    id,
                    model.display_name,
                    model.owned_by,
                    model.context_window,
                    if model.supports_vision { 1 } else { 0 },
                    if model.supports_tools { 1 } else { 0 }
                ],
            )
            .map_err(|e| format!("Update model error: {e}"))?;
            Ok(false)
        } else {
            conn.execute(
                "INSERT INTO ai_models (
                    id, provider_id, remote_model_id, display_name, owned_by, context_window,
                    supports_vision, supports_tools, enabled, probe_status, last_probe_latency_ms,
                    last_probe_error, last_checked_at, created_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    model.id,
                    model.provider_id,
                    model.remote_model_id,
                    model.display_name,
                    model.owned_by,
                    model.context_window,
                    if model.supports_vision { 1 } else { 0 },
                    if model.supports_tools { 1 } else { 0 },
                    if model.enabled { 1 } else { 0 },
                    model.probe_status,
                    model.last_probe_latency_ms,
                    model.last_probe_error,
                    model.last_checked_at,
                    model.created_at
                ],
            )
            .map_err(|e| format!("Insert model error: {e}"))?;
            Ok(true)
        }
    }

    pub fn patch_ai_model(
        &self,
        id: &str,
        enabled: Option<bool>,
        supports_vision: Option<bool>,
        supports_tools: Option<bool>,
    ) -> Result<bool, String> {
        let Some(mut model) = self.get_ai_model(id)? else {
            return Ok(false);
        };
        if let Some(v) = enabled {
            model.enabled = v;
        }
        if let Some(v) = supports_vision {
            model.supports_vision = v;
        }
        if let Some(v) = supports_tools {
            model.supports_tools = v;
        }
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE ai_models SET enabled = ?2, supports_vision = ?3, supports_tools = ?4 WHERE id = ?1",
                params![
                    id,
                    if model.enabled { 1 } else { 0 },
                    if model.supports_vision { 1 } else { 0 },
                    if model.supports_tools { 1 } else { 0 }
                ],
            )
            .map_err(|e| format!("Patch model error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn update_model_probe(
        &self,
        id: &str,
        status: &str,
        latency_ms: Option<i64>,
        error: Option<&str>,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE ai_models SET probe_status = ?2, last_probe_latency_ms = ?3,
                last_probe_error = ?4, last_checked_at = ?5 WHERE id = ?1",
            params![id, status, latency_ms, error, now],
        )
        .map_err(|e| format!("Update model probe error: {e}"))?;
        Ok(())
    }

    pub fn model_counts_for_provider(&self, provider_id: &str) -> Result<(i64, i64), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ai_models WHERE provider_id = ?1",
                params![provider_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("Count models error: {e}"))?;
        let enabled: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM ai_models WHERE provider_id = ?1 AND enabled = 1",
                params![provider_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("Count enabled models error: {e}"))?;
        Ok((total, enabled))
    }

    pub fn insert_route_target(
        &self,
        route_name: &str,
        provider_id: &str,
        model_id: &str,
        priority: i64,
        weight: i64,
    ) -> Result<(), String> {
        let id = Uuid::new_v4().to_string();
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT OR IGNORE INTO ai_route_targets (
                id, route_name, provider_id, model_id, priority, weight, enabled, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7)",
            params![id, route_name, provider_id, model_id, priority, weight, now],
        )
        .map_err(|e| format!("Insert route target error: {e}"))?;
        Ok(())
    }

    pub fn replace_route_targets(
        &self,
        route_name: &str,
        targets: &[(String, String, i64, i64, bool)],
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute_batch("BEGIN IMMEDIATE;")
            .map_err(|e| format!("Begin routing tx error: {e}"))?;
        let result = (|| -> Result<(), String> {
            conn.execute(
                "DELETE FROM ai_route_targets WHERE route_name = ?1",
                params![route_name],
            )
            .map_err(|e| format!("Clear route targets error: {e}"))?;
            for (provider_id, model_id, priority, weight, enabled) in targets {
                let id = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO ai_route_targets (
                        id, route_name, provider_id, model_id, priority, weight, enabled, created_at
                     ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        id,
                        route_name,
                        provider_id,
                        model_id,
                        priority,
                        weight,
                        if *enabled { 1 } else { 0 },
                        now
                    ],
                )
                .map_err(|e| format!("Insert route target error: {e}"))?;
            }
            Ok(())
        })();
        if result.is_ok() {
            conn.execute_batch("COMMIT;")
                .map_err(|e| format!("Commit routing tx error: {e}"))?;
        } else {
            let _ = conn.execute_batch("ROLLBACK;");
        }
        result
    }

    pub fn list_route_targets(&self, route_name: &str) -> Result<Vec<AiRouteTarget>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT t.id, t.route_name, t.provider_id, t.model_id, t.priority, t.weight, t.enabled,
                        p.name, p.adapter_type, p.base_url, p.api_key_encrypted, p.custom_headers_json,
                        m.remote_model_id, m.display_name, p.priority, p.health_status, p.cooldown_until,
                        p.consecutive_failures
                 FROM ai_route_targets t
                 JOIN ai_providers p ON p.id = t.provider_id
                 JOIN ai_models m ON m.id = t.model_id
                 WHERE t.route_name = ?1
                 ORDER BY t.priority ASC, p.priority ASC",
            )
            .map_err(|e| format!("Prepare route targets error: {e}"))?;
        let rows = stmt
            .query_map(params![route_name], |row| {
                Ok(AiRouteTarget {
                    id: row.get(0)?,
                    route_name: row.get(1)?,
                    provider_id: row.get(2)?,
                    model_id: row.get(3)?,
                    priority: row.get(4)?,
                    weight: row.get(5)?,
                    enabled: row.get::<_, i64>(6)? != 0,
                    provider_name: row.get(7)?,
                    adapter_type: row.get(8)?,
                    base_url: row.get(9)?,
                    api_key_encrypted: row.get(10)?,
                    custom_headers_json: row.get(11)?,
                    remote_model_id: row.get(12)?,
                    display_name: row.get(13)?,
                    provider_priority: row.get(14)?,
                    health_status: row.get(15)?,
                    cooldown_until: row.get(16)?,
                    consecutive_failures: row.get(17)?,
                })
            })
            .map_err(|e| format!("Read route targets error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn list_active_route_targets(&self, route_name: &str) -> Result<Vec<AiRouteTarget>, String> {
        let now = Utc::now().to_rfc3339();
        let all = self.list_route_targets(route_name)?;
        let enabled: Vec<AiRouteTarget> = all
            .into_iter()
            .filter(|t| t.enabled)
            .filter(|t| {
                self.get_ai_provider(&t.provider_id)
                    .ok()
                    .flatten()
                    .map(|p| p.enabled)
                    .unwrap_or(false)
                    && self
                        .get_ai_model(&t.model_id)
                        .ok()
                        .flatten()
                        .map(|m| m.enabled)
                        .unwrap_or(false)
            })
            .collect();
        let ready: Vec<AiRouteTarget> = enabled
            .iter()
            .filter(|t| match t.cooldown_until.as_deref() {
                Some(until) if until > now.as_str() => false,
                _ => true,
            })
            .cloned()
            .collect();
        if !ready.is_empty() {
            return Ok(ready);
        }
        // Graceful fallback: if every provider is cooling down, try the one whose cooldown ends soonest.
        let mut cooling = enabled;
        cooling.sort_by(|a, b| a.cooldown_until.cmp(&b.cooldown_until));
        Ok(cooling)
    }

    pub fn get_client_attestation(
        &self,
        device_id: &str,
    ) -> Result<Option<ClientAttestationRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT device_id, secret_encrypted, app_version, os_info, revoked, revoked_reason,
                    first_seen_at, last_seen_at, request_count, COALESCE(platform, 'windows')
             FROM client_attestations WHERE device_id = ?1",
            params![device_id],
            |row| {
                Ok(ClientAttestationRecord {
                    device_id: row.get(0)?,
                    secret_encrypted: row.get(1)?,
                    app_version: row.get(2)?,
                    os_info: row.get(3)?,
                    revoked: row.get::<_, i64>(4)? != 0,
                    revoked_reason: row.get(5)?,
                    first_seen_at: row.get(6)?,
                    last_seen_at: row.get(7)?,
                    request_count: row.get(8)?,
                    platform: row.get(9)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("Get client attestation error: {e}"))
    }

    pub fn upsert_client_attestation(
        &self,
        device_id: &str,
        secret_encrypted: &str,
        app_version: Option<&str>,
        os_info: Option<&str>,
    ) -> Result<(), String> {
        self.upsert_client_attestation_with_platform(
            device_id,
            secret_encrypted,
            app_version,
            os_info,
            "windows",
        )
    }

    pub fn upsert_client_attestation_with_platform(
        &self,
        device_id: &str,
        secret_encrypted: &str,
        app_version: Option<&str>,
        os_info: Option<&str>,
        platform: &str,
    ) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let platform = if platform == "android" { "android" } else { "windows" };
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO client_attestations (
                device_id, secret_encrypted, app_version, os_info, platform, revoked, revoked_reason,
                first_seen_at, last_seen_at, request_count
             ) VALUES (?1, ?2, ?3, ?4, ?5, 0, NULL, ?6, ?6, 0)
             ON CONFLICT(device_id) DO UPDATE SET
                secret_encrypted = excluded.secret_encrypted,
                app_version = excluded.app_version,
                os_info = excluded.os_info,
                platform = excluded.platform,
                last_seen_at = excluded.last_seen_at",
            params![device_id, secret_encrypted, app_version, os_info, platform, now],
        )
        .map_err(|e| format!("Upsert client attestation error: {e}"))?;
        Ok(())
    }

    pub fn touch_client_attestation(&self, device_id: &str) -> Result<(), String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE client_attestations
             SET last_seen_at = ?2, request_count = request_count + 1
             WHERE device_id = ?1",
            params![device_id, now],
        )
        .map_err(|e| format!("Touch client attestation error: {e}"))?;
        Ok(())
    }

    pub fn set_client_revoked(
        &self,
        device_id: &str,
        revoked: bool,
        reason: Option<&str>,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE client_attestations SET revoked = ?2, revoked_reason = ?3 WHERE device_id = ?1",
                params![device_id, if revoked { 1 } else { 0 }, reason],
            )
            .map_err(|e| format!("Revoke client error: {e}"))?;
        Ok(affected > 0)
    }

    /// Never removes a revoked device: the block lives in this row, so deleting it would let the
    /// same PC register again as active.
    pub fn delete_client_attestation(&self, device_id: &str) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "DELETE FROM client_attestations WHERE device_id = ?1 AND revoked = 0",
                params![device_id],
            )
            .map_err(|e| format!("Delete client error: {e}"))?;
        Ok(affected > 0)
    }

    /// Removes non-revoked devices last seen more than `inactive_days` days ago.
    pub fn delete_inactive_client_attestations(&self, inactive_days: i64) -> Result<usize, String> {
        let cutoff = (Utc::now() - Duration::days(inactive_days)).to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "DELETE FROM client_attestations WHERE revoked = 0 AND last_seen_at < ?1",
            params![cutoff],
        )
        .map_err(|e| format!("Clean up clients error: {e}"))
    }

    pub fn list_client_attestations(
        &self,
        search: &str,
    ) -> Result<Vec<ClientAttestationRecord>, String> {
        let like = format!("%{}%", search.trim().to_ascii_lowercase());
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT device_id, secret_encrypted, app_version, os_info, revoked, revoked_reason,
                        first_seen_at, last_seen_at, request_count, COALESCE(platform, 'windows')
                 FROM client_attestations
                 WHERE (?1 = '%%' OR LOWER(device_id) LIKE ?1 OR LOWER(COALESCE(app_version, '')) LIKE ?1)
                 ORDER BY last_seen_at DESC",
            )
            .map_err(|e| format!("Prepare client devices error: {e}"))?;
        let rows = stmt
            .query_map(params![like], |row| {
                Ok(ClientAttestationRecord {
                    device_id: row.get(0)?,
                    secret_encrypted: row.get(1)?,
                    app_version: row.get(2)?,
                    os_info: row.get(3)?,
                    revoked: row.get::<_, i64>(4)? != 0,
                    revoked_reason: row.get(5)?,
                    first_seen_at: row.get(6)?,
                    last_seen_at: row.get(7)?,
                    request_count: row.get(8)?,
                    platform: row.get(9)?,
                })
            })
            .map_err(|e| format!("Read client devices error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn count_user_devices(&self) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row("SELECT COUNT(*) FROM user_devices", [], |row| row.get(0))
            .map_err(|e| format!("Count user devices error: {e}"))
    }

    pub fn get_relay_device(
        &self,
        user_id: &str,
        device_id: &str,
    ) -> Result<Option<RelayDeviceRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT id, user_id, device_type, device_name, COALESCE(os_info, os_version), app_version,
                    public_key_x25519, cloud_remote_enabled, allow_remote_control, last_seen_at, created_at
             FROM user_devices WHERE id = ?1 AND user_id = ?2",
            params![device_id, user_id],
            map_relay_device_row,
        )
        .optional()
        .map_err(|e| format!("Get relay device error: {e}"))
    }

    pub fn list_relay_devices(&self, user_id: &str) -> Result<Vec<RelayDeviceRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, user_id, device_type, device_name, COALESCE(os_info, os_version), app_version,
                        public_key_x25519, cloud_remote_enabled, allow_remote_control, last_seen_at, created_at
                 FROM user_devices WHERE user_id = ?1 ORDER BY last_seen_at DESC",
            )
            .map_err(|e| format!("Prepare relay devices error: {e}"))?;
        let rows = stmt
            .query_map(params![user_id], map_relay_device_row)
            .map_err(|e| format!("Read relay devices error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    /// Registers or updates a device. New devices are rejected when the account already has 3.
    pub fn register_relay_device(
        &self,
        user_id: &str,
        input: &RelayDeviceInput,
    ) -> Result<DeviceRegisterOutcome, String> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Begin device tx error: {e}"))?;

        let owner: Option<String> = tx
            .query_row(
                "SELECT user_id FROM user_devices WHERE id = ?1",
                params![input.device_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Lookup device owner error: {e}"))?;
        if let Some(owner) = owner.as_deref() {
            if owner != user_id {
                return Ok(DeviceRegisterOutcome::OwnedByAnotherAccount);
            }
        } else {
            let count: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM user_devices WHERE user_id = ?1",
                    params![user_id],
                    |row| row.get(0),
                )
                .map_err(|e| format!("Count devices error: {e}"))?;
            if count >= 3 {
                let devices = list_relay_devices_locked(&tx, user_id)?;
                return Ok(DeviceRegisterOutcome::LimitReached(devices));
            }
        }

        tx.execute(
            "INSERT INTO user_devices (
                id, user_id, device_name, os_version, app_version, last_seen_at,
                device_type, os_info, public_key_x25519, cloud_remote_enabled,
                allow_remote_control, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?4, ?8, ?9, ?10, ?6)
             ON CONFLICT(id) DO UPDATE SET
                device_name = excluded.device_name,
                os_version = excluded.os_version,
                app_version = excluded.app_version,
                last_seen_at = excluded.last_seen_at,
                device_type = excluded.device_type,
                os_info = excluded.os_info,
                public_key_x25519 = COALESCE(excluded.public_key_x25519, user_devices.public_key_x25519),
                cloud_remote_enabled = excluded.cloud_remote_enabled,
                allow_remote_control = excluded.allow_remote_control
             WHERE user_devices.user_id = excluded.user_id",
            params![
                input.device_id,
                user_id,
                input.device_name,
                input.os_info,
                input.app_version,
                now,
                input.device_type,
                input.public_key_x25519,
                input.cloud_remote_enabled as i64,
                input.allow_remote_control as i64,
            ],
        )
        .map_err(|e| format!("Register device error: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Commit device tx error: {e}"))?;
        drop(conn);
        let device = self
            .get_relay_device(user_id, &input.device_id)?
            .ok_or_else(|| "Registered device was not stored.".to_string())?;
        Ok(DeviceRegisterOutcome::Saved(device))
    }

    pub fn patch_relay_device(
        &self,
        user_id: &str,
        device_id: &str,
        patch: &RelayDevicePatch,
    ) -> Result<Option<RelayDeviceRecord>, String> {
        let Some(current) = self.get_relay_device(user_id, device_id)? else {
            return Ok(None);
        };
        let now = Utc::now().to_rfc3339();
        let device_name = patch
            .device_name
            .clone()
            .unwrap_or(current.device_name);
        let public_key = patch
            .public_key_x25519
            .clone()
            .or(current.public_key_x25519);
        let cloud_remote = patch
            .cloud_remote_enabled
            .unwrap_or(current.cloud_remote_enabled);
        let allow_control = patch
            .allow_remote_control
            .unwrap_or(current.allow_remote_control);
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "UPDATE user_devices
             SET device_name = ?3, public_key_x25519 = ?4, cloud_remote_enabled = ?5,
                 allow_remote_control = ?6, last_seen_at = ?7
             WHERE id = ?1 AND user_id = ?2",
            params![
                device_id,
                user_id,
                device_name,
                public_key,
                cloud_remote as i64,
                allow_control as i64,
                now
            ],
        )
        .map_err(|e| format!("Patch device error: {e}"))?;
        drop(conn);
        self.get_relay_device(user_id, device_id)
    }

    pub fn delete_relay_device(&self, user_id: &str, device_id: &str) -> Result<bool, String> {
        let mut conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Begin delete device tx error: {e}"))?;
        tx.execute(
            "DELETE FROM relay_pairings WHERE user_id = ?1 AND (desktop_device_id = ?2 OR mobile_device_id = ?2)",
            params![user_id, device_id],
        )
        .map_err(|e| format!("Delete device pairings error: {e}"))?;
        tx.execute(
            "DELETE FROM relay_pair_codes WHERE user_id = ?1 AND desktop_device_id = ?2",
            params![user_id, device_id],
        )
        .map_err(|e| format!("Delete device pair codes error: {e}"))?;
        let affected = tx
            .execute(
                "DELETE FROM user_devices WHERE id = ?1 AND user_id = ?2",
                params![device_id, user_id],
            )
            .map_err(|e| format!("Delete relay device error: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Commit delete device error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn insert_pair_code(
        &self,
        code: &str,
        user_id: &str,
        desktop_device_id: &str,
        desktop_public_key: &str,
        expires_at: &str,
    ) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO relay_pair_codes (code, user_id, desktop_device_id, desktop_public_key, expires_at, used_at)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
            params![code, user_id, desktop_device_id, desktop_public_key, expires_at],
        )
        .map_err(|e| format!("Insert pair code error: {e}"))?;
        Ok(())
    }

    pub fn get_pair_code(&self, code: &str) -> Result<Option<PairCodeRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT code, user_id, desktop_device_id, desktop_public_key, expires_at, used_at
             FROM relay_pair_codes WHERE code = ?1",
            params![code],
            |row| {
                Ok(PairCodeRecord {
                    code: row.get(0)?,
                    user_id: row.get(1)?,
                    desktop_device_id: row.get(2)?,
                    desktop_public_key: row.get(3)?,
                    expires_at: row.get(4)?,
                    used_at: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| format!("Get pair code error: {e}"))
    }

    pub fn claim_pair_code(
        &self,
        code: &str,
        user_id: &str,
        mobile_device_id: &str,
        mobile_public_key: &str,
    ) -> Result<ClaimPairOutcome, String> {
        let now = Utc::now().to_rfc3339();
        let mut conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let tx = conn
            .transaction()
            .map_err(|e| format!("Begin pair claim tx error: {e}"))?;
        let record: Option<PairCodeRecord> = tx
            .query_row(
                "SELECT code, user_id, desktop_device_id, desktop_public_key, expires_at, used_at
                 FROM relay_pair_codes WHERE code = ?1",
                params![code],
                |row| {
                    Ok(PairCodeRecord {
                        code: row.get(0)?,
                        user_id: row.get(1)?,
                        desktop_device_id: row.get(2)?,
                        desktop_public_key: row.get(3)?,
                        expires_at: row.get(4)?,
                        used_at: row.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(|e| format!("Read pair code error: {e}"))?;
        let Some(record) = record else {
            return Ok(ClaimPairOutcome::Invalid);
        };
        if record.user_id != user_id {
            return Ok(ClaimPairOutcome::WrongAccount);
        }
        if record.used_at.is_some() || record.expires_at <= now {
            return Ok(ClaimPairOutcome::Invalid);
        }
        let pairing_id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO relay_pairings (
                id, user_id, desktop_device_id, mobile_device_id, desktop_public_key,
                mobile_public_key, created_at, revoked_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL)
             ON CONFLICT(desktop_device_id, mobile_device_id) DO UPDATE SET
                desktop_public_key = excluded.desktop_public_key,
                mobile_public_key = excluded.mobile_public_key,
                revoked_at = NULL,
                created_at = excluded.created_at",
            params![
                pairing_id,
                user_id,
                record.desktop_device_id,
                mobile_device_id,
                record.desktop_public_key,
                mobile_public_key,
                now
            ],
        )
        .map_err(|e| format!("Insert pairing error: {e}"))?;
        tx.execute(
            "UPDATE relay_pair_codes SET used_at = ?2 WHERE code = ?1",
            params![code, now],
        )
        .map_err(|e| format!("Consume pair code error: {e}"))?;
        let stored_id: String = tx
            .query_row(
                "SELECT id FROM relay_pairings WHERE desktop_device_id = ?1 AND mobile_device_id = ?2",
                params![record.desktop_device_id, mobile_device_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("Read pairing id error: {e}"))?;
        tx.commit()
            .map_err(|e| format!("Commit pair claim error: {e}"))?;
        Ok(ClaimPairOutcome::Paired {
            pairing_id: stored_id,
            desktop_device_id: record.desktop_device_id,
            desktop_public_key: record.desktop_public_key,
        })
    }

    pub fn list_active_pairings(&self, user_id: &str) -> Result<Vec<RelayPairingRecord>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, user_id, desktop_device_id, mobile_device_id, desktop_public_key,
                        mobile_public_key, created_at, revoked_at
                 FROM relay_pairings WHERE user_id = ?1 AND revoked_at IS NULL
                 ORDER BY created_at DESC",
            )
            .map_err(|e| format!("Prepare pairings error: {e}"))?;
        let rows = stmt
            .query_map(params![user_id], map_pairing_row)
            .map_err(|e| format!("Read pairings error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn devices_are_paired(
        &self,
        user_id: &str,
        a: &str,
        b: &str,
    ) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let found: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM relay_pairings
                 WHERE user_id = ?1 AND revoked_at IS NULL
                   AND ((desktop_device_id = ?2 AND mobile_device_id = ?3)
                     OR (desktop_device_id = ?3 AND mobile_device_id = ?2))",
                params![user_id, a, b],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| format!("Pairing lookup error: {e}"))?;
        Ok(found.is_some())
    }

    pub fn revoke_pairing(&self, user_id: &str, pairing_id: &str) -> Result<bool, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE relay_pairings SET revoked_at = ?3
                 WHERE id = ?1 AND user_id = ?2 AND revoked_at IS NULL",
                params![pairing_id, user_id, now],
            )
            .map_err(|e| format!("Revoke pairing error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn upsert_chat_session(&self, row: &ChatSessionRow) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.execute(
            "INSERT INTO chat_sessions (
                id, user_id, title_encrypted, target_device_id, status, pending_task_encrypted,
                origin_device_id, created_at, updated_at, deleted_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                title_encrypted = excluded.title_encrypted,
                target_device_id = excluded.target_device_id,
                status = excluded.status,
                pending_task_encrypted = excluded.pending_task_encrypted,
                origin_device_id = COALESCE(excluded.origin_device_id, chat_sessions.origin_device_id),
                updated_at = excluded.updated_at,
                deleted_at = excluded.deleted_at
             WHERE chat_sessions.user_id = excluded.user_id",
            params![
                row.id,
                row.user_id,
                row.title_encrypted,
                row.target_device_id,
                row.status,
                row.pending_task_encrypted,
                row.origin_device_id,
                row.created_at,
                row.updated_at,
                row.deleted_at
            ],
        )
        .map_err(|e| format!("Upsert chat session error: {e}"))?;
        Ok(())
    }

    pub fn get_chat_session(
        &self,
        user_id: &str,
        session_id: &str,
    ) -> Result<Option<ChatSessionRow>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT id, user_id, title_encrypted, target_device_id, status, pending_task_encrypted,
                    origin_device_id, created_at, updated_at, deleted_at
             FROM chat_sessions WHERE id = ?1 AND user_id = ?2",
            params![session_id, user_id],
            map_chat_session_row,
        )
        .optional()
        .map_err(|e| format!("Get chat session error: {e}"))
    }

    pub fn get_chat_session_any(&self, session_id: &str) -> Result<Option<ChatSessionRow>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT id, user_id, title_encrypted, target_device_id, status, pending_task_encrypted,
                    origin_device_id, created_at, updated_at, deleted_at
             FROM chat_sessions WHERE id = ?1",
            params![session_id],
            map_chat_session_row,
        )
        .optional()
        .map_err(|e| format!("Get chat session error: {e}"))
    }

    pub fn list_chat_sessions(
        &self,
        user_id: &str,
        since: Option<&str>,
        include_deleted: bool,
    ) -> Result<Vec<ChatSessionRow>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, user_id, title_encrypted, target_device_id, status, pending_task_encrypted,
                        origin_device_id, created_at, updated_at, deleted_at
                 FROM chat_sessions
                 WHERE user_id = ?1
                   AND (?2 IS NULL OR updated_at > ?2)
                   AND (?3 = 1 OR deleted_at IS NULL)
                 ORDER BY updated_at DESC",
            )
            .map_err(|e| format!("Prepare chat sessions error: {e}"))?;
        let rows = stmt
            .query_map(
                params![user_id, since, include_deleted as i64],
                map_chat_session_row,
            )
            .map_err(|e| format!("Read chat sessions error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    pub fn soft_delete_chat_session(&self, user_id: &str, session_id: &str) -> Result<bool, String> {
        let now = Utc::now().to_rfc3339();
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let affected = conn
            .execute(
                "UPDATE chat_sessions SET deleted_at = ?3, updated_at = ?3
                 WHERE id = ?1 AND user_id = ?2 AND deleted_at IS NULL",
                params![session_id, user_id, now],
            )
            .map_err(|e| format!("Delete chat session error: {e}"))?;
        Ok(affected > 0)
    }

    pub fn next_chat_seq(&self, session_id: &str) -> Result<i64, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let max: Option<i64> = conn
            .query_row(
                "SELECT MAX(seq) FROM chat_messages WHERE session_id = ?1",
                params![session_id],
                |row| row.get(0),
            )
            .map_err(|e| format!("Read chat seq error: {e}"))?;
        Ok(max.unwrap_or(0) + 1)
    }

    pub fn insert_chat_message(&self, row: &ChatMessageRow) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM chat_messages WHERE id = ?1",
                params![row.id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Lookup chat message error: {e}"))?;
        if existing.is_some() {
            return Ok(false);
        }
        conn.execute(
            "INSERT INTO chat_messages (
                id, session_id, user_id, role, content_encrypted, metadata_encrypted,
                origin_device_id, seq, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                row.id,
                row.session_id,
                row.user_id,
                row.role,
                row.content_encrypted,
                row.metadata_encrypted,
                row.origin_device_id,
                row.seq,
                row.created_at
            ],
        )
        .map_err(|e| format!("Insert chat message error: {e}"))?;
        conn.execute(
            "UPDATE chat_sessions SET updated_at = ?2 WHERE id = ?1",
            params![row.session_id, row.created_at],
        )
        .map_err(|e| format!("Touch chat session error: {e}"))?;
        Ok(true)
    }

    pub fn list_chat_messages(
        &self,
        user_id: &str,
        session_id: &str,
        after_seq: i64,
        limit: i64,
    ) -> Result<Vec<ChatMessageRow>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        let mut stmt = conn
            .prepare(
                "SELECT id, session_id, user_id, role, content_encrypted, metadata_encrypted,
                        origin_device_id, seq, created_at
                 FROM chat_messages
                 WHERE session_id = ?1 AND user_id = ?2 AND seq > ?3
                 ORDER BY seq ASC LIMIT ?4",
            )
            .map_err(|e| format!("Prepare chat messages error: {e}"))?;
        let rows = stmt
            .query_map(params![session_id, user_id, after_seq, limit], map_chat_message_row)
            .map_err(|e| format!("Read chat messages error: {e}"))?;
        Ok(rows.flatten().collect())
    }

    #[cfg(test)]
    pub fn raw_chat_title_ciphertext(&self, session_id: &str) -> Result<Option<String>, String> {
        let conn = self.conn.lock().map_err(|e| format!("DB lock error: {e}"))?;
        conn.query_row(
            "SELECT title_encrypted FROM chat_sessions WHERE id = ?1",
            params![session_id],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| format!("Read raw chat title error: {e}"))
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayDeviceRecord {
    pub id: String,
    pub user_id: String,
    pub device_type: String,
    pub device_name: String,
    pub os_info: Option<String>,
    pub app_version: String,
    pub public_key_x25519: Option<String>,
    pub cloud_remote_enabled: bool,
    pub allow_remote_control: bool,
    pub last_seen_at: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct RelayDeviceInput {
    pub device_id: String,
    pub device_type: String,
    pub device_name: String,
    pub os_info: String,
    pub app_version: String,
    pub public_key_x25519: Option<String>,
    pub cloud_remote_enabled: bool,
    pub allow_remote_control: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RelayDevicePatch {
    pub device_name: Option<String>,
    pub public_key_x25519: Option<String>,
    pub cloud_remote_enabled: Option<bool>,
    pub allow_remote_control: Option<bool>,
}

pub enum DeviceRegisterOutcome {
    Saved(RelayDeviceRecord),
    LimitReached(Vec<RelayDeviceRecord>),
    OwnedByAnotherAccount,
}

#[derive(Debug, Clone)]
pub struct PairCodeRecord {
    pub code: String,
    pub user_id: String,
    pub desktop_device_id: String,
    pub desktop_public_key: String,
    pub expires_at: String,
    pub used_at: Option<String>,
}

pub enum ClaimPairOutcome {
    Paired {
        pairing_id: String,
        desktop_device_id: String,
        desktop_public_key: String,
    },
    Invalid,
    WrongAccount,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayPairingRecord {
    pub id: String,
    pub user_id: String,
    pub desktop_device_id: String,
    pub mobile_device_id: String,
    pub desktop_public_key: String,
    pub mobile_public_key: String,
    pub created_at: String,
    pub revoked_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChatSessionRow {
    pub id: String,
    pub user_id: String,
    pub title_encrypted: String,
    pub target_device_id: Option<String>,
    pub status: String,
    pub pending_task_encrypted: Option<String>,
    pub origin_device_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChatMessageRow {
    pub id: String,
    pub session_id: String,
    pub user_id: String,
    pub role: String,
    pub content_encrypted: String,
    pub metadata_encrypted: Option<String>,
    pub origin_device_id: Option<String>,
    pub seq: i64,
    pub created_at: String,
}

fn map_relay_device_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RelayDeviceRecord> {
    Ok(RelayDeviceRecord {
        id: row.get(0)?,
        user_id: row.get(1)?,
        device_type: row.get(2)?,
        device_name: row.get(3)?,
        os_info: row.get(4)?,
        app_version: row.get(5)?,
        public_key_x25519: row.get(6)?,
        cloud_remote_enabled: row.get::<_, i64>(7)? != 0,
        allow_remote_control: row.get::<_, i64>(8)? != 0,
        last_seen_at: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn list_relay_devices_locked(
    tx: &rusqlite::Transaction<'_>,
    user_id: &str,
) -> Result<Vec<RelayDeviceRecord>, String> {
    let mut stmt = tx
        .prepare(
            "SELECT id, user_id, device_type, device_name, COALESCE(os_info, os_version), app_version,
                    public_key_x25519, cloud_remote_enabled, allow_remote_control, last_seen_at, created_at
             FROM user_devices WHERE user_id = ?1 ORDER BY last_seen_at DESC",
        )
        .map_err(|e| format!("Prepare limit devices error: {e}"))?;
    let rows = stmt
        .query_map(params![user_id], map_relay_device_row)
        .map_err(|e| format!("Read limit devices error: {e}"))?;
    Ok(rows.flatten().collect())
}

fn map_pairing_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RelayPairingRecord> {
    Ok(RelayPairingRecord {
        id: row.get(0)?,
        user_id: row.get(1)?,
        desktop_device_id: row.get(2)?,
        mobile_device_id: row.get(3)?,
        desktop_public_key: row.get(4)?,
        mobile_public_key: row.get(5)?,
        created_at: row.get(6)?,
        revoked_at: row.get(7)?,
    })
}

fn map_chat_session_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatSessionRow> {
    Ok(ChatSessionRow {
        id: row.get(0)?,
        user_id: row.get(1)?,
        title_encrypted: row.get(2)?,
        target_device_id: row.get(3)?,
        status: row.get(4)?,
        pending_task_encrypted: row.get(5)?,
        origin_device_id: row.get(6)?,
        created_at: row.get(7)?,
        updated_at: row.get(8)?,
        deleted_at: row.get(9)?,
    })
}

fn map_chat_message_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatMessageRow> {
    Ok(ChatMessageRow {
        id: row.get(0)?,
        session_id: row.get(1)?,
        user_id: row.get(2)?,
        role: row.get(3)?,
        content_encrypted: row.get(4)?,
        metadata_encrypted: row.get(5)?,
        origin_device_id: row.get(6)?,
        seq: row.get(7)?,
        created_at: row.get(8)?,
    })
}
