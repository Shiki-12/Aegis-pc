//! Max-3 device slots, X25519 pairing, zero-knowledge WebSocket relay, and in-memory widget snapshots.
//! The relay never decrypts `ciphertext`; it only checks pairing, device ownership, and envelope shape.

use crate::auth::authenticate_session;
use crate::controls::{json_error, runtime_controls};
use crate::db::{
    ClaimPairOutcome, DeviceRegisterOutcome, RelayDeviceInput, RelayDevicePatch, RelayDeviceRecord,
};
use crate::AppState;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use futures_util::{SinkExt, StreamExt};
use rand::RngCore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration as StdDuration, Instant};
use tokio::sync::mpsc;

const MAX_DEVICES: usize = 3;
const PAIR_CODE_TTL_SECS: i64 = 300;
const SNAPSHOT_TTL: StdDuration = StdDuration::from_secs(600);
const SNAPSHOT_MAX_BYTES: usize = 8 * 1024;
const PAIR_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone, Default)]
pub struct RelayHub {
    inner: Arc<Mutex<HubInner>>,
}

#[derive(Default)]
struct HubInner {
    connections: HashMap<String, HubConn>,
}

struct HubConn {
    user_id: String,
    device_id: String,
    device_type: String,
    tx: mpsc::UnboundedSender<String>,
    watching: HashSet<String>,
}

#[derive(Clone, Default)]
pub struct SnapshotCache {
    inner: Arc<Mutex<HashMap<String, CachedSnapshot>>>,
}

#[derive(Clone)]
struct CachedSnapshot {
    user_id: String,
    desktop_device_id: String,
    target_mobile_device_id: Option<String>,
    nonce: String,
    ciphertext: String,
    updated_at: String,
    stored_at: Instant,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterDeviceBody {
    pub device_id: String,
    pub device_type: String,
    pub device_name: String,
    #[serde(default)]
    pub os_info: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub public_key_x25519: Option<String>,
    #[serde(default)]
    pub cloud_remote_enabled: Option<bool>,
    #[serde(default)]
    pub allow_remote_control: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchDeviceBody {
    #[serde(default)]
    pub device_name: Option<String>,
    #[serde(default)]
    pub public_key_x25519: Option<String>,
    #[serde(default)]
    pub cloud_remote_enabled: Option<bool>,
    #[serde(default)]
    pub allow_remote_control: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairInitBody {
    pub desktop_device_id: String,
    pub desktop_public_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairClaimBody {
    pub code: String,
    pub mobile_device_id: String,
    pub mobile_public_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotBody {
    pub desktop_device_id: String,
    #[serde(default)]
    pub target_mobile_device_id: Option<String>,
    pub nonce: String,
    pub ciphertext: String,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct WsQuery {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default, rename = "deviceId")]
    pub device_id: Option<String>,
}

impl RelayHub {
    pub fn connect(
        &self,
        user_id: &str,
        device_id: &str,
        device_type: &str,
    ) -> mpsc::UnboundedReceiver<String> {
        let (tx, rx) = mpsc::unbounded_channel();
        if let Ok(mut inner) = self.inner.lock() {
            inner.connections.insert(
                device_id.to_string(),
                HubConn {
                    user_id: user_id.to_string(),
                    device_id: device_id.to_string(),
                    device_type: device_type.to_string(),
                    tx,
                    watching: HashSet::new(),
                },
            );
        }
        rx
    }

    pub fn disconnect(&self, device_id: &str) -> Option<(String, String)> {
        let Ok(mut inner) = self.inner.lock() else {
            return None;
        };
        inner
            .connections
            .remove(device_id)
            .map(|conn| (conn.user_id, conn.device_type))
    }

    pub fn disconnect_device(&self, device_id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(conn) = inner.connections.remove(device_id) {
                let _ = conn.tx.send(json!({ "type": "relay_disabled" }).to_string());
            }
        }
    }

    pub fn is_connected(&self, device_id: &str) -> bool {
        self.inner
            .lock()
            .map(|inner| inner.connections.contains_key(device_id))
            .unwrap_or(false)
    }

    pub fn send_to(&self, device_id: &str, payload: &Value) -> bool {
        let Ok(inner) = self.inner.lock() else {
            return false;
        };
        inner
            .connections
            .get(device_id)
            .map(|conn| conn.tx.send(payload.to_string()).is_ok())
            .unwrap_or(false)
    }

    pub fn broadcast_user(&self, user_id: &str, except_device: Option<&str>, payload: &Value) {
        let Ok(inner) = self.inner.lock() else {
            return;
        };
        let text = payload.to_string();
        for conn in inner.connections.values() {
            if conn.user_id == user_id && except_device != Some(conn.device_id.as_str()) {
                let _ = conn.tx.send(text.clone());
            }
        }
    }

    pub fn set_watch(&self, viewer_id: &str, target_id: &str, active: bool) -> u32 {
        let Ok(mut inner) = self.inner.lock() else {
            return 0;
        };
        if let Some(conn) = inner.connections.get_mut(viewer_id) {
            if active {
                conn.watching.insert(target_id.to_string());
            } else {
                conn.watching.remove(target_id);
            }
        }
        inner
            .connections
            .values()
            .filter(|conn| conn.watching.contains(target_id))
            .count() as u32
    }

    pub fn viewer_count(&self, target_id: &str) -> u32 {
        self.inner
            .lock()
            .map(|inner| {
                inner
                    .connections
                    .values()
                    .filter(|conn| conn.watching.contains(target_id))
                    .count() as u32
            })
            .unwrap_or(0)
    }

    pub fn watchers_of(&self, target_id: &str) -> Vec<String> {
        self.inner
            .lock()
            .map(|inner| {
                inner
                    .connections
                    .values()
                    .filter(|conn| conn.watching.contains(target_id))
                    .map(|conn| conn.device_id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn counts(&self) -> (u32, u32) {
        self.inner
            .lock()
            .map(|inner| {
                let desktops = inner
                    .connections
                    .values()
                    .filter(|c| c.device_type == "desktop_windows")
                    .count() as u32;
                let mobiles = inner
                    .connections
                    .values()
                    .filter(|c| c.device_type == "mobile_android")
                    .count() as u32;
                (desktops, mobiles)
            })
            .unwrap_or((0, 0))
    }

    pub fn device_status(&self, device: &RelayDeviceRecord) -> &'static str {
        if !self.is_connected(&device.id) {
            return "offline";
        }
        if device.device_type == "desktop_windows" && self.viewer_count(&device.id) == 0 {
            "standby"
        } else {
            "online"
        }
    }
}

impl SnapshotCache {
    pub fn put(&self, snapshot: CachedSnapshotInput) {
        self.evict_expired();
        if let Ok(mut inner) = self.inner.lock() {
            inner.insert(
                snapshot.desktop_device_id.clone(),
                CachedSnapshot {
                    user_id: snapshot.user_id,
                    desktop_device_id: snapshot.desktop_device_id,
                    target_mobile_device_id: snapshot.target_mobile_device_id,
                    nonce: snapshot.nonce,
                    ciphertext: snapshot.ciphertext,
                    updated_at: snapshot.updated_at,
                    stored_at: Instant::now(),
                },
            );
        }
    }

    pub fn get(&self, desktop_device_id: &str) -> Option<CachedSnapshotView> {
        self.evict_expired();
        let inner = self.inner.lock().ok()?;
        let snap = inner.get(desktop_device_id)?;
        if snap.stored_at.elapsed() > SNAPSHOT_TTL {
            return None;
        }
        Some(CachedSnapshotView {
            user_id: snap.user_id.clone(),
            desktop_device_id: snap.desktop_device_id.clone(),
            target_mobile_device_id: snap.target_mobile_device_id.clone(),
            nonce: snap.nonce.clone(),
            ciphertext: snap.ciphertext.clone(),
            updated_at: snap.updated_at.clone(),
        })
    }

    pub fn evict_expired(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.retain(|_, snap| snap.stored_at.elapsed() <= SNAPSHOT_TTL);
        }
    }

    #[cfg(test)]
    pub fn force_expire(&self, desktop_device_id: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(snap) = inner.get_mut(desktop_device_id) {
                snap.stored_at = Instant::now() - SNAPSHOT_TTL - StdDuration::from_secs(1);
            }
        }
        self.evict_expired();
    }
}

pub struct CachedSnapshotInput {
    pub user_id: String,
    pub desktop_device_id: String,
    pub target_mobile_device_id: Option<String>,
    pub nonce: String,
    pub ciphertext: String,
    pub updated_at: String,
}

pub struct CachedSnapshotView {
    pub user_id: String,
    pub desktop_device_id: String,
    pub target_mobile_device_id: Option<String>,
    pub nonce: String,
    pub ciphertext: String,
    pub updated_at: String,
}

fn clip(raw: &str, max: usize) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn sanitize_device_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 4 || trimmed.len() > 128 {
        return None;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .then(|| trimmed.to_string())
}

fn require_user(state: &AppState, headers: &HeaderMap) -> Result<crate::auth::Claims, Response> {
    let claims = authenticate_session(state, headers)?;
    match state.db.get_user_by_id(&claims.sub) {
        Ok(Some(user)) => {
            if let Some(resp) = crate::controls::reject_if_suspended(&user) {
                return Err(resp);
            }
            Ok(claims)
        }
        _ => Err(json_error(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "Account not found.",
        )),
    }
}

fn relay_enabled(state: &AppState) -> bool {
    runtime_controls(state).cloud_relay_enabled
}

fn device_json(hub: &RelayHub, device: &RelayDeviceRecord, pairings: &[Value]) -> Value {
    json!({
        "deviceId": device.id,
        "deviceType": device.device_type,
        "deviceName": device.device_name,
        "osInfo": device.os_info,
        "appVersion": device.app_version,
        "publicKeyX25519": device.public_key_x25519,
        "cloudRemoteEnabled": device.cloud_remote_enabled,
        "allowRemoteControl": device.allow_remote_control,
        "lastSeenAt": device.last_seen_at,
        "createdAt": device.created_at,
        "isOnline": hub.device_status(device),
        "pairings": pairings,
    })
}

/// `GET /v1/devices`
pub async fn list_devices(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let devices = match state.db.list_relay_devices(&claims.sub) {
        Ok(v) => v,
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    };
    let pairings = state.db.list_active_pairings(&claims.sub).unwrap_or_default();
    let payload: Vec<Value> = devices
        .iter()
        .map(|device| {
            let related: Vec<Value> = pairings
                .iter()
                .filter(|p| p.desktop_device_id == device.id || p.mobile_device_id == device.id)
                .map(|p| {
                    json!({
                        "pairingId": p.id,
                        "desktopDeviceId": p.desktop_device_id,
                        "mobileDeviceId": p.mobile_device_id,
                        "desktopPublicKey": p.desktop_public_key,
                        "mobilePublicKey": p.mobile_public_key,
                        "createdAt": p.created_at,
                    })
                })
                .collect();
            device_json(&state.relay, device, &related)
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "maxDevices": MAX_DEVICES,
            "devices": payload,
        })),
    )
        .into_response()
}

/// `POST /v1/devices/register`
pub async fn register_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<RegisterDeviceBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let Some(device_id) = sanitize_device_id(&body.device_id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "Provide a valid deviceId.");
    };
    let device_type = body.device_type.trim();
    if device_type != "desktop_windows" && device_type != "mobile_android" {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_DEVICE_TYPE",
            "deviceType must be desktop_windows or mobile_android.",
        );
    }
    let device_name = clip(&body.device_name, 80);
    if device_name.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_NAME", "deviceName is required.");
    }
    let input = RelayDeviceInput {
        device_id,
        device_type: device_type.to_string(),
        device_name,
        os_info: clip(body.os_info.as_deref().unwrap_or(""), 120),
        app_version: clip(body.app_version.as_deref().unwrap_or(""), 32),
        public_key_x25519: body
            .public_key_x25519
            .as_deref()
            .map(|s| clip(s, 128))
            .filter(|s| !s.is_empty()),
        cloud_remote_enabled: body.cloud_remote_enabled.unwrap_or(false),
        allow_remote_control: body.allow_remote_control.unwrap_or(false),
    };
    match state.db.register_relay_device(&claims.sub, &input) {
        Ok(DeviceRegisterOutcome::Saved(device)) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "device": device_json(&state.relay, &device, &[]) })),
        )
            .into_response(),
        Ok(DeviceRegisterOutcome::LimitReached(devices)) => (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "errorCode": "DEVICE_LIMIT_REACHED",
                "maxDevices": MAX_DEVICES,
                "devices": devices.iter().map(|d| device_json(&state.relay, d, &[])).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Ok(DeviceRegisterOutcome::OwnedByAnotherAccount) => json_error(
            StatusCode::CONFLICT,
            "DEVICE_OWNED",
            "This device is already linked to another account.",
        ),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `PATCH /v1/devices/{device_id}`
pub async fn patch_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
    Json(body): Json<PatchDeviceBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let Some(device_id) = sanitize_device_id(&device_id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "Provide a valid deviceId.");
    };
    let patch = RelayDevicePatch {
        device_name: body.device_name.as_deref().map(|s| clip(s, 80)).filter(|s| !s.is_empty()),
        public_key_x25519: body
            .public_key_x25519
            .as_deref()
            .map(|s| clip(s, 128))
            .filter(|s| !s.is_empty()),
        cloud_remote_enabled: body.cloud_remote_enabled,
        allow_remote_control: body.allow_remote_control,
    };
    match state.db.patch_relay_device(&claims.sub, &device_id, &patch) {
        Ok(Some(device)) => {
            if patch.cloud_remote_enabled == Some(false) {
                state.relay.disconnect_device(&device_id);
            }
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "device": device_json(&state.relay, &device, &[]) })),
            )
                .into_response()
        }
        Ok(None) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found."),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `DELETE /v1/devices/{device_id}`
pub async fn delete_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state.db.delete_relay_device(&claims.sub, device_id.trim()) {
        Ok(true) => {
            state.relay.disconnect_device(device_id.trim());
            (StatusCode::OK, Json(json!({ "ok": true, "deletedDeviceId": device_id }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found."),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

fn generate_pair_code() -> String {
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let chars: String = bytes
        .iter()
        .map(|b| PAIR_ALPHABET[(*b as usize) % PAIR_ALPHABET.len()] as char)
        .collect();
    format!("{}-{}", &chars[..4], &chars[4..])
}

pub fn normalize_pair_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect::<String>()
        .chars()
        .enumerate()
        .fold(String::new(), |mut acc, (i, c)| {
            if i == 4 {
                acc.push('-');
            }
            acc.push(c);
            acc
        })
}

/// `POST /v1/relay/pair/init`
pub async fn pair_init(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PairInitBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if !relay_enabled(&state) {
        return json_error(StatusCode::SERVICE_UNAVAILABLE, "RELAY_DISABLED", "Cloud relay is disabled.");
    }
    let Some(desktop_id) = sanitize_device_id(&body.desktop_device_id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "Provide a valid desktopDeviceId.");
    };
    let public_key = clip(&body.desktop_public_key, 128);
    if public_key.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_PUBLIC_KEY", "desktopPublicKey is required.");
    }
    match state.db.get_relay_device(&claims.sub, &desktop_id) {
        Ok(Some(device)) if device.device_type == "desktop_windows" => {}
        Ok(Some(_)) => {
            return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_TYPE", "Pairing must start from a desktop device.");
        }
        Ok(None) => return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Desktop device is not registered."),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
    let code = generate_pair_code();
    let expires_at = (Utc::now() + Duration::seconds(PAIR_CODE_TTL_SECS)).to_rfc3339();
    if let Err(e) = state
        .db
        .insert_pair_code(&code, &claims.sub, &desktop_id, &public_key, &expires_at)
    {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e);
    }
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "code": code,
            "expiresAt": expires_at,
            "ttlSeconds": PAIR_CODE_TTL_SECS,
        })),
    )
        .into_response()
}

/// `POST /v1/relay/pair/claim`
pub async fn pair_claim(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<PairClaimBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if !relay_enabled(&state) {
        return json_error(StatusCode::SERVICE_UNAVAILABLE, "RELAY_DISABLED", "Cloud relay is disabled.");
    }
    let code = normalize_pair_code(&body.code);
    if code.len() != 9 {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_PAIR_CODE", "Pairing code must look like XXXX-XXXX.");
    }
    let Some(mobile_id) = sanitize_device_id(&body.mobile_device_id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "Provide a valid mobileDeviceId.");
    };
    let mobile_key = clip(&body.mobile_public_key, 128);
    if mobile_key.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_PUBLIC_KEY", "mobilePublicKey is required.");
    }
    match state.db.get_relay_device(&claims.sub, &mobile_id) {
        Ok(Some(device)) if device.device_type == "mobile_android" => {}
        Ok(Some(_)) => {
            return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_TYPE", "Pairing must be claimed by an Android device.");
        }
        Ok(None) => return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Mobile device is not registered."),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
    match state
        .db
        .claim_pair_code(&code, &claims.sub, &mobile_id, &mobile_key)
    {
        Ok(ClaimPairOutcome::WrongAccount) => json_error(
            StatusCode::FORBIDDEN,
            "PAIR_ACCOUNT_MISMATCH",
            "This pairing code belongs to a different account.",
        ),
        Ok(ClaimPairOutcome::Invalid) => json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PAIR_CODE",
            "Pairing code is missing, expired, or already used.",
        ),
        Ok(ClaimPairOutcome::Paired {
            pairing_id,
            desktop_device_id,
            desktop_public_key,
        }) => {
            let desktop_name = state
                .db
                .get_relay_device(&claims.sub, &desktop_device_id)
                .ok()
                .flatten()
                .map(|d| d.device_name)
                .unwrap_or_else(|| "Windows PC".to_string());
            let mobile_name = state
                .db
                .get_relay_device(&claims.sub, &mobile_id)
                .ok()
                .flatten()
                .map(|d| d.device_name)
                .unwrap_or_else(|| "Android".to_string());
            state.relay.send_to(
                &desktop_device_id,
                &json!({
                    "type": "pair_completed",
                    "pairingId": pairing_id,
                    "mobileDeviceId": mobile_id,
                    "mobileName": mobile_name,
                    "mobilePublicKey": mobile_key,
                }),
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "pairingId": pairing_id,
                    "desktopDeviceId": desktop_device_id,
                    "desktopName": desktop_name,
                    "desktopPublicKey": desktop_public_key,
                })),
            )
                .into_response()
        }
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `DELETE /v1/relay/pair/{pairing_id}`
pub async fn pair_revoke(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(pairing_id): Path<String>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state.db.revoke_pairing(&claims.sub, pairing_id.trim()) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true, "pairingId": pairing_id }))).into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Pairing not found."),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `POST /v1/relay/snapshot`
pub async fn put_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SnapshotBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let encoded = serde_json::to_vec(&json!({
        "desktopDeviceId": body.desktop_device_id,
        "nonce": body.nonce,
        "ciphertext": body.ciphertext,
    }))
    .unwrap_or_default();
    if encoded.len() > SNAPSHOT_MAX_BYTES {
        return json_error(StatusCode::PAYLOAD_TOO_LARGE, "SNAPSHOT_TOO_LARGE", "Snapshot envelope must be 8 KB or smaller.");
    }
    let Some(desktop_id) = sanitize_device_id(&body.desktop_device_id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "Provide a valid desktopDeviceId.");
    };
    match state.db.get_relay_device(&claims.sub, &desktop_id) {
        Ok(Some(device)) if device.device_type == "desktop_windows" => {}
        Ok(_) => return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Desktop device is not registered."),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
    if body.nonce.trim().is_empty() || body.ciphertext.trim().is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_SNAPSHOT", "nonce and ciphertext are required.");
    }
    state.snapshots.put(CachedSnapshotInput {
        user_id: claims.sub,
        desktop_device_id: desktop_id,
        target_mobile_device_id: body.target_mobile_device_id,
        nonce: body.nonce,
        ciphertext: body.ciphertext,
        updated_at: body.updated_at.unwrap_or_else(|| Utc::now().to_rfc3339()),
    });
    (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
}

fn snapshot_response(state: &AppState, user_id: &str, desktop_id: &str) -> Response {
    let device = match state.db.get_relay_device(user_id, desktop_id) {
        Ok(Some(d)) => d,
        Ok(None) => return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Desktop device is not registered."),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    };
    let status = state.relay.device_status(&device);
    let envelope = state.snapshots.get(desktop_id).filter(|snap| snap.user_id == user_id);
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "desktopDeviceId": desktop_id,
            "status": status,
            "snapshot": envelope.map(|snap| json!({
                "desktopDeviceId": snap.desktop_device_id,
                "targetMobileDeviceId": snap.target_mobile_device_id,
                "nonce": snap.nonce,
                "ciphertext": snap.ciphertext,
                "updatedAt": snap.updated_at,
            })),
        })),
    )
        .into_response()
}

/// `GET /v1/relay/snapshot/{desktop_device_id}`
pub async fn get_snapshot(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(desktop_device_id): Path<String>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    snapshot_response(&state, &claims.sub, desktop_device_id.trim())
}

/// `GET /v1/relay/status/{desktop_device_id}`
pub async fn get_status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(desktop_device_id): Path<String>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let Some(device) = state
        .db
        .get_relay_device(&claims.sub, desktop_device_id.trim())
        .ok()
        .flatten()
    else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Desktop device is not registered.");
    };
    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "desktopDeviceId": device.id,
            "status": state.relay.device_status(&device),
            "cloudRemoteEnabled": device.cloud_remote_enabled,
            "lastSeenAt": device.last_seen_at,
        })),
    )
        .into_response()
}

fn token_from_headers_or_query(headers: &HeaderMap, query: &WsQuery) -> Option<String> {
    crate::auth::extract_bearer_token(headers)
        .map(str::to_string)
        .or_else(|| query.token.clone().filter(|t| !t.trim().is_empty()))
}

/// `GET /v1/relay/ws`
pub async fn relay_ws(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    if !relay_enabled(&state) {
        return json_error(StatusCode::SERVICE_UNAVAILABLE, "RELAY_DISABLED", "Cloud relay is disabled.");
    }
    let Some(token) = token_from_headers_or_query(&headers, &query) else {
        return json_error(StatusCode::UNAUTHORIZED, "UNAUTHORIZED", "Missing Bearer JWT token.");
    };
    let mut auth_headers = HeaderMap::new();
    if let Ok(value) = axum::http::HeaderValue::from_str(&format!("Bearer {token}")) {
        auth_headers.insert(axum::http::header::AUTHORIZATION, value);
    }
    let claims = match authenticate_session(&state, &auth_headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let device_id = query
        .device_id
        .as_deref()
        .or_else(|| headers.get("x-aegis-device-id").and_then(|v| v.to_str().ok()))
        .and_then(sanitize_device_id);
    let Some(device_id) = device_id else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_DEVICE_ID", "deviceId is required.");
    };
    let device = match state.db.get_relay_device(&claims.sub, &device_id) {
        Ok(Some(d)) => d,
        Ok(None) => return json_error(StatusCode::FORBIDDEN, "DEVICE_NOT_REGISTERED", "deviceId is not registered to this account."),
        Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    };
    if device.device_type == "desktop_windows" && !device.cloud_remote_enabled {
        return json_error(
            StatusCode::FORBIDDEN,
            "CLOUD_REMOTE_DISABLED",
            "Cloud remote is disabled for this desktop.",
        );
    }
    ws.on_upgrade(move |socket| handle_socket(state, claims.sub, device, socket))
}

async fn handle_socket(state: AppState, user_id: String, device: RelayDeviceRecord, socket: WebSocket) {
    let mut rx = state.relay.connect(&user_id, &device.id, &device.device_type);
    if device.device_type == "mobile_android" {
        if let Ok(pairings) = state.db.list_active_pairings(&user_id) {
            for pairing in pairings.into_iter().filter(|p| p.mobile_device_id == device.id) {
                let count = state.relay.set_watch(&device.id, &pairing.desktop_device_id, true);
                state.relay.send_to(
                    &pairing.desktop_device_id,
                    &json!({ "type": "viewer_state", "active": true, "viewerCount": count }),
                );
            }
        }
    }
    state.relay.broadcast_user(
        &user_id,
        Some(&device.id),
        &json!({ "type": "peer_status", "deviceId": device.id, "status": "online" }),
    );

    let (mut sink, mut stream) = socket.split();
    let device_id = device.id.clone();
    let send_task = tokio::spawn(async move {
        while let Some(text) = rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(Ok(msg)) = stream.next().await {
        match msg {
            Message::Text(text) => {
                if let Ok(value) = serde_json::from_str::<Value>(&text) {
                    handle_client_frame(&state, &user_id, &device_id, &value);
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }

    send_task.abort();
    let watched: Vec<String> = state.relay.watchers_of(&device_id);
    let _ = watched;
    if let Ok(pairings) = state.db.list_active_pairings(&user_id) {
        for pairing in pairings {
            if pairing.mobile_device_id == device_id {
                let count = state.relay.set_watch(&device_id, &pairing.desktop_device_id, false);
                state.relay.send_to(
                    &pairing.desktop_device_id,
                    &json!({
                        "type": "viewer_state",
                        "active": count > 0,
                        "viewerCount": count
                    }),
                );
            }
        }
    }
    state.relay.disconnect(&device_id);
    state.relay.broadcast_user(
        &user_id,
        Some(&device_id),
        &json!({ "type": "peer_status", "deviceId": device_id, "status": "offline" }),
    );
}

pub fn handle_client_frame(state: &AppState, user_id: &str, from_device_id: &str, frame: &Value) {
    let frame_type = frame.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match frame_type {
        "watch_device" => {
            let target = frame.get("targetDeviceId").and_then(|v| v.as_str()).unwrap_or("");
            let active = frame.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
            if state.db.devices_are_paired(user_id, from_device_id, target).unwrap_or(false) {
                let count = state.relay.set_watch(from_device_id, target, active);
                state.relay.send_to(
                    target,
                    &json!({ "type": "viewer_state", "active": count > 0, "viewerCount": count }),
                );
            }
        }
        "e2ee_telemetry" | "e2ee_rpc_request" | "e2ee_rpc_response" | "e2ee_event" => {
            forward_envelope(state, user_id, from_device_id, frame);
        }
        _ => {}
    }
}

fn forward_envelope(state: &AppState, user_id: &str, from_device_id: &str, frame: &Value) {
    let claimed_from = frame.get("fromDeviceId").and_then(|v| v.as_str()).unwrap_or("");
    if claimed_from != from_device_id {
        return;
    }
    let frame_type = frame.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let ciphertext = frame.get("ciphertext").and_then(|v| v.as_str()).unwrap_or("");
    let nonce = frame.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
    if ciphertext.is_empty() || nonce.is_empty() {
        return;
    }

    if frame_type == "e2ee_telemetry" || frame_type == "e2ee_event" {
        for watcher in state.relay.watchers_of(from_device_id) {
            if state.db.devices_are_paired(user_id, from_device_id, &watcher).unwrap_or(false) {
                state.relay.send_to(&watcher, frame);
            }
        }
        if let Some(to) = frame.get("toDeviceId").and_then(|v| v.as_str()) {
            if state.db.devices_are_paired(user_id, from_device_id, to).unwrap_or(false) {
                state.relay.send_to(to, frame);
            }
        }
        return;
    }

    let Some(to_device_id) = frame.get("toDeviceId").and_then(|v| v.as_str()) else {
        return;
    };
    if !state
        .db
        .devices_are_paired(user_id, from_device_id, to_device_id)
        .unwrap_or(false)
    {
        return;
    }
    if !state.relay.send_to(to_device_id, frame) && frame_type == "e2ee_rpc_request" {
        let request_id = frame.get("requestId").cloned().unwrap_or(Value::Null);
        state.relay.send_to(
            from_device_id,
            &json!({
                "type": "peer_offline",
                "requestId": request_id,
                "targetDeviceId": to_device_id,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::db::{RelayDeviceInput, Db};

    fn test_state() -> AppState {
        AppState {
            config: AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "unit-test-secret-key-32bytes-min".to_string(),
                google_client_id: Some("desktop-client-id.apps.googleusercontent.com".to_string()),
                google_client_secret: Some("desktop-secret".to_string()),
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
            db: Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            provider_http: reqwest::Client::new(),
            rate_limiter: crate::rate_limit::IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: RelayHub::default(),
            snapshots: SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    fn verified_user(state: &AppState, email: &str) -> crate::db::UserRecord {
        let hash = crate::auth::hash_password_argon2("Password123!").expect("hash");
        let user = state.db.create_email_user("Tester", email, &hash).expect("create");
        state
            .db
            .mark_user_verified_and_login(&user.id)
            .expect("verify")
            .expect("exists")
    }

    fn register(state: &AppState, user_id: &str, id: &str, kind: &str) {
        let outcome = state
            .db
            .register_relay_device(
                user_id,
                &RelayDeviceInput {
                    device_id: id.to_string(),
                    device_type: kind.to_string(),
                    device_name: id.to_string(),
                    os_info: "test".to_string(),
                    app_version: "1.5.0".to_string(),
                    public_key_x25519: Some(format!("pk-{id}")),
                    cloud_remote_enabled: true,
                    allow_remote_control: false,
                },
            )
            .expect("register");
        assert!(matches!(outcome, DeviceRegisterOutcome::Saved(_)));
    }

    #[test]
    fn device_limit_enforces_max_three_and_allows_after_delete() {
        let state = test_state();
        let user = verified_user(&state, "limit@example.com");
        register(&state, &user.id, "desk-1", "desktop_windows");
        register(&state, &user.id, "desk-2", "desktop_windows");
        register(&state, &user.id, "phone-1", "mobile_android");
        let fourth = state
            .db
            .register_relay_device(
                &user.id,
                &RelayDeviceInput {
                    device_id: "phone-2".to_string(),
                    device_type: "mobile_android".to_string(),
                    device_name: "Phone 2".to_string(),
                    os_info: "Android".to_string(),
                    app_version: "1.5.0".to_string(),
                    public_key_x25519: Some("pk-phone-2".to_string()),
                    cloud_remote_enabled: false,
                    allow_remote_control: false,
                },
            )
            .expect("fourth");
        match fourth {
            DeviceRegisterOutcome::LimitReached(devices) => {
                assert_eq!(devices.len(), 3);
            }
            _ => panic!("expected device limit"),
        }
        assert!(state.db.delete_relay_device(&user.id, "desk-2").expect("delete"));
        register(&state, &user.id, "phone-2", "mobile_android");
        assert_eq!(state.db.list_relay_devices(&user.id).expect("list").len(), 3);
    }

    #[test]
    fn relay_pairing_rejects_different_user_and_exchanges_public_keys() {
        let state = test_state();
        let owner = verified_user(&state, "owner@example.com");
        let other = verified_user(&state, "other@example.com");
        register(&state, &owner.id, "desk-a", "desktop_windows");
        register(&state, &owner.id, "phone-a", "mobile_android");
        register(&state, &other.id, "phone-b", "mobile_android");
        let code = "ABCD-EFGH";
        let expires = (Utc::now() + Duration::minutes(5)).to_rfc3339();
        state
            .db
            .insert_pair_code(code, &owner.id, "desk-a", "desktop-pub", &expires)
            .expect("code");
        match state
            .db
            .claim_pair_code(code, &other.id, "phone-b", "mobile-pub-b")
            .expect("claim other")
        {
            ClaimPairOutcome::WrongAccount => {}
            _ => panic!("different account must be rejected"),
        }
        match state
            .db
            .claim_pair_code(code, &owner.id, "phone-a", "mobile-pub-a")
            .expect("claim owner")
        {
            ClaimPairOutcome::Paired {
                desktop_public_key, ..
            } => assert_eq!(desktop_public_key, "desktop-pub"),
            _ => panic!("same account pairing should succeed"),
        }
        assert!(state
            .db
            .devices_are_paired(&owner.id, "desk-a", "phone-a")
            .expect("paired"));
        let pairings = state.db.list_active_pairings(&owner.id).expect("pairings");
        assert_eq!(pairings[0].mobile_public_key, "mobile-pub-a");
        assert_eq!(pairings[0].desktop_public_key, "desktop-pub");
    }

    #[test]
    fn relay_ws_forwards_e2ee_envelope_and_toggles_viewer_standby_state() {
        let state = test_state();
        let user = verified_user(&state, "relay@example.com");
        register(&state, &user.id, "desk-r", "desktop_windows");
        register(&state, &user.id, "phone-r", "mobile_android");
        let expires = (Utc::now() + Duration::minutes(5)).to_rfc3339();
        state
            .db
            .insert_pair_code("WXYZ-2345", &user.id, "desk-r", "desk-pk", &expires)
            .expect("code");
        let _ = state
            .db
            .claim_pair_code("WXYZ-2345", &user.id, "phone-r", "phone-pk")
            .expect("pair");

        let mut desktop_rx = state.relay.connect(&user.id, "desk-r", "desktop_windows");
        let mut phone_rx = state.relay.connect(&user.id, "phone-r", "mobile_android");
        let count = state.relay.set_watch("phone-r", "desk-r", true);
        assert_eq!(count, 1);
        state.relay.send_to(
            "desk-r",
            &json!({ "type": "viewer_state", "active": true, "viewerCount": count }),
        );
        let viewer = desktop_rx.try_recv().expect("viewer_state");
        assert!(viewer.contains("\"active\":true"));

        handle_client_frame(
            &state,
            &user.id,
            "desk-r",
            &json!({
                "type": "e2ee_telemetry",
                "fromDeviceId": "desk-r",
                "nonce": "n1",
                "ciphertext": "cipher-telemetry",
                "seq": 1
            }),
        );
        let forwarded = phone_rx.try_recv().expect("telemetry");
        assert!(forwarded.contains("cipher-telemetry"));
        assert!(forwarded.contains("e2ee_telemetry"));

        let idle = state.relay.set_watch("phone-r", "desk-r", false);
        assert_eq!(idle, 0);
        let desktop = state.db.get_relay_device(&user.id, "desk-r").unwrap().unwrap();
        assert_eq!(state.relay.device_status(&desktop), "standby");
    }

    #[test]
    fn widget_snapshot_cache_stores_and_expires_in_memory() {
        let cache = SnapshotCache::default();
        cache.put(CachedSnapshotInput {
            user_id: "user-1".to_string(),
            desktop_device_id: "desk-s".to_string(),
            target_mobile_device_id: Some("phone-s".to_string()),
            nonce: "nonce-1".to_string(),
            ciphertext: "encrypted-widget".to_string(),
            updated_at: Utc::now().to_rfc3339(),
        });
        let live = cache.get("desk-s").expect("cached");
        assert_eq!(live.ciphertext, "encrypted-widget");
        cache.force_expire("desk-s");
        assert!(cache.get("desk-s").is_none());
    }

    #[test]
    fn pair_code_alphabet_avoids_ambiguous_characters() {
        let code = generate_pair_code();
        assert_eq!(code.len(), 9);
        assert_eq!(&code[4..5], "-");
        assert!(!code.contains(['0', 'O', '1', 'I']));
    }
}
