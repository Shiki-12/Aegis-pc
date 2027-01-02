//! Cross-platform AegisPC E2EE envelope contract (Desktop Rust + Flutter).
//!
//! - Public keys: raw 32-byte X25519, Standard Base64 (44 chars).
//! - Shared secret: X25519 DH.
//! - Session key: HKDF-SHA256, salt `aegis-e2ee-v1`, info `{desktop_device_id}:{mobile_device_id}`.
//! - Envelope plaintext: `{ "ts": unix_ms, "seq": u64, "body": JSON }`.
//! - AES-256-GCM, 12-byte nonce, ciphertext includes the 16-byte tag, both Standard Base64.
//! - Replay window: reject `|now - ts| > 120s` or a `seq` that is not strictly increasing per peer.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use hkdf::Hkdf;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use x25519_dalek::{PublicKey, StaticSecret};

pub const E2EE_SALT: &[u8] = b"aegis-e2ee-v1";
pub const REPLAY_WINDOW_MS: i64 = 120_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvelopePlain {
    pub ts: i64,
    pub seq: u64,
    pub body: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EncryptedEnvelope {
    pub nonce: String,
    pub ciphertext: String,
    pub seq: u64,
}

#[derive(Debug, Default)]
pub struct ReplayGuard {
    last_seq: HashMap<String, u64>,
}

impl ReplayGuard {
    pub fn accept(&mut self, peer_id: &str, seq: u64) -> bool {
        match self.last_seq.get(peer_id).copied() {
            Some(prev) if seq <= prev => false,
            _ => {
                self.last_seq.insert(peer_id.to_string(), seq);
                true
            }
        }
    }
}

pub fn generate_static_secret() -> StaticSecret {
    StaticSecret::random_from_rng(OsRng)
}

pub fn secret_from_bytes(bytes: [u8; 32]) -> StaticSecret {
    StaticSecret::from(bytes)
}

pub fn public_from_secret(secret: &StaticSecret) -> PublicKey {
    PublicKey::from(secret)
}

pub fn encode_public_key(public: &PublicKey) -> String {
    STANDARD.encode(public.as_bytes())
}

pub fn decode_public_key(b64: &str) -> Result<PublicKey, String> {
    let raw = STANDARD
        .decode(b64.trim())
        .map_err(|_| "Invalid X25519 public key encoding.".to_string())?;
    if raw.len() != 32 {
        return Err("X25519 public key must be 32 bytes.".to_string());
    }
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&raw);
    Ok(PublicKey::from(bytes))
}

pub fn hkdf_info(desktop_device_id: &str, mobile_device_id: &str) -> String {
    format!("{desktop_device_id}:{mobile_device_id}")
}

pub fn derive_session_key(
    local_secret: &StaticSecret,
    peer_public: &PublicKey,
    desktop_device_id: &str,
    mobile_device_id: &str,
) -> Result<[u8; 32], String> {
    let shared = local_secret.diffie_hellman(peer_public);
    let hk = Hkdf::<Sha256>::new(Some(E2EE_SALT), shared.as_bytes());
    let mut okm = [0u8; 32];
    hk.expand(hkdf_info(desktop_device_id, mobile_device_id).as_bytes(), &mut okm)
        .map_err(|_| "HKDF expand failed.".to_string())?;
    Ok(okm)
}

pub fn unix_ms_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Next outbound E2EE sequence: strictly increasing, and never behind wall-clock milliseconds.
/// After a process restart `last_seq` may be restored from disk; using `max(last+1, now_ms)`
/// keeps `seq` ahead of any value a still-running phone already accepted.
pub fn next_monotonic_seq(last_seq: u64, now_ms: i64) -> u64 {
    let now = u64::try_from(now_ms.max(0)).unwrap_or(0);
    last_seq.saturating_add(1).max(now).max(1)
}

pub fn encrypt_envelope(
    key: &[u8; 32],
    seq: u64,
    body: &Value,
    ts_ms: i64,
    nonce_bytes: Option<[u8; 12]>,
) -> Result<EncryptedEnvelope, String> {
    let plain = EnvelopePlain {
        ts: ts_ms,
        seq,
        body: body.clone(),
    };
    let plain_bytes =
        serde_json::to_vec(&plain).map_err(|e| format!("Envelope JSON encode failed: {e}"))?;
    let mut nonce = [0u8; 12];
    if let Some(fixed) = nonce_bytes {
        nonce = fixed;
    } else {
        OsRng.fill_bytes(&mut nonce);
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "Invalid AES-256 key.".to_string())?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), plain_bytes.as_ref())
        .map_err(|_| "AES-256-GCM encrypt failed.".to_string())?;
    Ok(EncryptedEnvelope {
        nonce: STANDARD.encode(nonce),
        ciphertext: STANDARD.encode(ciphertext),
        seq,
    })
}

pub fn decrypt_envelope(
    key: &[u8; 32],
    nonce_b64: &str,
    ciphertext_b64: &str,
    now_ms: i64,
    expected_seq: Option<u64>,
) -> Result<EnvelopePlain, String> {
    let nonce_raw = STANDARD
        .decode(nonce_b64.trim())
        .map_err(|_| "Invalid envelope nonce.".to_string())?;
    if nonce_raw.len() != 12 {
        return Err("Envelope nonce must be 12 bytes.".to_string());
    }
    let ciphertext = STANDARD
        .decode(ciphertext_b64.trim())
        .map_err(|_| "Invalid envelope ciphertext.".to_string())?;
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "Invalid AES-256 key.".to_string())?;
    let plain_bytes = cipher
        .decrypt(Nonce::from_slice(&nonce_raw), ciphertext.as_ref())
        .map_err(|_| "AES-256-GCM decrypt failed.".to_string())?;
    let plain: EnvelopePlain = serde_json::from_slice(&plain_bytes)
        .map_err(|_| "Envelope plaintext JSON is invalid.".to_string())?;
    if (now_ms - plain.ts).abs() > REPLAY_WINDOW_MS {
        return Err("Envelope timestamp is outside the replay window.".to_string());
    }
    if let Some(seq) = expected_seq {
        if plain.seq != seq {
            return Err("Envelope seq does not match the frame seq.".to_string());
        }
    }
    Ok(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hex32(hex: &str) -> [u8; 32] {
        let raw = hex::decode(hex).expect("hex");
        let mut out = [0u8; 32];
        out.copy_from_slice(&raw);
        out
    }

    #[test]
    fn e2ee_x25519_hkdf_aes_gcm_roundtrip_and_replay_rejection() {
        // Deterministic non-secret test vector for Flutter Phase 3.
        let desktop_sk = hex32("0707070707070707070707070707070707070707070707070707070707070707");
        let mobile_sk = hex32("0909090909090909090909090909090909090909090909090909090909090909");
        let desktop_secret = secret_from_bytes(desktop_sk);
        let mobile_secret = secret_from_bytes(mobile_sk);
        let desktop_pub = public_from_secret(&desktop_secret);
        let mobile_pub = public_from_secret(&mobile_secret);
        let desktop_id = "desk-vector-01";
        let mobile_id = "phone-vector-01";

        let desktop_key = derive_session_key(&desktop_secret, &mobile_pub, desktop_id, mobile_id)
            .expect("desktop derive");
        let mobile_key = derive_session_key(&mobile_secret, &desktop_pub, desktop_id, mobile_id)
            .expect("mobile derive");
        assert_eq!(desktop_key, mobile_key);

        let nonce = [
            0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc,
        ];
        let body = json!({
            "action": "ping_sync",
            "requestId": "req-vector-1"
        });
        let ts = 1_767_225_600_000i64; // 2026-01-01T00:00:00.000Z
        let sealed = encrypt_envelope(&desktop_key, 7, &body, ts, Some(nonce)).expect("encrypt");

        println!("AEGIS_E2EE_TEST_VECTOR_BEGIN");
        println!("desktop_secret_hex={}", hex::encode(desktop_sk));
        println!("mobile_secret_hex={}", hex::encode(mobile_sk));
        println!("desktop_public_b64={}", encode_public_key(&desktop_pub));
        println!("mobile_public_b64={}", encode_public_key(&mobile_pub));
        println!("salt_utf8=aegis-e2ee-v1");
        println!("info_utf8={}", hkdf_info(desktop_id, mobile_id));
        println!("session_key_hex={}", hex::encode(desktop_key));
        println!("nonce_b64={}", sealed.nonce);
        println!("seq={}", sealed.seq);
        println!("ts={}", ts);
        println!(
            "plaintext_json={}",
            serde_json::to_string(&EnvelopePlain {
                ts,
                seq: 7,
                body: body.clone()
            })
            .unwrap()
        );
        println!("ciphertext_b64={}", sealed.ciphertext);
        println!("AEGIS_E2EE_TEST_VECTOR_END");

        let opened = decrypt_envelope(&mobile_key, &sealed.nonce, &sealed.ciphertext, ts, Some(7))
            .expect("decrypt");
        assert_eq!(opened.body, body);
        assert_eq!(opened.seq, 7);

        let stale = decrypt_envelope(
            &mobile_key,
            &sealed.nonce,
            &sealed.ciphertext,
            ts + REPLAY_WINDOW_MS + 1,
            Some(7),
        );
        assert!(stale.is_err());

        let mut guard = ReplayGuard::default();
        assert!(guard.accept(mobile_id, 7));
        assert!(!guard.accept(mobile_id, 7));
        assert!(!guard.accept(mobile_id, 6));
        assert!(guard.accept(mobile_id, 8));

        let live = encrypt_envelope(&desktop_key, 1, &json!({"ok": true}), unix_ms_now(), None)
            .expect("live encrypt");
        let live_open = decrypt_envelope(
            &mobile_key,
            &live.nonce,
            &live.ciphertext,
            unix_ms_now(),
            Some(1),
        )
        .expect("live decrypt");
        assert_eq!(live_open.body["ok"], true);
    }

    #[test]
    fn monotonic_seq_survives_restart_and_same_millisecond_bursts() {
        let now = 1_767_225_600_000i64;
        let first = next_monotonic_seq(0, now);
        assert_eq!(first, now as u64);

        let burst = next_monotonic_seq(first, now);
        assert_eq!(burst, first + 1);

        let after_restart = next_monotonic_seq(burst, now + 5_000);
        assert_eq!(after_restart, (now + 5_000) as u64);
        assert!(after_restart > burst);

        let clock_rollback = next_monotonic_seq(after_restart, now);
        assert_eq!(clock_rollback, after_restart + 1);

        let mut guard = ReplayGuard::default();
        assert!(guard.accept("desk", first));
        assert!(!guard.accept("desk", 1), "restarted counter from 1 must be rejected");
        assert!(guard.accept("desk", after_restart));
    }
}
