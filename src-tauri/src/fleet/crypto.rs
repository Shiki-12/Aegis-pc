//! Fleet protocol V2 cryptography.
//! Join codes are stretched with PBKDF2, peers agree on X25519, and every
//! authenticated request and response is HMAC-SHA256 signed.

use ring::{
    agreement, hmac, pbkdf2,
    rand::{SecureRandom, SystemRandom},
};
use std::num::NonZeroU32;

pub const FLEET_PROTOCOL_V2: &str = "AEGIS_FLEET_V2";
pub const JOIN_CODE_DIGITS: usize = 12;
pub const PBKDF2_ITERATIONS: u32 = 100_000;
pub const JOIN_SALT_LEN: usize = 16;
pub const X25519_PUBLIC_LEN: usize = 32;
const SESSION_INFO: &[u8] = b"aegis-fleet-v2-session";

pub fn random_bytes(len: usize) -> Result<Vec<u8>, String> {
    let rng = SystemRandom::new();
    let mut buf = vec![0u8; len];
    rng.fill(&mut buf)
        .map_err(|_| "Secure RNG failed.".to_string())?;
    Ok(buf)
}

pub fn random_salt_hex() -> String {
    random_bytes(JOIN_SALT_LEN)
        .map(|b| hex::encode(b))
        .unwrap_or_else(|_| hex::encode([0u8; JOIN_SALT_LEN]))
}

pub fn generate_join_code_v2() -> String {
    let rng = SystemRandom::new();
    let mut buf = [0u8; 8];
    if rng.fill(&mut buf).is_err() {
        buf = [0xA5; 8];
    }
    let n = u64::from_le_bytes(buf) % 1_000_000_000_000;
    format!("{n:012}")
}

pub fn derive_join_key(join_code_digits: &str, salt_hex: &str) -> Result<[u8; 32], String> {
    let salt = hex::decode(salt_hex.trim()).map_err(|_| "Invalid join salt.".to_string())?;
    if salt.len() < 8 {
        return Err("Join salt is too short.".to_string());
    }
    let iterations = NonZeroU32::new(PBKDF2_ITERATIONS).expect("nonzero pbkdf2 iterations");
    let mut out = [0u8; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iterations,
        &salt,
        join_code_digits.as_bytes(),
        &mut out,
    );
    Ok(out)
}

pub fn join_key_hex(join_code_digits: &str, salt_hex: &str) -> Result<String, String> {
    derive_join_key(join_code_digits, salt_hex).map(hex::encode)
}

pub struct EphemeralX25519 {
    private: agreement::EphemeralPrivateKey,
    pub public_bytes: [u8; X25519_PUBLIC_LEN],
}

impl EphemeralX25519 {
    pub fn generate() -> Result<Self, String> {
        let rng = SystemRandom::new();
        let private = agreement::EphemeralPrivateKey::generate(&agreement::X25519, &rng)
            .map_err(|_| "X25519 key generation failed.".to_string())?;
        let public = private
            .compute_public_key()
            .map_err(|_| "X25519 public key failed.".to_string())?;
        let mut public_bytes = [0u8; X25519_PUBLIC_LEN];
        if public.as_ref().len() != X25519_PUBLIC_LEN {
            return Err("Unexpected X25519 public key length.".to_string());
        }
        public_bytes.copy_from_slice(public.as_ref());
        Ok(Self {
            private,
            public_bytes,
        })
    }

    pub fn public_hex(&self) -> String {
        hex::encode(self.public_bytes)
    }

    pub fn agree(self, peer_public: &[u8]) -> Result<[u8; 32], String> {
        if peer_public.len() != X25519_PUBLIC_LEN {
            return Err("Invalid peer X25519 public key.".to_string());
        }
        let peer = agreement::UnparsedPublicKey::new(&agreement::X25519, peer_public);
        agreement::agree_ephemeral(self.private, &peer, |shared| {
            let mut out = [0u8; 32];
            if shared.len() != 32 {
                return Err("Unexpected X25519 shared secret length.".to_string());
            }
            out.copy_from_slice(shared);
            Ok(out)
        })
        .map_err(|_| "X25519 key agreement failed.".to_string())?
    }
}

pub fn parse_x25519_public_hex(raw: &str) -> Result<[u8; X25519_PUBLIC_LEN], String> {
    let bytes = hex::decode(raw.trim()).map_err(|_| "Invalid X25519 public key.".to_string())?;
    if bytes.len() != X25519_PUBLIC_LEN {
        return Err("Invalid X25519 public key length.".to_string());
    }
    let mut out = [0u8; X25519_PUBLIC_LEN];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Session key = HKDF-SHA256(ikm = X25519 shared, salt = join_key, info = label || pubs || client_id).
pub fn derive_session_key(
    join_key: &[u8; 32],
    shared_secret: &[u8; 32],
    client_public: &[u8; 32],
    server_public: &[u8; 32],
    client_id: &str,
) -> String {
    let mut info = Vec::with_capacity(SESSION_INFO.len() + 64 + client_id.len());
    info.extend_from_slice(SESSION_INFO);
    info.extend_from_slice(client_public);
    info.extend_from_slice(server_public);
    info.extend_from_slice(client_id.as_bytes());

    let salt = hmac::Key::new(hmac::HMAC_SHA256, join_key);
    let prk = hmac::sign(&salt, shared_secret);
    let mut okm = [0u8; 32];
    hkdf_expand_sha256(prk.as_ref(), &info, &mut okm);
    hex::encode(okm)
}

fn hkdf_expand_sha256(prk: &[u8], info: &[u8], out: &mut [u8; 32]) {
    let key = hmac::Key::new(hmac::HMAC_SHA256, prk);
    let mut ctx = hmac::Context::with_key(&key);
    ctx.update(info);
    ctx.update(&[1u8]);
    out.copy_from_slice(ctx.sign().as_ref());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pbkdf2_join_key_is_deterministic_and_code_sensitive() {
        let salt = "00112233445566778899aabbccddeeff";
        let a = derive_join_key("123456789012", salt).unwrap();
        let b = derive_join_key("123456789012", salt).unwrap();
        let c = derive_join_key("123456789013", salt).unwrap();
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn x25519_session_keys_match_on_both_peers() {
        let client = EphemeralX25519::generate().unwrap();
        let server = EphemeralX25519::generate().unwrap();
        let client_pub = client.public_bytes;
        let server_pub = server.public_bytes;
        let client_shared = client.agree(&server_pub).unwrap();
        let server_shared = server.agree(&client_pub).unwrap();
        assert_eq!(client_shared, server_shared);

        let join_key = derive_join_key("999988887777", "aabbccddeeff00112233445566778899").unwrap();
        let client_session = derive_session_key(
            &join_key,
            &client_shared,
            &client_pub,
            &server_pub,
            "node-abc",
        );
        let server_session = derive_session_key(
            &join_key,
            &server_shared,
            &client_pub,
            &server_pub,
            "node-abc",
        );
        assert_eq!(client_session, server_session);
        assert_eq!(client_session.len(), 64);
    }

    #[test]
    fn generated_join_codes_are_twelve_digits() {
        let code = generate_join_code_v2();
        assert_eq!(code.len(), JOIN_CODE_DIGITS);
        assert!(code.chars().all(|c| c.is_ascii_digit()));
    }
}
