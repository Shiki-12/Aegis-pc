//! AegisPC Fleet Hub Server (`axum` HTTP on port 19430 + UDP LAN Beacon on 19431).
//! Client-push architecture means zero inbound ports need to be opened on client PCs.
//! Protocol V2: PBKDF2 join secret, X25519 session keys, mandatory signed requests and responses.

use super::crypto::{
    derive_session_key, parse_x25519_public_hex, EphemeralX25519, FLEET_PROTOCOL_V2,
    PBKDF2_ITERATIONS,
};
use super::{
    analyze_node_flags, collect_local_ipv4_broadcasts, ensure_can_start_server, is_client_blocked,
    is_node_stale, sanitize_display_name, show_windows_native_toast, verify_fleet_signature,
    FleetActionResult, FleetCommand, FleetCommandLog, FleetNetworkAppLite, FleetNodeAlert,
    FleetProcessLite, FleetRole, FleetState, PendingJoinDecision, PendingJoinRequest, ServerRuntime,
    StoredPendingJoin, DEFAULT_FLEET_HTTP_PORT, DEFAULT_FLEET_UDP_PORT, EVENT_FLEET_NODE_ALERT,
    FLEET_BEACON_MAGIC, FLEET_DISCOVER_MAGIC, PENDING_REQUEST_TTL_SECS,
};
use crate::db::DbState;
use crate::i18n::{tr, tr_owned};
use crate::monitor::hardware::{detect_primary_lan_ipv4, get_hardware_profile_cached, HardwareProfile};
use crate::monitor::hidden_command;
use crate::net_guard::{self, AttemptLimiter};
use crate::privilege::is_current_process_elevated;
use axum::{
    body::Bytes,
    extract::{ConnectInfo, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use serde::Deserialize;
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Clone)]
struct HubContext {
    app: AppHandle,
    fleet: FleetState,
    db: DbState,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterRequest {
    client_id: String,
    display_name: String,
    hardware: HardwareProfile,
    client_public_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterStatusRequest {
    request_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeartbeatRequest {
    node_id: String,
    health_score: u8,
    cpu_percent: u8,
    ram_percent: u8,
    ram_used_gb: f64,
    ram_total_gb: f64,
    disk_free_gb: f64,
    disk_free_percent: u8,
    download_mbps: f64,
    upload_mbps: f64,
    highest_temp_c: Option<f32>,
    uptime_seconds: u64,
    is_admin: bool,
    top_heavy_apps: Vec<FleetProcessLite>,
    top_network_apps: Vec<FleetNetworkAppLite>,
    active_window_title: Option<String>,
    action_results: Vec<FleetActionResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DisconnectRequest {
    node_id: String,
}

fn ensure_firewall_rules_best_effort(http_port: u16, udp_port: u16) {
    if !is_current_process_elevated() {
        return;
    }
    let tcp_name = "AegisPC Fleet Hub TCP";
    let udp_name = "AegisPC Fleet Hub UDP";

    // Re-create rules with `profile=any` so LAN discovery works on both Private and Public profiles.
    let _ = hidden_command("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={tcp_name}")])
        .output();
    let _ = hidden_command("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={tcp_name}"),
            "dir=in",
            "action=allow",
            "profile=any",
            "protocol=TCP",
            &format!("localport={http_port}"),
        ])
        .output();

    let _ = hidden_command("netsh")
        .args(["advfirewall", "firewall", "delete", "rule", &format!("name={udp_name}")])
        .output();
    let _ = hidden_command("netsh")
        .args([
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={udp_name}"),
            "dir=in",
            "action=allow",
            "profile=any",
            "protocol=UDP",
            &format!("localport={udp_port}"),
        ])
        .output();
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
}

fn signed_json(signing_key: &str, status: StatusCode, value: serde_json::Value) -> Response {
    let body = serde_json::to_vec(&value).unwrap_or_else(|_| b"{\"ok\":false}".to_vec());
    let ts = chrono::Utc::now().timestamp();
    let sig = super::sign_fleet_payload(signing_key, ts, &body);
    let mut response = (status, body).into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(v) = HeaderValue::from_str(&ts.to_string()) {
        response.headers_mut().insert("x-fleet-ts", v);
    }
    if let Ok(v) = HeaderValue::from_str(&sig) {
        response.headers_mut().insert("x-fleet-sig", v);
    }
    if let Ok(v) = HeaderValue::from_str(FLEET_PROTOCOL_V2) {
        response.headers_mut().insert("x-fleet-proto", v);
    }
    response
}

fn unsigned_json(status: StatusCode, value: serde_json::Value) -> Response {
    (status, Json(value)).into_response()
}

fn require_signed_request(signing_key: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    if signing_key.is_empty() {
        return false;
    }
    let ts_hdr = header_str(headers, "x-fleet-ts");
    let sig_hdr = header_str(headers, "x-fleet-sig");
    if ts_hdr.is_empty() || sig_hdr.is_empty() {
        return false;
    }
    verify_fleet_signature(
        signing_key,
        ts_hdr,
        sig_hdr,
        body,
        chrono::Utc::now().timestamp(),
    )
}

/// Public lightweight discovery endpoint (NEVER exposes Join Code or client tokens).
async fn handle_info(State(ctx): State<HubContext>) -> impl IntoResponse {
    if let Ok(guard) = ctx.fleet.inner.lock() {
        if let Some(ref srv) = guard.server {
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "magic": FLEET_BEACON_MAGIC,
                    "protocol": FLEET_PROTOCOL_V2,
                    "serverId": srv.server_id,
                    "serverName": srv.server_name,
                    "ip": srv.server_ip,
                    "port": srv.port,
                    "nodeCount": srv.nodes.len(),
                    "salt": srv.join_salt,
                    "kdf": "PBKDF2-HMAC-SHA256",
                    "iterations": PBKDF2_ITERATIONS,
                    "joinCodeDigits": super::JOIN_CODE_DIGITS,
                })),
            )
                .into_response();
        }
    }
    unsigned_json(
        StatusCode::SERVICE_UNAVAILABLE,
        serde_json::json!({ "ok": false }),
    )
}

async fn bind_available_port(preferred: u16) -> Result<(tokio::net::TcpListener, u16), String> {
    let bind_ip = net_guard::lan_service_bind_ipv4();
    for offset in 0u16..10 {
        let p = preferred.saturating_add(offset);
        if let Ok(listener) = tokio::net::TcpListener::bind((bind_ip, p)).await {
            return Ok((listener, p));
        }
    }
    Err(tr(
        "No available TCP port found for Fleet Server (19430-19439).",
        "Tidak ada port TCP tersedia untuk Fleet Server (19430-19439).",
    )
    .to_string())
}

fn peer_ip_key(addr: SocketAddr) -> String {
    addr.ip().to_string()
}

async fn handle_register(
    State(ctx): State<HubContext>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    if !net_guard::allow_fleet_peer(peer.ip()) {
        return net_guard::forbidden_peer_response();
    }

    let join_key_hex = {
        let Ok(mut guard) = ctx.fleet.inner.lock() else {
            return unsigned_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "ok": false, "error": "State lock error" }),
            );
        };
        let Some(ref mut srv) = guard.server else {
            return unsigned_json(
                StatusCode::SERVICE_UNAVAILABLE,
                serde_json::json!({ "ok": false, "error": "Fleet Server stopped" }),
            );
        };
        let ip_key = peer_ip_key(peer);
        let limiter = srv
            .join_attempts
            .entry(ip_key)
            .or_insert_with(AttemptLimiter::default);
        if limiter.is_locked() {
            return unsigned_json(
                StatusCode::TOO_MANY_REQUESTS,
                serde_json::json!({
                    "ok": false,
                    "error": tr(
                        "Too many invalid Join Code attempts. Wait 60 seconds and try again.",
                        "Terlalu banyak percobaan Join Code. Tunggu 60 detik lalu coba lagi."
                    )
                }),
            );
        }
        srv.join_key_hex.clone()
    };

    if !require_signed_request(&join_key_hex, &headers, &raw_body) {
        if let Ok(mut guard) = ctx.fleet.inner.lock() {
            if let Some(ref mut srv) = guard.server {
                srv.join_attempts
                    .entry(peer_ip_key(peer))
                    .or_insert_with(AttemptLimiter::default)
                    .record_failure();
            }
        }
        return unsigned_json(
            StatusCode::UNAUTHORIZED,
            serde_json::json!({
                "ok": false,
                "error": tr(
                    "Invalid or unsigned Fleet join request. Use a 12-digit Join Code.",
                    "Permintaan gabung Fleet tidak sah atau tanpa tanda tangan. Gunakan Join Code 12-digit."
                )
            }),
        );
    }

    let Ok(req) = serde_json::from_slice::<RegisterRequest>(&raw_body) else {
        return signed_json(
            &join_key_hex,
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "ok": false, "error": "Invalid JSON" }),
        );
    };

    let client_pub = match parse_x25519_public_hex(&req.client_public_key) {
        Ok(k) => k,
        Err(_) => {
            return signed_json(
                &join_key_hex,
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "ok": false, "error": "Invalid client public key" }),
            );
        }
    };

    let server_eph = match EphemeralX25519::generate() {
        Ok(k) => k,
        Err(_) => {
            return signed_json(
                &join_key_hex,
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "ok": false, "error": "Handshake error" }),
            );
        }
    };
    let server_pub = server_eph.public_bytes;
    let server_pub_hex = server_eph.public_hex();
    let shared = match server_eph.agree(&client_pub) {
        Ok(s) => s,
        Err(_) => {
            return signed_json(
                &join_key_hex,
                StatusCode::BAD_REQUEST,
                serde_json::json!({ "ok": false, "error": "Key agreement failed" }),
            );
        }
    };
    let join_key_bytes = match hex::decode(&join_key_hex) {
        Ok(b) if b.len() == 32 => {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&b);
            arr
        }
        _ => {
            return signed_json(
                &join_key_hex,
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "ok": false, "error": "Join key unavailable" }),
            );
        }
    };
    let session_key = derive_session_key(
        &join_key_bytes,
        &shared,
        &client_pub,
        &server_pub,
        &req.client_id,
    );

    let display_name = sanitize_display_name(&req.display_name);
    let ip_addr = peer.ip().to_string();
    let now = Local::now().format("%H:%M:%S").to_string();
    let request_id = format!("req-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let device_model = format!("{} {}", req.hardware.manufacturer, req.hardware.model)
        .trim()
        .to_string();

    let (server_id, server_name) = {
        let Ok(mut guard) = ctx.fleet.inner.lock() else {
            return signed_json(
                &join_key_hex,
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "ok": false, "error": "State lock error" }),
            );
        };
        let Some(ref mut srv) = guard.server else {
            return signed_json(
                &join_key_hex,
                StatusCode::SERVICE_UNAVAILABLE,
                serde_json::json!({ "ok": false, "error": "Fleet Server stopped" }),
            );
        };

        srv.join_attempts
            .entry(peer_ip_key(peer))
            .or_insert_with(AttemptLimiter::default)
            .record_success();

        let now_unix = chrono::Utc::now().timestamp();
        srv.blocked_clients
            .retain(|_, b| b.expires_at_unix.map(|exp| exp > now_unix).unwrap_or(true));
        if is_client_blocked(&srv.blocked_clients, &req.client_id, &ip_addr, now_unix) {
            return signed_json(
                &join_key_hex,
                StatusCode::FORBIDDEN,
                serde_json::json!({
                    "ok": false,
                    "error": tr(
                        "This PC is temporarily blocked or cooling down. Ask the Fleet Admin to unblock.",
                        "PC ini sedang diblokir sementara atau dalam cooldown. Hubungi Admin Fleet."
                    )
                }),
            );
        }

        if let Some(existing) = srv.nodes.get_mut(&req.client_id) {
            existing.token.clear();
            existing.snapshot.status = "OFFLINE".to_string();
        }
        srv.pending_requests.retain(|_, r| {
            r.created_at.elapsed().as_secs() < PENDING_REQUEST_TTL_SECS
                && r.info.client_id != req.client_id
        });

        srv.pending_requests.insert(
            request_id.clone(),
            StoredPendingJoin {
                info: PendingJoinRequest {
                    request_id: request_id.clone(),
                    client_id: req.client_id.clone(),
                    display_name: display_name.clone(),
                    ip_address: ip_addr.clone(),
                    device_model: device_model.clone(),
                    os_name: req.hardware.os_name.clone(),
                    is_admin: req.hardware.is_admin,
                    requested_at: now.clone(),
                },
                hardware: req.hardware.clone(),
                created_at: Instant::now(),
                decision: PendingJoinDecision::Pending,
                session_key: session_key.clone(),
            },
        );
        (srv.server_id.clone(), srv.server_name.clone())
    };

    let alert_title = tr("Fleet Join Request", "Permintaan Gabung Fleet").to_string();
    let alert_msg = tr_owned(
        format!("{display_name} ({ip_addr}) wants to join. Approve or reject in Fleet Monitor."),
        format!("{display_name} ({ip_addr}) ingin bergabung. Setujui atau tolak di Fleet Monitor."),
    );
    let _ = ctx.app.emit(
        EVENT_FLEET_NODE_ALERT,
        FleetNodeAlert {
            id: request_id.clone(),
            kind: "join_request".to_string(),
            title: alert_title.clone(),
            message: alert_msg.clone(),
            node_name: display_name.clone(),
            ip_address: ip_addr,
            timestamp: now.clone(),
        },
    );
    show_windows_native_toast(alert_title, alert_msg.clone());

    ctx.fleet.push_command_log(
        Some(&ctx.db),
        FleetCommandLog {
            id: request_id.clone(),
            created_at: now,
            node_id: req.client_id,
            node_name: display_name,
            action_type: "join_request".to_string(),
            target_label: "Join Request".to_string(),
            reason: device_model,
            status: "PENDING".to_string(),
            result_message: alert_msg,
        },
    );

    signed_json(
        &join_key_hex,
        StatusCode::OK,
        serde_json::json!({
            "ok": true,
            "pendingApproval": true,
            "requestId": request_id,
            "serverId": server_id,
            "serverName": server_name,
            "serverPublicKey": server_pub_hex,
            "protocol": FLEET_PROTOCOL_V2,
        }),
    )
}

async fn handle_register_status(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    let Ok(req) = serde_json::from_slice::<RegisterStatusRequest>(&raw_body) else {
        return unsigned_json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "status": "EXPIRED" }),
        );
    };

    let Ok(mut guard) = ctx.fleet.inner.lock() else {
        return unsigned_json(
            StatusCode::INTERNAL_SERVER_ERROR,
            serde_json::json!({ "status": "EXPIRED" }),
        );
    };
    let Some(ref mut srv) = guard.server else {
        return unsigned_json(
            StatusCode::SERVICE_UNAVAILABLE,
            serde_json::json!({ "status": "EXPIRED" }),
        );
    };

    srv.pending_requests
        .retain(|_, r| r.created_at.elapsed().as_secs() < PENDING_REQUEST_TTL_SECS);

    let Some(entry) = srv.pending_requests.get(&req.request_id) else {
        return unsigned_json(StatusCode::OK, serde_json::json!({ "status": "EXPIRED" }));
    };
    let session_key = entry.session_key.clone();
    if !require_signed_request(&session_key, &headers, &raw_body) {
        return unsigned_json(
            StatusCode::UNAUTHORIZED,
            serde_json::json!({ "ok": false, "error": "Invalid payload signature" }),
        );
    }

    match &entry.decision {
        PendingJoinDecision::Pending => signed_json(
            &session_key,
            StatusCode::OK,
            serde_json::json!({ "status": "PENDING" }),
        ),
        PendingJoinDecision::Approved(_) => {
            let srv_id = srv.server_id.clone();
            let srv_name = srv.server_name.clone();
            srv.pending_requests.remove(&req.request_id);
            signed_json(
                &session_key,
                StatusCode::OK,
                serde_json::json!({
                    "status": "APPROVED",
                    "serverId": srv_id,
                    "serverName": srv_name,
                }),
            )
        }
        PendingJoinDecision::Rejected => {
            srv.pending_requests.remove(&req.request_id);
            signed_json(
                &session_key,
                StatusCode::OK,
                serde_json::json!({ "status": "REJECTED" }),
            )
        }
    }
}

async fn handle_heartbeat(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    let Ok(req) = serde_json::from_slice::<HeartbeatRequest>(&raw_body) else {
        return unsigned_json(
            StatusCode::BAD_REQUEST,
            serde_json::json!({ "ok": false, "error": "Invalid JSON" }),
        );
    };

    let mut logs_to_persist: Vec<FleetCommandLog> = Vec::new();
    let (response_payload, session_key): (serde_json::Value, String) = {
        let Ok(mut guard) = ctx.fleet.inner.lock() else {
            return unsigned_json(
                StatusCode::INTERNAL_SERVER_ERROR,
                serde_json::json!({ "ok": false }),
            );
        };
        let watchlist = guard.watchlist.clone();
        let Some(ref mut srv) = guard.server else {
            return unsigned_json(
                StatusCode::SERVICE_UNAVAILABLE,
                serde_json::json!({ "ok": false }),
            );
        };
        let srv_name = srv.server_name.clone();
        let Some(reg) = srv.nodes.get_mut(&req.node_id) else {
            return unsigned_json(
                StatusCode::UNAUTHORIZED,
                serde_json::json!({ "ok": false, "error": "Node not registered" }),
            );
        };
        if reg.token.is_empty() || !require_signed_request(&reg.token, &headers, &raw_body) {
            return unsigned_json(
                StatusCode::UNAUTHORIZED,
                serde_json::json!({ "ok": false, "error": "Invalid or unsigned Fleet request" }),
            );
        }
        let session_key = reg.token.clone();

        let now = Local::now().format("%H:%M:%S").to_string();
        let flags = analyze_node_flags(
            &req.top_heavy_apps,
            &req.top_network_apps,
            req.ram_percent,
            &watchlist,
        );
        reg.last_seen_instant = Instant::now();
        reg.stale_alerted = false;
        reg.snapshot.status = "ONLINE".to_string();
        reg.snapshot.last_seen_at = now.clone();
        reg.snapshot.seconds_since_seen = 0;
        reg.snapshot.health_score = req.health_score;
        reg.snapshot.cpu_percent = req.cpu_percent;
        reg.snapshot.ram_percent = req.ram_percent;
        reg.snapshot.ram_used_gb = req.ram_used_gb;
        reg.snapshot.ram_total_gb = req.ram_total_gb;
        reg.snapshot.disk_free_gb = req.disk_free_gb;
        reg.snapshot.disk_free_percent = req.disk_free_percent;
        reg.snapshot.download_mbps = req.download_mbps;
        reg.snapshot.upload_mbps = req.upload_mbps;
        reg.snapshot.highest_temp_c = req.highest_temp_c;
        reg.snapshot.uptime_seconds = req.uptime_seconds;
        reg.snapshot.is_admin = req.is_admin;
        reg.snapshot.top_heavy_apps = req.top_heavy_apps;
        reg.snapshot.top_network_apps = req.top_network_apps;
        reg.snapshot.active_window_title = req.active_window_title;
        reg.snapshot.flags = flags;

        let node_name = reg.snapshot.display_name.clone();
        for res in req.action_results {
            logs_to_persist.push(FleetCommandLog {
                id: res.command_id,
                created_at: now.clone(),
                node_id: req.node_id.clone(),
                node_name: node_name.clone(),
                action_type: res.action_type,
                target_label: res.target_label,
                reason: String::new(),
                status: if res.success { "DONE" } else { "FAILED" }.to_string(),
                result_message: res.message,
            });
        }

        let pending_commands: Vec<FleetCommand> = reg.pending_commands.drain(..).collect();
        (
            serde_json::json!({
                "ok": true,
                "serverName": srv_name,
                "pendingCommands": pending_commands,
                "watchlist": watchlist,
            }),
            session_key,
        )
    };

    for entry in logs_to_persist {
        ctx.fleet.push_command_log(Some(&ctx.db), entry);
    }

    signed_json(&session_key, StatusCode::OK, response_payload)
}

async fn handle_disconnect(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    let Ok(req) = serde_json::from_slice::<DisconnectRequest>(&raw_body) else {
        return unsigned_json(StatusCode::BAD_REQUEST, serde_json::json!({ "ok": false }));
    };

    let disconnected: Option<(String, String, bool, String)> = {
        if let Ok(mut guard) = ctx.fleet.inner.lock() {
            if let Some(ref mut srv) = guard.server {
                let mut rotated = false;
                let info = if let Some(reg) = srv.nodes.get_mut(&req.node_id) {
                    if !reg.token.is_empty() && require_signed_request(&reg.token, &headers, &raw_body)
                    {
                        let session_key = reg.token.clone();
                        reg.snapshot.status = "OFFLINE".to_string();
                        reg.token.clear();
                        reg.stale_alerted = true;
                        if srv.auto_rotate_join_code {
                            rotated = true;
                        }
                        Some((
                            reg.snapshot.display_name.clone(),
                            reg.snapshot.ip_address.clone(),
                            session_key,
                        ))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if rotated {
                    srv.rotate_join_secret();
                }
                info.map(|(n, ip, key)| (n, ip, rotated, key))
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some((node_name, ip_address, rotated, session_key)) = disconnected {
        let now = Local::now().format("%H:%M:%S").to_string();
        let title = tr("Client Disconnected", "Client Keluar dari Fleet").to_string();
        let message = if rotated {
            tr_owned(
                format!("{node_name} ({ip_address}) disconnected. Join Code rotated automatically."),
                format!("{node_name} ({ip_address}) terputus. Join Code diganti otomatis."),
            )
        } else {
            tr_owned(
                format!("{node_name} ({ip_address}) disconnected. Reconnecting requires Admin approval."),
                format!("{node_name} ({ip_address}) terputus. Koneksi ulang wajib disetujui Admin."),
            )
        };
        let _ = ctx.app.emit(
            EVENT_FLEET_NODE_ALERT,
            FleetNodeAlert {
                id: format!("disc-{}", &Uuid::new_v4().simple().to_string()[..8]),
                kind: "disconnected".to_string(),
                title: title.clone(),
                message: message.clone(),
                node_name: node_name.clone(),
                ip_address,
                timestamp: now.clone(),
            },
        );
        show_windows_native_toast(title, message.clone());
        ctx.fleet.push_command_log(
            Some(&ctx.db),
            FleetCommandLog {
                id: format!("disc-{}", &Uuid::new_v4().simple().to_string()[..8]),
                created_at: now,
                node_id: req.node_id,
                node_name,
                action_type: "disconnected".to_string(),
                target_label: "Disconnect".to_string(),
                reason: String::new(),
                status: "OFFLINE".to_string(),
                result_message: message,
            },
        );
        return signed_json(
            &session_key,
            StatusCode::OK,
            serde_json::json!({ "ok": true }),
        );
    }

    unsigned_json(
        StatusCode::UNAUTHORIZED,
        serde_json::json!({ "ok": false, "error": "Invalid or unsigned Fleet request" }),
    )
}

pub async fn start_server_impl(
    app: AppHandle,
    fleet: FleetState,
    db: DbState,
    server_name: Option<String>,
    preferred_port: Option<u16>,
) -> Result<(), String> {
    {
        let guard = fleet.inner.lock().map_err(|_| "Fleet state lock error".to_string())?;
        ensure_can_start_server(guard.role)?;
        if guard.server.is_some() {
            return Ok(());
        }
    }

    let hw = tokio::task::spawn_blocking(get_hardware_profile_cached)
        .await
        .map_err(|e| format!("Hardware probe error: {e}"))?;
    let lan_ip = detect_primary_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_string());
    let name = sanitize_display_name(
        &server_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| hw.computer_name.clone()),
    );

    let (listener, port) = bind_available_port(preferred_port.unwrap_or(DEFAULT_FLEET_HTTP_PORT)).await?;
    let _ = tokio::task::spawn_blocking(move || {
        ensure_firewall_rules_best_effort(port, DEFAULT_FLEET_UDP_PORT)
    })
    .await;

    let server_id = format!("srv-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let beacon_stop = Arc::new(AtomicBool::new(false));

    {
        let mut guard = fleet.inner.lock().map_err(|_| "Fleet state lock error".to_string())?;
        ensure_can_start_server(guard.role)?;
        guard.role = FleetRole::Server;
        let mut runtime = ServerRuntime {
            server_id: server_id.clone(),
            server_name: name.clone(),
            server_ip: lan_ip.clone(),
            port,
            join_code: String::new(),
            join_salt: String::new(),
            join_key_hex: String::new(),
            auto_rotate_join_code: true,
            nodes: HashMap::new(),
            pending_requests: HashMap::new(),
            blocked_clients: HashMap::new(),
            join_attempts: HashMap::new(),
            shutdown_tx: Some(shutdown_tx),
            beacon_stop: Arc::clone(&beacon_stop),
        };
        runtime.rotate_join_secret();
        guard.server = Some(runtime);
    }

    let ctx = HubContext {
        app: app.clone(),
        fleet: fleet.clone(),
        db: db.clone(),
    };
    let router = Router::new()
        .route("/fleet/info", get(handle_info))
        .route("/fleet/register", post(handle_register))
        .route("/fleet/register-status", post(handle_register_status))
        .route("/fleet/heartbeat", post(handle_heartbeat))
        .route("/fleet/disconnect", post(handle_disconnect))
        .layer(middleware::from_fn(net_guard::fleet_lan_middleware))
        .with_state(ctx);

    tauri::async_runtime::spawn(async move {
        let _ = axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = shutdown_rx.await;
        })
        .await;
    });

    // Sunshine/Moonlight-style UDP Discovery Responder + Multi-NIC Directed Broadcast Beacon.
    // Binds all local NICs so active Client probes receive immediate unicast replies, while
    // net_guard drops probes from non-LAN sources. NEVER includes Join Code!
    let fleet_beacon = fleet.clone();
    std::thread::Builder::new()
        .name("aegis-fleet-udp-beacon".to_string())
        .spawn(move || {
            let bind_ip = net_guard::lan_service_bind_ipv4();
            let sock = UdpSocket::bind((bind_ip, DEFAULT_FLEET_UDP_PORT))
                .or_else(|_| UdpSocket::bind((bind_ip, 0)));
            let Ok(sock) = sock else {
                return;
            };
            let _ = sock.set_broadcast(true);
            let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));

            let build_packet = || -> Option<Vec<u8>> {
                let count = fleet_beacon
                    .inner
                    .lock()
                    .ok()
                    .and_then(|g| g.server.as_ref().map(|s| s.nodes.len()))
                    .unwrap_or(0);
                let payload = serde_json::json!({
                    "magic": FLEET_BEACON_MAGIC,
                    "protocol": FLEET_PROTOCOL_V2,
                    "serverId": server_id,
                    "serverName": name,
                    "ip": lan_ip,
                    "port": port,
                    "nodeCount": count,
                });
                serde_json::to_vec(&payload).ok()
            };

            let mut buf = [0u8; 512];
            let mut last_broadcast = Instant::now() - Duration::from_secs(5);

            while !beacon_stop.load(Ordering::Relaxed) {
                if let Ok((len, src_addr)) = sock.recv_from(&mut buf) {
                    if net_guard::allow_fleet_peer(src_addr.ip()) {
                        if let Ok(text) = std::str::from_utf8(&buf[..len]) {
                            if text.contains(FLEET_DISCOVER_MAGIC) {
                                if let Some(bytes) = build_packet() {
                                    let _ = sock.send_to(&bytes, src_addr);
                                }
                            }
                        }
                    }
                }

                if last_broadcast.elapsed() >= Duration::from_secs(2) {
                    last_broadcast = Instant::now();
                    if let Some(bytes) = build_packet() {
                        for bcast_ip in collect_local_ipv4_broadcasts() {
                            let target = (bcast_ip, DEFAULT_FLEET_UDP_PORT);
                            let _ = sock.send_to(&bytes, target);
                        }
                    }

                    let newly_stale: Vec<(String, String, String)> = fleet_beacon
                        .inner
                        .lock()
                        .ok()
                        .and_then(|mut g| {
                            g.server.as_mut().map(|srv| {
                                let mut list = Vec::new();
                                for (id, reg) in srv.nodes.iter_mut() {
                                    let secs = reg.last_seen_instant.elapsed().as_secs();
                                    if !reg.stale_alerted && is_node_stale(secs) {
                                        reg.stale_alerted = true;
                                        reg.snapshot.status = "OFFLINE".to_string();
                                        list.push((
                                            id.clone(),
                                            reg.snapshot.display_name.clone(),
                                            reg.snapshot.ip_address.clone(),
                                        ));
                                    }
                                }
                                list
                            })
                        })
                        .unwrap_or_default();

                    for (nid, nname, nip) in newly_stale {
                        let now = Local::now().format("%H:%M:%S").to_string();
                        let title = tr("Client Went Offline", "Client Menjadi Offline").to_string();
                        let message = tr_owned(
                            format!("{nname} ({nip}) stopped sending heartbeats."),
                            format!("{nname} ({nip}) berhenti mengirim heartbeat."),
                        );
                        let _ = app.emit(
                            EVENT_FLEET_NODE_ALERT,
                            FleetNodeAlert {
                                id: format!("off-{}", &Uuid::new_v4().simple().to_string()[..8]),
                                kind: "offline".to_string(),
                                title: title.clone(),
                                message: message.clone(),
                                node_name: nname.clone(),
                                ip_address: nip,
                                timestamp: now.clone(),
                            },
                        );
                        show_windows_native_toast(title, message.clone());
                        fleet_beacon.push_command_log(
                            Some(&db),
                            FleetCommandLog {
                                id: format!("off-{}", &Uuid::new_v4().simple().to_string()[..8]),
                                created_at: now,
                                node_id: nid,
                                node_name: nname,
                                action_type: "offline".to_string(),
                                target_label: "Timeout".to_string(),
                                reason: String::new(),
                                status: "OFFLINE".to_string(),
                                result_message: message,
                            },
                        );
                    }
                }
            }
        })
        .ok();

    Ok(())
}
