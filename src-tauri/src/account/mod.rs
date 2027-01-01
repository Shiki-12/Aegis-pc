//! Optional Google Account & Cloud Sync Engine (`src-tauri/src/account/mod.rs`).
//! - 100% optional (zero login wall): defaults to `Local Profile`.
//! - Google OAuth2 Desktop PKCE Loopback (RFC 7636 S256) + Google Drive `appDataFolder`.
//! - Refresh token encrypted with Windows DPAPI when available.
//! - Privacy-safe sync payload: NEVER includes API keys, Fleet/Remote tokens, or personal files.

pub mod client_attestation;

use crate::db::DbState;
use crate::i18n::{tr, tr_owned};
use crate::preferences::{load_preferences, resolve_cloud_url, save_preferences, AppPreferences};
use crate::tools::denylist::sanitize_user_path;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{Local, Utc};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::State;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use uuid::Uuid;

static OAUTH_SEQ: AtomicU64 = AtomicU64::new(0);
static OAUTH_CANCEL_NOTIFY: OnceLock<Mutex<Option<Arc<Notify>>>> = OnceLock::new();

fn oauth_cancel_slot() -> &'static Mutex<Option<Arc<Notify>>> {
    OAUTH_CANCEL_NOTIFY.get_or_init(|| Mutex::new(None))
}

fn begin_oauth_wait() -> (u64, Arc<Notify>) {
    let seq = OAUTH_SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    let notify = Arc::new(Notify::new());
    if let Ok(mut slot) = oauth_cancel_slot().lock() {
        if let Some(prev) = slot.replace(Arc::clone(&notify)) {
            prev.notify_waiters();
        }
    }
    (seq, notify)
}

fn finish_oauth_wait(seq: u64) {
    if OAUTH_SEQ.load(Ordering::SeqCst) == seq {
        if let Ok(mut slot) = oauth_cancel_slot().lock() {
            *slot = None;
        }
    }
}

#[tauri::command]
pub fn cancel_google_sign_in() {
    OAUTH_SEQ.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut slot) = oauth_cancel_slot().lock() {
        if let Some(notify) = slot.take() {
            notify.notify_waiters();
        }
    }
}

const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const GOOGLE_DRIVE_FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const GOOGLE_DRIVE_UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const SYNC_FILE_NAME: &str = "aegispc-sync-v1.json";
const OAUTH_SCOPES: &str = "openid email profile https://www.googleapis.com/auth/drive.appdata";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountOAuthConfig {
    pub google_client_id: String,
    #[serde(default)]
    pub google_client_secret: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudQuotaInfo {
    #[serde(default)]
    pub tier: Option<String>,
    pub daily_limit: i64,
    pub used_today: i64,
    pub remaining_today: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudDeviceInfo {
    pub id: String,
    pub device_name: String,
    pub os_version: String,
    pub app_version: String,
    pub last_seen_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAccountSession {
    pub sub: String,
    pub name: String,
    pub email: String,
    pub picture: Option<String>,
    pub access_token: String,
    pub expires_at_unix: i64,
    pub refresh_token_enc: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_sync_status: Option<String>,
    /// `"aegis_cloud" | "direct_google"`
    #[serde(default = "default_session_provider")]
    pub provider: String,
    #[serde(default)]
    pub aegis_jwt_enc: Option<String>,
    #[serde(default = "default_plan_tier")]
    pub plan_tier: String,
    #[serde(default)]
    pub quota: Option<CloudQuotaInfo>,
    #[serde(default)]
    pub sync_revision: i64,
    #[serde(default = "default_true_bool")]
    pub email_verified: bool,
    #[serde(default = "default_auth_provider")]
    pub auth_provider: String,
}

fn default_true_bool() -> bool {
    true
}

fn default_auth_provider() -> String {
    "google".to_string()
}

fn default_session_provider() -> String {
    "direct_google".to_string()
}

fn default_plan_tier() -> String {
    "free".to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    pub signed_in: bool,
    pub mode: String, // "local" | "google" | "email"
    pub oauth_configured: bool,
    pub configured_client_id_preview: Option<String>,
    pub name: String,
    pub email: Option<String>,
    pub picture: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_sync_status: Option<String>,
    pub provider: String,
    pub plan_tier: String,
    pub quota: Option<CloudQuotaInfo>,
    pub sync_revision: i64,
    pub cloud_url: Option<String>,
    pub device_id: String,
    pub auto_sync: bool,
    pub email_verified: bool,
    pub auth_provider: String,
    pub credential_storage_supported: bool,
    pub credential_storage_message: Option<String>,
}

fn credential_storage_supported() -> bool {
    if cfg!(target_os = "windows") {
        true
    } else if cfg!(target_os = "linux") {
        crate::platform::secret_service::is_secret_service_available()
    } else {
        false
    }
}

fn credential_storage_message() -> String {
    if cfg!(target_os = "windows") {
        "Windows DPAPI credential protection is available.".to_string()
    } else if cfg!(target_os = "linux") && crate::platform::secret_service::is_secret_service_available() {
        tr(
            "Linux Secret Service keyring with AES-256-GCM protection is available.",
            "Keyring Secret Service Linux dengan perlindungan AES-256-GCM tersedia.",
        )
        .to_string()
    } else {
        tr(
            "No Secret Service keyring (org.freedesktop.secrets) is available. Account sign-in stays disabled; no insecure fallback is used.",
            "Keyring Secret Service (org.freedesktop.secrets) tidak tersedia. Login akun dinonaktifkan; tidak ada fallback tidak aman yang dipakai.",
        )
        .to_string()
    }
}

fn ensure_credential_storage() -> Result<(), String> {
    if credential_storage_supported() {
        Ok(())
    } else {
        Err(credential_storage_message())
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailAuthStepResponse {
    pub ok: bool,
    pub requires_verification: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooldown_secs: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Returns the decrypted Aegis Cloud JWT if signed in via `aegis-cloud`.
pub fn load_cloud_jwt() -> Option<String> {
    let sess = load_session()?;
    let enc = sess.aegis_jwt_enc.as_deref()?;
    unprotect_secret(enc)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreferencesSubset {
    pub language: String,
    pub default_admin: bool,
    pub auto_start_requested: bool,
    pub start_minimized: bool,
    pub auto_check_updates: bool,
    pub fleet_watchlist: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRollbackSummary {
    pub created_at: String,
    pub trigger_title: String,
    pub category: String,
    pub summary_before_after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudSyncBundle {
    pub schema_version: u32,
    pub exported_at: String,
    pub app_version: String,
    pub preferences: SyncPreferencesSubset,
    pub recent_rollback_summaries: Vec<SyncRollbackSummary>,
}

#[derive(Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct GoogleUserInfo {
    sub: String,
    name: Option<String>,
    email: Option<String>,
    picture: Option<String>,
}

#[derive(Deserialize)]
struct DriveFileList {
    files: Option<Vec<DriveFileEntry>>,
}

#[derive(Deserialize)]
struct DriveFileEntry {
    id: String,
}

fn account_dir() -> Option<PathBuf> {
    crate::platform::paths::config_dir()
}

fn config_path() -> Option<PathBuf> {
    account_dir().map(|d| d.join("account_config.json"))
}

fn session_path() -> Option<PathBuf> {
    account_dir().map(|d| d.join("account_session.json"))
}

fn load_oauth_config() -> AccountOAuthConfig {
    let env_id = std::env::var("GOOGLE_CLIENT_ID")
        .unwrap_or_default()
        .trim()
        .to_string();
    let env_secret = std::env::var("GOOGLE_CLIENT_SECRET")
        .unwrap_or_default()
        .trim()
        .to_string();
    if !env_id.is_empty() {
        return AccountOAuthConfig {
            google_client_id: env_id,
            google_client_secret: env_secret,
        };
    }

    config_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|raw| serde_json::from_str::<AccountOAuthConfig>(&raw).ok())
        .unwrap_or_default()
}

fn mask_client_id(id: &str) -> Option<String> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 14 {
        return Some(trimmed.to_string());
    }
    let head: String = chars[..8].iter().collect();
    let tail: String = chars[chars.len() - 6..].iter().collect();
    Some(format!("{head}...{tail}"))
}

fn load_session() -> Option<StoredAccountSession> {
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }

    #[cfg(target_os = "linux")]
    {
        if !credential_storage_supported() {
            return None;
        }
        let sess = session_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<StoredAccountSession>(&raw).ok())?;

        // Fail closed: reject legacy XOR or plaintext tokens on Linux.
        if !sess.access_token.is_empty()
            && !sess
                .access_token
                .starts_with(crate::platform::secret_service::KEYRING_PREFIX)
        {
            return None;
        }
        if let Some(ref jwt) = sess.aegis_jwt_enc {
            if !jwt.starts_with(crate::platform::secret_service::KEYRING_PREFIX)
                || unprotect_secret_result(jwt).is_err()
            {
                return None;
            }
        }
        if let Some(ref rt) = sess.refresh_token_enc {
            if !rt.starts_with(crate::platform::secret_service::KEYRING_PREFIX) {
                return None;
            }
        }
        Some(sess)
    }

    #[cfg(target_os = "windows")]
    {
        let mut sess = session_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str::<StoredAccountSession>(&raw).ok())?;

        // Transparently migrate legacy `v1:` XOR tokens (and plaintext access_token) to `v2:dpapi:`
        let mut migrated = false;
        if let Some(ref rt) = sess.refresh_token_enc {
            if rt.starts_with("v1:") {
                match unprotect_secret_result(rt) {
                    Ok(plain) => {
                        sess.refresh_token_enc = Some(protect_secret(&plain).ok()?);
                        migrated = true;
                    }
                    Err(_) => return None,
                }
            }
        }
        if let Some(ref jwt) = sess.aegis_jwt_enc {
            if jwt.starts_with("v1:") {
                match unprotect_secret_result(jwt) {
                    Ok(plain) => {
                        sess.aegis_jwt_enc = Some(protect_secret(&plain).ok()?);
                        migrated = true;
                    }
                    Err(_) => return None,
                }
            }
        }
        if !sess.access_token.is_empty() && !sess.access_token.starts_with("v2:dpapi:") {
            sess.access_token = protect_secret(&sess.access_token).ok()?;
            migrated = true;
        }

        // Validate DPAPI integrity on load; if moved to another Windows user/PC, gracefully fall back to Local Profile
        if let Some(ref jwt) = sess.aegis_jwt_enc {
            if jwt.starts_with("v2:dpapi:") && unprotect_secret_result(jwt).is_err() {
                return None;
            }
        }
        if migrated {
            let _ = save_session(&sess);
        }
        Some(sess)
    }
}

fn save_session(sess: &StoredAccountSession) -> Result<(), String> {
    if !credential_storage_supported() {
        return Err(credential_storage_message());
    }
    let path = session_path()
        .ok_or_else(|| "Could not resolve the AegisPC configuration directory.".to_string())?;
    if let Some(parent) = path.parent() {
        crate::platform::paths::ensure_private_dir(parent)
            .map_err(|e| format!("Failed to create AegisPC config folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(sess)
        .map_err(|e| format!("Failed to serialize account session: {e}"))?;
    crate::platform::paths::write_private_file(&path, json.as_bytes())
        .map_err(|e| format!("Failed to save account session: {e}"))
}

fn delete_session() {
    if let Some(path) = session_path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Public helper to clear expired or revoked local cloud sessions cleanly.
pub fn clear_local_session() {
    delete_session();
    crate::platform::secret_service::clear_keyring_master_key();
}

const DPAPI_PREFIX: &str = "v2:dpapi:";

#[cfg(target_os = "windows")]
fn dpapi_protect_bytes(plain: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: plain.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if let Err(e) = res {
        return Err(format!("CryptProtectData failed: {e}"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let owned = slice.to_vec();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
    }
    Ok(owned)
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect_bytes(cipher: &[u8]) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: cipher.len() as u32,
        pbData: cipher.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if let Err(e) = res {
        return Err(format!("CryptUnprotectData failed: {e}"));
    }
    let slice = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) };
    let owned = slice.to_vec();
    unsafe {
        let _ = LocalFree(Some(HLOCAL(output.pbData as *mut core::ffi::c_void)));
    }
    Ok(owned)
}

#[cfg(target_os = "windows")]
fn legacy_xor_unprotect(body: &str) -> Result<String, String> {
    let raw = URL_SAFE_NO_PAD
        .decode(body)
        .map_err(|e| format!("Invalid legacy base64: {e}"))?;
    let key = b"AEGIS_LOCAL_CRED_V1";
    let plain: Vec<u8> = raw
        .iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % key.len()])
        .collect();
    String::from_utf8(plain).map_err(|e| format!("Invalid UTF-8 in legacy token: {e}"))
}

/// Encrypts sensitive tokens bound to the current Windows user via native Win32 DPAPI.
/// Output format: `v2:dpapi:<base64url>`.
/// On Linux, encrypts through the Secret Service keyring backend (`v2:keyring:...`)
/// and fails closed when no keyring is available.
pub(crate) fn protect_secret(plain: &str) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        if let Ok(cipher) = dpapi_protect_bytes(plain.as_bytes()) {
            return Ok(format!("{DPAPI_PREFIX}{}", URL_SAFE_NO_PAD.encode(cipher)));
        }
        // Preserve the legacy Windows fallback only when DPAPI itself is unavailable.
        let key = b"AEGIS_LOCAL_CRED_V1";
        let xored: Vec<u8> = plain
            .as_bytes()
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ key[i % key.len()])
            .collect();
        Ok(format!("v1:{}", URL_SAFE_NO_PAD.encode(xored)))
    }
    #[cfg(target_os = "linux")]
    {
        crate::platform::secret_service::protect_secret_linux(plain)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = plain;
        Err(credential_storage_message())
    }
}

pub(crate) fn unprotect_secret_result(encoded: &str) -> Result<String, String> {
    if encoded.starts_with(crate::platform::secret_service::KEYRING_PREFIX) {
        #[cfg(target_os = "linux")]
        {
            return crate::platform::secret_service::unprotect_secret_linux(encoded);
        }
        #[cfg(not(target_os = "linux"))]
        {
            return Err("Linux keyring ciphertext cannot be decrypted on this platform.".to_string());
        }
    }
    if let Some(body) = encoded.strip_prefix(DPAPI_PREFIX) {
        let raw = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|e| format!("Corrupted DPAPI base64: {e}"))?;
        #[cfg(target_os = "windows")]
        {
            let plain = dpapi_unprotect_bytes(&raw)?;
            return String::from_utf8(plain)
                .map_err(|e| format!("Invalid UTF-8 in decrypted token: {e}"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = raw;
            return Err(credential_storage_message());
        }
    }
    if let Some(body) = encoded.strip_prefix("v1:") {
        #[cfg(target_os = "windows")]
        {
            return legacy_xor_unprotect(body);
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = body;
            return Err(credential_storage_message());
        }
    }
    Err("Unrecognized secret encoding format.".to_string())
}

pub(crate) fn unprotect_secret(encoded: &str) -> Option<String> {
    unprotect_secret_result(encoded).ok()
}

pub fn generate_pkce_verifier() -> String {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 48];
    let _ = rng.fill(&mut bytes);
    URL_SAFE_NO_PAD.encode(bytes)
}

/// RFC 7636 S256 PKCE code challenge: `BASE64URL-ENCODE(SHA256(ASCII(code_verifier)))`.
pub fn compute_pkce_challenge(verifier: &str) -> String {
    let hash = digest(&SHA256, verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(hash.as_ref())
}

fn url_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn encode_form_body(params: &[(&str, String)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn url_decode_param(raw: &str) -> String {
    let mut bytes = Vec::with_capacity(raw.len());
    let src = raw.as_bytes();
    let mut i = 0;
    while i < src.len() {
        if src[i] == b'%' && i + 2 < src.len() {
            if let Ok(hex_str) = std::str::from_utf8(&src[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    bytes.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if src[i] == b'+' {
            bytes.push(b' ');
            i += 1;
            continue;
        }
        bytes.push(src[i]);
        i += 1;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn extract_query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        let mut it = pair.splitn(2, '=');
        let k = it.next()?;
        let v = it.next().unwrap_or("");
        if k == key {
            return Some(url_decode_param(v));
        }
    }
    None
}

/// Constructs a strictly privacy-safe sync bundle (zero secrets, API keys, or tokens).
pub fn build_safe_sync_bundle(
    prefs: &AppPreferences,
    rollbacks: Vec<SyncRollbackSummary>,
) -> CloudSyncBundle {
    let sanitized_rollbacks = rollbacks
        .into_iter()
        .take(20)
        .map(|r| SyncRollbackSummary {
            created_at: r.created_at,
            trigger_title: sanitize_user_path(&r.trigger_title),
            category: r.category,
            summary_before_after: sanitize_user_path(&r.summary_before_after),
        })
        .collect();

    CloudSyncBundle {
        schema_version: 1,
        exported_at: Utc::now().to_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        preferences: SyncPreferencesSubset {
            language: prefs.language.clone(),
            default_admin: prefs.default_admin,
            auto_start_requested: prefs.auto_start_requested,
            start_minimized: prefs.start_minimized,
            auto_check_updates: prefs.auto_check_updates,
            fleet_watchlist: prefs.fleet_watchlist.clone(),
        },
        recent_rollback_summaries: sanitized_rollbacks,
    }
}

pub fn apply_imported_sync_bundle(
    mut current: AppPreferences,
    bundle: &CloudSyncBundle,
) -> AppPreferences {
    if bundle.preferences.language == "en" || bundle.preferences.language == "id" {
        current.language = bundle.preferences.language.clone();
    }
    current.default_admin = bundle.preferences.default_admin;
    current.auto_start_requested = bundle.preferences.auto_start_requested;
    current.start_minimized = bundle.preferences.start_minimized;
    current.auto_check_updates = bundle.preferences.auto_check_updates;
    if !bundle.preferences.fleet_watchlist.is_empty() {
        current.fleet_watchlist = bundle.preferences.fleet_watchlist.clone();
    }
    current
}

fn build_status_snapshot() -> AccountStatus {
    let cfg = load_oauth_config();
    let prefs = load_preferences();
    let cloud_url = resolve_cloud_url();
    let configured = !cfg.google_client_id.trim().is_empty() || cloud_url.is_some();
    let preview = mask_client_id(&cfg.google_client_id);

    if let Some(sess) = load_session() {
        AccountStatus {
            signed_in: true,
            mode: if sess.auth_provider == "email" {
                "email".to_string()
            } else {
                "google".to_string()
            },
            oauth_configured: configured,
            configured_client_id_preview: preview,
            name: sess.name,
            email: Some(sess.email),
            picture: sess.picture,
            last_synced_at: sess.last_synced_at,
            last_sync_status: sess.last_sync_status,
            provider: sess.provider,
            plan_tier: sess.plan_tier,
            quota: sess.quota,
            sync_revision: sess.sync_revision,
            cloud_url,
            device_id: prefs.device_id,
            auto_sync: prefs.auto_sync,
            email_verified: sess.email_verified,
            auth_provider: sess.auth_provider,
            credential_storage_supported: credential_storage_supported(),
            credential_storage_message: Some(credential_storage_message()),
        }
    } else {
        AccountStatus {
            signed_in: false,
            mode: "local".to_string(),
            oauth_configured: configured,
            configured_client_id_preview: preview,
            name: "Local Profile".to_string(),
            email: None,
            picture: None,
            last_synced_at: None,
            last_sync_status: None,
            provider: if cloud_url.is_some() {
                "aegis_cloud".to_string()
            } else {
                "local".to_string()
            },
            plan_tier: "free".to_string(),
            quota: None,
            sync_revision: 0,
            cloud_url,
            device_id: prefs.device_id,
            auto_sync: prefs.auto_sync,
            email_verified: false,
            auth_provider: "local".to_string(),
            credential_storage_supported: credential_storage_supported(),
            credential_storage_message: Some(credential_storage_message()),
        }
    }
}

#[tauri::command]
pub async fn save_cloud_server_url(cloud_url: String) -> Result<AccountStatus, String> {
    tokio::task::spawn_blocking(move || -> Result<AccountStatus, String> {
        let trimmed = cloud_url.trim().trim_end_matches('/').to_string();
        if !trimmed.is_empty()
            && !(trimmed.starts_with("https://") || trimmed.starts_with("http://"))
        {
            return Err("Cloud server URL must start with https:// or http://.".to_string());
        }
        let mut prefs = load_preferences();
        prefs.cloud_url = trimmed;
        save_preferences(&prefs)?;
        Ok(build_status_snapshot())
    })
    .await
    .map_err(|e| format!("Save cloud URL error: {e}"))?
}

#[tauri::command]
pub async fn get_cloud_devices() -> Result<Vec<CloudDeviceInfo>, String> {
    let Some(cloud_url) = resolve_cloud_url() else {
        return Ok(Vec::new());
    };
    let Some(jwt) = load_cloud_jwt() else {
        return Ok(Vec::new());
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP error: {e}"))?;
    let resp = http
        .get(format!("{cloud_url}/v1/account/me"))
        .bearer_auth(&jwt)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        delete_session();
        return Err(tr(
            "SESSION_EXPIRED: Your session expired — please sign in again.",
            "SESSION_EXPIRED: Sesi Anda berakhir — silakan masuk kembali.",
        )
        .to_string());
    }
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let val: serde_json::Value = resp.json().await.map_err(|e| format!("Invalid JSON: {e}"))?;
    let devices = val
        .get("devices")
        .cloned()
        .and_then(|d| serde_json::from_value::<Vec<CloudDeviceInfo>>(d).ok())
        .unwrap_or_default();
    if let Some(q) = val
        .get("quota")
        .cloned()
        .and_then(|qv| serde_json::from_value::<CloudQuotaInfo>(qv).ok())
    {
        if let Some(mut sess) = load_session() {
            sess.quota = Some(q);
            let _ = save_session(&sess);
        }
    }
    Ok(devices)
}

#[tauri::command]
pub async fn remove_cloud_device(device_id: String) -> Result<bool, String> {
    let Some(cloud_url) = resolve_cloud_url() else {
        return Err("Aegis Cloud server URL is not configured.".to_string());
    };
    let Some(jwt) = load_cloud_jwt() else {
        return Err("Not signed in via Aegis Cloud.".to_string());
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP error: {e}"))?;
    let resp = http
        .delete(format!("{cloud_url}/v1/account/devices/{device_id}"))
        .bearer_auth(&jwt)
        .send()
        .await
        .map_err(|e| format!("Failed to remove device: {e}"))?;
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        delete_session();
        return Err(tr(
            "SESSION_EXPIRED: Your session expired — please sign in again.",
            "SESSION_EXPIRED: Sesi Anda berakhir — silakan masuk kembali.",
        )
        .to_string());
    }
    Ok(resp.status().is_success())
}

#[tauri::command]
pub async fn delete_cloud_account() -> Result<AccountStatus, String> {
    let cloud_url = require_cloud_url()?;
    let jwt = load_cloud_jwt().ok_or_else(|| {
        tr(
            "Not signed in via Aegis Cloud.",
            "Belum masuk melalui Aegis Cloud.",
        )
        .to_string()
    })?;
    let http = build_http_client()?;
    let resp = http
        .delete(format!("{cloud_url}/v1/account/me"))
        .bearer_auth(&jwt)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        delete_session();
        return Err(tr(
            "SESSION_EXPIRED: Your session expired — please sign in again.",
            "SESSION_EXPIRED: Sesi Anda berakhir — silakan masuk kembali.",
        )
        .to_string());
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(parse_cloud_auth_error(&text, status));
    }

    delete_session();
    Ok(build_status_snapshot())
}

#[tauri::command]
pub async fn get_account_status() -> Result<AccountStatus, String> {
    tokio::task::spawn_blocking(build_status_snapshot)
        .await
        .map_err(|e| format!("Account status error: {e}"))
}

#[tauri::command]
pub async fn save_google_oauth_config(
    client_id: String,
    client_secret: Option<String>,
) -> Result<AccountStatus, String> {
    tokio::task::spawn_blocking(move || -> Result<AccountStatus, String> {
        let path = config_path()
            .ok_or_else(|| "Could not resolve the AegisPC configuration directory.".to_string())?;
        if let Some(parent) = path.parent() {
            crate::platform::paths::ensure_private_dir(parent)
                .map_err(|e| format!("Failed to create config folder: {e}"))?;
        }
        let cfg = AccountOAuthConfig {
            google_client_id: client_id.trim().to_string(),
            google_client_secret: client_secret.unwrap_or_default().trim().to_string(),
        };
        let json = serde_json::to_string_pretty(&cfg)
            .map_err(|e| format!("Failed to serialize OAuth config: {e}"))?;
        crate::platform::paths::write_private_file(&path, json.as_bytes())
            .map_err(|e| format!("Failed to write OAuth config: {e}"))?;
        Ok(build_status_snapshot())
    })
    .await
    .map_err(|e| format!("Save OAuth config task error: {e}"))?
}

#[tauri::command]
pub async fn sign_in_with_google(app: tauri::AppHandle) -> Result<AccountStatus, String> {
    ensure_credential_storage()?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    // Check if Aegis Cloud backend is configured & exposes Google OAuth Client ID publicly
    let mut cloud_endpoint: Option<String> = None;
    let mut client_id_opt: Option<String> = None;
    if let Some(url) = resolve_cloud_url() {
        if let Ok(resp) = http.get(format!("{url}/v1/auth/config")).send().await {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<serde_json::Value>().await {
                    let ready = val
                        .get("googleAuthReady")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    if ready {
                        if let Some(cid) = val.get("googleClientId").and_then(|v| v.as_str()) {
                            if !cid.trim().is_empty() {
                                cloud_endpoint = Some(url);
                                client_id_opt = Some(cid.trim().to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    let local_cfg = load_oauth_config();
    let use_cloud_broker = cloud_endpoint.is_some();
    let client_id = client_id_opt
        .or_else(|| {
            let trimmed = local_cfg.google_client_id.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        })
        .ok_or_else(|| {
            tr(
                "Google Sign-In is not configured yet. Configure Aegis Cloud URL or add GOOGLE_CLIENT_ID in .env, or use Local Backup.",
                "Login Google belum dikonfigurasi. Atur URL Aegis Cloud atau tambahkan GOOGLE_CLIENT_ID di .env, atau gunakan Cadangan Lokal.",
            )
            .to_string()
        })?;

    let scopes = if use_cloud_broker {
        "openid email profile"
    } else {
        OAUTH_SCOPES
    };

    let verifier = generate_pkce_verifier();
    let challenge = compute_pkce_challenge(&verifier);
    let state_token = Uuid::new_v4().simple().to_string();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Failed to bind local OAuth callback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Failed to read callback port: {e}"))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let auth_url = format!(
        "{GOOGLE_AUTH_URL}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&access_type=offline&prompt=consent",
        url_encode(&client_id),
        url_encode(&redirect_uri),
        url_encode(scopes),
        url_encode(&challenge),
        url_encode(&state_token),
    );

    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_url(&auth_url, None::<&str>)
        .map_err(|e| format!("Failed to open default browser for Google sign-in: {e}"))?;

    let (oauth_seq, cancel_notify) = begin_oauth_wait();
    let accept_res = tokio::select! {
        res = tokio::time::timeout(Duration::from_secs(180), listener.accept()) => res,
        _ = cancel_notify.notified() => {
            finish_oauth_wait(oauth_seq);
            return Err(tr(
                "Google sign-in canceled.",
                "Login Google dibatalkan.",
            )
            .to_string());
        }
    };
    finish_oauth_wait(oauth_seq);

    let (mut stream, _) = accept_res
        .map_err(|_| {
            tr(
                "Google sign-in timed out after 3 minutes. Please try again.",
                "Login Google habis waktu setelah 3 menit. Silakan coba lagi.",
            )
            .to_string()
        })?
        .map_err(|e| format!("Callback accept error: {e}"))?;

    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).await.unwrap_or(0);
    let req_line = String::from_utf8_lossy(&buf[..n])
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    let path_and_query = req_line.split_whitespace().nth(1).unwrap_or("/");
    let query = path_and_query.splitn(2, '?').nth(1).unwrap_or("");

    let returned_state = extract_query_param(query, "state").unwrap_or_default();
    let code = extract_query_param(query, "code");

    let html_ok = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<!doctype html><html><body style=\"font-family:system-ui;background:#0e1016;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:100vh;margin:0\"><div style=\"text-align:center;padding:32px;border-radius:20px;border:1px solid #27272a;background:#141418\"><h2>Signed in to AegisPC</h2><p style=\"color:#a1a1aa\">You may safely close this tab and return to AegisPC.</p></div></body></html>";
    let html_err = "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<!doctype html><html><body style=\"font-family:system-ui;background:#0e1016;color:#f4f4f5;display:flex;align-items:center;justify-content:center;height:100vh;margin:0\"><div><h2>Sign-in canceled</h2><p>Return to AegisPC and try again.</p></div></body></html>";

    let Some(auth_code) = code else {
        let _ = stream.write_all(html_err.as_bytes()).await;
        return Err(tr(
            "Google sign-in was canceled or denied.",
            "Login Google dibatalkan atau ditolak.",
        )
        .to_string());
    };
    if !constant_time_eq::constant_time_eq(returned_state.as_bytes(), state_token.as_bytes()) {
        let _ = stream.write_all(html_err.as_bytes()).await;
        return Err("OAuth state mismatch. Please try again.".to_string());
    }
    let _ = stream.write_all(html_ok.as_bytes()).await;

    // Broker exchange via Aegis Cloud (no Google client secret stored in desktop binary!)
    if let Some(cloud_url) = cloud_endpoint {
        let prefs = load_preferences();
        let dev_name = crate::platform::client_device_name();
        let os_label = crate::platform::client_os_label();
        let exchange_body = serde_json::to_vec(&serde_json::json!({
            "code": auth_code,
            "codeVerifier": verifier,
            "redirectUri": redirect_uri,
            "deviceId": prefs.device_id,
            "deviceName": dev_name,
            "osVersion": os_label,
            "appVersion": env!("CARGO_PKG_VERSION"),
        }))
        .map_err(|e| format!("Failed to encode sign-in request: {e}"))?;
        let signed = client_attestation::attest_and_sign(
            &cloud_url,
            "POST",
            "/v1/auth/google/exchange",
            &exchange_body,
        )
        .await?;
        let ex_resp = client_attestation::apply_signed_headers(
            http.post(format!("{cloud_url}/v1/auth/google/exchange"))
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(exchange_body),
            &signed,
        )
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud auth broker: {e}"))?;

        if !ex_resp.status().is_success() {
            let status = ex_resp.status();
            let text = ex_resp.text().await.unwrap_or_default();
            return Err(parse_cloud_auth_error(&text, status));
        }

        let body: serde_json::Value = ex_resp
            .json()
            .await
            .map_err(|e| format!("Invalid auth broker JSON: {e}"))?;
        let jwt = body
            .get("token")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "Auth broker response missing JWT token.".to_string())?;
        let user_obj = body.get("user").cloned().unwrap_or_default();
        let quota = body
            .get("quota")
            .cloned()
            .and_then(|q| serde_json::from_value::<CloudQuotaInfo>(q).ok());

        let sess = StoredAccountSession {
            sub: user_obj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            name: user_obj.get("name").and_then(|v| v.as_str()).unwrap_or("AegisPC User").to_string(),
            email: user_obj.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            picture: user_obj.get("picture").and_then(|v| v.as_str()).map(|s| s.to_string()),
            access_token: String::new(),
            expires_at_unix: Utc::now().timestamp() + (30 * 86400),
            refresh_token_enc: None,
            last_synced_at: Some(Local::now().format("%H:%M").to_string()),
            last_sync_status: Some(tr("Connected via Aegis Cloud", "Terhubung via Aegis Cloud").to_string()),
            provider: "aegis_cloud".to_string(),
            aegis_jwt_enc: Some(protect_secret(jwt)?),
            plan_tier: user_obj.get("planTier").and_then(|v| v.as_str()).unwrap_or("free").to_string(),
            quota,
            sync_revision: 0,
            email_verified: user_obj.get("emailVerified").and_then(|v| v.as_bool()).unwrap_or(true),
            auth_provider: user_obj.get("authProvider").and_then(|v| v.as_str()).unwrap_or("google").to_string(),
        };
        save_session(&sess)?;
        return Ok(build_status_snapshot());
    }

    // Direct local Google PKCE fallback (when developer provides GOOGLE_CLIENT_ID in `.env`)
    let mut form_params = vec![
        ("code", auth_code),
        ("client_id", client_id),
        ("code_verifier", verifier),
        ("grant_type", "authorization_code".to_string()),
        ("redirect_uri", redirect_uri),
    ];
    if !local_cfg.google_client_secret.is_empty() {
        form_params.push(("client_secret", local_cfg.google_client_secret));
    }

    let token_resp = http
        .post(GOOGLE_TOKEN_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(encode_form_body(&form_params))
        .send()
        .await
        .map_err(|e| format!("Token exchange failed: {e}"))?;

    if !token_resp.status().is_success() {
        return Err(format!("Google token endpoint returned HTTP {}.", token_resp.status()));
    }

    let tokens: GoogleTokenResponse = token_resp
        .json()
        .await
        .map_err(|e| format!("Invalid token JSON: {e}"))?;

    let info: GoogleUserInfo = http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(&tokens.access_token)
        .send()
        .await
        .map_err(|e| format!("Userinfo fetch failed: {e}"))?
        .json()
        .await
        .map_err(|e| format!("Invalid userinfo JSON: {e}"))?;

    let expires_at_unix = Utc::now().timestamp() + tokens.expires_in.unwrap_or(3600) - 60;
    let sess = StoredAccountSession {
        sub: info.sub,
        name: info.name.unwrap_or_else(|| "Google User".to_string()),
        email: info.email.unwrap_or_default(),
        picture: info.picture,
        access_token: protect_secret(&tokens.access_token)?,
        expires_at_unix,
        refresh_token_enc: tokens
            .refresh_token
            .map(|rt| protect_secret(&rt))
            .transpose()?,
        last_synced_at: None,
        last_sync_status: Some(tr("Connected", "Terhubung").to_string()),
        provider: "direct_google".to_string(),
        aegis_jwt_enc: None,
        plan_tier: "free".to_string(),
        quota: None,
        sync_revision: 0,
        email_verified: true,
        auth_provider: "google".to_string(),
    };
    save_session(&sess)?;
    Ok(build_status_snapshot())
}

fn require_cloud_url() -> Result<String, String> {
    resolve_cloud_url().ok_or_else(|| {
        tr(
            "Aegis Cloud server URL is not configured yet.",
            "URL server Aegis Cloud belum dikonfigurasi.",
        )
        .to_string()
    })
}

fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))
}

fn parse_cloud_auth_error(text: &str, fallback_status: reqwest::StatusCode) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
        let code = val.get("errorCode").and_then(|v| v.as_str()).unwrap_or("");
        let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("");
        let cooldown = val.get("cooldownSecs").or_else(|| val.get("retryAfterSecs")).and_then(|v| v.as_i64()).unwrap_or(60);
        if code == "EMAIL_NOT_VERIFIED" {
            return format!("EMAIL_NOT_VERIFIED|{cooldown}|{msg}");
        }
        if !code.is_empty() && !msg.is_empty() {
            return format!("{code}: {msg}");
        }
        if !msg.is_empty() {
            return msg.to_string();
        }
    }
    format!("Aegis Cloud returned HTTP {fallback_status}.")
}

async fn finalize_cloud_auth_session(
    http: &reqwest::Client,
    cloud_url: &str,
    db: &DbState,
    body: serde_json::Value,
) -> Result<AccountStatus, String> {
    let jwt = body
        .get("token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Auth server response missing JWT token.".to_string())?;
    let user_obj = body.get("user").cloned().unwrap_or_default();
    let quota = body
        .get("quota")
        .cloned()
        .and_then(|q| serde_json::from_value::<CloudQuotaInfo>(q).ok());

    let mut sess = StoredAccountSession {
        sub: user_obj.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        name: user_obj.get("name").and_then(|v| v.as_str()).unwrap_or("AegisPC User").to_string(),
        email: user_obj.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        picture: user_obj.get("picture").and_then(|v| v.as_str()).map(|s| s.to_string()),
        access_token: String::new(),
        expires_at_unix: Utc::now().timestamp() + (30 * 86400),
        refresh_token_enc: None,
        last_synced_at: Some(Local::now().format("%H:%M").to_string()),
        last_sync_status: Some(tr("Connected via Aegis Cloud", "Terhubung via Aegis Cloud").to_string()),
        provider: "aegis_cloud".to_string(),
        aegis_jwt_enc: Some(protect_secret(jwt)?),
        plan_tier: user_obj.get("planTier").and_then(|v| v.as_str()).unwrap_or("free").to_string(),
        quota,
        sync_revision: 0,
        email_verified: user_obj.get("emailVerified").and_then(|v| v.as_bool()).unwrap_or(true),
        auth_provider: user_obj.get("authProvider").and_then(|v| v.as_str()).unwrap_or("email").to_string(),
    };

    // Initial cloud sync: pull existing profile if revision > 0, else push local preferences.
    let sync_get = match client_attestation::attest_and_sign(&cloud_url, "GET", "/v1/account/sync", &[]).await {
        Ok(signed) => client_attestation::apply_signed_headers(
            http.get(format!("{cloud_url}/v1/account/sync")).bearer_auth(jwt),
            &signed,
        )
        .send()
        .await
        .ok(),
        Err(_) => None,
    };
    if let Some(sync_resp) = sync_get
    {
        if sync_resp.status().is_success() {
            if let Ok(val) = sync_resp.json::<serde_json::Value>().await {
                let rev = val.get("revision").and_then(|v| v.as_i64()).unwrap_or(0);
                if rev > 0 {
                    sess.sync_revision = rev;
                    if let Some(prefs_val) = val.get("preferences") {
                        if let Ok(subset) = serde_json::from_value::<SyncPreferencesSubset>(prefs_val.clone()) {
                            let mut cur = load_preferences();
                            if subset.language == "en" || subset.language == "id" {
                                cur.language = subset.language;
                            }
                            cur.default_admin = subset.default_admin;
                            cur.auto_start_requested = subset.auto_start_requested;
                            cur.start_minimized = subset.start_minimized;
                            cur.auto_check_updates = subset.auto_check_updates;
                            if !subset.fleet_watchlist.is_empty() {
                                cur.fleet_watchlist = subset.fleet_watchlist;
                            }
                            let _ = save_preferences(&cur);
                        }
                    }
                    sess.last_sync_status = Some(tr("Synced from Aegis Cloud", "Disinkronkan dari Aegis Cloud").to_string());
                } else {
                    let prefs = load_preferences();
                    let rollbacks: Vec<SyncRollbackSummary> = db
                        .list_rollback_sessions(50)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|r| SyncRollbackSummary {
                            created_at: r.created_at,
                            trigger_title: r.trigger_title,
                            category: r.category,
                            summary_before_after: r.summary_before_after,
                        })
                        .collect();
                    let bundle = build_safe_sync_bundle(&prefs, rollbacks);
                    let put_body = serde_json::to_vec(&serde_json::json!({
                        "preferences": bundle.preferences,
                        "history": bundle.recent_rollback_summaries,
                    }))
                    .unwrap_or_default();
                    let put_signed = client_attestation::attest_and_sign(
                        &cloud_url,
                        "PUT",
                        "/v1/account/sync",
                        &put_body,
                    )
                    .await;
                    if let Ok(signed) = put_signed {
                    if let Ok(put_r) = client_attestation::apply_signed_headers(
                        http.put(format!("{cloud_url}/v1/account/sync"))
                            .bearer_auth(jwt)
                            .header(reqwest::header::CONTENT_TYPE, "application/json")
                            .body(put_body),
                        &signed,
                    )
                        .send()
                        .await
                    {
                        if let Ok(pv) = put_r.json::<serde_json::Value>().await {
                            sess.sync_revision = pv.get("revision").and_then(|v| v.as_i64()).unwrap_or(1);
                        }
                    }
                    }
                }
            }
        }
    }

    save_session(&sess)?;
    Ok(build_status_snapshot())
}

#[tauri::command]
pub async fn register_with_email(
    name: String,
    email: String,
    password: String,
) -> Result<EmailAuthStepResponse, String> {
    ensure_credential_storage()?;
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let resp = http
        .post(format!("{cloud_url}/v1/auth/register"))
        .json(&serde_json::json!({
            "name": name.trim(),
            "email": email.trim(),
            "password": password,
        }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let val: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(EmailAuthStepResponse {
        ok: true,
        requires_verification: val.get("requiresVerification").and_then(|v| v.as_bool()).unwrap_or(true),
        email: val.get("email").and_then(|v| v.as_str()).map(|s| s.to_string()),
        cooldown_secs: val.get("cooldownSecs").and_then(|v| v.as_i64()),
        message: None,
    })
}

#[tauri::command]
pub async fn verify_email_otp(
    db: State<'_, DbState>,
    email: String,
    code: String,
) -> Result<AccountStatus, String> {
    ensure_credential_storage()?;
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let prefs = load_preferences();
    let dev_name = crate::platform::client_device_name();
    let os_label = crate::platform::client_os_label();
    let verify_body = serde_json::to_vec(&serde_json::json!({
        "email": email.trim(),
        "code": code.trim(),
        "deviceId": prefs.device_id,
        "deviceName": dev_name,
        "osVersion": os_label,
        "appVersion": env!("CARGO_PKG_VERSION"),
    }))
    .map_err(|e| format!("Failed to encode verification request: {e}"))?;
    let signed = client_attestation::attest_and_sign(
        &cloud_url,
        "POST",
        "/v1/auth/verify-email",
        &verify_body,
    )
    .await?;
    let resp = client_attestation::apply_signed_headers(
        http.post(format!("{cloud_url}/v1/auth/verify-email"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(verify_body),
        &signed,
    )
    .send()
    .await
    .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let body: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("Invalid verify response JSON: {e}"))?;
    finalize_cloud_auth_session(&http, &cloud_url, db.inner(), body).await
}

#[tauri::command]
pub async fn resend_email_otp(
    email: String,
    purpose: String,
) -> Result<EmailAuthStepResponse, String> {
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let resp = http
        .post(format!("{cloud_url}/v1/auth/resend-otp"))
        .json(&serde_json::json!({
            "email": email.trim(),
            "purpose": purpose.trim(),
        }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let val: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(EmailAuthStepResponse {
        ok: true,
        requires_verification: true,
        email: Some(email.trim().to_ascii_lowercase()),
        cooldown_secs: val.get("cooldownSecs").and_then(|v| v.as_i64()).or(Some(60)),
        message: None,
    })
}

#[tauri::command]
pub async fn sign_in_with_email(
    db: State<'_, DbState>,
    email: String,
    password: String,
) -> Result<AccountStatus, String> {
    ensure_credential_storage()?;
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let prefs = load_preferences();
    let dev_name = crate::platform::client_device_name();
    let os_label = crate::platform::client_os_label();
    let login_body = serde_json::to_vec(&serde_json::json!({
        "email": email.trim(),
        "password": password,
        "deviceId": prefs.device_id,
        "deviceName": dev_name,
        "osVersion": os_label,
        "appVersion": env!("CARGO_PKG_VERSION"),
    }))
    .map_err(|e| format!("Failed to encode login request: {e}"))?;
    let signed = client_attestation::attest_and_sign(
        &cloud_url,
        "POST",
        "/v1/auth/login",
        &login_body,
    )
    .await?;
    let resp = client_attestation::apply_signed_headers(
        http.post(format!("{cloud_url}/v1/auth/login"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(login_body),
        &signed,
    )
    .send()
    .await
    .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let body: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("Invalid login response JSON: {e}"))?;
    finalize_cloud_auth_session(&http, &cloud_url, db.inner(), body).await
}

#[tauri::command]
pub async fn request_password_reset(email: String) -> Result<EmailAuthStepResponse, String> {
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let resp = http
        .post(format!("{cloud_url}/v1/auth/forgot-password"))
        .json(&serde_json::json!({ "email": email.trim() }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let val: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(EmailAuthStepResponse {
        ok: true,
        requires_verification: true,
        email: Some(email.trim().to_ascii_lowercase()),
        cooldown_secs: val.get("cooldownSecs").and_then(|v| v.as_i64()).or(Some(60)),
        message: None,
    })
}

#[tauri::command]
pub async fn confirm_password_reset(
    email: String,
    code: String,
    new_password: String,
) -> Result<EmailAuthStepResponse, String> {
    let cloud_url = require_cloud_url()?;
    let http = build_http_client()?;
    let resp = http
        .post(format!("{cloud_url}/v1/auth/reset-password"))
        .json(&serde_json::json!({
            "email": email.trim(),
            "code": code.trim(),
            "newPassword": new_password,
        }))
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;

    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(parse_cloud_auth_error(&text, status));
    }
    let val: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    Ok(EmailAuthStepResponse {
        ok: true,
        requires_verification: false,
        email: Some(email.trim().to_ascii_lowercase()),
        cooldown_secs: None,
        message: val.get("message").and_then(|v| v.as_str()).map(|s| s.to_string()),
    })
}

#[tauri::command]
pub async fn get_ai_quota_status() -> Result<Option<CloudQuotaInfo>, String> {
    let Some(cloud_url) = resolve_cloud_url() else {
        return Ok(None);
    };
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let prefs = load_preferences();
    if client_attestation::ensure_attested_device(
        &cloud_url,
        &prefs.device_id,
        env!("CARGO_PKG_VERSION"),
    )
    .await
    .is_err()
    {
        return Ok(None);
    }
    let send_quota = |http: &reqwest::Client| {
        let mut req = http.get(format!("{cloud_url}/v1/ai/quota"));
        if let Some(jwt) = load_cloud_jwt() {
            req = req.bearer_auth(jwt);
        }
        match client_attestation::sign_cloud_request("GET", "/v1/ai/quota", &[]) {
            Ok(headers) => client_attestation::apply_signed_headers(req, &headers),
            Err(_) => req.header("X-Aegis-Device-Id", prefs.device_id.clone()),
        }
    };
    let Ok(mut resp) = send_quota(&http).send().await else {
        return Ok(None);
    };
    if resp.status() == reqwest::StatusCode::FORBIDDEN {
        let body = resp.text().await.unwrap_or_default();
        if client_attestation::is_invalid_client_signature(403, &body)
            && client_attestation::force_reattest_device(
                &cloud_url,
                &prefs.device_id,
                env!("CARGO_PKG_VERSION"),
            )
            .await
            .is_ok()
        {
            let Ok(retried) = send_quota(&http).send().await else {
                return Ok(None);
            };
            resp = retried;
        } else {
            return Ok(None);
        }
    }
    if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
        if load_cloud_jwt().is_some() {
            delete_session();
        }
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Ok(None);
    }
    let quota = resp.json::<CloudQuotaInfo>().await.ok();
    if let Some(ref q) = quota {
        if let Some(mut sess) = load_session() {
            sess.quota = Some(q.clone());
            let _ = save_session(&sess);
        }
    }
    Ok(quota)
}

#[tauri::command]
pub async fn sign_out_account() -> Result<AccountStatus, String> {
    tokio::task::spawn_blocking(|| {
        delete_session();
        build_status_snapshot()
    })
    .await
    .map_err(|e| format!("Sign out error: {e}"))
}

async fn ensure_valid_access_token(
    http: &reqwest::Client,
    sess: &mut StoredAccountSession,
) -> Result<String, String> {
    if Utc::now().timestamp() < sess.expires_at_unix && !sess.access_token.is_empty() {
        #[cfg(target_os = "linux")]
        {
            return unprotect_secret_result(&sess.access_token);
        }
        #[cfg(not(target_os = "linux"))]
        {
            return unprotect_secret_result(&sess.access_token)
                .or_else(|_| Ok(sess.access_token.clone()));
        }
    }
    let cfg = load_oauth_config();
    let enc = sess
        .refresh_token_enc
        .as_deref()
        .ok_or_else(|| "Session expired. Please sign in again.".to_string())?;
    let refresh_token =
        unprotect_secret(enc).ok_or_else(|| "Could not decrypt refresh token.".to_string())?;

    let mut form_params = vec![
        ("client_id", cfg.google_client_id),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token".to_string()),
    ];
    if !cfg.google_client_secret.is_empty() {
        form_params.push(("client_secret", cfg.google_client_secret));
    }

    let resp = http
        .post(GOOGLE_TOKEN_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(encode_form_body(&form_params))
        .send()
        .await
        .map_err(|e| format!("Token refresh failed: {e}"))?;
    if !resp.status().is_success() {
        return Err("Session expired. Please sign in with Google again.".to_string());
    }
    let tokens: GoogleTokenResponse = resp
        .json()
        .await
        .map_err(|e| format!("Invalid refresh JSON: {e}"))?;
    sess.access_token = protect_secret(&tokens.access_token)?;
    sess.expires_at_unix = Utc::now().timestamp() + tokens.expires_in.unwrap_or(3600) - 60;
    if let Some(new_rt) = tokens.refresh_token {
        sess.refresh_token_enc = Some(protect_secret(&new_rt)?);
    }
    save_session(sess)?;
    Ok(tokens.access_token)
}

#[tauri::command]
pub async fn sync_account_cloud(db: State<'_, DbState>) -> Result<AccountStatus, String> {
    let mut sess = load_session().ok_or_else(|| {
        tr(
            "Sign in with Google first to use Cloud Sync.",
            "Masuk dengan Google terlebih dahulu untuk memakai Cloud Sync.",
        )
        .to_string()
    })?;

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    // Branch 1: Sync via Aegis Cloud backend (`PUT /v1/account/sync`)
    if sess.provider == "aegis_cloud" {
        let cloud_url = resolve_cloud_url().ok_or_else(|| {
            "Aegis Cloud server URL is not configured.".to_string()
        })?;
        let jwt = sess
            .aegis_jwt_enc
            .as_deref()
            .and_then(unprotect_secret)
            .ok_or_else(|| "Cloud session expired. Please sign in again.".to_string())?;

        let prefs = load_preferences();
        let rollbacks: Vec<SyncRollbackSummary> = db
            .list_rollback_sessions(50)
            .unwrap_or_default()
            .into_iter()
            .map(|r| SyncRollbackSummary {
                created_at: r.created_at,
                trigger_title: r.trigger_title,
                category: r.category,
                summary_before_after: r.summary_before_after,
            })
            .collect();
        let bundle = build_safe_sync_bundle(&prefs, rollbacks);

        let put_body = serde_json::to_vec(&serde_json::json!({
            "preferences": bundle.preferences,
            "history": bundle.recent_rollback_summaries,
        }))
        .map_err(|e| format!("Cloud sync upload failed: {e}"))?;
        let signed = client_attestation::attest_and_sign(
            &cloud_url,
            "PUT",
            "/v1/account/sync",
            &put_body,
        )
        .await?;
        let put_resp = client_attestation::apply_signed_headers(
            http.put(format!("{cloud_url}/v1/account/sync"))
                .bearer_auth(&jwt)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(put_body),
            &signed,
        )
        .send()
        .await
        .map_err(|e| format!("Cloud sync upload failed: {e}"))?;
        if put_resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            delete_session();
            return Err(tr(
                "SESSION_EXPIRED: Your session expired — please sign in again.",
                "SESSION_EXPIRED: Sesi Anda berakhir — silakan masuk kembali.",
            )
            .to_string());
        }
        if !put_resp.status().is_success() {
            return Err(format!("Cloud sync failed (HTTP {}).", put_resp.status()));
        }
        let body: serde_json::Value = put_resp.json().await.unwrap_or_default();
        if let Some(rev) = body.get("revision").and_then(|v| v.as_i64()) {
            sess.sync_revision = rev;
        }
        // Refresh quota silently
        if let Ok(me_resp) = http
            .get(format!("{cloud_url}/v1/account/me"))
            .bearer_auth(&jwt)
            .send()
            .await
        {
            if let Ok(me_val) = me_resp.json::<serde_json::Value>().await {
                if let Some(q) = me_val
                    .get("quota")
                    .cloned()
                    .and_then(|qv| serde_json::from_value::<CloudQuotaInfo>(qv).ok())
                {
                    sess.quota = Some(q);
                }
            }
        }
        sess.last_synced_at = Some(Local::now().format("%H:%M").to_string());
        sess.last_sync_status = Some(tr("Synced to Aegis Cloud", "Tersinkron ke Aegis Cloud").to_string());
        save_session(&sess)?;
        return Ok(build_status_snapshot());
    }

    let token = ensure_valid_access_token(&http, &mut sess).await?;

    let prefs = load_preferences();
    let rollbacks = db
        .list_rollback_sessions(20)
        .unwrap_or_default()
        .into_iter()
        .map(|r| SyncRollbackSummary {
            created_at: r.created_at,
            trigger_title: r.trigger_title,
            category: r.category,
            summary_before_after: r.summary_before_after,
        })
        .collect();
    let bundle = build_safe_sync_bundle(&prefs, rollbacks);
    let payload_json = serde_json::to_string_pretty(&bundle)
        .map_err(|e| format!("Failed to serialize sync bundle: {e}"))?;

    // Check if `aegispc-sync-v1.json` already exists in Drive `appDataFolder`
    let list_resp = http
        .get(format!(
            "{GOOGLE_DRIVE_FILES_URL}?spaces=appDataFolder&q=name%3D%27{SYNC_FILE_NAME}%27&fields=files(id)"
        ))
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| format!("Google Drive list failed: {e}"))?;

    if !list_resp.status().is_success() {
        return Err(format!("Google Drive returned HTTP {}.", list_resp.status()));
    }

    let listed: DriveFileList = list_resp
        .json()
        .await
        .map_err(|e| format!("Invalid Drive list JSON: {e}"))?;
    let existing_id = listed
        .files
        .and_then(|mut f| f.drain(..).next())
        .map(|e| e.id);

    if let Some(file_id) = existing_id {
        let up = http
            .patch(format!(
                "{GOOGLE_DRIVE_UPLOAD_URL}/{file_id}?uploadType=media"
            ))
            .bearer_auth(&token)
            .header("Content-Type", "application/json")
            .body(payload_json)
            .send()
            .await
            .map_err(|e| format!("Drive sync update failed: {e}"))?;
        if !up.status().is_success() {
            return Err(format!("Drive upload failed (HTTP {}).", up.status()));
        }
    } else {
        let boundary = format!("aegis-{}", Uuid::new_v4().simple());
        let meta = format!(
            "{{\"name\":\"{SYNC_FILE_NAME}\",\"parents\":[\"appDataFolder\"]}}"
        );
        let multipart = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/json\r\n\r\n{payload_json}\r\n--{boundary}--"
        );
        let up = http
            .post(format!("{GOOGLE_DRIVE_UPLOAD_URL}?uploadType=multipart"))
            .bearer_auth(&token)
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(multipart)
            .send()
            .await
            .map_err(|e| format!("Drive sync create failed: {e}"))?;
        if !up.status().is_success() {
            return Err(format!("Drive create failed (HTTP {}).", up.status()));
        }
    }

    let now_str = Local::now().format("%H:%M:%S").to_string();
    sess.last_synced_at = Some(now_str);
    sess.last_sync_status = Some(tr("Synced", "Tersinkron").to_string());
    save_session(&sess)?;
    Ok(build_status_snapshot())
}

#[tauri::command]
pub async fn export_local_profile_json(db: State<'_, DbState>) -> Result<String, String> {
    let cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let prefs = load_preferences();
        let rollbacks = cloned
            .list_rollback_sessions(20)
            .unwrap_or_default()
            .into_iter()
            .map(|r| SyncRollbackSummary {
                created_at: r.created_at,
                trigger_title: r.trigger_title,
                category: r.category,
                summary_before_after: r.summary_before_after,
            })
            .collect();
        let bundle = build_safe_sync_bundle(&prefs, rollbacks);
        let content = serde_json::to_string_pretty(&bundle)
            .map_err(|e| format!("Serialize profile error: {e}"))?;

        let dir = dirs::download_dir()
            .or_else(|| account_dir().map(|d| d.join("exports")))
            .ok_or_else(|| "Could not resolve Downloads directory.".to_string())?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create export folder: {e}"))?;
        let stamp = Local::now().format("%Y%m%d-%H%M%S");
        let path = dir.join(format!("aegispc-profile-{stamp}.json"));
        std::fs::write(&path, content)
            .map_err(|e| format!("Failed to write profile JSON: {e}"))?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| format!("Export profile task error: {e}"))?
}

#[tauri::command]
pub async fn import_local_profile_json(json_content: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let bundle: CloudSyncBundle = serde_json::from_str(&json_content)
            .map_err(|e| format!("Invalid AegisPC profile JSON: {e}"))?;
        if bundle.schema_version != 1 {
            return Err(format!("Unsupported profile schema version: {}", bundle.schema_version));
        }
        let merged = apply_imported_sync_bundle(load_preferences(), &bundle);
        save_preferences(&merged)?;
        Ok(tr_owned(
            format!(
                "Profile imported (v{}, {} rollback note(s)).",
                bundle.app_version,
                bundle.recent_rollback_summaries.len()
            ),
            format!(
                "Profil diimpor (v{}, {} ringkasan Rollback).",
                bundle.app_version,
                bundle.recent_rollback_summaries.len()
            ),
        ))
    })
    .await
    .map_err(|e| format!("Import profile task error: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::{
        apply_imported_sync_bundle, build_safe_sync_bundle, compute_pkce_challenge,
        SyncRollbackSummary,
    };
    #[cfg(target_os = "windows")]
    use super::{protect_secret, unprotect_secret};
    use crate::preferences::AppPreferences;

    #[test]
    fn computes_rfc7636_pkce_s256_challenge() {
        // Official RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(compute_pkce_challenge(verifier), expected);
    }

    #[test]
    fn sync_payload_excludes_sensitive_secrets() {
        let prefs = AppPreferences::default();
        let bundle = build_safe_sync_bundle(
            &prefs,
            vec![SyncRollbackSummary {
                created_at: "2026-12-29".to_string(),
                trigger_title: r"Cleanup C:\Users\Alice\AppData\Local\Temp".to_string(),
                category: "cleaner".to_string(),
                summary_before_after: "Freed 500 MB".to_string(),
            }],
        );
        let json = serde_json::to_string(&bundle).expect("serialize");
        let lower = json.to_ascii_lowercase();
        assert!(!lower.contains("api_key"));
        assert!(!lower.contains("apikey"));
        assert!(!lower.contains("client_secret"));
        assert!(!lower.contains("refresh_token"));
        assert!(!lower.contains("access_token"));
        assert!(json.contains("<USER>"));
        assert!(!json.contains("Alice"));
    }

    #[test]
    fn roundtrips_local_profile_export_import() {
        let original = AppPreferences {
            tos_accepted: true,
            tos_version: "1.0".to_string(),
            default_admin: false,
            auto_start_requested: false,
            start_minimized: true,
            language: "id".to_string(),
            fleet_watchlist: vec!["roblox".to_string()],
            auto_check_updates: false,
            glass_theme: "dark".to_string(),
            device_id: "dev-123".to_string(),
            cloud_url: String::new(),
            auto_sync: true,
            has_completed_tour: false,
        };
        let bundle = build_safe_sync_bundle(&original, Vec::new());
        let restored = apply_imported_sync_bundle(AppPreferences::default(), &bundle);
        assert_eq!(restored.language, "id");
        assert!(!restored.default_admin);
        assert!(!restored.auto_check_updates);
        assert_eq!(restored.fleet_watchlist, vec!["roblox".to_string()]);

        #[cfg(target_os = "windows")]
        {
            let enc = protect_secret("rt-test-secret-123").expect("windows DPAPI secret");
            assert_ne!(enc, "rt-test-secret-123");
            assert!(!enc.contains("rt-test-secret-123"));
            assert!(enc.starts_with("v2:dpapi:"));
            assert_eq!(unprotect_secret(&enc).as_deref(), Some("rt-test-secret-123"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert!(super::unprotect_secret_result("v1:abc").is_err());
            assert!(super::unprotect_secret_result("v2:keyring:truncated").is_err());
        }
        assert!(super::unprotect_secret_result("v2:dpapi:NOT_VALID_CIPHERTEXT!!!").is_err());
        assert!(super::unprotect_secret_result("unknown-prefix:abc").is_err());
    }
}
