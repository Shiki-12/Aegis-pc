//! Authentication Engine: Google OAuth2 Broker + Email/Password (Argon2id) + 6-Digit Email OTP.
//! Issues HS256 JWTs (30 days) ready for both desktop AegisPC and future web portals.

use crate::controls::{
    client_ip_string, record_auth_fail, record_otp_sent, reject_if_ip_blocked, reject_if_suspended,
    runtime_controls,
};
use crate::db::{effective_daily_limit, Db, QuotaStatus, UserRecord};
use crate::mailer::{send_password_reset_otp, send_verification_otp, MailerError};
use crate::rate_limit::{extract_client_ip, short_ip_hash};
use crate::AppState;
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{ConnectInfo, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};

const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GOOGLE_USERINFO_URL: &str = "https://www.googleapis.com/oauth2/v3/userinfo";
const GOOGLE_TOKENINFO_URL: &str = "https://oauth2.googleapis.com/tokeninfo";
const JWT_EXPIRY_DAYS: i64 = 30;
const MOBILE_OAUTH_TTL: StdDuration = StdDuration::from_secs(600);
const MOBILE_DEEP_LINK: &str = "aegispc://auth/callback";

#[derive(Clone, Default)]
pub struct MobileOAuthStore {
    inner: Arc<Mutex<MobileOAuthInner>>,
}

#[derive(Default)]
struct MobileOAuthInner {
    pending: HashMap<String, PendingMobileOAuth>,
    exchanges: HashMap<String, MobileExchange>,
}

struct PendingMobileOAuth {
    client_state: String,
    expires_at: Instant,
}

struct MobileExchange {
    user_id: String,
    client_state: String,
    expires_at: Instant,
}

impl MobileOAuthStore {
    fn prune(inner: &mut MobileOAuthInner) {
        let now = Instant::now();
        inner.pending.retain(|_, v| v.expires_at > now);
        inner.exchanges.retain(|_, v| v.expires_at > now);
    }

    pub fn insert_pending(&self, server_state: String, client_state: String) {
        if let Ok(mut inner) = self.inner.lock() {
            Self::prune(&mut inner);
            inner.pending.insert(
                server_state,
                PendingMobileOAuth {
                    client_state,
                    expires_at: Instant::now() + MOBILE_OAUTH_TTL,
                },
            );
        }
    }

    pub fn take_pending(&self, server_state: &str) -> Option<String> {
        let mut inner = self.inner.lock().ok()?;
        Self::prune(&mut inner);
        inner.pending.remove(server_state).map(|v| v.client_state)
    }

    pub fn insert_exchange(&self, code: String, user_id: String, client_state: String) {
        if let Ok(mut inner) = self.inner.lock() {
            Self::prune(&mut inner);
            inner.exchanges.insert(
                code,
                MobileExchange {
                    user_id,
                    client_state,
                    expires_at: Instant::now() + MOBILE_OAUTH_TTL,
                },
            );
        }
    }

    pub fn take_exchange(&self, code: &str, state: Option<&str>) -> Option<String> {
        let mut inner = self.inner.lock().ok()?;
        Self::prune(&mut inner);
        let entry = inner.exchanges.remove(code)?;
        if let Some(expected) = state.map(str::trim).filter(|s| !s.is_empty()) {
            if expected != entry.client_state {
                return None;
            }
        }
        Some(entry.user_id)
    }
}

#[derive(Debug, Deserialize)]
pub struct GoogleStartQuery {
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct GoogleCallbackQuery {
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn mobile_callback_redirect(code: &str, state: &str) -> String {
    format!(
        "{MOBILE_DEEP_LINK}?code={}&state={}",
        urlencoding_lite(code),
        urlencoding_lite(state)
    )
}

fn urlencoding_lite(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}
pub const OTP_MAX_ATTEMPTS: i64 = 5;
pub const OTP_HOURLY_LIMIT_PER_EMAIL: i64 = 5;
pub const PURPOSE_VERIFY_EMAIL: &str = "verify_email";
pub const PURPOSE_RESET_PASSWORD: &str = "reset_password";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub email: String,
    pub plan_tier: String,
    pub exp: usize,
    pub iat: usize,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleExchangeRequest {
    pub code: String,
    #[serde(default)]
    pub code_verifier: String,
    #[serde(default)]
    pub redirect_uri: String,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    pub name: String,
    pub email: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyEmailRequest {
    pub email: String,
    pub code: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResendOtpRequest {
    pub email: String,
    pub purpose: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub os_version: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForgotPasswordRequest {
    pub email: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetPasswordRequest {
    pub email: String,
    pub code: String,
    pub new_password: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleWebSignInRequest {
    pub credential: String,
}

#[derive(Debug, Deserialize)]
pub struct GoogleTokenInfo {
    #[serde(default)]
    pub sub: Option<String>,
    #[serde(default)]
    pub aud: Option<String>,
    #[serde(default)]
    pub iss: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<serde_json::Value>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GoogleTokenResponse {
    access_token: String,
}

#[derive(Debug, Deserialize)]
struct GoogleUserInfo {
    sub: String,
    email: Option<String>,
    // oauth2/v2 uses `verified_email`; OpenID Connect / oauth2/v3 uses `email_verified`.
    #[serde(default, alias = "email_verified")]
    verified_email: Option<bool>,
    name: Option<String>,
    picture: Option<String>,
}

impl GoogleUserInfo {
    fn email_is_verified(&self) -> bool {
        self.verified_email == Some(true)
    }
}

// ---------------------------------------------------------------------------
// Pure Helpers (Tested Directly)
// ---------------------------------------------------------------------------

pub fn normalize_email(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

pub fn is_valid_email(email: &str) -> bool {
    let trimmed = email.trim();
    if trimmed.len() < 5 || trimmed.len() > 160 || trimmed.contains(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = trimmed.split_once('@') else {
        return false;
    };
    if local.is_empty() || domain.is_empty() || domain.contains('@') {
        return false;
    }
    let Some((host, tld)) = domain.rsplit_once('.') else {
        return false;
    };
    !host.is_empty() && tld.len() >= 2 && !domain.starts_with('.') && !domain.ends_with('.')
}

pub fn validate_password(raw: &str) -> Result<(), &'static str> {
    let len = raw.chars().count();
    if len < 8 {
        return Err("Password must be at least 8 characters long.");
    }
    if len > 128 {
        return Err("Password must be 128 characters or fewer.");
    }
    Ok(())
}

pub fn hash_password_argon2(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Failed to hash password: {e}"))
}

pub fn verify_password_argon2(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

pub fn generate_6digit_otp() -> String {
    let num: u32 = rand::rngs::OsRng.gen_range(0..1_000_000);
    format!("{num:06}")
}

pub fn hash_otp(jwt_secret: &str, email: &str, purpose: &str, code: &str) -> String {
    let clean_email = normalize_email(email);
    let mut hasher = Sha256::new();
    hasher.update(format!("{jwt_secret}:{clean_email}:{purpose}:{}", code.trim()).as_bytes());
    hex::encode(hasher.finalize())
}

pub fn constant_time_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn otp_cooldown_remaining(db: &Db, email: &str, purpose: &str, cooldown_secs: i64) -> i64 {
    let Ok(Some(created_str)) = db.get_latest_otp_created_at(email, purpose) else {
        return 0;
    };
    let Ok(created_at) = DateTime::parse_from_rfc3339(&created_str) else {
        return 0;
    };
    let elapsed = (Utc::now() - created_at.with_timezone(&Utc)).num_seconds();
    (cooldown_secs - elapsed).max(0)
}

#[derive(Debug, PartialEq, Eq)]
pub enum OtpVerifyResult {
    Valid,
    NotFound,
    Expired,
    Locked,
    Invalid { remaining_attempts: i64 },
}

pub fn check_and_consume_otp(
    db: &Db,
    jwt_secret: &str,
    email: &str,
    purpose: &str,
    code: &str,
) -> Result<OtpVerifyResult, String> {
    let Some(otp) = db.get_latest_pending_otp(email, purpose)? else {
        return Ok(OtpVerifyResult::NotFound);
    };

    if otp.attempts >= OTP_MAX_ATTEMPTS {
        let _ = db.consume_otp(&otp.id);
        return Ok(OtpVerifyResult::Locked);
    }

    if let Ok(exp) = DateTime::parse_from_rfc3339(&otp.expires_at) {
        if Utc::now() > exp.with_timezone(&Utc) {
            let _ = db.consume_otp(&otp.id);
            return Ok(OtpVerifyResult::Expired);
        }
    }

    let candidate_hash = hash_otp(jwt_secret, email, purpose, code);
    if constant_time_eq_bytes(candidate_hash.as_bytes(), otp.code_hash.as_bytes()) {
        db.consume_otp(&otp.id)?;
        return Ok(OtpVerifyResult::Valid);
    }

    let attempts = db.increment_otp_attempts(&otp.id)?;
    if attempts >= OTP_MAX_ATTEMPTS {
        let _ = db.consume_otp(&otp.id);
        return Ok(OtpVerifyResult::Locked);
    }
    Ok(OtpVerifyResult::Invalid {
        remaining_attempts: (OTP_MAX_ATTEMPTS - attempts).max(0),
    })
}

/// Strictly allows only loopback redirect URIs (`http://127.0.0.1:<port>...` or `http://localhost:<port>...`).
pub fn validate_loopback_redirect_uri(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("http://127.0.0.1:") {
        r
    } else if let Some(r) = trimmed.strip_prefix("http://localhost:") {
        r
    } else {
        return Err("redirectUri must start with http://127.0.0.1: or http://localhost:".to_string());
    };

    let port_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if port_end == 0 {
        return Err("redirectUri must include a valid numeric loopback port.".to_string());
    }
    let port_str = &rest[..port_end];
    let port: u16 = port_str
        .parse()
        .map_err(|_| "redirectUri port is out of valid range (1-65535).".to_string())?;
    if port == 0 {
        return Err("redirectUri port cannot be 0.".to_string());
    }

    let after_port = &rest[port_end..];
    if !after_port.is_empty() && !(after_port.starts_with('/') || after_port.starts_with('?')) {
        return Err("redirectUri contains unexpected host/authority characters.".to_string());
    }

    Ok(())
}

pub fn issue_jwt(
    user_id: &str,
    email: &str,
    plan_tier: &str,
    secret: &str,
) -> Result<String, String> {
    let now = Utc::now();
    let exp = now + Duration::days(JWT_EXPIRY_DAYS);
    let claims = Claims {
        sub: user_id.to_string(),
        email: email.to_string(),
        plan_tier: plan_tier.to_string(),
        iat: now.timestamp() as usize,
        exp: exp.timestamp() as usize,
    };
    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| format!("Failed to sign JWT: {e}"))
}

pub fn verify_jwt(token: &str, secret: &str) -> Result<Claims, String> {
    let mut validation = Validation::default();
    validation.validate_exp = true;
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map(|data| data.claims)
    .map_err(|e| format!("Invalid or expired token: {e}"))
}

pub fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(axum::http::header::AUTHORIZATION)?.to_str().ok()?;
    let trimmed = value.trim();
    trimmed
        .strip_prefix("Bearer ")
        .or_else(|| trimmed.strip_prefix("bearer "))
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
}

pub fn authenticate_request(headers: &HeaderMap, secret: &str) -> Result<Claims, Response> {
    let Some(token) = extract_bearer_token(headers) else {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": "Missing Bearer JWT token." })),
        )
            .into_response());
    };
    verify_jwt(token, secret).map_err(|msg| {
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "error": msg })),
        )
            .into_response()
    })
}

/// JWT check plus server-side session state: the account must still exist and the token must have
/// been issued after the last password reset.
pub fn authenticate_session(state: &AppState, headers: &HeaderMap) -> Result<Claims, Response> {
    let claims = authenticate_request(headers, &state.config.jwt_secret)?;
    let cutoff = state.db.sessions_valid_after(&claims.sub).unwrap_or(i64::MAX);
    if (claims.iat as i64) < cutoff {
        return Err((
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "errorCode": "SESSION_REVOKED",
                "error": "Your session has ended. Please sign in again."
            })),
        )
            .into_response());
    }
    Ok(claims)
}

/// Spends the same Argon2 work as a real check so unknown emails are not distinguishable by timing.
fn burn_password_check(password: &str) {
    static DUMMY_HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let hash = DUMMY_HASH.get_or_init(|| {
        hash_password_argon2("aegis-timing-equalizer").unwrap_or_default()
    });
    let _ = verify_password_argon2(password, hash);
}

fn clip_field(raw: Option<&str>, max: usize) -> String {
    raw.unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect()
}

fn enforce_auth_rate_limit(state: &AppState, peer: SocketAddr, headers: &HeaderMap, tag: &str) -> Option<Response> {
    let client_ip = extract_client_ip(peer, headers);
    if let Some(resp) = reject_if_ip_blocked(state, client_ip) {
        return Some(resp);
    }
    if let Err(retry_after) = state
        .rate_limiter
        .check_and_hit_auth(client_ip, state.config.auth_ip_per_minute_limit)
    {
        tracing::warn!(
            "Rate-limited auth {tag} (ip_hash={}, retry_after={}s)",
            short_ip_hash(client_ip),
            retry_after
        );
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": "RATE_LIMITED",
                "error": format!("Too many requests. Please retry in {retry_after}s."),
                "retryAfterSecs": retry_after,
            })),
        )
            .into_response();
        if let Ok(hv) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(axum::http::header::RETRY_AFTER, hv);
        }
        return Some(resp);
    }
    None
}

/// Links a desktop device to the account. A device id is only accepted when this same request
/// carried a valid attestation signature for it (checked by the client gate), so nobody can attach
/// or rename someone else's device. Returns the rejection when the payload asks for a device
/// without that proof.
fn upsert_optional_device(
    db: &Db,
    headers: &HeaderMap,
    user_id: &str,
    device_id: Option<&str>,
    device_name: Option<&str>,
    os_version: Option<&str>,
    app_version: Option<&str>,
) -> Result<(), Response> {
    let Some(raw_dev_id) = device_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(());
    };
    if let Some(version) = app_version.map(str::trim).filter(|s| !s.is_empty()) {
        if !crate::attestation::client_version_is_supported(Some(version)) {
            return Err(crate::attestation::upgrade_required_response());
        }
    }
    let attested = headers
        .extensions_attested_device()
        .filter(|id| id == raw_dev_id);
    let Some(dev_id) = attested else {
        return Err((
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "errorCode": "CLIENT_ATTESTATION_REQUIRED",
                "error": "Registering a device requires a signed AegisPC request."
            })),
        )
            .into_response());
    };
    let dev_name = clip_field(device_name, 80);
    let dev_name = if dev_name.is_empty() { "Windows PC".to_string() } else { dev_name };
    let _ = db.upsert_device(
        user_id,
        &dev_id,
        &dev_name,
        &clip_field(os_version, 80),
        &clip_field(app_version, 32),
    );
    Ok(())
}

/// Device id proven by the client gate for this request, stored in a request header copy.
trait AttestedDevice {
    fn extensions_attested_device(&self) -> Option<String>;
}

pub const ATTESTED_DEVICE_HEADER: &str = "x-aegis-attested-device";

impl AttestedDevice for HeaderMap {
    fn extensions_attested_device(&self) -> Option<String> {
        self.get(ATTESTED_DEVICE_HEADER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }
}

fn build_auth_success_response(state: &AppState, user: &UserRecord) -> Response {
    if let Some(resp) = reject_if_suspended(user) {
        return resp;
    }
    let jwt = match issue_jwt(&user.id, &user.email, &user.plan_tier, &state.config.jwt_secret) {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    let runtime = runtime_controls(state);
    let daily_limit = effective_daily_limit(user, runtime.verified_daily_limit);
    let subject_key = format!("user:{}", user.id);
    let quota = state
        .db
        .compute_quota(&subject_key, daily_limit)
        .unwrap_or(QuotaStatus {
            tier: "verified".to_string(),
            daily_limit,
            used_today: 0,
            remaining_today: daily_limit,
        });

    (
        StatusCode::OK,
        Json(json!({
            "token": jwt,
            "user": {
                "id": user.id,
                "email": user.email,
                "name": user.name,
                "picture": user.picture,
                "planTier": user.plan_tier,
                "emailVerified": user.email_verified,
                "authProvider": user.auth_provider,
            },
            "quota": quota,
        })),
    )
        .into_response()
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

fn encode_form_body(params: &[(&str, &str)]) -> String {
    params
        .iter()
        .map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

// ---------------------------------------------------------------------------
// Public Auth Endpoints
// ---------------------------------------------------------------------------

pub fn validate_google_tokeninfo(
    info: &GoogleTokenInfo,
    expected_client_id: &str,
) -> Result<(String, String, String, Option<String>), &'static str> {
    let aud = info.aud.as_deref().map(str::trim).unwrap_or("");
    if aud.is_empty() || aud != expected_client_id.trim() {
        return Err("Google token audience does not match this application.");
    }

    let iss = info.iss.as_deref().map(str::trim).unwrap_or("");
    if iss != "accounts.google.com" && iss != "https://accounts.google.com" {
        return Err("Google token issuer is invalid.");
    }

    let verified = match &info.email_verified {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::String(s)) => s.trim().eq_ignore_ascii_case("true"),
        _ => false,
    };
    if !verified {
        return Err("Google account email is not verified.");
    }

    let sub = info.sub.as_deref().map(str::trim).unwrap_or("");
    if sub.is_empty() {
        return Err("Google token is missing subject identifier.");
    }

    let email = info
        .email
        .as_deref()
        .map(normalize_email)
        .unwrap_or_default();
    if !is_valid_email(&email) {
        return Err("Google token does not contain a valid email address.");
    }

    let name = info
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("AegisPC User")
        .to_string();
    let picture = info
        .picture
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());

    Ok((sub.to_string(), email, name, picture))
}

/// `GET /v1/auth/config` — Public safe metadata (never leaks secrets).
pub async fn get_auth_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    let runtime = runtime_controls(&state);
    Json(json!({
        "googleAuthReady": state.config.google_auth_ready(),
        "googleClientId": state.config.google_client_id,
        "googleWebClientId": state.config.google_web_client_id,
        "emailAuthReady": state.config.email_auth_ready(),
        "managedAiReady": crate::controls::ai_gateway_ready(&state),
        "aiGatewayEnabled": runtime.ai_gateway_enabled,
        "defaultModel": runtime.active_ai_model,
        "guestDailyLimit": runtime.guest_daily_limit,
        "verifiedDailyLimit": runtime.verified_daily_limit,
        "guestAiEnabled": runtime.guest_ai_enabled,
        "anonIpDailyLimit": runtime.anon_ip_daily_limit,
    }))
}

/// `POST /v1/auth/register` — Creates unverified email account & sends 6-digit OTP via Resend.
pub async fn register_email(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<RegisterRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "register") {
        return resp;
    }

    let name = payload.name.trim();
    if name.chars().count() < 2 || name.chars().count() > 60 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "INVALID_NAME", "error": "Name must be between 2 and 60 characters." })),
        )
            .into_response();
    }

    let email = normalize_email(&payload.email);
    if !is_valid_email(&email) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "INVALID_EMAIL", "error": "Please enter a valid email address." })),
        )
            .into_response();
    }

    if let Err(msg) = validate_password(&payload.password) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "WEAK_PASSWORD", "error": msg })),
        )
            .into_response();
    }

    if !state.config.email_auth_ready() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "errorCode": "EMAIL_AUTH_NOT_CONFIGURED",
                "error": "Email verification service is not configured on the server yet. Use Google Sign-In for now."
            })),
        )
            .into_response();
    }

    let pw_hash = match hash_password_argon2(&payload.password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    let existing = match state.db.get_user_by_email_lower(&email) {
        Ok(u) => u,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if let Some(ref user) = existing {
        if user.email_verified {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "ok": false,
                    "errorCode": "EMAIL_ALREADY_REGISTERED",
                    "error": "This email is already registered. Please sign in or reset your password."
                })),
            )
                .into_response();
        }
        if let Err(e) = state.db.update_unverified_email_user(&user.id, name) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    } else if let Err(e) = state.db.create_email_user(name, &email, &pw_hash) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }

    let remaining = otp_cooldown_remaining(
        &state.db,
        &email,
        PURPOSE_VERIFY_EMAIL,
        state.config.otp_resend_cooldown_secs,
    );
    if remaining == 0 {
        let hourly = state.db.count_recent_otps_for_email(&email, 60).unwrap_or(0);
        if hourly >= OTP_HOURLY_LIMIT_PER_EMAIL {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({
                    "ok": false,
                    "errorCode": "OTP_HOURLY_LIMIT",
                    "error": "Too many verification codes requested for this email. Please try again in an hour."
                })),
            )
                .into_response();
        }
        let code = generate_6digit_otp();
        let code_hash = hash_otp(&state.config.jwt_secret, &email, PURPOSE_VERIFY_EMAIL, &code);
        let _ = state.db.invalidate_pending_otps(&email, PURPOSE_VERIFY_EMAIL);
        if let Err(e) = state.db.create_email_otp(
            &email,
            PURPOSE_VERIFY_EMAIL,
            &code_hash,
            state.config.otp_ttl_minutes,
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
        if let Err(err) = send_verification_otp(&state.http, &state.config, &email, name, &code).await {
            return match err {
                MailerError::NotConfigured => (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(json!({ "ok": false, "errorCode": "EMAIL_AUTH_NOT_CONFIGURED", "error": "Email provider is not configured." })),
                )
                    .into_response(),
                MailerError::SendFailed(msg) => (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "ok": false, "errorCode": "EMAIL_SEND_FAILED", "error": msg })),
                )
                    .into_response(),
            };
        }
        record_otp_sent(
            &state,
            None,
            Some(&client_ip_string(peer, &headers)),
        );
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "requiresVerification": true,
            "email": email,
            "cooldownSecs": if remaining > 0 { remaining } else { state.config.otp_resend_cooldown_secs },
        })),
    )
        .into_response()
}

/// `POST /v1/auth/verify-email` — Verifies 6-digit OTP, marks email verified, returns JWT + quota.
pub async fn verify_email_otp(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<VerifyEmailRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "verify_email") {
        return resp;
    }

    let email = normalize_email(&payload.email);
    let code = payload.code.trim();
    if !is_valid_email(&email) || code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "INVALID_OTP", "error": "Enter a valid 6-digit verification code." })),
        )
            .into_response();
    }

    match check_and_consume_otp(&state.db, &state.config.jwt_secret, &email, PURPOSE_VERIFY_EMAIL, code) {
        Ok(OtpVerifyResult::Valid) => {}
        Ok(OtpVerifyResult::NotFound) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_NOT_FOUND", "error": "No active verification code found. Please request a new code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Expired) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_EXPIRED", "error": "Verification code expired. Please request a new code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Locked) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_LOCKED", "error": "Too many incorrect attempts. Please request a new verification code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Invalid { remaining_attempts }) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "errorCode": "INVALID_OTP",
                    "remainingAttempts": remaining_attempts,
                    "error": format!("Incorrect code. {remaining_attempts} attempt(s) remaining."),
                })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }

    let Some(user) = state
        .db
        .get_user_by_email_lower(&email)
        .ok()
        .flatten()
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Account not found." })),
        )
            .into_response();
    };

    let verified_user = match state.db.mark_user_verified_and_login(&user.id) {
        Ok(Some(u)) => u,
        Ok(None) => user,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if let Err(resp) = upsert_optional_device(
        &state.db,
        &headers,
        &verified_user.id,
        payload.device_id.as_deref(),
        payload.device_name.as_deref(),
        payload.os_version.as_deref(),
        payload.app_version.as_deref(),
    ) {
        return resp;
    }

    build_auth_success_response(&state, &verified_user)
}

/// `POST /v1/auth/resend-otp` — Resends 6-digit OTP enforcing cooldown.
pub async fn resend_otp(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<ResendOtpRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "resend_otp") {
        return resp;
    }

    let email = normalize_email(&payload.email);
    let purpose = payload.purpose.trim();
    if !is_valid_email(&email)
        || (purpose != PURPOSE_VERIFY_EMAIL && purpose != PURPOSE_RESET_PASSWORD)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Provide a valid email and OTP purpose." })),
        )
            .into_response();
    }

    if !state.config.email_auth_ready() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "errorCode": "EMAIL_AUTH_NOT_CONFIGURED", "error": "Email provider is not configured." })),
        )
            .into_response();
    }

    let remaining = otp_cooldown_remaining(
        &state.db,
        &email,
        purpose,
        state.config.otp_resend_cooldown_secs,
    );
    if remaining > 0 {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": "OTP_COOLDOWN",
                "retryAfterSecs": remaining,
                "error": format!("Please wait {remaining}s before requesting another code."),
            })),
        )
            .into_response();
    }

    let hourly = state.db.count_recent_otps_for_email(&email, 60).unwrap_or(0);
    if hourly >= OTP_HOURLY_LIMIT_PER_EMAIL {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": "OTP_HOURLY_LIMIT",
                "error": "Too many verification codes requested for this email. Please try again in an hour."
            })),
        )
            .into_response();
    }

    if let Ok(Some(user)) = state.db.get_user_by_email_lower(&email) {
        if purpose == PURPOSE_VERIFY_EMAIL && user.email_verified {
            return (
                StatusCode::OK,
                Json(json!({ "ok": true, "cooldownSecs": state.config.otp_resend_cooldown_secs })),
            )
                .into_response();
        }
        let code = generate_6digit_otp();
        let code_hash = hash_otp(&state.config.jwt_secret, &email, purpose, &code);
        let _ = state.db.invalidate_pending_otps(&email, purpose);
        if state
            .db
            .create_email_otp(&email, purpose, &code_hash, state.config.otp_ttl_minutes)
            .is_ok()
        {
            let res = if purpose == PURPOSE_VERIFY_EMAIL {
                send_verification_otp(&state.http, &state.config, &email, &user.name, &code).await
            } else {
                send_password_reset_otp(&state.http, &state.config, &email, &code).await
            };
            if let Err(MailerError::SendFailed(msg)) = res {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({ "ok": false, "errorCode": "EMAIL_SEND_FAILED", "error": msg })),
                )
                    .into_response();
            }
            if res.is_ok() {
                record_otp_sent(
                    &state,
                    Some(&user.id),
                    Some(&client_ip_string(peer, &headers)),
                );
            }
        }
    }

    (
        StatusCode::OK,
        Json(json!({ "ok": true, "cooldownSecs": state.config.otp_resend_cooldown_secs })),
    )
        .into_response()
}

/// `POST /v1/auth/login` — Authenticates verified email + password using Argon2id.
pub async fn login_email(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<LoginRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "login") {
        return resp;
    }

    let email = normalize_email(&payload.email);
    if !is_valid_email(&email) || payload.password.is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "errorCode": "INVALID_CREDENTIALS", "error": "Invalid email or password." })),
        )
            .into_response();
    }

    let Some(user) = state.db.get_user_by_email_lower(&email).ok().flatten() else {
        burn_password_check(&payload.password);
        record_auth_fail(&state, Some(&client_ip_string(peer, &headers)));
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "errorCode": "INVALID_CREDENTIALS", "error": "Invalid email or password." })),
        )
            .into_response();
    };

    let Some(ref pw_hash) = user.password_hash else {
        burn_password_check(&payload.password);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "errorCode": "GOOGLE_ACCOUNT_ONLY",
                "error": "This email is registered with Google Sign-In. Continue with Google or use Forgot Password to set a password."
            })),
        )
            .into_response();
    };

    if !verify_password_argon2(&payload.password, pw_hash) {
        record_auth_fail(&state, Some(&client_ip_string(peer, &headers)));
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "ok": false, "errorCode": "INVALID_CREDENTIALS", "error": "Invalid email or password." })),
        )
            .into_response();
    }

    if let Some(resp) = reject_if_suspended(&user) {
        return resp;
    }

    if !user.email_verified {
        let remaining = otp_cooldown_remaining(
            &state.db,
            &email,
            PURPOSE_VERIFY_EMAIL,
            state.config.otp_resend_cooldown_secs,
        );
        if remaining == 0 && state.config.email_auth_ready() {
            let code = generate_6digit_otp();
            let code_hash = hash_otp(&state.config.jwt_secret, &email, PURPOSE_VERIFY_EMAIL, &code);
            let _ = state.db.invalidate_pending_otps(&email, PURPOSE_VERIFY_EMAIL);
            if state
                .db
                .create_email_otp(
                    &email,
                    PURPOSE_VERIFY_EMAIL,
                    &code_hash,
                    state.config.otp_ttl_minutes,
                )
                .is_ok()
            {
                if send_verification_otp(&state.http, &state.config, &email, &user.name, &code)
                    .await
                    .is_ok()
                {
                    record_otp_sent(
                        &state,
                        Some(&user.id),
                        Some(&client_ip_string(peer, &headers)),
                    );
                }
            }
        }
        return (
            StatusCode::FORBIDDEN,
            Json(json!({
                "ok": false,
                "errorCode": "EMAIL_NOT_VERIFIED",
                "email": email,
                "cooldownSecs": if remaining > 0 { remaining } else { state.config.otp_resend_cooldown_secs },
                "error": "Please verify your email with the 6-digit code we sent before signing in."
            })),
        )
            .into_response();
    }

    let _ = state.db.touch_user_login(&user.id);
    if let Err(resp) = upsert_optional_device(
        &state.db,
        &headers,
        &user.id,
        payload.device_id.as_deref(),
        payload.device_name.as_deref(),
        payload.os_version.as_deref(),
        payload.app_version.as_deref(),
    ) {
        return resp;
    }

    build_auth_success_response(&state, &user)
}

/// `POST /v1/auth/forgot-password` — Always returns generic 200 OK to prevent email enumeration.
pub async fn forgot_password(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<ForgotPasswordRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "forgot_password") {
        return resp;
    }

    let email = normalize_email(&payload.email);
    if is_valid_email(&email) && state.config.email_auth_ready() {
        if let Ok(Some(user)) = state.db.get_user_by_email_lower(&email) {
            let remaining = otp_cooldown_remaining(
                &state.db,
                &email,
                PURPOSE_RESET_PASSWORD,
                state.config.otp_resend_cooldown_secs,
            );
            if remaining == 0 {
                // Silently skip when the hourly cap is hit: a distinct response would reveal that the email exists.
                let hourly = state.db.count_recent_otps_for_email(&email, 60).unwrap_or(0);
                if hourly >= OTP_HOURLY_LIMIT_PER_EMAIL {
                    return (
                        StatusCode::OK,
                        Json(json!({
                            "ok": true,
                            "cooldownSecs": state.config.otp_resend_cooldown_secs,
                        })),
                    )
                        .into_response();
                }
                let code = generate_6digit_otp();
                let code_hash = hash_otp(&state.config.jwt_secret, &email, PURPOSE_RESET_PASSWORD, &code);
                let _ = state.db.invalidate_pending_otps(&email, PURPOSE_RESET_PASSWORD);
                if state
                    .db
                    .create_email_otp(
                        &email,
                        PURPOSE_RESET_PASSWORD,
                        &code_hash,
                        state.config.otp_ttl_minutes,
                    )
                    .is_ok()
                {
                    if send_password_reset_otp(&state.http, &state.config, &email, &code)
                        .await
                        .is_ok()
                    {
                        record_otp_sent(
                            &state,
                            Some(&user.id),
                            Some(&client_ip_string(peer, &headers)),
                        );
                    }
                }
            }
        }
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "cooldownSecs": state.config.otp_resend_cooldown_secs,
        })),
    )
        .into_response()
}

/// `POST /v1/auth/reset-password` — Verifies reset OTP and replaces password with Argon2id hash.
pub async fn reset_password(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<ResetPasswordRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "reset_password") {
        return resp;
    }

    let email = normalize_email(&payload.email);
    let code = payload.code.trim();
    if !is_valid_email(&email) || code.len() != 6 || !code.chars().all(|c| c.is_ascii_digit()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "INVALID_OTP", "error": "Enter a valid 6-digit reset code." })),
        )
            .into_response();
    }
    if let Err(msg) = validate_password(&payload.new_password) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "errorCode": "WEAK_PASSWORD", "error": msg })),
        )
            .into_response();
    }

    match check_and_consume_otp(&state.db, &state.config.jwt_secret, &email, PURPOSE_RESET_PASSWORD, code) {
        Ok(OtpVerifyResult::Valid) => {}
        Ok(OtpVerifyResult::NotFound) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_NOT_FOUND", "error": "No active reset code found. Please request a new code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Expired) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_EXPIRED", "error": "Reset code expired. Please request a new code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Locked) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "errorCode": "OTP_LOCKED", "error": "Too many incorrect attempts. Please request a new reset code." })),
            )
                .into_response();
        }
        Ok(OtpVerifyResult::Invalid { remaining_attempts }) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "errorCode": "INVALID_OTP",
                    "remainingAttempts": remaining_attempts,
                    "error": format!("Incorrect code. {remaining_attempts} attempt(s) remaining."),
                })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }

    let Some(user) = state.db.get_user_by_email_lower(&email).ok().flatten() else {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Account not found." })),
        )
            .into_response();
    };

    let pw_hash = match hash_password_argon2(&payload.new_password) {
        Ok(h) => h,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if let Err(e) = state
        .db
        .update_user_password_and_verify(&user.id, &pw_hash, user.google_sub.is_some())
    {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }
    if let Err(e) = state.db.invalidate_user_sessions(&user.id) {
        tracing::error!("Invalidate sessions after password reset: {e}");
    }

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "message": "Password updated. You can now sign in with your new password."
        })),
    )
        .into_response()
}

/// `POST /v1/auth/google/exchange` — Exchanges PKCE code using server-held Google secret.
pub async fn exchange_google_code(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<GoogleExchangeRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "google_exchange") {
        return resp;
    }
    let (Some(ref client_id), Some(ref client_secret)) = (
        state.config.google_client_id.as_ref(),
        state.config.google_client_secret.as_ref(),
    ) else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "Google OAuth2 is not configured on this server." })),
        )
            .into_response();
    };

    if payload.code_verifier.trim().is_empty() {
        return exchange_mobile_one_time_code(&state, &headers, &payload);
    }

    if payload.code.trim().is_empty() || payload.code_verifier.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Missing authorization code or codeVerifier." })),
        )
            .into_response();
    }

    if let Err(err) = validate_loopback_redirect_uri(&payload.redirect_uri) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": err })),
        )
            .into_response();
    }

    let form_body = encode_form_body(&[
        ("code", payload.code.trim()),
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("code_verifier", payload.code_verifier.trim()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", payload.redirect_uri.trim()),
    ]);

    let token_resp = match state
        .http
        .post(GOOGLE_TOKEN_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("Google token exchange request failed: {e}");
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": "Failed to reach Google OAuth2 endpoint." })),
            )
                .into_response();
        }
    };

    if !token_resp.status().is_success() {
        let code = token_resp.status().as_u16();
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("Google rejected authorization code (HTTP {code}).") })),
        )
            .into_response();
    }

    let tokens: GoogleTokenResponse = match token_resp.json().await {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": format!("Invalid Google token payload: {e}") })),
            )
                .into_response();
        }
    };

    let info_resp = match state
        .http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(&tokens.access_token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": "Failed to verify Google user profile." })),
            )
                .into_response();
        }
    };

    let info: GoogleUserInfo = match info_resp.json().await {
        Ok(u) => u,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": format!("Invalid Google userinfo JSON: {e}") })),
            )
                .into_response();
        }
    };

    let email = normalize_email(info.email.as_deref().unwrap_or(""));
    if !info.email_is_verified() || !is_valid_email(&email) || info.sub.trim().is_empty() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "errorCode": "GOOGLE_EMAIL_UNVERIFIED",
                "error": "Google did not confirm a verified email address for this account."
            })),
        )
            .into_response();
    }
    let name = info.name.unwrap_or_else(|| "AegisPC User".to_string());
    let user = match state
        .db
        .upsert_google_user(&info.sub, &email, &name, info.picture.as_deref())
    {
        Ok(u) => u,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if let Err(resp) = upsert_optional_device(
        &state.db,
        &headers,
        &user.id,
        payload.device_id.as_deref(),
        payload.device_name.as_deref(),
        payload.os_version.as_deref(),
        payload.app_version.as_deref(),
    ) {
        return resp;
    }

    build_auth_success_response(&state, &user)
}

fn exchange_mobile_one_time_code(
    state: &AppState,
    headers: &HeaderMap,
    payload: &GoogleExchangeRequest,
) -> Response {
    let Some(user_id) = state
        .mobile_oauth
        .take_exchange(payload.code.trim(), payload.state.as_deref())
    else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "errorCode": "INVALID_EXCHANGE_CODE",
                "error": "Mobile exchange code is missing, expired, or already used."
            })),
        )
            .into_response();
    };
    let user = match state.db.get_user_by_id(&user_id) {
        Ok(Some(user)) => user,
        _ => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "ok": false, "error": "Account not found." })),
            )
                .into_response();
        }
    };
    if let Err(resp) = upsert_optional_device(
        &state.db,
        headers,
        &user.id,
        payload.device_id.as_deref(),
        payload.device_name.as_deref(),
        payload.os_version.as_deref(),
        payload.app_version.as_deref(),
    ) {
        return resp;
    }
    build_auth_success_response(state, &user)
}

/// `GET /v1/auth/google/start?platform=mobile`
pub async fn google_oauth_start(
    State(state): State<AppState>,
    Query(query): Query<GoogleStartQuery>,
) -> Response {
    let platform = query.platform.as_deref().unwrap_or("").trim();
    if platform != "mobile" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "error": "platform=mobile is required for the hosted Google start flow. Desktop continues to use loopback PKCE."
            })),
        )
            .into_response();
    }
    if !state.config.google_mobile_oauth_ready() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "errorCode": "GOOGLE_WEB_OAUTH_NOT_CONFIGURED",
                "error": "Google mobile OAuth requires GOOGLE_WEB_CLIENT_ID and GOOGLE_WEB_CLIENT_SECRET."
            })),
        )
            .into_response();
    }
    let Some(client_id) = state.config.google_web_client_id.as_ref() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "errorCode": "GOOGLE_WEB_OAUTH_NOT_CONFIGURED",
                "error": "Google mobile OAuth requires GOOGLE_WEB_CLIENT_ID and GOOGLE_WEB_CLIENT_SECRET."
            })),
        )
            .into_response();
    };
    let client_state = query
        .state
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let server_state = uuid::Uuid::new_v4().to_string();
    state
        .mobile_oauth
        .insert_pending(server_state.clone(), client_state);
    let mut url = match url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth") {
        Ok(u) => u,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": "Unable to build Google authorization URL." })),
            )
                .into_response();
        }
    };
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", &state.config.google_oauth_redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", "openid email profile")
        .append_pair("state", &server_state)
        .append_pair("access_type", "online")
        .append_pair("prompt", "select_account");
    Redirect::temporary(url.as_str()).into_response()
}

/// `GET /v1/auth/google/callback` — Google returns here; mobile apps receive a one-time code on the deep link.
pub async fn google_oauth_callback(
    State(state): State<AppState>,
    Query(query): Query<GoogleCallbackQuery>,
) -> Response {
    let fail = |reason: &str| {
        Redirect::temporary(&format!(
            "{MOBILE_DEEP_LINK}?error={}",
            urlencoding_lite(reason)
        ))
        .into_response()
    };
    if query.error.is_some() {
        return fail("google_denied");
    }
    let Some(server_state) = query.state.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return fail("missing_state");
    };
    let Some(client_state) = state.mobile_oauth.take_pending(server_state) else {
        return fail("invalid_state");
    };
    let Some(code) = query.code.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return fail("missing_code");
    };
    let (Some(client_id), Some(client_secret)) = (
        state.config.google_web_client_id.as_ref(),
        state.config.google_web_client_secret.as_ref(),
    ) else {
        return fail("oauth_unconfigured");
    };
    let form_body = encode_form_body(&[
        ("code", code),
        ("client_id", client_id.as_str()),
        ("client_secret", client_secret.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", state.config.google_oauth_redirect_uri.as_str()),
    ]);
    let token_resp = match state
        .http
        .post(GOOGLE_TOKEN_URL)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(form_body)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return fail("token_exchange_failed"),
    };
    let tokens: GoogleTokenResponse = match token_resp.json().await {
        Ok(t) => t,
        Err(_) => return fail("token_payload_invalid"),
    };
    let info_resp = match state
        .http
        .get(GOOGLE_USERINFO_URL)
        .bearer_auth(&tokens.access_token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return fail("userinfo_failed"),
    };
    let info: GoogleUserInfo = match info_resp.json().await {
        Ok(u) => u,
        Err(_) => return fail("userinfo_invalid"),
    };
    let email = normalize_email(info.email.as_deref().unwrap_or(""));
    if !info.email_is_verified() || !is_valid_email(&email) || info.sub.trim().is_empty() {
        return fail("email_unverified");
    }
    let name = info.name.unwrap_or_else(|| "AegisPC User".to_string());
    let user = match state
        .db
        .upsert_google_user(&info.sub, &email, &name, info.picture.as_deref())
    {
        Ok(u) => u,
        Err(_) => return fail("account_upsert_failed"),
    };
    let exchange_code = uuid::Uuid::new_v4().to_string();
    state
        .mobile_oauth
        .insert_exchange(exchange_code.clone(), user.id, client_state.clone());
    Redirect::temporary(&mobile_callback_redirect(&exchange_code, &client_state)).into_response()
}

/// `POST /v1/auth/google/web-signin` — Verifies a Google Identity Services `id_token`
/// against Google's official `tokeninfo` endpoint and issues an AegisPC JWT.
pub async fn google_web_signin(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<GoogleWebSignInRequest>,
) -> Response {
    if let Some(resp) = enforce_auth_rate_limit(&state, peer, &headers, "google_web_signin") {
        return resp;
    }

    let Some(ref web_client_id) = state.config.google_web_client_id else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "ok": false,
                "errorCode": "GOOGLE_WEB_NOT_CONFIGURED",
                "error": "Google Sign-In for web is not configured on this server."
            })),
        )
            .into_response();
    };

    let credential = payload.credential.trim();
    if credential.is_empty() || credential.len() > 8192 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "ok": false,
                "errorCode": "INVALID_GOOGLE_TOKEN",
                "error": "Missing or invalid Google credential token."
            })),
        )
            .into_response();
    }

    let verify_url = format!("{GOOGLE_TOKENINFO_URL}?id_token={}", url_encode(credential));
    let info_resp = match state.http.get(&verify_url).send().await {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!("Google tokeninfo request failed: {}", e.without_url());
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "ok": false,
                    "errorCode": "GOOGLE_VERIFY_UNREACHABLE",
                    "error": "Failed to reach Google token verification endpoint."
                })),
            )
                .into_response();
        }
    };

    if !info_resp.status().is_success() {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "ok": false,
                "errorCode": "INVALID_GOOGLE_TOKEN",
                "error": "Google rejected this sign-in credential."
            })),
        )
            .into_response();
    }

    let info: GoogleTokenInfo = match info_resp.json().await {
        Ok(t) => t,
        Err(_) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "errorCode": "INVALID_GOOGLE_TOKEN",
                    "error": "Invalid Google token verification payload."
                })),
            )
                .into_response();
        }
    };

    let (sub, email, name, picture) = match validate_google_tokeninfo(&info, web_client_id) {
        Ok(validated) => validated,
        Err(msg) => {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "errorCode": "INVALID_GOOGLE_TOKEN",
                    "error": msg
                })),
            )
                .into_response();
        }
    };

    let user = match state
        .db
        .upsert_google_user(&sub, &email, &name, picture.as_deref())
    {
        Ok(u) => u,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    build_auth_success_response(&state, &user)
}

#[cfg(test)]
mod mobile_oauth_tests {
    use super::*;

    #[test]
    fn mobile_attestation_and_oauth_deep_link_contract() {
        assert_eq!(
            crate::attestation::normalize_client_platform(None),
            "windows"
        );
        assert_eq!(
            crate::attestation::normalize_client_platform(Some("android")),
            "android"
        );
        assert_eq!(
            crate::attestation::normalize_client_platform(Some("WINDOWS")),
            "windows"
        );
        let v3: GoogleUserInfo = serde_json::from_value(serde_json::json!({
            "sub": "google-sub",
            "email": "user@example.com",
            "email_verified": true,
            "name": "User"
        }))
        .expect("v3 userinfo");
        assert!(v3.email_is_verified());
        let v2: GoogleUserInfo = serde_json::from_value(serde_json::json!({
            "sub": "google-sub",
            "email": "user@example.com",
            "verified_email": true
        }))
        .expect("v2 userinfo");
        assert!(v2.email_is_verified());

        let link = mobile_callback_redirect("exchange-code-1", "client-state-9");
        assert!(link.starts_with("aegispc://auth/callback?"));
        assert!(link.contains("code=exchange-code-1"));
        assert!(link.contains("state=client-state-9"));
        assert!(!link.contains("jwt"));
        assert!(!link.to_ascii_lowercase().contains("bearer"));

        let store = MobileOAuthStore::default();
        store.insert_pending("server-state".to_string(), "client-state-9".to_string());
        assert_eq!(
            store.take_pending("server-state").as_deref(),
            Some("client-state-9")
        );
        store.insert_exchange(
            "exchange-code-1".to_string(),
            "user-1".to_string(),
            "client-state-9".to_string(),
        );
        assert_eq!(
            store
                .take_exchange("exchange-code-1", Some("client-state-9"))
                .as_deref(),
            Some("user-1")
        );
        assert!(store
            .take_exchange("exchange-code-1", Some("client-state-9"))
            .is_none());
    }
}
