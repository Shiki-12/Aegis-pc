//! Runtime configuration loaded from environment variables (`.env` supported).

use std::env;

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 8787;
pub const DEFAULT_DB_PATH: &str = "./data/aegis-cloud.db";
pub const DEFAULT_EMAIL_FROM: &str = "AegisPC <auth@aegispc.web.id>";
pub const DEFAULT_OTP_TTL_MINUTES: i64 = 10;
pub const DEFAULT_OTP_RESEND_COOLDOWN_SECS: i64 = 60;
pub const DEFAULT_FREE_DAILY_LIMIT: i64 = 45;
pub const DEFAULT_ANON_DAILY_LIMIT: i64 = 5;
pub const DEFAULT_AI_IP_PER_MINUTE_LIMIT: u32 = 12;
pub const DEFAULT_AI_ANON_IP_DAILY_LIMIT: u32 = 10;
pub const DEFAULT_AUTH_IP_PER_MINUTE_LIMIT: u32 = 10;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub bind_addr: String,
    pub port: u16,
    pub database_path: String,
    pub jwt_secret: String,
    pub google_client_id: Option<String>,
    pub google_client_secret: Option<String>,
    pub google_web_client_id: Option<String>,
    pub google_web_client_secret: Option<String>,
    pub google_oauth_redirect_uri: String,
    pub resend_api_key: Option<String>,
    pub email_from: String,
    pub otp_ttl_minutes: i64,
    pub otp_resend_cooldown_secs: i64,
    pub free_daily_ai_limit: i64,
    pub anon_daily_ai_limit: i64,
    pub ai_ip_per_minute_limit: u32,
    pub ai_anon_ip_daily_limit: u32,
    pub auth_ip_per_minute_limit: u32,
    /// Lowercased, trimmed admin emails. Empty list is fail-closed.
    pub admin_emails: Vec<String>,
    pub encryption_master_key: [u8; 32],
    pub client_app_secret: String,
    /// Local development only: lets admins point providers at loopback `http://` mock servers.
    pub allow_private_provider_urls: bool,
}

fn non_empty_env(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl AppConfig {
    pub fn from_env() -> Self {
        let bind_addr =
            non_empty_env("BIND_ADDR").unwrap_or_else(|| DEFAULT_BIND_ADDR.to_string());
        let port = non_empty_env("PORT")
            .and_then(|v| v.parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);

        let database_path =
            non_empty_env("DATABASE_PATH").unwrap_or_else(|| DEFAULT_DB_PATH.to_string());

        let jwt_secret = non_empty_env("JWT_SECRET").unwrap_or_else(|| {
            tracing::warn!(
                "JWT_SECRET is missing — generating ephemeral secret (sessions will reset on restart). Set JWT_SECRET in .env for production!"
            );
            format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
        });

        let google_client_id = non_empty_env("GOOGLE_CLIENT_ID");
        let google_client_secret = non_empty_env("GOOGLE_CLIENT_SECRET");
        let google_web_client_id = non_empty_env("GOOGLE_WEB_CLIENT_ID");
        let google_web_client_secret = non_empty_env("GOOGLE_WEB_CLIENT_SECRET");
        let google_oauth_redirect_uri = non_empty_env("GOOGLE_OAUTH_REDIRECT_URI")
            .unwrap_or_else(|| "https://api.aegispc.web.id/v1/auth/google/callback".to_string());

        let resend_api_key = non_empty_env("RESEND_API_KEY");
        let email_from =
            non_empty_env("EMAIL_FROM").unwrap_or_else(|| DEFAULT_EMAIL_FROM.to_string());
        let otp_ttl_minutes = non_empty_env("OTP_TTL_MINUTES")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| n > 0 && n <= 60)
            .unwrap_or(DEFAULT_OTP_TTL_MINUTES);
        let otp_resend_cooldown_secs = non_empty_env("OTP_RESEND_COOLDOWN_SECS")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| (10..=600).contains(&n))
            .unwrap_or(DEFAULT_OTP_RESEND_COOLDOWN_SECS);

        let allow_private_provider_urls = non_empty_env("ALLOW_PRIVATE_PROVIDER_URLS")
            .map(|v| matches!(v.to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);
        if allow_private_provider_urls {
            tracing::warn!(
                "ALLOW_PRIVATE_PROVIDER_URLS is enabled — provider URLs may target loopback hosts. Never enable this in production."
            );
        }

        let free_daily_ai_limit = non_empty_env("FREE_DAILY_AI_LIMIT")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| n >= 0)
            .unwrap_or(DEFAULT_FREE_DAILY_LIMIT);

        let anon_daily_ai_limit = non_empty_env("ANON_DAILY_AI_LIMIT")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|&n| n >= 0)
            .unwrap_or(DEFAULT_ANON_DAILY_LIMIT);

        let ai_ip_per_minute_limit = non_empty_env("AI_IP_PER_MINUTE_LIMIT")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(DEFAULT_AI_IP_PER_MINUTE_LIMIT);

        let ai_anon_ip_daily_limit = non_empty_env("AI_ANON_IP_DAILY_LIMIT")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(DEFAULT_AI_ANON_IP_DAILY_LIMIT);

        let auth_ip_per_minute_limit = non_empty_env("AUTH_IP_PER_MINUTE_LIMIT")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(DEFAULT_AUTH_IP_PER_MINUTE_LIMIT);

        let admin_emails = parse_admin_emails(non_empty_env("ADMIN_EMAILS"));
        let encryption_master_key = crate::crypto::derive_master_key(
            non_empty_env("ENCRYPTION_MASTER_KEY").as_deref(),
            &jwt_secret,
        );
        let client_app_secret = non_empty_env("CLIENT_APP_SECRET").unwrap_or_else(|| {
            tracing::warn!(
                "CLIENT_APP_SECRET is missing — falling back to JWT_SECRET for local/dev only."
            );
            jwt_secret.clone()
        });
        if bind_addr != "127.0.0.1" && bind_addr != "::1" && bind_addr != "localhost" {
            tracing::warn!(
                "BIND_ADDR is not loopback — proxy headers are only trusted from a loopback reverse proxy, so client IPs will be the direct peer."
            );
        }

        Self {
            bind_addr,
            port,
            database_path,
            jwt_secret,
            google_client_id,
            google_client_secret,
            google_web_client_id,
            google_web_client_secret,
            google_oauth_redirect_uri,
            resend_api_key,
            email_from,
            otp_ttl_minutes,
            otp_resend_cooldown_secs,
            free_daily_ai_limit,
            anon_daily_ai_limit,
            ai_ip_per_minute_limit,
            ai_anon_ip_daily_limit,
            auth_ip_per_minute_limit,
            admin_emails,
            encryption_master_key,
            client_app_secret,
            allow_private_provider_urls,
        }
    }

    pub fn google_auth_ready(&self) -> bool {
        self.google_client_id.is_some() && self.google_client_secret.is_some()
    }

    pub fn google_web_auth_ready(&self) -> bool {
        self.google_web_client_id.is_some()
    }

    /// Mobile hosted OAuth needs the Web client pair. Desktop loopback stays on `GOOGLE_CLIENT_*`.
    pub fn google_mobile_oauth_ready(&self) -> bool {
        self.google_web_client_id.is_some() && self.google_web_client_secret.is_some()
    }

    pub fn email_auth_ready(&self) -> bool {
        self.resend_api_key.is_some()
    }

    /// Fail-closed: empty `ADMIN_EMAILS` never grants admin access.
    pub fn is_admin_email(&self, email: &str) -> bool {
        if self.admin_emails.is_empty() {
            return false;
        }
        let needle = email.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return false;
        }
        self.admin_emails.iter().any(|allowed| allowed == &needle)
    }
}

fn parse_admin_emails(raw: Option<String>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    raw.split(',')
        .map(|part| part.trim().to_ascii_lowercase())
        .filter(|part| !part.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{parse_admin_emails, AppConfig};

    fn cfg_with_admins(emails: Vec<String>) -> AppConfig {
        AppConfig {
            bind_addr: "127.0.0.1".to_string(),
            port: 0,
            database_path: ":memory:".to_string(),
            jwt_secret: "test-secret".to_string(),
            google_client_id: None,
            google_client_secret: None,
            google_web_client_id: None,
            google_web_client_secret: None,
            google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback".to_string(),
            resend_api_key: None,
            email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
            otp_ttl_minutes: 10,
            otp_resend_cooldown_secs: 60,
            free_daily_ai_limit: 45,
            anon_daily_ai_limit: 5,
            ai_ip_per_minute_limit: 12,
            ai_anon_ip_daily_limit: 10,
            auth_ip_per_minute_limit: 10,
            admin_emails: emails,
            encryption_master_key: crate::crypto::sha256_bytes(b"test-secret"),
            client_app_secret: "test-client-secret".to_string(),
            allow_private_provider_urls: true,
        }
    }

    #[test]
    fn admin_emails_are_trimmed_case_insensitive_and_fail_closed_when_empty() {
        assert!(parse_admin_emails(None).is_empty());
        assert_eq!(
            parse_admin_emails(Some("  Admin@Example.COM , other@aegispc.web.id ".to_string())),
            vec!["admin@example.com".to_string(), "other@aegispc.web.id".to_string()]
        );

        let empty = cfg_with_admins(Vec::new());
        assert!(!empty.is_admin_email("admin@example.com"));

        let cfg = cfg_with_admins(vec!["admin@example.com".to_string()]);
        assert!(cfg.is_admin_email("  ADMIN@example.com "));
        assert!(!cfg.is_admin_email("user@example.com"));
    }
}
