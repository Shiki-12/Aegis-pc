//! Desktop client attestation: lightweight PoW handshake + HMAC-SHA256 signed requests.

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
const NONCE_TTL: StdDuration = StdDuration::from_secs(180);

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
    pub challenge_id: String,
    pub device_id: String,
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

pub fn enforce_client_attestation(
    state: &AppState,
    method: &Method,
    path: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<(), Response> {
    let runtime = state.db.runtime_controls(&state.config);
    let signature = header_str(headers, "x-aegis-signature");
    let device_id = header_str(headers, "x-aegis-device-id")
        .and_then(sanitize_device_id);

    if let Some(ref id) = device_id {
        if let Ok(Some(rec)) = state.db.get_client_attestation(id) {
            if rec.revoked {
                return Err(json_error(
                    StatusCode::FORBIDDEN,
                    "CLIENT_REVOKED",
                    rec.revoked_reason
                        .as_deref()
                        .unwrap_or("This device has been revoked."),
                ));
            }
        }
    }

    if signature.is_none() {
        if runtime.strict_client_signing {
            return Err(json_error(
                StatusCode::FORBIDDEN,
                "CLIENT_ATTESTATION_REQUIRED",
                "Signed AegisPC client attestation is required.",
            ));
        }
        tracing::debug!("AI request without client signature accepted in soft mode.");
        return Ok(());
    }

    let Some(device_id) = device_id else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Signed requests must include X-Aegis-Device-Id.",
        ));
    };
    let Some(timestamp) = header_str(headers, "x-aegis-timestamp") else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Missing X-Aegis-Timestamp.",
        ));
    };
    let Some(nonce) = header_str(headers, "x-aegis-nonce").filter(|s| !s.is_empty()) else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Missing X-Aegis-Nonce.",
        ));
    };
    let Ok(ts) = timestamp.parse::<i64>() else {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "X-Aegis-Timestamp must be unix seconds.",
        ));
    };
    let now = Utc::now().timestamp();
    if (now - ts).abs() > TIMESTAMP_SKEW_SECS {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Request timestamp is outside the allowed window.",
        ));
    }
    if !state.attestation.remember_nonce(nonce) {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Request nonce was already used.",
        ));
    }

    let rec = match state.db.get_client_attestation(&device_id) {
        Ok(Some(r)) => r,
        _ => {
            return Err(json_error(
                StatusCode::FORBIDDEN,
                "CLIENT_ATTESTATION_REQUIRED",
                "Device is not registered.",
            ))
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
        .map_err(|_| {
            json_error(
                StatusCode::FORBIDDEN,
                "INVALID_CLIENT_SIGNATURE",
                "Unable to verify device secret.",
            )
        })?;
    let key = hmac_signing_key(&state.config.client_app_secret, &device_secret);
    let payload = canonical_signing_payload(
        method.as_str(),
        path,
        timestamp,
        nonce,
        &sha256_hex(body),
    );
    if !verify_hmac_signature(&key, &payload, signature.unwrap_or("")) {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "INVALID_CLIENT_SIGNATURE",
            "Client signature is invalid.",
        ));
    }
    let _ = state.db.touch_client_attestation(&device_id);
    Ok(())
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

    #[tokio::test]
    async fn strict_client_signing_rejects_unsigned_and_soft_mode_allows_legacy() {
        let state = test_state();
        let headers = HeaderMap::new();
        enforce_client_attestation(
            &state,
            &Method::POST,
            "/v1/ai/chat/completions",
            &headers,
            b"{}",
        )
        .expect("soft mode allows unsigned v1.0.1 clients");

        state
            .db
            .upsert_setting("strict_client_signing", "true", "test")
            .unwrap();
        let denied = enforce_client_attestation(
            &state,
            &Method::POST,
            "/v1/ai/chat/completions",
            &headers,
            b"{}",
        );
        assert!(denied.is_err());
        assert_eq!(denied.unwrap_err().status(), StatusCode::FORBIDDEN);
    }
}
