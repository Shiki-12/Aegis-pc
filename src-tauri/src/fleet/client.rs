//! AegisPC Fleet Client Node (`src-tauri/src/fleet/client.rs`).
//! Outbound HTTP push only (zero inbound firewall setup on client PCs),
//! UDP LAN discovery scanner, strict denylist enforcement, and dual admin notices
//! (native Windows Toast + `aegis://fleet-admin-notice` event).

use super::crypto::{
    derive_session_key, join_key_hex, parse_x25519_public_hex, EphemeralX25519, FLEET_PROTOCOL_V2,
};
use super::{
    collect_local_ipv4_broadcasts, collect_local_subnet_24_bases, ensure_can_connect_client,
    normalize_join_code, sanitize_display_name, show_windows_native_toast, sign_fleet_payload,
    validate_remote_terminate, verify_fleet_signature, ClientRuntime, DiscoveredFleetServer,
    FleetActionResult, FleetAdminNotice, FleetCommand, FleetNetworkAppLite, FleetProcessLite,
    FleetRole, FleetState, DEFAULT_FLEET_HTTP_PORT, DEFAULT_FLEET_UDP_PORT, EVENT_FLEET_ADMIN_NOTICE,
    FLEET_BEACON_MAGIC, FLEET_DISCOVER_MAGIC, JOIN_CODE_DIGITS, MAX_ADMIN_NOTICES,
};
use crate::i18n::{tr, tr_owned};
use crate::monitor::hardware::get_hardware_profile_cached;
use crate::monitor::hidden_command;
use crate::monitor::network::{count_connections_by_pid, NetworkBandwidthTracker};
use crate::monitor::processes::{group_heavy_processes, run_safe_ram_trim_impl};
use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::is_protected_process;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeaconPacket {
    magic: String,
    server_id: String,
    server_name: String,
    ip: String,
    port: u16,
    node_count: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FleetInfoResp {
    protocol: Option<String>,
    magic: Option<String>,
    salt: Option<String>,
    server_name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterPayload {
    client_id: String,
    display_name: String,
    hardware: crate::monitor::hardware::HardwareProfile,
    client_public_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterResp {
    ok: bool,
    #[serde(default)]
    pending_approval: bool,
    request_id: Option<String>,
    server_name: Option<String>,
    server_public_key: Option<String>,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegisterStatusResp {
    status: String,
    server_name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeartbeatResp {
    ok: bool,
    server_name: Option<String>,
    pending_commands: Option<Vec<FleetCommand>>,
}

fn header_value(headers: &reqwest::header::HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .trim()
        .to_string()
}

async fn read_signed_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    signing_key: &str,
) -> Result<T, String> {
    let headers = resp.headers().clone();
    let status = resp.status();
    let body = resp
        .bytes()
        .await
        .map_err(|e| format!("Invalid Fleet response body: {e}"))?;
    let ts = header_value(&headers, "x-fleet-ts");
    let sig = header_value(&headers, "x-fleet-sig");
    if !verify_fleet_signature(
        signing_key,
        &ts,
        &sig,
        &body,
        chrono::Utc::now().timestamp(),
    ) {
        return Err(tr(
            "Fleet Server response signature was missing or invalid.",
            "Tanda tangan respons Fleet Server hilang atau tidak valid.",
        )
        .to_string());
    }
    if !status.is_success() {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) {
            if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                return Err(err.to_string());
            }
        }
        return Err(format!("HTTP {status}"));
    }
    serde_json::from_slice(&body).map_err(|e| format!("Invalid signed Fleet JSON: {e}"))
}

fn signed_headers(signing_key: &str, body: &[u8]) -> (String, String) {
    let ts = chrono::Utc::now().timestamp();
    let sig = sign_fleet_payload(signing_key, ts, body);
    (ts.to_string(), sig)
}

async fn probe_http_subnets(
    existing: &mut HashMap<String, DiscoveredFleetServer>,
) {
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_millis(380))
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    let mut targets: Vec<std::net::Ipv4Addr> = vec![std::net::Ipv4Addr::LOCALHOST];
    for base in collect_local_subnet_24_bases() {
        for host in 1u8..=254 {
            targets.push(std::net::Ipv4Addr::new(base[0], base[1], base[2], host));
        }
    }

    let sem = Arc::new(tokio::sync::Semaphore::new(64));
    let mut handles = Vec::with_capacity(targets.len());

    for ip in targets {
        let sem_clone = Arc::clone(&sem);
        let client_clone = client.clone();
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem_clone.acquire_owned().await else {
                return None;
            };
            let url = format!("http://{ip}:{DEFAULT_FLEET_HTTP_PORT}/fleet/info");
            let resp = client_clone.get(url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let pkt = resp.json::<BeaconPacket>().await.ok()?;
            if pkt.magic != FLEET_BEACON_MAGIC {
                return None;
            }
            Some(DiscoveredFleetServer {
                server_id: pkt.server_id,
                server_name: pkt.server_name,
                ip: ip.to_string(),
                port: pkt.port,
                node_count: pkt.node_count,
            })
        }));
    }

    for h in handles {
        if let Ok(Some(srv)) = h.await {
            existing.entry(srv.server_id.clone()).or_insert(srv);
        }
    }
}

/// 3-Layer Sunshine/Moonlight-style LAN discovery:
/// 1. Active UDP Probe-Response over ephemeral port (unicast reply bypasses Client Firewall!)
/// 2. Multi-NIC directed subnet broadcasts (`172.20.2.255`, etc.) + `127.0.0.1`
/// 3. Fast parallel HTTP `/fleet/info` subnet sweep fallback when UDP is blocked by router/AP
pub async fn discover_servers_impl(timeout_ms: u64) -> Result<Vec<DiscoveredFleetServer>, String> {
    let udp_window = timeout_ms.clamp(600, 1400);
    let mut found = tokio::task::spawn_blocking(move || -> HashMap<String, DiscoveredFleetServer> {
        let mut results: HashMap<String, DiscoveredFleetServer> = HashMap::new();
        let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
            return results;
        };
        let _ = sock.set_broadcast(true);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(180)));

        let send_probes = |s: &UdpSocket| {
            let probe = FLEET_DISCOVER_MAGIC.as_bytes();
            let _ = s.send_to(probe, (std::net::Ipv4Addr::LOCALHOST, DEFAULT_FLEET_UDP_PORT));
            for bcast_ip in collect_local_ipv4_broadcasts() {
                let _ = s.send_to(probe, (bcast_ip, DEFAULT_FLEET_UDP_PORT));
            }
        };

        send_probes(&sock);
        let mut resent = false;
        let start = Instant::now();
        let deadline = start + Duration::from_millis(udp_window);
        let mut buf = [0u8; 2048];

        while Instant::now() < deadline {
            if !resent && start.elapsed() >= Duration::from_millis(320) {
                resent = true;
                send_probes(&sock);
            }
            if let Ok((len, src_addr)) = sock.recv_from(&mut buf) {
                if let Ok(pkt) = serde_json::from_slice::<BeaconPacket>(&buf[..len]) {
                    if pkt.magic == FLEET_BEACON_MAGIC {
                        let reachable_ip = match src_addr.ip() {
                            std::net::IpAddr::V4(v4) if !v4.is_unspecified() => v4.to_string(),
                            _ => pkt.ip,
                        };
                        results.insert(
                            pkt.server_id.clone(),
                            DiscoveredFleetServer {
                                server_id: pkt.server_id,
                                server_name: pkt.server_name,
                                ip: reachable_ip,
                                port: pkt.port,
                                node_count: pkt.node_count,
                            },
                        );
                    }
                }
            }
        }
        results
    })
    .await
    .map_err(|e| format!("Discovery task error: {e}"))?;

    // Unstoppable HTTP fallback when UDP broadcast/probe is filtered by Wi-Fi/router/firewall.
    if found.is_empty() {
        probe_http_subnets(&mut found).await;
    }

    Ok(found.into_values().collect())
}

fn push_admin_notice(app: &AppHandle, fleet: &FleetState, notice: FleetAdminNotice) {
    if let Ok(mut guard) = fleet.inner.lock() {
        guard.client_admin_notices.push_front(notice.clone());
        while guard.client_admin_notices.len() > MAX_ADMIN_NOTICES {
            guard.client_admin_notices.pop_back();
        }
    }
    // Delivered instantly to ALL open windows (Main Window + Floating Pill HUD!)
    let _ = app.emit(EVENT_FLEET_ADMIN_NOTICE, notice.clone());

    // Reliable Windows 10/11 notification center toast
    #[cfg(target_os = "windows")]
    {
        let installed = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("uninstall.exe").exists()))
            .unwrap_or(false);
        if installed {
            use tauri_plugin_notification::NotificationExt;
            if app
                .notification()
                .builder()
                .title(&notice.title)
                .body(&notice.message)
                .show()
                .is_err()
                || notice.action_type == "send_notice"
            {
                show_windows_native_toast(notice.title.clone(), notice.message.clone());
            }
        } else {
            show_windows_native_toast(notice.title.clone(), notice.message.clone());
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        use tauri_plugin_notification::NotificationExt;
        let _ = app
            .notification()
            .builder()
            .title(&notice.title)
            .body(&notice.message)
            .show();
    }
}

fn execute_remote_command(app: &AppHandle, fleet: &FleetState, cmd: FleetCommand) -> FleetActionResult {
    let now = Local::now().format("%H:%M:%S").to_string();
    let target_label = cmd
        .friendly_name
        .clone()
        .or_else(|| cmd.process_name.clone())
        .or_else(|| cmd.title.clone())
        .unwrap_or_else(|| cmd.action_type.clone());

    match cmd.action_type.as_str() {
        "terminate_app" => {
            let proc_name = cmd.process_name.clone().unwrap_or_default();
            let friendly = cmd.friendly_name.clone().unwrap_or_else(|| proc_name.clone());
            if let Err(err) = validate_remote_terminate(&proc_name, &cmd.pids, std::process::id()) {
                return FleetActionResult {
                    command_id: cmd.id,
                    action_type: cmd.action_type,
                    success: false,
                    message: err,
                    target_label,
                };
            }

            let mut killed = 0usize;
            if let Ok(mut sys) = System::new() {
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    crate::monitor::processes::process_refresh_kind(),
                );
                let self_pid = std::process::id();
                let candidates: Vec<Pid> = if !cmd.pids.is_empty() {
                    cmd.pids.iter().map(|&p| Pid::from_u32(p)).collect()
                } else {
                    let target_lower = proc_name.to_ascii_lowercase();
                    sys.processes()
                        .iter()
                        .filter(|(_, p)| crate::monitor::processes::is_real_process(p))
                        .filter(|(_, p)| {
                            crate::monitor::processes::resolve_process_name(p).to_ascii_lowercase()
                                == target_lower
                        })
                        .map(|(pid, _)| *pid)
                        .collect()
                };

                for pid in candidates {
                    let u = pid.as_u32();
                    if u <= 4 || u == self_pid {
                        continue;
                    }
                    if let Some(p) = sys.process(pid) {
                        if is_protected_process(&crate::monitor::processes::resolve_process_name(p)) {
                            continue;
                        }
                        if p.kill() {
                            killed += 1;
                        }
                    }
                }
            }

            let success = killed > 0;
            let notice_title = tr("App Closed by AegisPC Admin", "Aplikasi Ditutup oleh Admin AegisPC").to_string();
            let notice_msg = tr_owned(
                format!("{friendly} was closed by {}. Reason: {}", cmd.admin_name, cmd.reason),
                format!("{friendly} ditutup oleh {}. Alasan: {}", cmd.admin_name, cmd.reason),
            );
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "terminate_app".to_string(),
                    title: notice_title,
                    message: notice_msg.clone(),
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success,
                },
            );

            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success,
                message: if success {
                    tr_owned(format!("Closed {killed} process(es)."), format!("{killed} Process ditutup."))
                } else {
                    tr("No matching process could be terminated.", "Tidak ada Process yang dapat dihentikan.").to_string()
                },
                target_label,
            }
        }
        "focus_boost" => {
            let res = run_safe_ram_trim_impl();
            let (ok, msg) = match res {
                Ok(t) => (
                    true,
                    tr_owned(
                        format!("Focus Boost freed {:.0} MB RAM ({} processes).", t.freed_mb, t.trimmed_processes),
                        format!("Focus Boost membebaskan {:.0} MB RAM ({} Process).", t.freed_mb, t.trimmed_processes),
                    ),
                ),
                Err(e) => (false, e),
            };
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "focus_boost".to_string(),
                    title: tr("Focus Boost by AegisPC Admin", "Focus Boost dari Admin AegisPC").to_string(),
                    message: msg.clone(),
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: ok,
                },
            );
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: ok,
                message: msg,
                target_label,
            }
        }
        "flush_dns" => {
            let ok = hidden_command("ipconfig")
                .arg("/flushdns")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            let msg = if ok {
                tr("DNS cache flushed by Admin.", "Cache DNS berhasil dibersihkan oleh Admin.").to_string()
            } else {
                tr("DNS flush returned an error.", "Flush DNS mengembalikan error.").to_string()
            };
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "flush_dns".to_string(),
                    title: tr("Network Refresh by Admin", "Penyegaran Jaringan oleh Admin").to_string(),
                    message: msg.clone(),
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: ok,
                },
            );
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: ok,
                message: msg,
                target_label,
            }
        }
        "clean_temp_safe" => {
            let temp_dir = std::env::temp_dir();
            let mut freed = 0u64;
            if let Ok(entries) = std::fs::read_dir(&temp_dir) {
                for entry in entries.flatten().take(400) {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            let len = meta.len();
                            if std::fs::remove_file(entry.path()).is_ok() {
                                freed += len;
                            }
                        }
                    }
                }
            }
            let mb = (freed as f64 / 1_048_576.0 * 10.0).round() / 10.0;
            let msg = tr_owned(
                format!("Safe %TEMP% cleanup freed {mb:.1} MB."),
                format!("Pembersihan %TEMP% aman membebaskan {mb:.1} MB."),
            );
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "clean_temp_safe".to_string(),
                    title: tr("Safe Cleanup by Admin", "Pembersihan Aman oleh Admin").to_string(),
                    message: msg.clone(),
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: true,
                },
            );
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: true,
                message: msg,
                target_label,
            }
        }
        "set_power_profile" => {
            let mode = cmd.power_mode.unwrap_or_else(|| "balanced".to_string());
            let guid = match mode.to_ascii_lowercase().as_str() {
                "powersaver" | "saver" => "a1841308-3541-4fab-bc81-f71556f20b4a",
                "highperformance" | "performance" => "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c",
                _ => "381b4222-f694-41f0-9685-ff5bb260df2e",
            };
            let ok = hidden_command("powercfg")
                .args(["/setactive", guid])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            let msg = if ok {
                tr_owned(
                    format!("Power Plan switched to {mode} by Admin."),
                    format!("Power Plan diubah ke {mode} oleh Admin."),
                )
            } else {
                tr("Power Plan change rejected by Windows.", "Perubahan Power Plan ditolak Windows.").to_string()
            };
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "set_power_profile".to_string(),
                    title: tr("Power Plan Updated by Admin", "Power Plan Diubah Admin").to_string(),
                    message: msg.clone(),
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: ok,
                },
            );
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: ok,
                message: msg,
                target_label,
            }
        }
        "lock_pc" => {
            let msg = tr("Screen locked by AegisPC Admin.", "Layar dikunci oleh Admin AegisPC.").to_string();
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "lock_pc".to_string(),
                    title: tr("PC Locked by Admin", "PC Dikunci oleh Admin").to_string(),
                    message: if cmd.reason.is_empty() { msg.clone() } else { format!("{msg} ({})", cmd.reason) },
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: true,
                },
            );
            #[cfg(target_os = "windows")]
            let ok = unsafe { windows::Win32::System::Shutdown::LockWorkStation() }.is_ok();
            #[cfg(not(target_os = "windows"))]
            let ok = false;
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: ok,
                message: msg,
                target_label,
            }
        }
        "send_notice" => {
            let title = cmd
                .title
                .unwrap_or_else(|| tr("Message from AegisPC Admin", "Pesan dari Admin AegisPC").to_string());
            let body = cmd.message.unwrap_or_else(|| cmd.reason.clone());
            push_admin_notice(
                app,
                fleet,
                FleetAdminNotice {
                    id: cmd.id.clone(),
                    timestamp: now,
                    action_type: "send_notice".to_string(),
                    title,
                    message: body,
                    admin_name: cmd.admin_name,
                    reason: cmd.reason,
                    success: true,
                },
            );
            FleetActionResult {
                command_id: cmd.id,
                action_type: cmd.action_type,
                success: true,
                message: tr("Notice delivered to user screen.", "Pesan tampil di layar pengguna.").to_string(),
                target_label,
            }
        }
        other => FleetActionResult {
            command_id: cmd.id,
            action_type: other.to_string(),
            success: false,
            message: format!("Unknown action: {other}"),
            target_label,
        },
    }
}

pub async fn connect_client_impl(
    app: AppHandle,
    fleet: FleetState,
    raw_url: String,
    join_code: String,
    display_name: Option<String>,
) -> Result<(), String> {
    {
        let guard = fleet.inner.lock().map_err(|_| "Fleet state lock error".to_string())?;
        ensure_can_connect_client(guard.role)?;
        if let Some(ref c) = guard.client {
            c.stop_flag.store(true, Ordering::SeqCst);
        }
    }

    let server_url = {
        let trimmed = raw_url.trim().trim_end_matches('/');
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_string()
        } else {
            format!("http://{trimmed}")
        }
    };

    let hw = tokio::task::spawn_blocking(get_hardware_profile_cached)
        .await
        .map_err(|e| format!("Hardware probe error: {e}"))?;
    let client_id = format!("node-{}", &Uuid::new_v4().simple().to_string()[..12]);
    let name = sanitize_display_name(
        &display_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| hw.computer_name.clone()),
    );
    let join_digits = normalize_join_code(&join_code);
    if join_digits.len() != JOIN_CODE_DIGITS {
        return Err(tr(
            "Join Code must be 12 digits.",
            "Join Code harus 12 digit.",
        )
        .to_string());
    }

    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let info_resp = http
        .get(format!("{server_url}/fleet/info"))
        .send()
        .await
        .map_err(|e| {
            tr_owned(
                format!("Could not reach Fleet Server at {server_url}: {e}"),
                format!("Tidak dapat terhubung ke Fleet Server di {server_url}: {e}"),
            )
        })?;
    let info: FleetInfoResp = info_resp
        .json()
        .await
        .map_err(|e| format!("Invalid Fleet info response: {e}"))?;
    let protocol_ok = info.protocol.as_deref() == Some(FLEET_PROTOCOL_V2)
        || info.magic.as_deref() == Some(FLEET_BEACON_MAGIC);
    if !protocol_ok {
        return Err(tr(
            "Fleet Server is not using protocol V2. Update both PCs.",
            "Fleet Server belum memakai protokol V2. Perbarui kedua PC.",
        )
        .to_string());
    }
    let salt = info.salt.filter(|s| !s.is_empty()).ok_or_else(|| {
        tr(
            "Fleet Server did not provide a join salt.",
            "Fleet Server tidak memberikan salt Join Code.",
        )
        .to_string()
    })?;

    let join_digits_clone = join_digits.clone();
    let salt_clone = salt.clone();
    let join_key = tokio::task::spawn_blocking(move || join_key_hex(&join_digits_clone, &salt_clone))
        .await
        .map_err(|e| format!("Join key task error: {e}"))??;

    let client_eph = EphemeralX25519::generate()?;
    let client_pub = client_eph.public_bytes;
    let client_pub_hex = client_eph.public_hex();

    let register_body = serde_json::to_vec(&RegisterPayload {
        client_id: client_id.clone(),
        display_name: name.clone(),
        hardware: hw,
        client_public_key: client_pub_hex,
    })
    .map_err(|e| format!("Register payload error: {e}"))?;
    let (reg_ts, reg_sig) = signed_headers(&join_key, &register_body);

    let resp = http
        .post(format!("{server_url}/fleet/register"))
        .header("Content-Type", "application/json")
        .header("X-Fleet-Ts", reg_ts)
        .header("X-Fleet-Sig", reg_sig)
        .header("X-Fleet-Proto", FLEET_PROTOCOL_V2)
        .body(register_body)
        .send()
        .await
        .map_err(|e| {
            tr_owned(
                format!("Could not reach Fleet Server at {server_url}: {e}"),
                format!("Tidak dapat terhubung ke Fleet Server di {server_url}: {e}"),
            )
        })?;

    if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err(tr(
            "Too many invalid Join Code attempts. Wait 60 seconds and try again.",
            "Terlalu banyak percobaan Join Code. Tunggu 60 detik lalu coba lagi.",
        )
        .to_string());
    }

    let parsed: RegisterResp = if resp.status().is_success()
        || resp.headers().get("x-fleet-sig").is_some()
    {
        read_signed_json(resp, &join_key).await?
    } else {
        let status = resp.status();
        let body = resp.bytes().await.unwrap_or_default();
        if let Ok(v) = serde_json::from_slice::<RegisterResp>(&body) {
            v
        } else {
            return Err(format!("HTTP {status}"));
        }
    };
    if !parsed.ok {
        return Err(parsed
            .error
            .unwrap_or_else(|| tr("Registration rejected by server.", "Registrasi ditolak server.").to_string()));
    }
    let server_pub_hex = parsed.server_public_key.ok_or_else(|| {
        tr(
            "Fleet Server omitted its handshake public key.",
            "Fleet Server tidak mengirim kunci publik handshake.",
        )
        .to_string()
    })?;
    let server_pub = parse_x25519_public_hex(&server_pub_hex)?;
    let shared = client_eph.agree(&server_pub)?;
    let join_key_bytes = {
        let decoded = hex::decode(&join_key).map_err(|_| "Invalid join key.".to_string())?;
        if decoded.len() != 32 {
            return Err("Invalid join key length.".to_string());
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&decoded);
        arr
    };
    let initial_token = derive_session_key(
        &join_key_bytes,
        &shared,
        &client_pub,
        &server_pub,
        &client_id,
    );
    let server_name = parsed
        .server_name
        .or(info.server_name)
        .unwrap_or_else(|| "Fleet Server".to_string());
    let needs_approval = parsed.pending_approval;
    let request_id = parsed.request_id;

    let stop_flag = Arc::new(AtomicBool::new(false));
    {
        let mut guard = fleet.inner.lock().map_err(|_| "Fleet state lock error".to_string())?;
        ensure_can_connect_client(guard.role)?;
        guard.role = FleetRole::Client;
        guard.client = Some(ClientRuntime {
            server_url: server_url.clone(),
            server_name,
            client_id: client_id.clone(),
            display_name: name,
            client_token: initial_token.clone(),
            stop_flag: Arc::clone(&stop_flag),
            last_heartbeat_at: None,
            last_error: None,
            connected: !needs_approval && !initial_token.is_empty(),
            waiting_approval: needs_approval,
        });
    }

    // Spawn approval-polling (if required) followed by 3-second outbound heartbeat loop
    tauri::async_runtime::spawn(async move {
        let token = initial_token;
        if needs_approval {
            let Some(req_id) = request_id else {
                if let Ok(mut guard) = fleet.inner.lock() {
                    guard.client = None;
                    guard.role = FleetRole::Standalone;
                }
                return;
            };
            let deadline = Instant::now() + Duration::from_secs(120);
            let mut approved = false;

            while !stop_flag.load(Ordering::Relaxed) && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if stop_flag.load(Ordering::Relaxed) {
                    return;
                }
                let status_body =
                    serde_json::to_vec(&serde_json::json!({ "requestId": req_id })).unwrap_or_default();
                let (st_ts, st_sig) = signed_headers(&token, &status_body);
                let Ok(resp) = http
                    .post(format!("{server_url}/fleet/register-status"))
                    .header("Content-Type", "application/json")
                    .header("X-Fleet-Ts", st_ts)
                    .header("X-Fleet-Sig", st_sig)
                    .body(status_body)
                    .send()
                    .await
                else {
                    continue;
                };
                let Ok(st) = read_signed_json::<RegisterStatusResp>(resp, &token).await else {
                    continue;
                };
                match st.status.as_str() {
                    "APPROVED" => {
                        if let Ok(mut guard) = fleet.inner.lock() {
                            if let Some(ref mut cli) = guard.client {
                                cli.client_token = token.clone();
                                cli.waiting_approval = false;
                                cli.connected = true;
                                cli.last_error = None;
                                if let Some(sn) = st.server_name {
                                    cli.server_name = sn;
                                }
                            }
                        }
                        approved = true;
                        break;
                    }
                    "REJECTED" | "EXPIRED" => {
                        let msg = if st.status == "REJECTED" {
                            tr("Connection request was rejected by Admin.", "Permintaan koneksi ditolak oleh Admin.").to_string()
                        } else {
                            tr("Approval request expired. Please try connecting again.", "Permintaan persetujuan kedaluwarsa. Silakan hubungkan kembali.").to_string()
                        };
                        if let Ok(mut guard) = fleet.inner.lock() {
                            guard.client = None;
                            guard.role = FleetRole::Standalone;
                        }
                        show_windows_native_toast(
                            tr("Fleet Connection Denied", "Koneksi Fleet Ditolak").to_string(),
                            msg,
                        );
                        return;
                    }
                    _ => {}
                }
            }

            if !approved {
                if let Ok(mut guard) = fleet.inner.lock() {
                    guard.client = None;
                    guard.role = FleetRole::Standalone;
                }
                return;
            }
        }

        if token.is_empty() {
            return;
        }

        let mut sys = System::new().ok();
        if let Some(ref mut s) = sys {
            s.refresh_cpu_usage();
        }
        let mut disks = Disks::new_with_refreshed_list().ok();
        let mut networks = Networks::new_with_refreshed_list().ok();
        let mut net_tracker = NetworkBandwidthTracker::default();
        let mut last_net_refresh = Instant::now();
        let mut last_proc_refresh = Instant::now();
        let mut pending_results: Vec<FleetActionResult> = Vec::new();
        let mut tick: u64 = 0;

        while !stop_flag.load(Ordering::Relaxed) {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            tick = tick.wrapping_add(1);

            let (cpu_pct, ram_used, ram_total, ram_pct, disk_free, disk_free_pct, dl_mbps, ul_mbps, heavy, net_apps) = {
                if let Some(ref mut s) = sys {
                    s.refresh_cpu_usage();
                    s.refresh_memory();
                }
                if tick % 4 == 0 {
                    if let Some(ref mut d) = disks {
                        d.refresh(true);
                    }
                }
                let cpu = sys.as_ref().map(|s| s.global_cpu_usage().round().clamp(0.0, 100.0) as u8).unwrap_or(0);
                let total_mem = sys.as_ref().map(|s| s.total_memory()).unwrap_or(1) as f64;
                let used_mem = sys.as_ref().map(|s| s.used_memory()).unwrap_or(0) as f64;
                let r_total = (total_mem / 1_073_741_824.0 * 10.0).round() / 10.0;
                let r_used = (used_mem / 1_073_741_824.0 * 10.0).round() / 10.0;
                let r_pct = ((used_mem / total_mem.max(1.0)) * 100.0).round().clamp(0.0, 100.0) as u8;

                let (d_free, d_pct) = disks
                    .as_ref()
                    .and_then(|d| {
                        d.iter()
                            .find(|x| x.mount_point().to_string_lossy().eq_ignore_ascii_case("C:\\"))
                            .or_else(|| d.first())
                    })
                    .map(|d| {
                        let tot = d.total_space() as f64;
                        let av = d.available_space() as f64;
                        ((av / 1_073_741_824.0 * 10.0).round() / 10.0, ((av / tot.max(1.0)) * 100.0).round() as u8)
                    })
                    .unwrap_or((0.0, 0));

                let conn_counts = count_connections_by_pid();
                let mut app_net_map: HashMap<String, u64> = HashMap::new();
                let (dl_m, ul_m, n_apps) = if let (Some(ref mut s), Some(ref mut n)) = (sys.as_mut(), networks.as_mut()) {
                    let net_snap = crate::monitor::network::collect_network(
                        n,
                        &mut last_net_refresh,
                        s,
                        &mut net_tracker,
                    );
                    let dl = (net_snap.total_download_bps as f64 * 8.0 / 1_000_000.0 * 10.0).round() / 10.0;
                    let ul = (net_snap.total_upload_bps as f64 * 8.0 / 1_000_000.0 * 10.0).round() / 10.0;
                    for a in &net_snap.app_usage {
                        app_net_map.insert(a.app_key.clone(), a.total_bps);
                    }
                    let lite_net: Vec<FleetNetworkAppLite> = net_snap
                        .app_usage
                        .into_iter()
                        .take(6)
                        .map(|a| FleetNetworkAppLite {
                            friendly_name: a.friendly_name,
                            process_name: a.process_name.clone(),
                            download_mbps: a.download_mbps,
                            upload_mbps: a.upload_mbps,
                            session_total_mb: a.session_total_mb,
                            pids: Vec::new(),
                            is_protected: is_protected_process(&a.process_name),
                        })
                        .collect();
                    (dl, ul, lite_net)
                } else {
                    (0.0, 0.0, Vec::new())
                };

                let lite_heavy: Vec<FleetProcessLite> = sys
                    .as_mut()
                    .map(|s| {
                        let proc_snap = crate::monitor::processes::collect_processes(
                            s,
                            &mut last_proc_refresh,
                            &conn_counts,
                        );
                        let g = group_heavy_processes(&proc_snap, r_total.max(1.0), &app_net_map);
                        g.apps
                            .into_iter()
                            .take(8)
                            .map(|a| FleetProcessLite {
                                process_name: a.process_name,
                                friendly_name: a.friendly_name,
                                pids: a.pids,
                                process_count: a.process_count,
                                total_ram_mb: a.total_ram_mb,
                                total_cpu_percent: a.total_cpu_percent,
                                is_protected: a.is_protected,
                            })
                            .collect()
                    })
                    .unwrap_or_default();

                (cpu, r_used, r_total, r_pct, d_free, d_pct, dl_m, ul_m, lite_heavy, n_apps)
            };

            let health = crate::daemon::compute_health_score(cpu_pct, ram_pct, disk_free_pct, 88, 88);
            let outgoing_results = std::mem::take(&mut pending_results);
            let body = serde_json::json!({
                "nodeId": client_id,
                "healthScore": health,
                "cpuPercent": cpu_pct,
                "ramPercent": ram_pct,
                "ramUsedGb": ram_used,
                "ramTotalGb": ram_total,
                "diskFreeGb": disk_free,
                "diskFreePercent": disk_free_pct,
                "downloadMbps": dl_mbps,
                "uploadMbps": ul_mbps,
                "highestTempC": serde_json::Value::Null,
                "uptimeSeconds": System::uptime().unwrap_or(0),
                "isAdmin": is_current_process_elevated(),
                "topHeavyApps": heavy,
                "topNetworkApps": net_apps,
                "activeWindowTitle": serde_json::Value::Null,
                "actionResults": outgoing_results,
            });

            let raw_body = serde_json::to_vec(&body).unwrap_or_default();
            let ts = chrono::Utc::now().timestamp();
            let sig = sign_fleet_payload(&token, ts, &raw_body);
            let send_res = http
                .post(format!("{server_url}/fleet/heartbeat"))
                .header("Content-Type", "application/json")
                .header("X-Fleet-Ts", ts.to_string())
                .header("X-Fleet-Sig", sig)
                .body(raw_body)
                .send()
                .await;

            match send_res {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(hb) = read_signed_json::<HeartbeatResp>(resp, &token).await {
                        if hb.ok {
                            if let Ok(mut guard) = fleet.inner.lock() {
                                if let Some(ref mut cli) = guard.client {
                                    cli.connected = true;
                                    cli.last_error = None;
                                    cli.last_heartbeat_at =
                                        Some(Local::now().format("%H:%M:%S").to_string());
                                    if let Some(sn) = hb.server_name {
                                        cli.server_name = sn;
                                    }
                                }
                            }
                            if let Some(cmds) = hb.pending_commands {
                                for cmd in cmds {
                                    let app_c = app.clone();
                                    let fleet_c = fleet.clone();
                                    if let Ok(res) = tokio::task::spawn_blocking(move || {
                                        execute_remote_command(&app_c, &fleet_c, cmd)
                                    })
                                    .await
                                    {
                                        pending_results.push(res);
                                    }
                                }
                            }
                        }
                    }
                }
                Ok(resp) => {
                    if let Ok(mut guard) = fleet.inner.lock() {
                        if let Some(ref mut cli) = guard.client {
                            cli.connected = false;
                            cli.last_error = Some(format!("HTTP {}", resp.status()));
                        }
                    }
                }
                Err(_) => {
                    if let Ok(mut guard) = fleet.inner.lock() {
                        if let Some(ref mut cli) = guard.client {
                            cli.connected = false;
                            cli.last_error = Some(
                                tr("Reconnecting to Fleet Server...", "Menyambung ulang ke Fleet Server...")
                                    .to_string(),
                            );
                        }
                    }
                }
            }
        }
    });

    Ok(())
}

pub async fn disconnect_client_impl(fleet: FleetState) {
    let maybe_info = {
        let Ok(mut guard) = fleet.inner.lock() else {
            return;
        };
        let taken = guard.client.take();
        if let Some(ref cli) = taken {
            cli.stop_flag.store(true, Ordering::SeqCst);
        }
        if guard.role == FleetRole::Client {
            guard.role = FleetRole::Standalone;
        }
        taken.map(|c| (c.server_url, c.client_id, c.client_token))
    };

    if let Some((url, id, token)) = maybe_info {
        if let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(2)).build() {
            let raw_body = serde_json::to_vec(&serde_json::json!({ "nodeId": id })).unwrap_or_default();
            let ts = chrono::Utc::now().timestamp();
            let sig = sign_fleet_payload(&token, ts, &raw_body);
            let _ = client
                .post(format!("{url}/fleet/disconnect"))
                .header("Content-Type", "application/json")
                .header("X-Fleet-Ts", ts.to_string())
                .header("X-Fleet-Sig", sig)
                .body(raw_body)
                .send()
                .await;
        }
    }
}
