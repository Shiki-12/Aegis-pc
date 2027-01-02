//! Desktop Cloud Remote engine: max-3 device slots, X25519 pairing, E2EE WebSocket relay,
//! standby telemetry, widget snapshots, and remote RPC execution.

pub mod e2ee;
pub mod keys;
pub mod messages;
pub mod rpc;

use crate::account::load_cloud_jwt;
use crate::db::DbState;
use crate::preferences::{load_preferences, resolve_cloud_url, save_preferences};
use crate::relay::e2ee::{
    decode_public_key, decrypt_envelope, derive_session_key, encrypt_envelope, next_monotonic_seq,
    unix_ms_now, ReplayGuard,
};
use crate::relay::keys::{
    load_last_relay_seq, load_or_create_keys, pairing_for_mobile, remove_pairing, save_last_relay_seq,
    upsert_pairing, PairedPhone,
};
use crate::relay::messages::{
    build_outgoing_device_message_payload, validate_outgoing_device_message, RelayMessage,
    MAX_STORED_MESSAGES,
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

pub const EVENT_RELAY_STATE: &str = "aegis://relay-state-changed";
pub const EVENT_DEVICE_LIMIT: &str = "aegis://device-limit-reached";
pub const EVENT_CLOUD_CHAT: &str = "aegis://cloud-chat-updated";
pub const EVENT_RELAY_MESSAGE: &str = "aegis://relay-message-received";

#[derive(Clone)]
pub struct CloudRelayState {
    inner: Arc<RelayInner>,
}

struct RelayInner {
    app: Mutex<Option<AppHandle>>,
    stop: AtomicBool,
    connected: AtomicBool,
    viewer_active: AtomicBool,
    viewer_count: AtomicU32,
    seq: AtomicU64,
    last_error: Mutex<Option<String>>,
    last_limit: Mutex<Option<Value>>,
    outbound: Mutex<Option<mpsc::UnboundedSender<String>>>,
    replay: Mutex<ReplayGuard>,
    messages: Mutex<VecDeque<RelayMessage>>,
    details_cache: Mutex<RelayDetailsCache>,
    loop_running: AtomicBool,
    first_frame_logged: AtomicBool,
}

#[derive(Clone, Default)]
struct RelayDetailsCache {
    top_apps: Vec<Value>,
    net_down_mbps: f64,
    net_up_mbps: f64,
    temp_c: Option<f32>,
}

impl Default for CloudRelayState {
    fn default() -> Self {
        Self {
            inner: Arc::new(RelayInner {
                app: Mutex::new(None),
                stop: AtomicBool::new(true),
                connected: AtomicBool::new(false),
                viewer_active: AtomicBool::new(false),
                viewer_count: AtomicU32::new(0),
                seq: AtomicU64::new(load_last_relay_seq()),
                last_error: Mutex::new(None),
                last_limit: Mutex::new(None),
                outbound: Mutex::new(None),
                replay: Mutex::new(ReplayGuard::default()),
                messages: Mutex::new(VecDeque::with_capacity(MAX_STORED_MESSAGES)),
                details_cache: Mutex::new(RelayDetailsCache::default()),
                loop_running: AtomicBool::new(false),
                first_frame_logged: AtomicBool::new(false),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayStatusView {
    pub signed_in: bool,
    pub cloud_remote_enabled: bool,
    pub allow_remote_control: bool,
    pub connected: bool,
    pub viewer_active: bool,
    pub viewer_count: u32,
    pub status: String,
    pub device_id: String,
    pub public_key_x25519: String,
    pub pairings: Vec<PairedPhone>,
    pub last_error: Option<String>,
    pub device_limit: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudRelayDevice {
    pub device_id: String,
    pub device_type: String,
    pub device_name: String,
    #[serde(default)]
    pub os_info: Option<String>,
    #[serde(default)]
    pub app_version: Option<String>,
    #[serde(default)]
    pub cloud_remote_enabled: bool,
    #[serde(default)]
    pub allow_remote_control: bool,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub is_online: Option<String>,
    #[serde(default)]
    pub pairings: Vec<Value>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingCodeView {
    pub code: String,
    pub expires_at: String,
    pub qr_payload: String,
}

impl CloudRelayState {
    pub fn bind_app(&self, app: AppHandle) {
        if let Ok(mut guard) = self.inner.app.lock() {
            *guard = Some(app);
        }
    }

    fn app(&self) -> Option<AppHandle> {
        self.inner.app.lock().ok().and_then(|g| g.clone())
    }

    fn emit_state(&self) {
        if let Some(app) = self.app() {
            let _ = app.emit(EVENT_RELAY_STATE, self.status_view());
        }
    }

    pub fn status_view(&self) -> RelayStatusView {
        let prefs = load_preferences();
        let keys = load_or_create_keys().ok();
        let connected = self.inner.connected.load(Ordering::SeqCst);
        let viewer_active = self.inner.viewer_active.load(Ordering::SeqCst);
        let viewer_count = self.inner.viewer_count.load(Ordering::SeqCst);
        let status = if !prefs.cloud_remote_enabled || !connected {
            "offline"
        } else if viewer_active {
            "online"
        } else {
            "standby"
        };
        RelayStatusView {
            signed_in: load_cloud_jwt().is_some(),
            cloud_remote_enabled: prefs.cloud_remote_enabled,
            allow_remote_control: prefs.allow_remote_control,
            connected,
            viewer_active,
            viewer_count,
            status: status.to_string(),
            device_id: prefs.device_id,
            public_key_x25519: keys.as_ref().map(|k| k.public_key_b64.clone()).unwrap_or_default(),
            pairings: keys.map(|k| k.pairings).unwrap_or_default(),
            last_error: self.inner.last_error.lock().ok().and_then(|g| g.clone()),
            device_limit: self.inner.last_limit.lock().ok().and_then(|g| g.clone()),
        }
    }

    fn set_error(&self, msg: Option<String>) {
        if let Ok(mut guard) = self.inner.last_error.lock() {
            *guard = msg;
        }
    }

    pub fn shutdown(&self) {
        self.inner.stop.store(true, Ordering::SeqCst);
        self.inner.viewer_active.store(false, Ordering::SeqCst);
        self.inner.connected.store(false, Ordering::SeqCst);
        if let Ok(mut guard) = self.inner.outbound.lock() {
            *guard = None;
        }
        self.emit_state();
    }

    pub fn record_message(&self, app: &AppHandle, msg: RelayMessage) {
        if let Some(db) = app.try_state::<DbState>() {
            let _ = db.insert_relay_message(&(&msg).into());
        }
        if let Ok(mut guard) = self.inner.messages.lock() {
            guard.retain(|m| m.message_id != msg.message_id);
            guard.push_front(msg);
            while guard.len() > MAX_STORED_MESSAGES {
                guard.pop_back();
            }
        }
    }

    pub fn list_messages(&self, app: &AppHandle) -> Vec<RelayMessage> {
        if let Some(db) = app.try_state::<DbState>() {
            if let Ok(rows) = db.list_relay_messages(MAX_STORED_MESSAGES) {
                if !rows.is_empty() {
                    return rows.into_iter().map(RelayMessage::from).collect();
                }
            }
        }
        self.inner
            .messages
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }
}

fn cloud_base() -> Result<String, String> {
    resolve_cloud_url().ok_or_else(|| "Aegis Cloud URL is not configured.".to_string())
}

fn require_jwt() -> Result<String, String> {
    load_cloud_jwt().ok_or_else(|| "Sign in to use Cloud Remote.".to_string())
}

async fn cloud_json(
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<(u16, Value), String> {
    let base = cloud_base()?;
    let jwt = require_jwt()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| format!("HTTP error: {e}"))?;
    let url = format!("{base}{path}");
    let mut req = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        "PATCH" => client.patch(url),
        "DELETE" => client.delete(url),
        _ => return Err("Unsupported method.".to_string()),
    }
    .bearer_auth(jwt);
    if let Some(payload) = body {
        req = req.json(&payload);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud: {e}"))?;
    let status = resp.status().as_u16();
    let val = resp.json::<Value>().await.unwrap_or_else(|_| json!({}));
    Ok((status, val))
}

pub async fn register_this_device(state: &CloudRelayState) -> Result<Value, String> {
    let prefs = load_preferences();
    let keys = load_or_create_keys()?;
    let body = json!({
        "deviceId": prefs.device_id,
        "deviceType": "desktop_windows",
        "deviceName": std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string()),
        "osInfo": "Windows",
        "appVersion": env!("CARGO_PKG_VERSION"),
        "publicKeyX25519": keys.public_key_b64,
        "cloudRemoteEnabled": prefs.cloud_remote_enabled,
        "allowRemoteControl": prefs.allow_remote_control
    });
    let (status, val) = cloud_json("POST", "/v1/devices/register", Some(body)).await?;
    if status == 409 && val.get("errorCode").and_then(|v| v.as_str()) == Some("DEVICE_LIMIT_REACHED") {
        if let Ok(mut guard) = state.inner.last_limit.lock() {
            *guard = Some(val.clone());
        }
        if let Some(app) = state.app() {
            let _ = app.emit(EVENT_DEVICE_LIMIT, val.clone());
        }
        return Err("DEVICE_LIMIT_REACHED".to_string());
    }
    if status >= 400 {
        let err = val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Device registration failed.")
            .to_string();
        state.set_error(Some(err.clone()));
        return Err(err);
    }
    if let Ok(mut guard) = state.inner.last_limit.lock() {
        *guard = None;
    }
    state.set_error(None);
    Ok(val)
}

pub async fn after_cloud_login(app: AppHandle) {
    let Some(state) = app.try_state::<CloudRelayState>() else {
        return;
    };
    state.bind_app(app.clone());
    let _ = register_this_device(state.inner()).await;
    let _ = crate::account::chat_sync::pull_cloud_chat(&app).await;
    reconcile_socket(state.inner()).await;
    state.emit_state();
}

pub fn after_cloud_logout(app: &AppHandle) {
    if let Some(state) = app.try_state::<CloudRelayState>() {
        state.shutdown();
    }
}

pub async fn reconcile_socket(state: &CloudRelayState) {
    let prefs = load_preferences();
    if load_cloud_jwt().is_none() || !prefs.cloud_remote_enabled {
        state.shutdown();
        return;
    }
    start_socket_loop(state.clone());
}

fn start_socket_loop(state: CloudRelayState) {
    if state
        .inner
        .loop_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        state.inner.stop.store(false, Ordering::SeqCst);
        return;
    }
    state.inner.stop.store(false, Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        let mut backoff_idx = 0usize;
        let backoffs = [2u64, 5, 10, 30];
        while !state.inner.stop.load(Ordering::SeqCst) {
            match run_socket_once(&state).await {
                Ok(()) => backoff_idx = 0,
                Err(err) => {
                    state.set_error(Some(err));
                    state.inner.connected.store(false, Ordering::SeqCst);
                    state.emit_state();
                }
            }
            if state.inner.stop.load(Ordering::SeqCst) {
                break;
            }
            let wait = backoffs[backoff_idx.min(backoffs.len() - 1)];
            backoff_idx = (backoff_idx + 1).min(backoffs.len() - 1);
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
        state.inner.loop_running.store(false, Ordering::SeqCst);
        state.inner.connected.store(false, Ordering::SeqCst);
        state.emit_state();
    });
}

async fn run_socket_once(state: &CloudRelayState) -> Result<(), String> {
    let prefs = load_preferences();
    let jwt = require_jwt()?;
    let base = cloud_base()?;
    let ws_base = if let Some(rest) = base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("wss://{base}")
    };
    let url = format!(
        "{ws_base}/v1/relay/ws?deviceId={}",
        urlencoding_lite(&prefs.device_id)
    );
    let mut request = url
        .into_client_request()
        .map_err(|e| format!("Invalid relay URL: {e}"))?;
    request.headers_mut().insert(
        "Authorization",
        format!("Bearer {jwt}")
            .parse()
            .map_err(|_| "Invalid JWT header.".to_string())?,
    );
    let (ws, _) = tokio_tungstenite::connect_async(request)
        .await
        .map_err(|e| format!("Relay WebSocket failed: {e}"))?;
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    if let Ok(mut guard) = state.inner.outbound.lock() {
        *guard = Some(tx);
    }
    state.inner.connected.store(true, Ordering::SeqCst);
    state.inner.viewer_active.store(false, Ordering::SeqCst);
    state.inner.first_frame_logged.store(false, Ordering::SeqCst);
    state.set_error(None);
    state.emit_state();
    relay_log("websocket connected");
    spawn_snapshot_publish(state);

    let mut ping = tokio::time::interval(Duration::from_secs(30));
    let mut telemetry = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_millis(2500),
        Duration::from_millis(2500),
    );
    let mut snapshot = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(180),
        Duration::from_secs(180),
    );
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    telemetry.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    snapshot.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        if state.inner.stop.load(Ordering::SeqCst) {
            let _ = sink.send(Message::Close(None)).await;
            break;
        }
        tokio::select! {
            _ = ping.tick() => {
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() {
                    break;
                }
            }
            _ = telemetry.tick() => {
                if state.inner.viewer_active.load(Ordering::SeqCst) {
                    refresh_details_cache(state).await;
                    let _ = send_telemetry(state, false).await;
                }
            }
            _ = snapshot.tick() => {
                let _ = publish_snapshots(state).await;
            }
            outbound = rx.recv() => {
                let Some(text) = outbound else { break; };
                if sink.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        handle_server_frame(state, &text).await;
                    }
                    Some(Ok(Message::Ping(p))) => {
                        let _ = sink.send(Message::Pong(p)).await;
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    if let Ok(mut guard) = state.inner.outbound.lock() {
        *guard = None;
    }
    state.inner.connected.store(false, Ordering::SeqCst);
    state.inner.viewer_active.store(false, Ordering::SeqCst);
    Ok(())
}

fn urlencoding_lite(raw: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~') {
                c.to_string()
            } else {
                format!("%{:02X}", c as u8)
            }
        })
        .collect()
}

fn send_frame_checked(state: &CloudRelayState, frame: &Value) -> Result<(), String> {
    let guard = state
        .inner
        .outbound
        .lock()
        .map_err(|_| "Relay channel lock poisoned.".to_string())?;
    let Some(tx) = guard.as_ref() else {
        return Err("Cloud Remote WebSocket is not connected.".to_string());
    };
    tx.send(frame.to_string())
        .map_err(|_| "Cloud Remote WebSocket connection dropped while sending.".to_string())
}

fn relay_log(message: &str) {
    eprintln!("[aegis-relay] {message}");
}

fn spawn_snapshot_publish(state: &CloudRelayState) {
    let snapshot_state = state.clone();
    tauri::async_runtime::spawn(async move {
        let _ = publish_snapshots(&snapshot_state).await;
    });
}

fn next_seq(state: &CloudRelayState) -> u64 {
    loop {
        let prev = state.inner.seq.load(Ordering::SeqCst);
        let next = next_monotonic_seq(prev, unix_ms_now());
        if state
            .inner
            .seq
            .compare_exchange(prev, next, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            save_last_relay_seq(next);
            return next;
        }
    }
}

fn session_key_for(mobile_id: &str, mobile_pub_b64: &str) -> Result<[u8; 32], String> {
    let keys = load_or_create_keys()?;
    let peer = decode_public_key(mobile_pub_b64)?;
    let desktop_id = load_preferences().device_id;
    derive_session_key(&keys.secret, &peer, &desktop_id, mobile_id)
}

async fn send_encrypted(
    state: &CloudRelayState,
    frame_type: &str,
    mobile: &PairedPhone,
    body: &Value,
    request_id: Option<&str>,
) {
    let _ = send_encrypted_checked(state, frame_type, mobile, body, request_id).await;
}

async fn send_encrypted_checked(
    state: &CloudRelayState,
    frame_type: &str,
    mobile: &PairedPhone,
    body: &Value,
    request_id: Option<&str>,
) -> Result<(), String> {
    let key = session_key_for(&mobile.mobile_device_id, &mobile.mobile_public_key_b64)?;
    let seq = next_seq(state);
    let env = encrypt_envelope(&key, seq, body, unix_ms_now(), None)?;
    let prefs = load_preferences();
    let mut frame = json!({
        "type": frame_type,
        "fromDeviceId": prefs.device_id,
        "toDeviceId": mobile.mobile_device_id,
        "nonce": env.nonce,
        "ciphertext": env.ciphertext,
        "seq": env.seq
    });
    if let Some(id) = request_id {
        frame["requestId"] = json!(id);
    }
    send_frame_checked(state, &frame)
}

fn cached_details(state: &CloudRelayState) -> RelayDetailsCache {
    state
        .inner
        .details_cache
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

fn store_details_cache(state: &CloudRelayState, cache: RelayDetailsCache) {
    if let Ok(mut guard) = state.inner.details_cache.lock() {
        *guard = cache;
    }
}

fn details_from_sample(
    grouped: &crate::monitor::processes::GroupedProcessesSnapshot,
    net: &crate::monitor::network::NetworkSnapshot,
    thermal: Option<&crate::monitor::thermal::ThermalSnapshot>,
) -> RelayDetailsCache {
    RelayDetailsCache {
        top_apps: grouped
            .apps
            .iter()
            .take(12)
            .map(|item| {
                json!({
                    "name": item.friendly_name,
                    "cpu": item.total_cpu_percent,
                    "ramMb": item.total_ram_mb,
                    "pids": item.pids,
                    "protected": item.is_protected || item.is_self_runtime
                })
            })
            .collect(),
        net_down_mbps: (net.total_download_bps as f64) / 125_000.0,
        net_up_mbps: (net.total_upload_bps as f64) / 125_000.0,
        temp_c: thermal.and_then(|t| t.cpu_temp_c.or(t.gpu_temp_c)),
    }
}

async fn refresh_details_cache(state: &CloudRelayState) {
    let Some(app) = state.app() else { return };
    let sampled = tauri::async_runtime::spawn_blocking(move || {
        app.try_state::<crate::monitor::MonitorState>()
            .map(|monitor| monitor.sample_remote_details())
    })
    .await
    .ok()
    .flatten();
    if let Some((grouped, net, thermal)) = sampled {
        store_details_cache(state, details_from_sample(&grouped, &net, thermal.as_ref()));
    }
}

fn build_telemetry_body(state: &CloudRelayState, app: &AppHandle, allow_remote_control: bool) -> Value {
    let telemetry = app
        .try_state::<crate::daemon::TelemetryState>()
        .map(|s| s.get_latest());
    let details = cached_details(state);
    let pill_active = crate::pill_window::is_pill_active(app);
    let (battery_pct, battery_charging) = crate::monitor::thermal::read_battery_telemetry();
    json!({
        "healthScore": telemetry.as_ref().map(|t| t.health_score).unwrap_or(0),
        "cpuPct": telemetry.as_ref().map(|t| t.cpu_percent).unwrap_or(0),
        "ramPct": telemetry.as_ref().map(|t| t.ram_percent).unwrap_or(0),
        "ramUsedGb": telemetry.as_ref().map(|t| t.ram_used_gb).unwrap_or(0.0),
        "ramTotalGb": telemetry.as_ref().map(|t| t.ram_total_gb).unwrap_or(0.0),
        "diskPct": telemetry.as_ref().map(|t| 100u8.saturating_sub(t.disk_free_percent)).unwrap_or(0),
        "diskFreeGb": telemetry.as_ref().map(|t| t.disk_free_gb).unwrap_or(0.0),
        "tempC": details.temp_c,
        "batteryPct": battery_pct,
        "batteryCharging": battery_charging,
        "netDownMbps": details.net_down_mbps,
        "netUpMbps": details.net_up_mbps,
        "topApps": details.top_apps,
        "pillActive": pill_active,
        "allowRemoteControl": allow_remote_control
    })
}

async fn send_telemetry(state: &CloudRelayState, first_frame: bool) -> bool {
    let Some(app) = state.app() else { return false };
    let prefs = load_preferences();
    let body = build_telemetry_body(state, &app, prefs.allow_remote_control);
    let pairings = load_or_create_keys().map(|k| k.pairings).unwrap_or_default();
    let mut sent = false;
    for phone in pairings {
        if send_encrypted_checked(state, "e2ee_telemetry", &phone, &body, None)
            .await
            .is_ok()
        {
            sent = true;
        }
    }
    if first_frame && sent && !state.inner.first_frame_logged.swap(true, Ordering::SeqCst) {
        relay_log("first telemetry frame sent");
    }
    sent
}

async fn publish_snapshots(state: &CloudRelayState) -> Result<(), String> {
    let prefs = load_preferences();
    if !prefs.cloud_remote_enabled {
        return Ok(());
    }
    let Some(app) = state.app() else { return Ok(()) };
    let pairings = load_or_create_keys()?.pairings;
    if pairings.is_empty() {
        return Ok(());
    }
    let body = build_telemetry_body(state, &app, prefs.allow_remote_control);
    let mut uploaded = 0usize;
    for phone in pairings {
        let key = session_key_for(&phone.mobile_device_id, &phone.mobile_public_key_b64)?;
        let seq = next_seq(state);
        let env = encrypt_envelope(&key, seq, &body, unix_ms_now(), None)?;
        let payload = json!({
            "desktopDeviceId": prefs.device_id,
            "targetMobileDeviceId": phone.mobile_device_id,
            "nonce": env.nonce,
            "ciphertext": env.ciphertext,
            "updatedAt": chrono::Utc::now().to_rfc3339()
        });
        if serde_json::to_vec(&payload).unwrap_or_default().len() > 4 * 1024 {
            continue;
        }
        if let Ok((status, _)) = cloud_json("POST", "/v1/relay/snapshot", Some(payload)).await {
            if status < 400 {
                uploaded += 1;
            }
        }
    }
    if uploaded > 0 {
        relay_log(&format!("snapshot uploaded ({uploaded})"));
    }
    Ok(())
}

async fn handle_server_frame(state: &CloudRelayState, text: &str) {
    let Ok(frame) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let kind = frame.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match kind {
        "viewer_state" => {
            let active = frame.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
            let count = frame.get("viewerCount").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            state.inner.viewer_active.store(active, Ordering::SeqCst);
            state.inner.viewer_count.store(count, Ordering::SeqCst);
            state.emit_state();
            relay_log(&format!("viewer_state active={active} count={count}"));
            if active {
                let _ = send_telemetry(state, true).await;
                let refresh_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    refresh_details_cache(&refresh_state).await;
                });
            } else {
                state.inner.first_frame_logged.store(false, Ordering::SeqCst);
            }
        }
        "pair_completed" => {
            let pairing = PairedPhone {
                pairing_id: frame.get("pairingId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                mobile_device_id: frame.get("mobileDeviceId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                mobile_name: frame.get("mobileName").and_then(|v| v.as_str()).unwrap_or("Android").to_string(),
                mobile_public_key_b64: frame.get("mobilePublicKey").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            };
            if !pairing.pairing_id.is_empty() && !pairing.mobile_public_key_b64.is_empty() {
                let _ = upsert_pairing(pairing);
                state.emit_state();
                relay_log("pair_completed");
                spawn_snapshot_publish(state);
            }
        }
        "chat_updated" => {
            if let Some(app) = state.app() {
                let _ = app.emit(EVENT_CLOUD_CHAT, frame.clone());
                let _ = crate::account::chat_sync::pull_cloud_chat(&app).await;
            }
        }
        "relay_disabled" => {
            state.shutdown();
        }
        "e2ee_rpc_request" => {
            handle_rpc_request(state, &frame).await;
        }
        _ => {}
    }
}

async fn handle_rpc_request(state: &CloudRelayState, frame: &Value) {
    let from = frame.get("fromDeviceId").and_then(|v| v.as_str()).unwrap_or("");
    let Some(phone) = pairing_for_mobile(from) else {
        return;
    };
    let nonce = frame.get("nonce").and_then(|v| v.as_str()).unwrap_or("");
    let ciphertext = frame.get("ciphertext").and_then(|v| v.as_str()).unwrap_or("");
    let seq = frame.get("seq").and_then(|v| v.as_u64());
    let Ok(key) = session_key_for(&phone.mobile_device_id, &phone.mobile_public_key_b64) else {
        return;
    };
    let Ok(plain) = decrypt_envelope(&key, nonce, ciphertext, unix_ms_now(), seq) else {
        return;
    };
    if let Ok(mut guard) = state.inner.replay.lock() {
        if !guard.accept(from, plain.seq) {
            return;
        }
    }
    let action = plain
        .body
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let request_id = plain
        .body
        .get("requestId")
        .and_then(|v| v.as_str())
        .or_else(|| frame.get("requestId").and_then(|v| v.as_str()))
        .unwrap_or("")
        .to_string();
    let params = plain.body.get("params").cloned().unwrap_or(plain.body.clone());
    let Some(app) = state.app() else { return };
    let allow = load_preferences().allow_remote_control;
    let mut result = rpc::execute_rpc(&app, action, &params, allow, Some(&phone)).await;
    if let Some(obj) = result.as_object_mut() {
        obj.insert("requestId".to_string(), json!(request_id));
        obj.entry("action".to_string()).or_insert_with(|| json!(action));
    }
    send_encrypted(state, "e2ee_rpc_response", &phone, &result, Some(&request_id)).await;

    let is_toggle_pill = action == "control_action"
        && params
            .get("name")
            .or_else(|| params.get("action"))
            .and_then(|v| v.as_str())
            == Some("toggle_pill");
    if is_toggle_pill && state.inner.viewer_active.load(Ordering::SeqCst) {
        let _ = send_telemetry(state, false).await;
    }
}

pub async fn emit_approval_needed(app: &AppHandle, payload: Value) {
    let Some(state) = app.try_state::<CloudRelayState>() else {
        return;
    };
    if !load_preferences().cloud_remote_enabled || !state.inner.connected.load(Ordering::SeqCst) {
        return;
    }
    let pairings = load_or_create_keys().map(|k| k.pairings).unwrap_or_default();
    let body = json!({
        "event": "approval_needed",
        "payload": payload
    });
    for phone in pairings {
        send_encrypted(state.inner(), "e2ee_event", &phone, &body, None).await;
    }
}

#[tauri::command]
pub async fn cloud_list_devices() -> Result<Vec<CloudRelayDevice>, String> {
    let (status, val) = cloud_json("GET", "/v1/devices", None).await?;
    if status >= 400 {
        return Err(val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Could not list devices.")
            .to_string());
    }
    let devices = val
        .get("devices")
        .cloned()
        .and_then(|d| serde_json::from_value::<Vec<CloudRelayDevice>>(d).ok())
        .unwrap_or_default();
    Ok(devices)
}

#[tauri::command]
pub async fn cloud_delete_device(
    app: AppHandle,
    device_id: String,
) -> Result<bool, String> {
    let (status, val) = cloud_json("DELETE", &format!("/v1/devices/{device_id}"), None).await?;
    if status >= 400 {
        return Err(val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Could not remove device.")
            .to_string());
    }
    if let Some(state) = app.try_state::<CloudRelayState>() {
        let _ = register_this_device(state.inner()).await;
        reconcile_socket(state.inner()).await;
        state.emit_state();
    }
    Ok(true)
}

#[tauri::command]
pub async fn cloud_set_relay_prefs(
    app: AppHandle,
    cloud_remote_enabled: bool,
    allow_remote_control: bool,
) -> Result<RelayStatusView, String> {
    let mut prefs = load_preferences();
    prefs.cloud_remote_enabled = cloud_remote_enabled;
    prefs.allow_remote_control = allow_remote_control && cloud_remote_enabled;
    save_preferences(&prefs).map_err(|e| format!("Failed to save relay preferences: {e}"))?;
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    if load_cloud_jwt().is_some() {
        register_this_device(state.inner()).await?;
        let _ = cloud_json(
            "PATCH",
            &format!("/v1/devices/{}", prefs.device_id),
            Some(json!({
                "cloudRemoteEnabled": prefs.cloud_remote_enabled,
                "allowRemoteControl": prefs.allow_remote_control
            })),
        )
        .await;
    }
    if prefs.cloud_remote_enabled {
        reconcile_socket(state.inner()).await;
    } else {
        state.shutdown();
    }
    Ok(state.status_view())
}

#[tauri::command]
pub async fn cloud_init_pairing(app: AppHandle) -> Result<PairingCodeView, String> {
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    register_this_device(state.inner()).await?;
    let prefs = load_preferences();
    let keys = load_or_create_keys()?;
    let (status, val) = cloud_json(
        "POST",
        "/v1/relay/pair/init",
        Some(json!({
            "desktopDeviceId": prefs.device_id,
            "desktopPublicKey": keys.public_key_b64
        })),
    )
    .await?;
    if status >= 400 {
        return Err(val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Could not create a pairing code.")
            .to_string());
    }
    let code = val
        .get("code")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let expires_at = val
        .get("expiresAt")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let qr_payload = json!({
        "v": 1,
        "code": code,
        "desktopId": prefs.device_id,
        "desktopName": std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string())
    })
    .to_string();
    Ok(PairingCodeView {
        code,
        expires_at,
        qr_payload,
    })
}

#[tauri::command]
pub async fn cloud_revoke_pairing(app: AppHandle, pairing_id: String) -> Result<RelayStatusView, String> {
    let (status, val) = cloud_json("DELETE", &format!("/v1/relay/pair/{pairing_id}"), None).await?;
    if status >= 400 {
        return Err(val
            .get("error")
            .and_then(|v| v.as_str())
            .unwrap_or("Could not unpair that phone.")
            .to_string());
    }
    let _ = remove_pairing(&pairing_id);
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    state.emit_state();
    Ok(state.status_view())
}

#[tauri::command]
pub fn cloud_get_relay_status(app: AppHandle) -> Result<RelayStatusView, String> {
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    Ok(state.status_view())
}

#[tauri::command]
pub async fn cloud_sync_chat_now(app: AppHandle) -> Result<bool, String> {
    crate::account::chat_sync::pull_cloud_chat(&app).await
}

#[tauri::command]
pub async fn cloud_register_device(app: AppHandle) -> Result<RelayStatusView, String> {
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    register_this_device(state.inner()).await?;
    Ok(state.status_view())
}

#[tauri::command]
pub async fn cloud_send_device_message(
    app: AppHandle,
    mobile_device_id: String,
    title: String,
    body: String,
    urgent: bool,
) -> Result<RelayMessage, String> {
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    let prefs = load_preferences();
    if !prefs.cloud_remote_enabled || !state.inner.connected.load(Ordering::SeqCst) {
        return Err(
            "Cloud Remote is not connected. Enable Cloud Monitoring and wait until connected."
                .to_string(),
        );
    }
    let phone = pairing_for_mobile(mobile_device_id.trim())
        .ok_or_else(|| "Target phone is not paired with this PC.".to_string())?;
    let validated = validate_outgoing_device_message(&title, &body, urgent)?;
    let sent_at = unix_ms_now();
    let sender_name =
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string());
    let payload = build_outgoing_device_message_payload(
        &validated.message_id,
        &validated.title,
        &validated.body,
        validated.urgent,
        &sender_name,
        sent_at,
    );
    send_encrypted_checked(state.inner(), "e2ee_event", &phone, &payload, None).await?;
    let record = RelayMessage {
        message_id: validated.message_id,
        direction: "outgoing".to_string(),
        mobile_device_id: phone.mobile_device_id,
        sender_name,
        title: validated.title,
        body: validated.body,
        urgent: validated.urgent,
        timestamp_ms: sent_at,
    };
    state.record_message(&app, record.clone());
    Ok(record)
}

#[tauri::command]
pub fn cloud_list_device_messages(app: AppHandle) -> Result<Vec<RelayMessage>, String> {
    let state = app
        .try_state::<CloudRelayState>()
        .ok_or_else(|| "Cloud relay state is unavailable.".to_string())?;
    Ok(state.list_messages(&app))
}

pub fn bootstrap(app: &AppHandle) {
    if let Some(state) = app.try_state::<CloudRelayState>() {
        state.bind_app(app.clone());
        if load_cloud_jwt().is_some() {
            let handle = app.clone();
            tauri::async_runtime::spawn(async move {
                after_cloud_login(handle).await;
            });
        }
    }
}
