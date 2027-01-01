//! AES-256-GCM secret storage, API-key masking, and HMAC-SHA256 request signing.
//! Never log plaintext secrets.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

const GCM_NONCE_LEN: usize = 12;

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

pub fn parse_master_key(raw: &str) -> Option<[u8; 32]> {
    let trimmed = raw.trim();
    if trimmed.len() == 64 && trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        let decoded = hex::decode(trimmed).ok()?;
        return decoded.try_into().ok();
    }
    let decoded = B64.decode(trimmed).ok()?;
    decoded.try_into().ok()
}

pub fn derive_master_key(encryption_master_key: Option<&str>, jwt_secret: &str) -> [u8; 32] {
    if let Some(raw) = encryption_master_key {
        if let Some(key) = parse_master_key(raw) {
            return key;
        }
        tracing::warn!(
            "ENCRYPTION_MASTER_KEY is set but is not 32-byte hex/base64 — falling back to a JWT-derived key."
        );
    } else {
        tracing::warn!(
            "ENCRYPTION_MASTER_KEY is missing — using a deterministic JWT-derived fallback. Set ENCRYPTION_MASTER_KEY in production!"
        );
    }
    sha256_bytes(jwt_secret.as_bytes())
}

pub fn encrypt_secret(master_key: &[u8; 32], plaintext: &str) -> Result<String, String> {
    let cipher = Aes256Gcm::new_from_slice(master_key)
        .map_err(|e| format!("AES-256-GCM key error: {e}"))?;
    let mut nonce_bytes = [0u8; GCM_NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let nonce = Nonce::from_slice(&nonce_bytes);
    let ciphertext = cipher
        .encrypt(nonce, plaintext.as_bytes())
        .map_err(|_| "AES-256-GCM encryption failed.".to_string())?;
    Ok(format!(
        "v1:gcm:{}:{}",
        B64.encode(nonce_bytes),
        B64.encode(ciphertext)
    ))
}

pub fn decrypt_secret(master_key: &[u8; 32], packed: &str) -> Result<String, String> {
    let parts: Vec<&str> = packed.split(':').collect();
    if parts.len() != 4 || parts[0] != "v1" || parts[1] != "gcm" {
        return Err("Unsupported ciphertext format.".to_string());
    }
    let nonce_bytes = B64
        .decode(parts[2])
        .map_err(|_| "Invalid nonce encoding.".to_string())?;
    if nonce_bytes.len() != GCM_NONCE_LEN {
        return Err("Invalid nonce length.".to_string());
    }
    let ciphertext = B64
        .decode(parts[3])
        .map_err(|_| "Invalid ciphertext encoding.".to_string())?;
    let cipher = Aes256Gcm::new_from_slice(master_key)
        .map_err(|e| format!("AES-256-GCM key error: {e}"))?;
    let nonce = Nonce::from_slice(&nonce_bytes);
    let plain = cipher
        .decrypt(nonce, ciphertext.as_ref())
        .map_err(|_| "AES-256-GCM decryption failed.".to_string())?;
    String::from_utf8(plain).map_err(|_| "Decrypted secret is not valid UTF-8.".to_string())
}

pub fn mask_secret(plaintext: &str) -> String {
    let trimmed = plaintext.trim();
    if trimmed.is_empty() {
        return "••••".to_string();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    let last4: String = chars.iter().rev().take(4).copied().collect::<Vec<_>>().into_iter().rev().collect();
    if trimmed.starts_with("sk-") {
        format!("sk-••••{last4}")
    } else {
        format!("••••{last4}")
    }
}

pub fn hmac_signing_key(client_app_secret: &str, device_secret: &str) -> [u8; 32] {
    sha256_bytes(format!("{client_app_secret}:{device_secret}").as_bytes())
}

#[cfg(test)]
pub fn sign_hmac_sha256(key: &[u8], message: &str) -> String {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(message.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn verify_hmac_signature(key: &[u8], message: &str, signature_hex: &str) -> bool {
    let Ok(expected) = hex::decode(signature_hex.trim()) else {
        return false;
    };
    let mut mac = match <HmacSha256 as Mac>::new_from_slice(key) {
        Ok(m) => m,
        Err(_) => return false,
    };
    mac.update(message.as_bytes());
    mac.verify_slice(&expected).is_ok()
}

/// v1.2.0 contract: the claimed app version is part of the signed message, so it cannot be altered
/// in transit or replayed with a different `X-Aegis-App-Version` header.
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

/// Registration proof: shows the caller holds `CLIENT_APP_SECRET` before the server stores a device.
pub fn registration_proof_payload(
    challenge_id: &str,
    device_id: &str,
    pow_nonce: &str,
    app_version: &str,
) -> String {
    format!(
        "REGISTER\n{}\n{}\n{}\n{}",
        challenge_id.trim(),
        device_id.trim(),
        pow_nonce.trim(),
        app_version.trim()
    )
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
    sha256_bytes(format!("{salt}:{device_id}:{pow_nonce}").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_gcm_encrypt_decrypt_and_mask_roundtrip() {
        let key = sha256_bytes(b"unit-test-master-key");
        let packed = encrypt_secret(&key, "sk-live-secret-4f9a").expect("encrypt");
        assert!(packed.starts_with("v1:gcm:"));
        assert!(!packed.contains("sk-live-secret-4f9a"));
        let plain = decrypt_secret(&key, &packed).expect("decrypt");
        assert_eq!(plain, "sk-live-secret-4f9a");
        assert_eq!(mask_secret(&plain), "sk-••••4f9a");
        assert_eq!(mask_secret("abcd1234"), "••••1234");
        assert!(decrypt_secret(&sha256_bytes(b"other-key"), &packed).is_err());
    }
}
