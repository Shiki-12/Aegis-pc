//! Signed desktop client attestation for Aegis Cloud `/v1/ai/*`.
//! PoW + HMAC-SHA256 contract is byte-identical to `aegis-cloud/src/attestation.rs`.

use crate::account::{protect_secret, unprotect_secret_result};
use crate::i18n::tr;
use crate::preferences::load_preferences;
use ring::digest::{digest, SHA256};
use ring::hmac;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use uuid::Uuid;

include!(concat!(env!("OUT_DIR"), "/client_secret.rs"));

const POW_SOLVE_LIMIT: u64 = 50_000_000;

#[derive(Debug, Clone)]
pub struct SignedHeaders {
    pub device_id: String,
    pub timestamp: String,
    pub nonce: String,
    pub signature: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredAttestation {
    device_id: String,
    device_secret_enc: String,
    #[serde(default)]
    app_version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChallengeResponse {
    challenge_id: String,
    salt: String,
    difficulty: u32,
    #[serde(default)]
    server_time: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterResponse {
    device_secret: String,
}

#[derive(Clone)]
struct CachedSecret {
    device_id: String,
    device_secret: String,
}

fn cache_slot() -> &'static Mutex<Option<CachedSecret>> {
    static CACHE: OnceLock<Mutex<Option<CachedSecret>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn attestation_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("client_attestation.json"))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(digest(&SHA256, data).as_ref())
}

pub fn leading_zero_bits(hash: &[u8]) -> u32 {
    let mut bits = 0u32;
    for byte in hash {
        if *byte == 0 {
            bits += 8;
            continue;
        }
        bits += byte.leading_zeros();
        break;
    }
    bits
}

pub fn pow_digest(salt: &str, device_id: &str, pow_nonce: &str) -> [u8; 32] {
    let digest = digest(
        &SHA256,
        format!("{salt}:{device_id}:{pow_nonce}").as_bytes(),
    );
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

pub fn hmac_signing_key(client_app_secret: &str, device_secret: &str) -> [u8; 32] {
    let digest = digest(
        &SHA256,
        format!("{client_app_secret}:{device_secret}").as_bytes(),
    );
    let mut out = [0u8; 32];
    out.copy_from_slice(digest.as_ref());
    out
}

pub fn canonical_signing_payload(
    method: &str,
    path: &str,
    timestamp: &str,
    nonce: &str,
    body_sha256_hex: &str,
    app_version: &str,
) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path,
        timestamp,
        nonce,
        body_sha256_hex,
        app_version.trim()
    )
}

fn clock_offset() -> &'static Mutex<i64> {
    static OFFSET: OnceLock<Mutex<i64>> = OnceLock::new();
    OFFSET.get_or_init(|| Mutex::new(0))
}

fn signing_timestamp() -> String {
    let offset = clock_offset().lock().map(|g| *g).unwrap_or(0);
    (chrono::Utc::now().timestamp() + offset).to_string()
}

fn remember_server_time(server_time: i64) {
    if let Ok(mut guard) = clock_offset().lock() {
        *guard = server_time - chrono::Utc::now().timestamp();
    }
}

pub fn sign_hmac_sha256(key: &[u8], message: &str) -> String {
    let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, key);
    hex::encode(hmac::sign(&hmac_key, message.as_bytes()).as_ref())
}

pub fn solve_pow(salt: &str, device_id: &str, difficulty: u32) -> Result<String, String> {
    for nonce in 0..POW_SOLVE_LIMIT {
        let candidate = nonce.to_string();
        if leading_zero_bits(&pow_digest(salt, device_id, &candidate)) >= difficulty {
            return Ok(candidate);
        }
    }
    Err("Unable to solve client attestation proof-of-work.".to_string())
}

/// Aegis Cloud enforces the version recorded at registration, so an app update must register again.
fn stored_attestation_is_current(stored: &StoredAttestation, device_id: &str) -> bool {
    stored.device_id == device_id
        && stored.app_version.as_deref() == Some(env!("CARGO_PKG_VERSION"))
}

fn load_cached_secret(device_id: &str) -> Option<String> {
    if let Ok(guard) = cache_slot().lock() {
        if let Some(cached) = guard.as_ref() {
            if cached.device_id == device_id {
                return Some(cached.device_secret.clone());
            }
        }
    }
    let stored = load_stored_attestation()?;
    if !stored_attestation_is_current(&stored, device_id) {
        return None;
    }
    let secret = unprotect_secret_result(&stored.device_secret_enc).ok()?;
    store_cache(device_id, &secret);
    Some(secret)
}

fn store_cache(device_id: &str, device_secret: &str) {
    if let Ok(mut guard) = cache_slot().lock() {
        *guard = Some(CachedSecret {
            device_id: device_id.to_string(),
            device_secret: device_secret.to_string(),
        });
    }
}

pub fn clear_attestation_cache() {
    if let Ok(mut guard) = cache_slot().lock() {
        *guard = None;
    }
}

fn load_stored_attestation() -> Option<StoredAttestation> {
    let path = attestation_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn save_stored_attestation(device_id: &str, device_secret: &str, app_version: &str) -> Result<(), String> {
    let path = attestation_path().ok_or_else(|| "Could not resolve %APPDATA% directory.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create AegisPC config folder: {e}"))?;
    }
    let stored = StoredAttestation {
        device_id: device_id.to_string(),
        device_secret_enc: protect_secret(device_secret),
        app_version: Some(app_version.to_string()),
    };
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| format!("Failed to serialize client attestation: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("Failed to save client attestation: {e}"))?;
    store_cache(device_id, device_secret);
    Ok(())
}

fn delete_stored_attestation() {
    clear_attestation_cache();
    if let Some(path) = attestation_path() {
        let _ = std::fs::remove_file(path);
    }
}

pub fn apply_signed_headers(
    req: reqwest::RequestBuilder,
    headers: &SignedHeaders,
) -> reqwest::RequestBuilder {
    req.header("X-Aegis-Device-Id", &headers.device_id)
        .header("X-Aegis-Timestamp", &headers.timestamp)
        .header("X-Aegis-Nonce", &headers.nonce)
        .header("X-Aegis-Signature", &headers.signature)
        .header("X-Aegis-App-Version", env!("CARGO_PKG_VERSION"))
}

pub fn sign_cloud_request(method: &str, path: &str, body_bytes: &[u8]) -> Result<SignedHeaders, String> {
    let device_id = load_preferences().device_id;
    let device_secret = load_cached_secret(&device_id).ok_or_else(|| {
        tr(
            "This PC is not attested with Aegis Cloud yet.",
            "PC ini belum terverifikasi dengan Aegis Cloud.",
        )
        .to_string()
    })?;
    let timestamp = signing_timestamp();
    let nonce = Uuid::new_v4().to_string();
    let client_secret = deobfuscate_client_app_secret();
    let key = hmac_signing_key(&client_secret, &device_secret);
    let payload = canonical_signing_payload(
        method,
        path,
        &timestamp,
        &nonce,
        &sha256_hex(body_bytes),
        env!("CARGO_PKG_VERSION"),
    );
    Ok(SignedHeaders {
        device_id,
        timestamp,
        nonce,
        signature: sign_hmac_sha256(&key, &payload),
    })
}

/// Friendly text for Aegis Cloud policy responses. Retrying does not help with any of these.
pub fn cloud_policy_message(body: &str) -> Option<String> {
    let message = if body.contains("UPGRADE_REQUIRED") {
        tr(
            "This AegisPC version is no longer supported by Aegis Cloud. Update to v1.2.0 or newer in Settings → Check for Updates.",
            "Versi AegisPC ini sudah tidak didukung Aegis Cloud. Perbarui ke v1.2.0 atau lebih baru di Pengaturan → Cek Pembaruan.",
        )
    } else if body.contains("AI_GATEWAY_DISABLED") {
        tr(
            "Aegis Cloud AI is temporarily paused by the administrator. Please try again later, or use your own provider in Settings.",
            "Aegis Cloud AI sedang dijeda sementara oleh administrator. Silakan coba lagi nanti, atau gunakan provider Anda sendiri di Pengaturan.",
        )
    } else if body.contains("AI_NO_ACTIVE_PROVIDER") {
        tr(
            "No AI model is currently active on Aegis Cloud. Please try again later, or use your own provider in Settings.",
            "Belum ada model AI yang aktif di Aegis Cloud saat ini. Silakan coba lagi nanti, atau gunakan provider Anda sendiri di Pengaturan.",
        )
    } else if body.contains("GUEST_AI_DISABLED") {
        tr(
            "Guest AI is temporarily disabled. Sign in to keep using Aegis Cloud AI.",
            "AI untuk tamu sedang dinonaktifkan sementara. Masuk ke akun Anda untuk tetap memakai Aegis Cloud AI.",
        )
    } else {
        return None;
    };
    Some(message.to_string())
}

pub fn classify_cloud_attestation_error(status: u16, body: &str) -> Option<String> {
    let code = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("errorCode")
                .and_then(|c| c.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    if status == 403 && (code == "CLIENT_REVOKED" || body.contains("CLIENT_REVOKED")) {
        return Some(
            tr(
                "This PC was blocked by an Aegis administrator. Contact support if you believe this is a mistake.",
                "PC ini diblokir oleh administrator Aegis. Hubungi dukungan jika Anda merasa ini keliru.",
            )
            .to_string(),
        );
    }
    None
}

pub fn is_invalid_client_signature(status: u16, body: &str) -> bool {
    status == 403
        && (body.contains("INVALID_CLIENT_SIGNATURE") || body.contains("CLIENT_ATTESTATION_REQUIRED"))
}

/// Attests this PC if needed, then signs one request. `path` is the URL path only.
pub async fn attest_and_sign(
    cloud_url: &str,
    method: &str,
    path: &str,
    body: &[u8],
) -> Result<SignedHeaders, String> {
    let device_id = load_preferences().device_id;
    ensure_attested_device(cloud_url, &device_id, env!("CARGO_PKG_VERSION")).await?;
    sign_cloud_request(method, path, body)
}

pub async fn ensure_attested_device(
    cloud_url: &str,
    device_id: &str,
    app_version: &str,
) -> Result<(), String> {
    if load_cached_secret(device_id).is_some() {
        return Ok(());
    }
    handshake_and_store(cloud_url, device_id, app_version).await
}

pub async fn force_reattest_device(
    cloud_url: &str,
    device_id: &str,
    app_version: &str,
) -> Result<(), String> {
    delete_stored_attestation();
    handshake_and_store(cloud_url, device_id, app_version).await
}

async fn handshake_and_store(
    cloud_url: &str,
    device_id: &str,
    app_version: &str,
) -> Result<(), String> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let challenge_resp = http
        .post(format!(
            "{}/v1/client/challenge",
            cloud_url.trim_end_matches('/')
        ))
        .send()
        .await
        .map_err(|e| format!("Failed to request client challenge: {e}"))?;
    if !challenge_resp.status().is_success() {
        return Err(format!(
            "Client challenge failed (HTTP {}).",
            challenge_resp.status()
        ));
    }
    let challenge: ChallengeResponse = challenge_resp
        .json()
        .await
        .map_err(|e| format!("Invalid client challenge JSON: {e}"))?;
    if let Some(server_time) = challenge.server_time {
        remember_server_time(server_time);
    }

    let salt = challenge.salt.clone();
    let device = device_id.to_string();
    let difficulty = challenge.difficulty;
    let pow_nonce = tokio::task::spawn_blocking(move || solve_pow(&salt, &device, difficulty))
        .await
        .map_err(|e| format!("PoW solver task failed: {e}"))??;

    let proof_payload = format!(
        "REGISTER\n{}\n{}\n{}\n{}",
        challenge.challenge_id.trim(),
        device_id.trim(),
        pow_nonce.trim(),
        app_version.trim()
    );
    let proof = sign_hmac_sha256(deobfuscate_client_app_secret().as_bytes(), &proof_payload);
    let register_resp = http
        .post(format!(
            "{}/v1/client/register",
            cloud_url.trim_end_matches('/')
        ))
        .json(&serde_json::json!({
            "challengeId": challenge.challenge_id,
            "deviceId": device_id,
            "powNonce": pow_nonce,
            "appVersion": app_version,
            "osInfo": "Windows",
            "proof": proof,
        }))
        .send()
        .await
        .map_err(|e| format!("Failed to register attested device: {e}"))?;
    let status = register_resp.status();
    let body = register_resp.text().await.unwrap_or_default();
    if let Some(msg) = classify_cloud_attestation_error(status.as_u16(), &body) {
        return Err(msg);
    }
    if !status.is_success() {
        if let Some(msg) = cloud_policy_message(&body) {
            return Err(msg);
        }
        return Err(format!("Client registration failed (HTTP {status})."));
    }
    let registered: RegisterResponse = serde_json::from_str(&body)
        .map_err(|e| format!("Invalid client registration JSON: {e}"))?;
    if registered.device_secret.trim().is_empty() {
        return Err("Client registration did not return a device secret.".to_string());
    }
    save_stored_attestation(device_id, registered.device_secret.trim(), app_version)
}

#[cfg(test)]
mod tests {
    use super::{
        canonical_signing_payload, hmac_signing_key, leading_zero_bits, pow_digest, sha256_hex,
        apply_signed_headers, sign_hmac_sha256, solve_pow, stored_attestation_is_current,
        SignedHeaders, StoredAttestation,
    };

    #[test]
    fn signed_requests_always_carry_the_app_version() {
        let headers = SignedHeaders {
            device_id: "device-1".to_string(),
            timestamp: "1".to_string(),
            nonce: "n".to_string(),
            signature: "s".to_string(),
        };
        let req = apply_signed_headers(
            reqwest::Client::new().get("https://example.invalid/v1/ai/quota"),
            &headers,
        )
        .build()
        .unwrap();
        assert_eq!(
            req.headers().get("x-aegis-app-version").unwrap(),
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn attestation_from_an_older_app_version_is_registered_again() {
        let stored = |version: Option<&str>| StoredAttestation {
            device_id: "device-1".to_string(),
            device_secret_enc: String::new(),
            app_version: version.map(str::to_string),
        };
        let current = stored(Some(env!("CARGO_PKG_VERSION")));
        assert!(stored_attestation_is_current(&current, "device-1"));
        assert!(!stored_attestation_is_current(&current, "device-2"));
        assert!(!stored_attestation_is_current(&stored(Some("1.0.1")), "device-1"));
        assert!(!stored_attestation_is_current(&stored(None), "device-1"));
    }

    #[test]
    fn attestation_pow_solver_meets_target_difficulty() {
        let salt = "aabbccddeeff00112233445566778899";
        let device_id = "device-attest-1";
        let nonce = solve_pow(salt, device_id, 16).expect("pow");
        assert!(leading_zero_bits(&pow_digest(salt, device_id, &nonce)) >= 16);
    }

    #[test]
    fn attestation_hmac_signature_matches_cloud_contract() {
        let client_app_secret = "test-client-secret";
        let device_secret = "device-secret-value";
        let method = "POST";
        let path = "/v1/ai/chat/completions";
        let timestamp = "1700000000";
        let nonce = "nonce-1";
        let body = br#"{"messages":[]}"#;

        let key = hmac_signing_key(client_app_secret, device_secret);
        let payload = canonical_signing_payload(
            method,
            path,
            timestamp,
            nonce,
            &sha256_hex(body),
            "1.2.0",
        );
        let desktop_sig = sign_hmac_sha256(&key, &payload);

        // Independent cloud-contract reconstruction:
        // key = SHA256(CLIENT_APP_SECRET + ":" + device_secret)
        // msg = METHOD\nPATH\nTIMESTAMP\nNONCE\nSHA256_HEX(BODY)\nAPP_VERSION
        // sig = hex(HMAC-SHA256(key, msg))
        let expected_key = {
            use ring::digest::{digest, SHA256};
            let d = digest(
                &SHA256,
                format!("{client_app_secret}:{device_secret}").as_bytes(),
            );
            d.as_ref().to_vec()
        };
        let expected_payload = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            method,
            path,
            timestamp,
            nonce,
            sha256_hex(body),
            "1.2.0"
        );
        let expected_sig = {
            use ring::hmac;
            let hmac_key = hmac::Key::new(hmac::HMAC_SHA256, &expected_key);
            hex::encode(hmac::sign(&hmac_key, expected_payload.as_bytes()).as_ref())
        };
        assert_eq!(desktop_sig, expected_sig);
        assert_eq!(desktop_sig.len(), 64);
        assert_eq!(payload, expected_payload);
        assert_eq!(
            sha256_hex(body),
            "5e4ce7b36ba37b78a5d5f9fd08e6b7b54ba6879d651aa46ec9e1d6fa24ebe30a"
        );
        assert_eq!(desktop_sig.len(), 64);
        assert_ne!(
            desktop_sig,
            "39741674fb678f6b12dd9daa7056c3998fc7741fd82c2a5330df1f09864825fa",
            "v1.1.0 signatures must not validate under the v1.2.0 contract"
        );
    }
}
