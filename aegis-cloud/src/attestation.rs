//! Desktop client attestation: lightweight PoW handshake + HMAC-SHA256 signed requests.
//! Always strict: every `/v1/ai/*` request must be signed by AegisPC `MIN_REQUIRED_CLIENT_VERSION`+.

use crate::controls::json_error;
use crate::crypto::{
    canonical_signing_payload, decrypt_secret, encrypt_secret, hmac_signing_key, leading_zero_bits,
    pow_digest, registration_proof_payload, sha256_hex, verify_hmac_signature,
};
use crate::rate_limit::extract_client_ip;
use crate::AppState;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Method, StatusCode};
use std::net::SocketAddr;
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
/// Memory ceilings for the in-process handshake tables (t3.micro, 128 MB service limit).
const MAX_PENDING_CHALLENGES: usize = 20_000;
const MAX_TRACKED_NONCES: usize = 200_000;
/// Handshake requests per IP per minute (`/v1/client/challenge` and `/v1/client/register`).
pub const CLIENT_HANDSHAKE_IP_PER_MINUTE_LIMIT: u32 = 30;

pub const MIN_REQUIRED_CLIENT_VERSION: &str = "1.2.0";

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

pub fn upgrade_required_response() -> Response {
    (
        StatusCode::UPGRADE_REQUIRED,
        Json(json!({
            "ok": false,
            "errorCode": "UPGRADE_REQUIRED",
            "minVersion": MIN_REQUIRED_CLIENT_VERSION,
            "error": "AegisPC v1.2.0 or newer is required to use Aegis Cloud. Please update in Settings \u{2192} Check for Updates.",
        })),
    )
        .into_response()
}

fn too_many_requests(retry_after: u64) -> Response {
    let mut resp = json_error(
        StatusCode::TOO_MANY_REQUESTS,
        "RATE_LIMITED",
        &format!("Too many requests. Please retry in {retry_after}s."),
    );
    if let Ok(hv) = axum::http::HeaderValue::from_str(&retry_after.to_string()) {
        resp.headers_mut().insert(axum::http::header::RETRY_AFTER, hv);
    }
    resp
}

fn internal_error(context: &str, err: &str) -> Response {
    tracing::error!("{context}: {err}");
    json_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "INTERNAL_ERROR",
        "Something went wrong. Please try again.",
    )
}

/// Per-IP limit shared by the handshake endpoints. Returns the rejection response when exceeded.
fn handshake_rate_limited(state: &AppState, peer: SocketAddr, headers: &HeaderMap) -> Option<Response> {
    let ip = extract_client_ip(peer, headers);
    if let Some(resp) = crate::controls::reject_if_ip_blocked(state, ip) {
        return Some(resp);
    }
    state
        .rate_limiter
        .check_and_hit_client(ip, CLIENT_HANDSHAKE_IP_PER_MINUTE_LIMIT)
        .err()
        .map(too_many_requests)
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

    /// Stores a challenge. Returns false when the table is full even after pruning.
    pub fn insert_challenge(&self, id: String, salt: String, difficulty: u32) -> bool {
        let Ok(mut inner) = self.inner.lock() else {
            return false;
        };
        Self::prune(&mut inner);
        if inner.challenges.len() >= MAX_PENDING_CHALLENGES {
            return false;
        }
        inner.challenges.insert(
                id,
                ChallengeRecord {
                    salt,
                    difficulty,
                    expires_at: Instant::now() + StdDuration::from_secs(CHALLENGE_TTL_SECS as u64),
                    used: false,
                },
            );
        true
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
        if inner.nonces.len() >= MAX_TRACKED_NONCES {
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
    /// Hex HMAC-SHA256 keyed with `CLIENT_APP_SECRET` over `REGISTER\nchallengeId\ndeviceId\npowNonce\nappVersion`.
    #[serde(default)]
    pub proof: String,
    /// `windows` (default, desktop v1.2.1) or `android`.
    #[serde(default)]
    pub platform: Option<String>,
}

pub fn normalize_client_platform(raw: Option<&str>) -> &'static str {
    match raw.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
        "android" => "android",
        _ => "windows",
    }
}

/// `POST /v1/client/challenge`
pub async fn issue_challenge(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = handshake_rate_limited(&state, peer, &headers) {
        return resp;
    }
    let challenge_id = Uuid::new_v4().to_string();
    let mut salt_bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut salt_bytes);
    let salt = hex::encode(salt_bytes);
    if !state
        .attestation
        .insert_challenge(challenge_id.clone(), salt.clone(), POW_DIFFICULTY)
    {
        return too_many_requests(30);
    }
    let now = Utc::now();
    let expires_at = (now + Duration::seconds(CHALLENGE_TTL_SECS)).to_rfc3339();
    (
        StatusCode::OK,
        Json(json!({
            "challengeId": challenge_id,
            "salt": salt,
            "difficulty": POW_DIFFICULTY,
            "expiresAt": expires_at,
            // Lets clients with a skewed clock sign requests with server time.
            "serverTime": now.timestamp(),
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
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(payload): Json<RegisterRequest>,
) -> Response {
    // Version gate stays first so outdated clients always receive 426.
    if !client_version_is_supported(payload.app_version.as_deref()) {
        return upgrade_required_response();
    }
    if let Some(resp) = handshake_rate_limited(&state, peer, &headers) {
        return resp;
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
    // Only genuine AegisPC builds hold CLIENT_APP_SECRET; anonymous scripts cannot mint device secrets.
    let proof_payload = registration_proof_payload(
        &payload.challenge_id,
        &device_id,
        &payload.pow_nonce,
        payload.app_version.as_deref().unwrap_or(""),
    );
    if !verify_hmac_signature(
        state.config.client_app_secret.as_bytes(),
        &proof_payload,
        &payload.proof,
    ) {
        return json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_PROOF",
            "Client registration proof is missing or invalid.",
        );
    }
    let os_info: Option<String> = payload.os_info.as_deref().map(|s| {
        s.chars()
            .filter(|c| !c.is_control())
            .take(120)
            .collect::<String>()
    });

    let mut secret_bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut secret_bytes);
    let device_secret = hex::encode(secret_bytes);
    let encrypted = match encrypt_secret(&state.config.encryption_master_key, &device_secret) {
        Ok(v) => v,
        Err(e) => return internal_error("encrypt device secret", &e),
    };
    if let Err(e) = state.db.upsert_client_attestation_with_platform(
        &device_id,
        &encrypted,
        payload.app_version.as_deref().map(str::trim),
        os_info.as_deref(),
        normalize_client_platform(payload.platform.as_deref()),
    ) {
        return internal_error("store client attestation", &e);
    }

    (
        StatusCode::OK,
        Json(json!({
            "deviceId": device_id,
            "deviceSecret": device_secret,
            "platform": normalize_client_platform(payload.platform.as_deref()),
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
    let Some(app_version) = header_str(headers, "x-aegis-app-version").filter(|v| !v.is_empty()) else {
        return Err(upgrade_required_response());
    };
    if !client_version_is_supported(Some(app_version)) {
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
        Err(e) => return Err(internal_error("load client attestation", &e)),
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
        app_version,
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

/// True when the request carries any attestation header at all.
pub fn has_attestation_headers(headers: &HeaderMap) -> bool {
    [
        "x-aegis-signature",
        "x-aegis-timestamp",
        "x-aegis-nonce",
        "x-aegis-device-id",
    ]
    .iter()
    .any(|name| headers.contains_key(*name))
}

/// The device id proven by a valid signature on this request, if the request is signed.
pub fn attested_device_from_headers(headers: &HeaderMap) -> Option<String> {
    header_str(headers, "x-aegis-device-id").and_then(sanitize_device_id)
}

/// Registers `device_id` (as the current minimum version) when needed and returns fully signed headers for one request.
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
            .upsert_client_attestation(
                device_id,
                &encrypted,
                Some(MIN_REQUIRED_CLIENT_VERSION),
                Some("Windows"),
            )
            .unwrap();
    }
    let timestamp = Utc::now().timestamp().to_string();
    let nonce = Uuid::new_v4().to_string();
    let key = hmac_signing_key(&state.config.client_app_secret, &secret);
    let canonical = canonical_signing_payload(
        method,
        path,
        &timestamp,
        &nonce,
        &sha256_hex(body),
        MIN_REQUIRED_CLIENT_VERSION,
    );
    let signature = crate::crypto::sign_hmac_sha256(&key, &canonical);
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("x-aegis-device-id", device_id),
        ("x-aegis-timestamp", timestamp.as_str()),
        ("x-aegis-nonce", nonce.as_str()),
        ("x-aegis-signature", signature.as_str()),
        ("x-aegis-app-version", MIN_REQUIRED_CLIENT_VERSION),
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
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"unit-test-secret-key-32bytes-min"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: crate::db::Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            provider_http: reqwest::Client::new(),
            rate_limiter: crate::rate_limit::IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    fn loopback() -> ConnectInfo<std::net::SocketAddr> {
        ConnectInfo("127.0.0.1:40000".parse().unwrap())
    }

    fn proof_for(state: &AppState, challenge_id: &str, device_id: &str, pow: &str, version: &str) -> String {
        crate::crypto::sign_hmac_sha256(
            state.config.client_app_secret.as_bytes(),
            &registration_proof_payload(challenge_id, device_id, pow, version),
        )
    }

    #[tokio::test]
    async fn client_attestation_pow_and_hmac_verification_with_replay_protection() {
        let state = test_state();
        let challenge = issue_challenge(State(state.clone()), loopback(), HeaderMap::new()).await;
        assert_eq!(challenge.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(challenge.into_body(), 16_384)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(payload["serverTime"].as_i64().unwrap() > 1_700_000_000);
        let challenge_id = payload["challengeId"].as_str().unwrap().to_string();
        let salt = payload["salt"].as_str().unwrap().to_string();
        let difficulty = payload["difficulty"].as_u64().unwrap() as u32;
        let device_id = "device-attest-1";
        let pow_nonce = solve_pow_for_test(&salt, device_id, difficulty);

        // A solved PoW without the app-secret proof is refused and burns the challenge.
        let unproven = register_client(
            State(state.clone()),
            loopback(),
            HeaderMap::new(),
            Json(RegisterRequest {
                challenge_id: challenge_id.clone(),
                device_id: device_id.to_string(),
                pow_nonce: pow_nonce.clone(),
                app_version: Some("1.2.0".to_string()),
                os_info: Some("Windows".to_string()),
                proof: String::new(),
                platform: None,
            }),
        )
        .await;
        assert_eq!(
            error_code_for_test(unproven).await,
            (403, "INVALID_CLIENT_PROOF".to_string())
        );

        let challenge = issue_challenge(State(state.clone()), loopback(), HeaderMap::new()).await;
        let bytes = axum::body::to_bytes(challenge.into_body(), 16_384).await.unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let challenge_id = payload["challengeId"].as_str().unwrap().to_string();
        let salt = payload["salt"].as_str().unwrap().to_string();
        let pow_nonce = solve_pow_for_test(&salt, device_id, difficulty);
        let proof = proof_for(&state, &challenge_id, device_id, &pow_nonce, "1.2.0");

        let registered = register_client(
            State(state.clone()),
            loopback(),
            HeaderMap::new(),
            Json(RegisterRequest {
                challenge_id,
                device_id: device_id.to_string(),
                pow_nonce,
                app_version: Some("1.2.0".to_string()),
                os_info: Some("Windows".to_string()),
                proof,
                platform: None,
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
            "1.2.0",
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
        headers.insert("x-aegis-app-version", HeaderValue::from_static("1.2.0"));

        // The version header is covered by the signature.
        let mut swapped = headers.clone();
        swapped.insert("x-aegis-app-version", HeaderValue::from_static("1.2.1"));
        assert_eq!(denied(&state, &swapped, body).await, (403, "INVALID_CLIENT_SIGNATURE".to_string()));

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
        curl.insert("x-aegis-app-version", HeaderValue::from_static("1.2.0"));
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
    async fn legacy_client_version_below_1_2_0_is_rejected_with_426() {
        for ok in ["1.2.0", "1.2.1", "1.10.0", "2.0.0", "1.2.0-beta.1"] {
            assert!(client_version_is_supported(Some(ok)), "{ok}");
        }
        for old in ["1.1.0", "1.1.9", "1.0.1", "0.9.9", "", "abc", "1.2", "1.2.0.0", "v1.2.0"] {
            assert!(!client_version_is_supported(Some(old)), "{old}");
        }
        assert!(!client_version_is_supported(None));

        let state = test_state();
        let upgrade = (426, "UPGRADE_REQUIRED".to_string());

        // Registration: version is checked before anything else, even with a minimal body.
        for body in [
            json!({ "appVersion": "1.1.0" }),
            json!({ "appVersion": "1.0.1" }),
            json!({ "deviceId": "device-legacy" }),
        ] {
            let request: RegisterRequest = serde_json::from_value(body).unwrap();
            let resp =
                register_client(State(state.clone()), loopback(), HeaderMap::new(), Json(request)).await;
            assert_eq!(resp.status(), StatusCode::UPGRADE_REQUIRED);
            let bytes = axum::body::to_bytes(resp.into_body(), 16_384).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["errorCode"], "UPGRADE_REQUIRED");
            assert_eq!(body["minVersion"], "1.2.0");
        }

        // Signed request with an old or missing version header.
        let mut headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-legacy-1");
        headers.insert("x-aegis-app-version", HeaderValue::from_static("1.0.1"));
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);
        headers.remove("x-aegis-app-version");
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);

        // Claiming 1.2.0 in the header does not help when the device registered as 1.1.0.
        let encrypted = encrypt_secret(
            &state.config.encryption_master_key,
            "test-device-secret-device-legacy-2",
        )
        .unwrap();
        state
            .db
            .upsert_client_attestation("device-legacy-2", &encrypted, Some("1.1.0"), None)
            .unwrap();
        let headers = signed_headers_for_test(&state, "POST", CHAT, b"{}", "device-legacy-2");
        assert_eq!(denied(&state, &headers, b"{}").await, upgrade);
    }

    #[tokio::test]
    async fn handshake_endpoints_are_rate_limited_per_ip() {
        let state = test_state();
        for _ in 0..CLIENT_HANDSHAKE_IP_PER_MINUTE_LIMIT {
            let resp = issue_challenge(State(state.clone()), loopback(), HeaderMap::new()).await;
            assert_eq!(resp.status(), StatusCode::OK);
        }
        let blocked = issue_challenge(State(state.clone()), loopback(), HeaderMap::new()).await;
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);

        // A different network is unaffected.
        let other = issue_challenge(
            State(state.clone()),
            ConnectInfo("127.0.0.1:40001".parse().unwrap()),
            {
                let mut h = HeaderMap::new();
                h.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9"));
                h
            },
        )
        .await;
        assert_eq!(other.status(), StatusCode::OK);
    }
}
