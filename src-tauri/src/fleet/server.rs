//! AegisPC Fleet Hub Server (`axum` HTTP on port 19430 + UDP LAN Beacon on 19431).
//! Client-push architecture means zero inbound ports need to be opened on client PCs.

use super::{
    analyze_node_flags, collect_local_ipv4_broadcasts, ensure_can_start_server,
    generate_join_code, validate_join_code, FleetActionResult, FleetCommand, FleetCommandLog,
    FleetNetworkAppLite, FleetNodeSnapshot, FleetProcessLite, FleetRole, FleetState,
    RegisteredNode, ServerRuntime, DEFAULT_FLEET_HTTP_PORT, DEFAULT_FLEET_UDP_PORT,
    FLEET_BEACON_MAGIC, FLEET_DISCOVER_MAGIC,
};
use crate::db::DbState;
use crate::i18n::tr;
use crate::monitor::hardware::{detect_primary_lan_ipv4, get_hardware_profile_cached, HardwareProfile};
use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::net::UdpSocket;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tauri::AppHandle;
use tokio::sync::oneshot;
use uuid::Uuid;

#[derive(Clone)]
struct HubContext {
    fleet: FleetState,
    db: DbState,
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
    client_token: String,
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
    let hw_json = serde_json::to_string(&req.hardware).unwrap_or_else(|_| "{}".to_string());
    let ip_addr = req
        .hardware
        .local_ipv4
        .clone()
        .unwrap_or_else(|| "LAN".to_string());

    let reg_info: (String, String, String) = {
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

        let token = Uuid::new_v4().to_string();
        let now = Local::now().format("%H:%M:%S").to_string();
        let snap = FleetNodeSnapshot {
            node_id: req.client_id.clone(),
            display_name: req.display_name.clone(),
            ip_address: ip_addr.clone(),
            status: "ONLINE".to_string(),
            last_seen_at: now,
            seconds_since_seen: 0,
            health_score: 100,
            cpu_percent: 0,
            ram_percent: 0,
            ram_used_gb: 0.0,
            ram_total_gb: req.hardware.ram_total_gb,
            disk_free_gb: req.hardware.storage_drives.first().map(|d| d.free_gb).unwrap_or(0.0),
            disk_free_percent: 50,
            download_mbps: 0.0,
            upload_mbps: 0.0,
            highest_temp_c: None,
            uptime_seconds: 0,
            is_admin: req.hardware.is_admin,
            hardware: req.hardware.clone(),
            top_heavy_apps: Vec::new(),
            top_network_apps: Vec::new(),
            active_window_title: None,
            flags: Vec::new(),
            is_preview: false,
        };
        srv.nodes.insert(
            req.client_id.clone(),
            RegisteredNode {
                token: token.clone(),
                snapshot: snap,
                last_seen_instant: Instant::now(),
                pending_commands: VecDeque::new(),
            },
        );
        (token, srv.server_id.clone(), srv.server_name.clone())
    };

    let (client_token, server_id, server_name) = reg_info;
    let os_summary = format!("{} ({})", req.hardware.os_name, req.hardware.os_build);
    let _ = ctx.db.upsert_fleet_node(
        &req.client_id,
        &req.display_name,
        &ip_addr,
        &os_summary,
        &hw_json,
        req.hardware.is_admin,
        "ONLINE",
        100,
    );
    (
        StatusCode::OK,
        Json(RegisterResponse {
            ok: true,
            client_token,
            server_id,
            server_name,
        }),
    )
        .into_response()
}

async fn handle_heartbeat(
    State(ctx): State<HubContext>,
    headers: HeaderMap,
    Json(req): Json<HeartbeatRequest>,
) -> impl IntoResponse {
    let token = headers
        .get("x-fleet-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();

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
        if reg.token != token {
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "ok": false, "error": "Invalid Fleet token" })),
            )
                .into_response();
        }

        let now = Local::now().format("%H:%M:%S").to_string();
        let flags = analyze_node_flags(&req.top_heavy_apps, &req.top_network_apps, req.ram_percent, &watchlist);
        reg.last_seen_instant = Instant::now();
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
    Json(req): Json<DisconnectRequest>,
) -> impl IntoResponse {
    let token = headers
        .get("x-fleet-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim();

    if let Ok(mut guard) = ctx.fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            if let Some(reg) = srv.nodes.get_mut(&req.node_id) {
                if reg.token == token {
                    reg.snapshot.status = "OFFLINE".to_string();
                }
            }
        }
    }
    (StatusCode::OK, Json(serde_json::json!({ "ok": true })))
}

pub async fn start_server_impl(
    _app: AppHandle,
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
            nodes: HashMap::new(),
            shutdown_tx: Some(shutdown_tx),
            beacon_stop: Arc::clone(&beacon_stop),
        });
    }

    let ctx = HubContext {
        fleet: fleet.clone(),
        db,
    };
    let router = Router::new()
        .route("/fleet/info", get(handle_info))
        .route("/fleet/register", post(handle_register))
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

                // 2. Periodic multi-NIC directed broadcast beacon every 2s
                if last_broadcast.elapsed() >= Duration::from_secs(2) {
                    last_broadcast = Instant::now();
                    if let Some(bytes) = build_packet() {
                        for bcast_ip in collect_local_ipv4_broadcasts() {
                            let target = (bcast_ip, DEFAULT_FLEET_UDP_PORT);
                            let _ = sock.send_to(&bytes, target);
                        }
                    }
                }
            }
        })
        .ok();

    Ok(())
}
