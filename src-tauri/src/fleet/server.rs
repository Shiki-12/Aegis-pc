//! AegisPC Fleet Hub Server (`axum` HTTP on port 19430 + UDP LAN Beacon on 19431).
//! Client-push architecture means zero inbound ports need to be opened on client PCs.

use super::{
    analyze_node_flags, collect_local_ipv4_broadcasts, constant_time_str_eq,
    ensure_can_start_server, generate_join_code, is_client_blocked, is_node_stale,
    show_windows_native_toast, validate_join_code, verify_fleet_signature, FleetActionResult,
    FleetCommand, FleetCommandLog, FleetNetworkAppLite, FleetNodeAlert, FleetProcessLite,
    FleetRole, FleetState, PendingJoinDecision, PendingJoinRequest, ServerRuntime,
    StoredPendingJoin, DEFAULT_FLEET_HTTP_PORT, DEFAULT_FLEET_UDP_PORT, EVENT_FLEET_NODE_ALERT,
    FLEET_BEACON_MAGIC, FLEET_DISCOVER_MAGIC, PENDING_REQUEST_TTL_SECS,
};
use crate::db::DbState;
use crate::i18n::{tr, tr_owned};
use crate::monitor::hardware::{detect_primary_lan_ipv4, get_hardware_profile_cached, HardwareProfile};
use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use axum::{
    body::Bytes,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::UdpSocket;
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
struct RegisterStatusQuery {
    request_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterRequest {
    join_code: String,
    client_id: String,
    display_name: String,
    hardware: HardwareProfile,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterResponse {
    ok: bool,
    pending_approval: bool,
    request_id: String,
    server_id: String,
    server_name: String,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HeartbeatResponse {
    ok: bool,
    server_name: String,
    pending_commands: Vec<FleetCommand>,
    watchlist: Vec<String>,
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

/// Public lightweight discovery endpoint (NEVER exposes Join Code or client tokens).
async fn handle_info(State(ctx): State<HubContext>) -> impl IntoResponse {
    if let Ok(guard) = ctx.fleet.inner.lock() {
        if let Some(ref srv) = guard.server {
            return (
                StatusCode::OK,
                Json(serde_json::json!({
                    "magic": FLEET_BEACON_MAGIC,
                    "serverId": srv.server_id,
                    "serverName": srv.server_name,
                    "ip": srv.server_ip,
                    "port": srv.port,
                    "nodeCount": srv.nodes.len(),
                })),
            )
                .into_response();
        }
    }
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(serde_json::json!({ "ok": false })),
    )
        .into_response()
}

async fn bind_available_port(preferred: u16) -> Result<(tokio::net::TcpListener, u16), String> {
    for offset in 0u16..10 {
        let p = preferred.saturating_add(offset);
        if let Ok(listener) = tokio::net::TcpListener::bind(("0.0.0.0", p)).await {
            return Ok((listener, p));
        }
    }
    Err(tr(
        "No available TCP port found for Fleet Server (19430-19439).",
        "Tidak ada port TCP tersedia untuk Fleet Server (19430-19439).",
    )
    .to_string())
}

async fn handle_register(
    State(ctx): State<HubContext>,
    Json(req): Json<RegisterRequest>,
) -> impl IntoResponse {
    let ip_addr = req
        .hardware
        .local_ipv4
        .clone()
        .unwrap_or_else(|| "LAN".to_string());
    let now = Local::now().format("%H:%M:%S").to_string();
    let request_id = format!("req-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let device_model = format!("{} {}", req.hardware.manufacturer, req.hardware.model)
        .trim()
        .to_string();

    let (server_id, server_name) = {
        let Ok(mut guard) = ctx.fleet.inner.lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": "State lock error" })),
            )
                .into_response();
        };
        let Some(ref mut srv) = guard.server else {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "ok": false, "error": "Fleet Server stopped" })),
            )
                .into_response();
        };
        if !validate_join_code(&srv.join_code, &req.join_code) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({
                    "ok": false,
                    "error": tr("Invalid 6-digit Join Code.", "Join Code 6-digit salah.")
                })),
            )
                .into_response();
        }

        let now_unix = chrono::Utc::now().timestamp();
        srv.blocked_clients
            .retain(|_, b| b.expires_at_unix.map(|exp| exp > now_unix).unwrap_or(true));
        if is_client_blocked(&srv.blocked_clients, &req.client_id, &ip_addr, now_unix) {
            return (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "ok": false,
                    "error": tr(
                        "This PC is temporarily blocked or cooling down. Ask the Fleet Admin to unblock.",
                        "PC ini sedang diblokir sementara atau dalam cooldown. Hubungi Admin Fleet."
                    )
                })),
            )
                .into_response();
        }

        // Security: ANY re-registration invalidates previous tokens for that client ID
        // so disconnected PCs can NEVER silently rejoin without Admin re-approval.
        if let Some(existing) = srv.nodes.get_mut(&req.client_id) {
            existing.token.clear();
            existing.snapshot.status = "OFFLINE".to_string();
        }
        srv.pending_requests
            .retain(|_, r| r.created_at.elapsed().as_secs() < PENDING_REQUEST_TTL_SECS && r.info.client_id != req.client_id);

        srv.pending_requests.insert(
            request_id.clone(),
            StoredPendingJoin {
                info: PendingJoinRequest {
                    request_id: request_id.clone(),
                    client_id: req.client_id.clone(),
                    display_name: req.display_name.clone(),
                    ip_address: ip_addr.clone(),
                    device_model: device_model.clone(),
                    os_name: req.hardware.os_name.clone(),
                    is_admin: req.hardware.is_admin,
                    requested_at: now.clone(),
                },
                hardware: req.hardware.clone(),
                created_at: Instant::now(),
                decision: PendingJoinDecision::Pending,
            },
        );
        (srv.server_id.clone(), srv.server_name.clone())
    };

    let alert_title = tr("Fleet Join Request", "Permintaan Gabung Fleet").to_string();
    let alert_msg = tr_owned(
        format!("{} ({ip_addr}) wants to join. Approve or reject in Fleet Monitor.", req.display_name),
        format!("{} ({ip_addr}) ingin bergabung. Setujui atau tolak di Fleet Monitor.", req.display_name),
    );
    let _ = ctx.app.emit(
        EVENT_FLEET_NODE_ALERT,
        FleetNodeAlert {
            id: request_id.clone(),
            kind: "join_request".to_string(),
            title: alert_title.clone(),
            message: alert_msg.clone(),
            node_name: req.display_name.clone(),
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
            node_name: req.display_name,
            action_type: "join_request".to_string(),
            target_label: "Join Request".to_string(),
            reason: device_model,
            status: "PENDING".to_string(),
            result_message: alert_msg,
        },
    );

    (
        StatusCode::OK,
        Json(RegisterResponse {
            ok: true,
            pending_approval: true,
            request_id,
            server_id,
            server_name,
        }),
    )
        .into_response()
}

async fn handle_register_status(
    State(ctx): State<HubContext>,
    Query(q): Query<RegisterStatusQuery>,
) -> impl IntoResponse {
    let Ok(mut guard) = ctx.fleet.inner.lock() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "status": "EXPIRED" })),
        )
            .into_response();
    };
    let Some(ref mut srv) = guard.server else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "status": "EXPIRED" })),
        )
            .into_response();
    };

    srv.pending_requests
        .retain(|_, r| r.created_at.elapsed().as_secs() < PENDING_REQUEST_TTL_SECS);

    let Some(entry) = srv.pending_requests.get(&q.request_id) else {
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "EXPIRED" })),
        )
            .into_response();
    };

    match &entry.decision {
        PendingJoinDecision::Pending => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "PENDING" })),
        )
            .into_response(),
        PendingJoinDecision::Approved(token) => {
            let tok = token.clone();
            let srv_id = srv.server_id.clone();
            let srv_name = srv.server_name.clone();
            // Consume once so approval token cannot be replayed.
            srv.pending_requests.remove(&q.request_id);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "APPROVED",
                    "clientToken": tok,
                    "serverId": srv_id,
                    "serverName": srv_name,
                })),
            )
                .into_response()
        }
        PendingJoinDecision::Rejected => {
            srv.pending_requests.remove(&q.request_id);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "REJECTED" })),
            )
                .into_response()
        }
    }
}

async fn handle_heartbeat(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> impl IntoResponse {
    let token = headers
        .get("x-fleet-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let ts_hdr = headers
        .get("x-fleet-ts")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let sig_hdr = headers
        .get("x-fleet-sig")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let Ok(req) = serde_json::from_slice::<HeartbeatRequest>(&raw_body) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false, "error": "Invalid JSON" })))
            .into_response();
    };
    let now_unix = chrono::Utc::now().timestamp();

    let mut logs_to_persist: Vec<FleetCommandLog> = Vec::new();
    let response_payload: HeartbeatResponse = {
        let Ok(mut guard) = ctx.fleet.inner.lock() else {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "ok": false })))
                .into_response();
        };
        let watchlist = guard.watchlist.clone();
        let Some(ref mut srv) = guard.server else {
            return (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({ "ok": false })))
                .into_response();
        };
        let srv_name = srv.server_name.clone();
        let Some(reg) = srv.nodes.get_mut(&req.node_id) else {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "ok": false, "error": "Node not registered" })),
            )
                .into_response();
        };
        if reg.token.is_empty() || !constant_time_str_eq(&reg.token, token) {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "ok": false, "error": "Invalid Fleet token" })),
            )
                .into_response();
        }
        if !ts_hdr.is_empty() || !sig_hdr.is_empty() {
            if !verify_fleet_signature(&reg.token, ts_hdr, sig_hdr, &raw_body, now_unix) {
                return (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "ok": false, "error": "Invalid payload signature" })),
                )
                    .into_response();
            }
        }

        let now = Local::now().format("%H:%M:%S").to_string();
        let flags = analyze_node_flags(&req.top_heavy_apps, &req.top_network_apps, req.ram_percent, &watchlist);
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
        HeartbeatResponse {
            ok: true,
            server_name: srv_name,
            pending_commands,
            watchlist,
        }
    };

    for entry in logs_to_persist {
        ctx.fleet.push_command_log(Some(&ctx.db), entry);
    }

    (StatusCode::OK, Json(response_payload)).into_response()
}

async fn handle_disconnect(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> impl IntoResponse {
    let token = headers
        .get("x-fleet-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let ts_hdr = headers
        .get("x-fleet-ts")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let sig_hdr = headers
        .get("x-fleet-sig")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();
    let Ok(req) = serde_json::from_slice::<DisconnectRequest>(&raw_body) else {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "ok": false })));
    };
    let now_unix = chrono::Utc::now().timestamp();

    let disconnected: Option<(String, String, bool)> = {
        if let Ok(mut guard) = ctx.fleet.inner.lock() {
            if let Some(ref mut srv) = guard.server {
                let mut rotated = false;
                let info = if let Some(reg) = srv.nodes.get_mut(&req.node_id) {
                    let sig_ok = (ts_hdr.is_empty() && sig_hdr.is_empty())
                        || verify_fleet_signature(&reg.token, ts_hdr, sig_hdr, &raw_body, now_unix);
                    if !token.is_empty() && !reg.token.is_empty() && constant_time_str_eq(&reg.token, token) && sig_ok {
                        reg.snapshot.status = "OFFLINE".to_string();
                        reg.token.clear();
                        reg.stale_alerted = true;
                        if srv.auto_rotate_join_code {
                            rotated = true;
                        }
                        Some((reg.snapshot.display_name.clone(), reg.snapshot.ip_address.clone()))
                    } else {
                        None
                    }
                } else {
                    None
                };
                if rotated {
                    srv.join_code = generate_join_code();
                }
                info.map(|(n, ip)| (n, ip, rotated))
            } else {
                None
            }
        } else {
            None
        }
    };

    if let Some((node_name, ip_address, rotated)) = disconnected {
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
    }

    (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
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
    let name = server_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| hw.computer_name.clone());

    let (listener, port) = bind_available_port(preferred_port.unwrap_or(DEFAULT_FLEET_HTTP_PORT)).await?;
    let _ = tokio::task::spawn_blocking(move || {
        ensure_firewall_rules_best_effort(port, DEFAULT_FLEET_UDP_PORT)
    })
    .await;

    let server_id = format!("srv-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let join_code = generate_join_code();
    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
    let beacon_stop = Arc::new(AtomicBool::new(false));

    {
        let mut guard = fleet.inner.lock().map_err(|_| "Fleet state lock error".to_string())?;
        ensure_can_start_server(guard.role)?;
        guard.role = FleetRole::Server;
        guard.server = Some(ServerRuntime {
            server_id: server_id.clone(),
            server_name: name.clone(),
            server_ip: lan_ip.clone(),
            port,
            join_code,
            auto_rotate_join_code: true,
            nodes: HashMap::new(),
            pending_requests: HashMap::new(),
            blocked_clients: HashMap::new(),
            shutdown_tx: Some(shutdown_tx),
            beacon_stop: Arc::clone(&beacon_stop),
        });
    }

    let ctx = HubContext {
        app: app.clone(),
        fleet: fleet.clone(),
        db: db.clone(),
    };
    let router = Router::new()
        .route("/fleet/info", get(handle_info))
        .route("/fleet/register", post(handle_register))
        .route("/fleet/register-status", get(handle_register_status))
        .route("/fleet/heartbeat", post(handle_heartbeat))
        .route("/fleet/disconnect", post(handle_disconnect))
        .with_state(ctx);

    tauri::async_runtime::spawn(async move {
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.await;
            })
            .await;
    });

    // Sunshine/Moonlight-style UDP Discovery Responder + Multi-NIC Directed Broadcast Beacon.
    // Binds `0.0.0.0:19431` so active Client probes receive immediate unicast replies (bypassing
    // Windows Firewall on the Client side), while also broadcasting every 2s to all subnet masks.
    // NEVER includes Join Code!
    let fleet_beacon = fleet.clone();
    std::thread::Builder::new()
        .name("aegis-fleet-udp-beacon".to_string())
        .spawn(move || {
            let sock = UdpSocket::bind(("0.0.0.0", DEFAULT_FLEET_UDP_PORT))
                .or_else(|_| UdpSocket::bind("0.0.0.0:0"));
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
                // 1. Reply immediately unicast to active Client probes (`AEGIS_FLEET_DISCOVER_V1`)
                if let Ok((len, src_addr)) = sock.recv_from(&mut buf) {
                    if let Ok(text) = std::str::from_utf8(&buf[..len]) {
                        if text.contains(FLEET_DISCOVER_MAGIC) {
                            if let Some(bytes) = build_packet() {
                                let _ = sock.send_to(&bytes, src_addr);
                            }
                        }
                    }
                }

                // 2. Periodic multi-NIC directed broadcast beacon + stale-node alert check every 2s
                if last_broadcast.elapsed() >= Duration::from_secs(2) {
                    last_broadcast = Instant::now();
                    if let Some(bytes) = build_packet() {
                        for bcast_ip in collect_local_ipv4_broadcasts() {
                            let target = (bcast_ip, DEFAULT_FLEET_UDP_PORT);
                            let _ = sock.send_to(&bytes, target);
                        }
                    }

                    // Alert Admin once when a previously online Client stops sending heartbeats.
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
