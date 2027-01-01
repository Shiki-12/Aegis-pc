//! Desktop client attestation: lightweight PoW handshake + HMAC-SHA256 signed requests.
//! Always strict: every `/v1/ai/*` request must be signed by AegisPC `MIN_REQUIRED_CLIENT_VERSION`+.

use crate::controls::json_error;
use crate::crypto::{
    canonical_signing_payload, decrypt_secret, encrypt_secret, hmac_signing_key, leading_zero_bits,
    pow_digest, sha256_hex, verify_hmac_signature,
};
use crate::AppState;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use rand::RngCore;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};
use uuid::Uuid;

const CHALLENGE_TTL_SECS: i64 = 120;
const POW_DIFFICULTY: u32 = 16;
const TIMESTAMP_SKEW_SECS: i64 = 90;
// Must outlive the full timestamp window (2 x TIMESTAMP_SKEW_SECS) so a nonce can never be replayed.
const NONCE_TTL: StdDuration = StdDuration::from_secs(190);

pub const MIN_REQUIRED_CLIENT_VERSION: &str = "1.1.0";

/// Parses `major.minor.patch`, ignoring any `-pre` / `+build` suffix.
fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let core = raw.trim().split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// Missing or unparseable versions are treated as outdated.
pub fn client_version_is_supported(version: Option<&str>) -> bool {
    match (
        version.and_then(parse_version),
        parse_version(MIN_REQUIRED_CLIENT_VERSION),
    ) {
        (Some(current), Some(minimum)) => current >= minimum,
        _ => false,
    }
}

fn upgrade_required_response() -> Response {
    (
        StatusCode::UPGRADE_REQUIRED,
        Json(json!({
            "ok": false,
            "errorCode": "UPGRADE_REQUIRED",
            "minVersion": MIN_REQUIRED_CLIENT_VERSION,
            "error": "AegisPC v1.1.0 or newer is required to use Aegis Cloud AI. Please update in Settings \u{2192} Check for Updates.",
        })),
    )
        .into_response()
}

#[derive(Clone, Default)]
pub struct AttestationStore {
    inner: Arc<Mutex<AttestationInner>>,
}

#[derive(Default)]
struct AttestationInner {
    challenges: HashMap<String, ChallengeRecord>,
    nonces: HashMap<String, Instant>,
}

struct ChallengeRecord {
    salt: String,
    difficulty: u32,
    expires_at: Instant,
    used: bool,
}

impl AttestationStore {
    fn prune(inner: &mut AttestationInner) {
        let now = Instant::now();
        inner.challenges.retain(|_, c| c.expires_at > now);
        inner
            .nonces
            .retain(|_, seen| now.duration_since(*seen) < NONCE_TTL);
    }

    pub fn insert_challenge(&self, id: String, salt: String, difficulty: u32) {
        if let Ok(mut inner) = self.inner.lock() {
            Self::prune(&mut inner);
            inner.challenges.insert(
                id,
                ChallengeRecord {
                    salt,
                    difficulty,
                    expires_at: Instant::now() + StdDuration::from_secs(CHALLENGE_TTL_SECS as u64),
                    used: false,
                },
            );
        }
    }

    pub fn consume_challenge(&self, id: &str) -> Option<(String, u32)> {
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        Self::prune(&mut inner);
        let challenge = inner.challenges.get_mut(id)?;
        if challenge.used || challenge.expires_at <= Instant::now() {
            return None;
        }
        challenge.used = true;
        Some((challenge.salt.clone(), challenge.difficulty))
    }

    pub fn remember_nonce(&self, nonce: &str) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        Self::prune(&mut inner);
        if inner.nonces.contains_key(nonce) {
            return false;
        }
        inner.nonces.insert(nonce.to_string(), Instant::now());
        true
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    // Defaulted so an outdated client always reaches the version gate instead of a 422.
    #[serde(default)]
    pub challenge_id: String,
    #[serde(default)]
    pub device_id: String,
    #[serde(default)]
    pub pow_nonce: String,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub os_info: Option<String>,
}

/// `POST /v1/client/challenge`
pub async fn issue_challenge(State(state): State<AppState>) -> Response {
    let challenge_id = Uuid::new_v4().to_string();
    let mut salt_bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut salt_bytes);
    let salt = hex::encode(salt_bytes);
    state
        .attestation
        .insert_challenge(challenge_id.clone(), salt.clone(), POW_DIFFICULTY);
    let expires_at = (Utc::now() + Duration::seconds(CHALLENGE_TTL_SECS)).to_rfc3339();
    (
        StatusCode::OK,
        Json(json!({
            "challengeId": challenge_id,
            "salt": salt,
            "difficulty": POW_DIFFICULTY,
            "expiresAt": expires_at,
        })),
    )
        .into_response()
}

fn sanitize_device_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 4 || trimmed.len() > 128 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// `POST /v1/client/register`
pub async fn register_client(
    State(state): State<AppState>,
    Json(payload): Json<RegisterRequest>,
) -> Response {
    if !client_version_is_supported(payload.app_version.as_deref()) {
        return upgrade_required_response();
    }
    let Some(device_id) = sanitize_device_id(&payload.device_id) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_DEVICE_ID",
            "Provide a valid deviceId.",
        );
    };
    if let Ok(Some(existing)) = state.db.get_client_attestation(&device_id) {
        if existing.revoked {
            return json_error(
                StatusCode::FORBIDDEN,
                "CLIENT_REVOKED",
                existing
                    .revoked_reason
                    .as_deref()
                    .unwrap_or("This device has been revoked."),
            );
        }
    }
    let Some((salt, difficulty)) = state.attestation.consume_challenge(payload.challenge_id.trim())
    else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CHALLENGE",
            "Challenge is missing, expired, or already used.",
        );
    };
    let digest = pow_digest(&salt, &device_id, payload.pow_nonce.trim());
    if leading_zero_bits(&digest) < difficulty {
        return json_error(
            StatusCode::BAD_REQUEST,
            "POW_FAILED",
            "Proof-of-work solution is invalid.",
        );
    }

    let mut secret_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret_bytes);
    let device_secret = hex::encode(secret_bytes);
    let encrypted = match encrypt_secret(&state.config.encryption_master_key, &device_secret) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    if let Err(e) = state.db.upsert_client_attestation(
        &device_id,
        &encrypted,
        payload.app_version.as_deref(),
        payload.os_info.as_deref(),
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }

    (
        StatusCode::OK,
        Json(json!({
            "deviceId": device_id,
            "deviceSecret": device_secret,
        })),
    )
        .into_response()
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim)
}

fn invalid_signature(error: &str) -> Response {
    json_error(StatusCode::FORBIDDEN, "INVALID_CLIENT_SIGNATURE", error)
}

pub fn enforce_client_attestation(
    state: &AppState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(), Response> {
    let Some(signature) = header_str(headers, "x-aegis-signature").filter(|s| !s.is_empty()) else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "CLIENT_ATTESTATION_REQUIRED",
            "Signed AegisPC client attestation is required.",
        ));
    };
    if !client_version_is_supported(header_str(headers, "x-aegis-app-version")) {
        return Err(upgrade_required_response());
    }
    let device_id = header_str(headers, "x-aegis-device-id")
        .and_then(sanitize_device_id)
        .ok_or_else(|| invalid_signature("Signed requests must include X-Aegis-Device-Id."))?;
    let timestamp = header_str(headers, "x-aegis-timestamp")
        .ok_or_else(|| invalid_signature("Missing X-Aegis-Timestamp."))?;
    let nonce = header_str(headers, "x-aegis-nonce")
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| invalid_signature("Missing or invalid X-Aegis-Nonce."))?;
    let ts = timestamp
        .parse::<i64>()
        .map_err(|_| invalid_signature("X-Aegis-Timestamp must be unix seconds."))?;
    if Utc::now().timestamp().abs_diff(ts) > TIMESTAMP_SKEW_SECS as u64 {
        return Err(invalid_signature(
            "Request timestamp is outside the allowed window.",
        ));
    }

    let rec = match state.db.get_client_attestation(&device_id) {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Err(json_error(
                StatusCode::FORBIDDEN,
                "CLIENT_ATTESTATION_REQUIRED",
                "Device is not registered.",
            ))
        }
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response())
        }
    };
    if rec.revoked {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "CLIENT_REVOKED",
            rec.revoked_reason
                .as_deref()
                .unwrap_or("This device has been revoked."),
        ));
    }
    let device_secret = decrypt_secret(&state.config.encryption_master_key, &rec.secret_encrypted)
        .map_err(|_| invalid_signature("Unable to verify device secret."))?;
    let key = hmac_signing_key(&state.config.client_app_secret, &device_secret);
    let payload = canonical_signing_payload(
        method.as_str(),
        path,
        timestamp,
        nonce,
        &sha256_hex(body),
    );
    if !verify_hmac_signature(&key, &payload, signature) {
        return Err(invalid_signature("Client signature is invalid."));
    }
    // Only authenticated requests may consume a nonce, so outsiders cannot burn or flood the store.
    if !state
        .attestation
        .remember_nonce(&format!("{device_id}:{nonce}"))
    {
        return Err(invalid_signature("Request nonce was already used."));
    }
    // The version header is not covered by the HMAC, so the version recorded at registration counts too.
    if !client_version_is_supported(rec.app_version.as_deref()) {
        return Err(upgrade_required_response());
    }
    let _ = state.db.touch_client_attestation(&device_id);
    Ok(())
}

/// Registers `device_id` (as v1.1.0) when needed and returns fully signed headers for one request.
#[cfg(test)]
pub fn signed_headers_for_test(
    state: &AppState,
    method: &str,
    path: &str,
    body: &[u8],
    device_id: &str,
) -> HeaderMap {
    use axum::http::HeaderValue;
    let secret = format!("test-device-secret-{device_id}");
    if state.db.get_client_attestation(device_id).unwrap().is_none() {
        let encrypted = encrypt_secret(&state.config.encryption_master_key, &secret).unwrap();
        state
            .db
            .upsert_client_attestation(device_id, &encrypted, Some("1.1.0"), Some("Windows"))
            .unwrap();
    }
    let timestamp = Utc::now().timestamp().to_string();
    let nonce = Uuid::new_v4().to_string();
    let key = hmac_signing_key(&state.config.client_app_secret, &secret);
    let canonical = canonical_signing_payload(method, path, &timestamp, &nonce, &sha256_hex(body));
    let signature = crate::crypto::sign_hmac_sha256(&key, &canonical);
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("x-aegis-device-id", device_id),
        ("x-aegis-timestamp", timestamp.as_str()),
        ("x-aegis-nonce", nonce.as_str()),
        ("x-aegis-signature", signature.as_str()),
        ("x-aegis-app-version", "1.1.0"),
    ] {
        headers.insert(name, HeaderValue::from_str(value).unwrap());
    }
    headers
}

#[cfg(test)]
pub async fn error_code_for_test(resp: Response) -> (u16, String) {
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 65_536).await.unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
    (
        status,
        body["errorCode"].as_str().unwrap_or_default().to_string(),
    )
}

#[cfg(test)]
pub fn solve_pow_for_test(salt: &str, device_id: &str, difficulty: u32) -> String {
    for nonce in 0..50_000_000u64 {
        let candidate = nonce.to_string();
        if leading_zero_bits(&pow_digest(salt, device_id, &candidate)) >= difficulty {
            return candidate;
        }
    }
    panic!("unable to solve test PoW");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::{canonical_signing_payload, hmac_signing_key, sha256_hex, sign_hmac_sha256};
    use axum::extract::State;
    use axum::http::{HeaderMap, HeaderValue, Method};
    use axum::Json;

    fn test_state() -> AppState {
        AppState {
            config: crate::config::AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "unit-test-secret-key-32bytes-min".to_string(),
                google_client_id: None,
                google_client_secret: None,
                google_web_client_id: None,
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                xkiro_base_url: "https://api.xkiro.com/v1/chat/completions".to_string(),
                xkiro_api_key: Some("test-key".to_string()),
                xkiro_model: "qwen/qwen3.8-max:free".to_string(),
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"unit-test-secret-key-32bytes-min"),
                client_app_secret: "test-client-secret".to_string(),
            },
            db: crate::db::Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            rate_limiter: crate::rate_limit::IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: AttestationStore::default(),
        }
    }

    #[tokio::test]
    async fn client_attestation_pow_and_hmac_verification_with_replay_protection() {
        let state = test_state();
        let challenge = issue_challenge(State(state.clone())).await;
        assert_eq!(challenge.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(challenge.into_body(), 16_384)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let challenge_id = payload["challengeId"].as_str().unwrap().to_string();
        let salt = payload["salt"].as_str().unwrap().to_string();
        let difficulty = payload["difficulty"].as_u64().unwrap() as u32;
        let device_id = "device-attest-1";
        let pow_nonce = solve_pow_for_test(&salt, device_id, difficulty);

        let registered = register_client(
            State(state.clone()),
            Json(RegisterRequest {
                challenge_id,
                device_id: device_id.to_string(),
                pow_nonce,
                app_version: Some("1.1.0".to_string()),
                os_info: Some("Windows".to_string()),
            }),
        )
        .await;
        assert_eq!(registered.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(registered.into_body(), 16_384)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let device_secret = payload["deviceSecret"].as_str().unwrap().to_string();

        let body = br#"{"messages":[]}"#;
        let timestamp = Utc::now().timestamp().to_string();
        let nonce = "nonce-1";
        let key = hmac_signing_key(&state.config.client_app_secret, &device_secret);
        let canonical = canonical_signing_payload(
            "POST",
            "/v1/ai/chat/completions",
            &timestamp,
            nonce,
            &sha256_hex(body),
        );
        let signature = sign_hmac_sha256(&key, &canonical);

        let mut headers = HeaderMap::new();
        headers.insert("x-aegis-device-id", HeaderValue::from_static(device_id));
        headers.insert(
            "x-aegis-timestamp",
            HeaderValue::from_str(&timestamp).unwrap(),
        );
        headers.insert("x-aegis-nonce", HeaderValue::from_static(nonce));
        headers.insert(
            "x-aegis-signature",
            HeaderValue::from_str(&signature).unwrap(),
        );
        headers.insert("x-aegis-app-version", HeaderValue::from_static("1.1.0"));

        enforce_client_attestation(
            &state,
            &Method::POST,
            "/v1/ai/chat/completions",
            &headers,
            body,
        )
        .expect("valid signature");

        let replay = enforce_client_attestation(
            &state,
            &Method::POST,
            "/v1/ai/chat/completions",
            &headers,
            body,
        );
        assert!(replay.is_err());
        assert_eq!(replay.unwrap_err().status(), StatusCode::FORBIDDEN);
    }

    const CHAT: &str = "/v1/ai/chat/completions";

    async fn denied(state: &AppState, headers: &HeaderMap, body: &[u8]) -> (u16, String) {
        let resp = enforce_client_attestation(state, &Method::POST, CHAT, headers, body)
            .expect_err("request must be rejected");
        error_code_for_test(resp).await
    }

    #[tokio::test]
    async fn strict_attestation_always_blocks_unsigned_external_requests() {
        let state = test_state();
        let required = (403, "CLIENT_ATTESTATION_REQUIRED".to_string());
        let invalid = (403, "INVALID_CLIENT_SIGNATURE".to_string());

        // A leftover soft-mode row must have no effect whatsoever.
        state
            .db
            .upsert_setting("strict_client_signing", "false", "test")
            .unwrap();

        assert_eq!(denied(&state, &HeaderMap::new(), b"{}").await, required);

        // curl with a made-up device id and version, still unsigned.
        let mut curl = HeaderMap::new();
        curl.insert("x-aegis-device-id", HeaderValue::from_static("device-curl-1"));
        curl.insert("x-aegis-app-version", HeaderValue::from_static("1.1.0"));
        assert_eq!(denied(&state, &curl, b"{}").await, required);

        // Any single missing header rejects an otherwise valid request.
        for missing in ["x-aegis-device-id", "x-aegis-timestamp", "x-aegis-nonce"] {
            let mut headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
            headers.remove(missing);
            assert_eq!(denied(&state, &headers, b"{}").await, invalid, "{missing}");
        }

        // Forged signature, tampered body, stale timestamp.
        let mut forged = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
        forged.insert("x-aegis-signature", HeaderValue::from_static("deadbeef"));
        assert_eq!(denied(&state, &forged, b"{}").await, invalid);
        let headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
        assert_eq!(denied(&state, &headers, b"{\"x\":1}").await, invalid);
        let mut stale = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
        stale.insert("x-aegis-timestamp", HeaderValue::from_static("1000"));
        assert_eq!(denied(&state, &stale, b"{}").await, invalid);

        // Revoked devices stay out even with a valid signature.
        let headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
        enforce_client_attestation(&state, &Method::POST, CHAT, &headers, b"{}").expect("valid");
        state
            .db
            .set_client_revoked("device-strict-1", true, Some("abuse"))
            .unwrap();
        let headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-strict-1");
        assert_eq!(
            denied(&state, &headers, b"{}").await,
            (403, "CLIENT_REVOKED".to_string())
        );
    }

    #[tokio::test]
    async fn legacy_client_version_below_1_1_0_is_rejected_with_426() {
        for ok in ["1.1.0", "1.1.1", "1.2.0", "1.10.0", "2.0.0", "1.1.0-beta.1"] {
            assert!(client_version_is_supported(Some(ok)), "{ok}");
        }
        for old in ["1.0.1", "1.0.99", "0.9.9", "", "abc", "1.1", "1.1.0.0", "v1.1.0"] {
            assert!(!client_version_is_supported(Some(old)), "{old}");
        }
        assert!(!client_version_is_supported(None));

        let state = test_state();
        let upgrade = (426, "UPGRADE_REQUIRED".to_string());

        // Registration: version is checked before anything else, even with a minimal body.
        for body in [json!({ "appVersion": "1.0.1" }), json!({ "deviceId": "device-legacy" })] {
            let request: RegisterRequest = serde_json::from_value(body).unwrap();
            let resp = register_client(State(state.clone()), Json(request)).await;
            assert_eq!(resp.status(), StatusCode::UPGRADE_REQUIRED);
            let bytes = axum::body::to_bytes(resp.into_body(), 16_384).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["errorCode"], "UPGRADE_REQUIRED");
            assert_eq!(body["minVersion"], "1.1.0");
        }

        // Signed request with an old or missing version header.
        let mut headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-legacy-1");
        headers.insert("x-aegis-app-version", HeaderValue::from_static("1.0.1"));
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);
        headers.remove("x-aegis-app-version");
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);

        // Claiming 1.1.0 in the header does not help when the device registered as 1.0.1.
        let encrypted = encrypt_secret(
            &state.config.encryption_master_key,
            "test-device-secret-device-legacy-2",
        )
        .unwrap();
        state
            .db
            .upsert_client_attestation("device-legacy-2", &encrypted, Some("1.0.1"), None)
            .unwrap();
        let headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-legacy-2");
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);
    }
}
