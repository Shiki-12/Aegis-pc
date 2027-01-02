//! Persistent desktop X25519 identity and paired-phone records.
//! Secrets are stored with the same Win32 DPAPI `v2:dpapi:` wrapper used by account tokens.

use crate::account::{protect_secret, unprotect_secret};
use crate::relay::e2ee::{
    decode_public_key, encode_public_key, generate_static_secret, public_from_secret,
    secret_from_bytes,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use x25519_dalek::StaticSecret;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedPhone {
    pub pairing_id: String,
    pub mobile_device_id: String,
    pub mobile_name: String,
    pub mobile_public_key_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredRelayKeys {
    secret_key_enc: String,
    public_key_b64: String,
    #[serde(default)]
    pairings: Vec<PairedPhone>,
}

#[derive(Clone)]
pub struct RelayKeyStore {
    pub secret: StaticSecret,
    pub public_key_b64: String,
    pub pairings: Vec<PairedPhone>,
}

fn keys_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("relay_keys.json"))
}

fn seq_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("relay_seq.json"))
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredRelaySeq {
    last_seq: u64,
}

pub fn load_last_relay_seq() -> u64 {
    let Some(path) = seq_path() else {
        return 0;
    };
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return 0;
    };
    serde_json::from_str::<StoredRelaySeq>(&raw)
        .map(|stored| stored.last_seq)
        .unwrap_or(0)
}

pub fn save_last_relay_seq(last_seq: u64) {
    let Some(path) = seq_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(&StoredRelaySeq { last_seq }) {
        let _ = std::fs::write(&path, json);
    }
}

pub fn load_or_create_keys() -> Result<RelayKeyStore, String> {
    if let Some(existing) = load_keys()? {
        return Ok(existing);
    }
    let secret = generate_static_secret();
    let store = RelayKeyStore {
        public_key_b64: encode_public_key(&public_from_secret(&secret)),
        secret,
        pairings: Vec::new(),
    };
    save_keys(&store)?;
    Ok(store)
}

pub fn load_keys() -> Result<Option<RelayKeyStore>, String> {
    let Some(path) = keys_path() else {
        return Ok(None);
    };
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("Failed to read relay keys: {e}"))?;
    let stored: StoredRelayKeys =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid relay_keys.json: {e}"))?;
    let secret_b64 = unprotect_secret(&stored.secret_key_enc)
        .ok_or_else(|| "Could not decrypt relay identity key.".to_string())?;
    let secret_raw = STANDARD
        .decode(secret_b64.trim())
        .map_err(|_| "Relay identity key encoding is invalid.".to_string())?;
    if secret_raw.len() != 32 {
        return Err("Relay identity key must be 32 bytes.".to_string());
    }
    let mut bytes = [0u8; 32];
    bytes.copy_from_slice(&secret_raw);
    let secret = secret_from_bytes(bytes);
    let public_key_b64 = if stored.public_key_b64.trim().is_empty() {
        encode_public_key(&public_from_secret(&secret))
    } else {
        stored.public_key_b64
    };
    Ok(Some(RelayKeyStore {
        secret,
        public_key_b64,
        pairings: stored.pairings,
    }))
}

pub fn save_keys(store: &RelayKeyStore) -> Result<(), String> {
    let Some(path) = keys_path() else {
        return Err("Could not resolve AegisPC config folder.".to_string());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create AegisPC config folder: {e}"))?;
    }
    let stored = StoredRelayKeys {
        secret_key_enc: protect_secret(&STANDARD.encode(store.secret.to_bytes())),
        public_key_b64: store.public_key_b64.clone(),
        pairings: store.pairings.clone(),
    };
    let json = serde_json::to_string_pretty(&stored)
        .map_err(|e| format!("Failed to encode relay keys: {e}"))?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to save relay keys: {e}"))
}

pub fn upsert_pairing(pairing: PairedPhone) -> Result<RelayKeyStore, String> {
    let mut store = load_or_create_keys()?;
    if decode_public_key(&pairing.mobile_public_key_b64).is_err() {
        return Err("Paired phone public key is invalid.".to_string());
    }
    store
        .pairings
        .retain(|p| p.pairing_id != pairing.pairing_id && p.mobile_device_id != pairing.mobile_device_id);
    store.pairings.push(pairing);
    save_keys(&store)?;
    Ok(store)
}

pub fn remove_pairing(pairing_id: &str) -> Result<RelayKeyStore, String> {
    let mut store = load_or_create_keys()?;
    store.pairings.retain(|p| p.pairing_id != pairing_id);
    save_keys(&store)?;
    Ok(store)
}

pub fn pairing_for_mobile(mobile_device_id: &str) -> Option<PairedPhone> {
    load_or_create_keys()
        .ok()?
        .pairings
        .into_iter()
        .find(|p| p.mobile_device_id == mobile_device_id)
}
