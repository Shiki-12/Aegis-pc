//! Embedded Remote Monitor & Safe Remote Control Server (`axum` + SSE + Cloudflare Quick Tunnel).
//! - OFF by default (zero idle overhead when disabled)
//! - Mandatory 6-digit Pairing PIN + HttpOnly `aegis_session` Cookie / Session Token auth
//! - Cleans `?token=` from browser URL via HTTP 302 redirect + `Set-Cookie`
//! - Opt-in Remote Control (`allow_remote_control`) with Denylist enforcement & audit log
//! - Optional `cloudflared` quick tunnel (`CREATE_NO_WINDOW`) cleanly killed on stop / app exit

use crate::daemon::TelemetryState;
use crate::monitor::processes::run_safe_ram_trim_impl;
use crate::monitor::{hidden_command, MonitorState};
use crate::net_guard::{self, AttemptLimiter};
use crate::privilege::collect_privilege_status;
use crate::tools::denylist::is_protected_process;
use crate::window_shell::ensure_main_window;
use axum::{
    extract::{ConnectInfo, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware,
    response::{
        sse::{Event, KeepAlive, Sse},
        Html, IntoResponse, Response,
    },
    routing::{get, post},
    Json, Router,
};
use chrono::Local;
use futures_util::stream::Stream;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::convert::Infallible;
use std::io::{BufRead, BufReader};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::process::{Child, Stdio};
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use sysinfo::{Networks, Pid, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter, Manager, State as TauriState};
use tokio::sync::oneshot;
use uuid::Uuid;

const DEFAULT_PORT: u16 = 19420;
const SESSION_COOKIE_NAME: &str = "aegis_session";
const MAX_REMOTE_LOGS: usize = 20;
const MOBILE_HTML: &str = include_str!("mobile_ui.html");

pub const EVENT_REMOTE_ACTION_LOG: &str = "aegis://remote-action-log";
pub const EVENT_REMOTE_TRIGGER_AUDIT: &str = "aegis://remote-trigger-audit";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteActionLog {
    pub id: String,
    pub timestamp: String,
    pub action_type: String,
    pub target_label: String,
    pub success: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteMonitorStatus {
    pub running: bool,
    pub port: u16,
    pub pin: String,
    pub token: String,
    pub local_url: Option<String>,
    pub local_url_with_token: Option<String>,
    pub tailscale_url: Option<String>,
    pub public_url: Option<String>,
    pub public_url_with_token: Option<String>,
    pub tunnel_state: String,
    pub cloudflared_installed: bool,
    pub connected_clients: usize,
    pub remote_control_enabled: bool,
    pub recent_actions: Vec<RemoteActionLog>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteNetworkAppDto {
    app_key: String,
    friendly_name: String,
    process_name: String,
    process_count: usize,
    download_mbps: f64,
    upload_mbps: f64,
    total_bps: u64,
    session_total_mb: f64,
    share_percent: f32,
    category_label: String,
    plain_status: String,
    is_protected: bool,
    pids: Vec<u32>,
    icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RemoteSnapshotPayload {
    language: String,
    hostname_masked: String,
    os_version: String,
    is_admin: bool,
    remote_control_enabled: bool,
    uptime_seconds: u64,
    health_score: u8,
    cpu_percent: u8,
    ram_percent: u8,
    ram_used_gb: f64,
    ram_total_gb: f64,
    disk_free_gb: f64,
    disk_total_gb: f64,
    disk_free_percent: u8,
    gpu_name: Option<String>,
    gpu_percent: Option<f32>,
    gpu_temp_c: Option<f32>,
    cpu_temp_c: Option<f32>,
    highest_temp_c: Option<f32>,
    thermal_status: String,
    download_mbps: f64,
    upload_mbps: f64,
    total_download_bps: u64,
    total_upload_bps: u64,
    active_adapter_name: Option<String>,
    network_mode: String,
    top_heavy_apps: Vec<crate::monitor::processes::GroupedAppProcess>,
    top_network_apps: Vec<RemoteNetworkAppDto>,
    agent_state: String,
    pending_action_plan_title: Option<String>,
    recent_remote_actions: Vec<RemoteActionLog>,
}

struct RemoteSharedContext {
    pin: Mutex<String>,
    token: Mutex<String>,
    connected_clients: Arc<AtomicUsize>,
    allow_remote_control: Arc<AtomicBool>,
    recent_actions: Arc<Mutex<VecDeque<RemoteActionLog>>>,
    agent_state_label: Mutex<String>,
    pending_plan_title: Mutex<Option<String>>,
    app_handle: AppHandle,
    active_flag: Arc<AtomicBool>,
    pin_attempts: Mutex<HashMap<String, AttemptLimiter>>,
}

struct RemoteInner {
    running: bool,
    port: u16,
    local_ip: Option<String>,
    tailscale_ip: Option<String>,
    public_url: Arc<Mutex<Option<String>>>,
    tunnel_state: Arc<Mutex<String>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    cloudflared_child: Option<Child>,
    shared: Option<Arc<RemoteSharedContext>>,
}

pub struct RemoteMonitorState {
    inner: Mutex<RemoteInner>,
    allow_remote_control: Arc<AtomicBool>,
    recent_actions: Arc<Mutex<VecDeque<RemoteActionLog>>>,
    agent_state_label: Arc<Mutex<String>>,
    pending_plan_title: Arc<Mutex<Option<String>>>,
}

impl Default for RemoteMonitorState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(RemoteInner {
                running: false,
                port: DEFAULT_PORT,
                local_ip: None,
                tailscale_ip: None,
                public_url: Arc::new(Mutex::new(None)),
                tunnel_state: Arc::new(Mutex::new("OFF".to_string())),
                shutdown_tx: None,
                cloudflared_child: None,
                shared: None,
            }),
            allow_remote_control: Arc::new(AtomicBool::new(false)),
            recent_actions: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_REMOTE_LOGS))),
            agent_state_label: Arc::new(Mutex::new("MONITORING".to_string())),
            pending_plan_title: Arc::new(Mutex::new(None)),
        }
    }
}

impl RemoteMonitorState {
    pub fn sync_agent_state(&self, state_label: String, awaiting_title: Option<String>) {
        if let Ok(mut guard) = self.agent_state_label.lock() {
            *guard = state_label.clone();
        }
        if let Ok(mut guard) = self.pending_plan_title.lock() {
            *guard = awaiting_title.clone();
        }
        if let Ok(inner) = self.inner.lock() {
            if let Some(ref shared) = inner.shared {
                if let Ok(mut g) = shared.agent_state_label.lock() {
                    *g = state_label;
                }
                if let Ok(mut g) = shared.pending_plan_title.lock() {
                    *g = awaiting_title;
                }
            }
        }
    }

    pub fn set_remote_control(&self, enabled: bool) {
        self.allow_remote_control.store(enabled, Ordering::SeqCst);
    }

    pub fn shutdown_cleanly(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(ref shared) = guard.shared {
                shared.active_flag.store(false, Ordering::SeqCst);
            }
            if let Some(tx) = guard.shutdown_tx.take() {
                let _ = tx.send(());
            }
            if let Some(mut child) = guard.cloudflared_child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            guard.running = false;
            guard.shared = None;
            if let Ok(mut pub_url) = guard.public_url.lock() {
                *pub_url = None;
            }
            if let Ok(mut ts) = guard.tunnel_state.lock() {
                *ts = "OFF".to_string();
            }
        }
    }

    pub fn current_status(&self) -> RemoteMonitorStatus {
        let cf_installed = is_cloudflared_installed();
        let remote_control_enabled = self.allow_remote_control.load(Ordering::SeqCst);
        let recent_actions: Vec<RemoteActionLog> = self
            .recent_actions
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default();

        let Ok(guard) = self.inner.lock() else {
            return RemoteMonitorStatus {
                running: false,
                port: DEFAULT_PORT,
                pin: String::new(),
                token: String::new(),
                local_url: None,
                local_url_with_token: None,
                tailscale_url: None,
                public_url: None,
                public_url_with_token: None,
                tunnel_state: "OFF".to_string(),
                cloudflared_installed: cf_installed,
                connected_clients: 0,
                remote_control_enabled,
                recent_actions,
            };
        };

        let (pin, token, clients) = if let Some(ref shared) = guard.shared {
            let p = shared.pin.lock().map(|g| g.clone()).unwrap_or_default();
            let t = shared.token.lock().map(|g| g.clone()).unwrap_or_default();
            let c = shared.connected_clients.load(Ordering::Relaxed);
            (p, t, c)
        } else {
            (String::new(), String::new(), 0)
        };

        let local_url = guard
            .running
            .then(|| guard.local_ip.as_ref().map(|ip| format!("http://{ip}:{}", guard.port)))
            .flatten();
        let local_url_with_token = local_url.as_ref().map(|u| format!("{u}/?token={token}"));

        let tailscale_url = guard
            .running
            .then(|| {
                guard
                    .tailscale_ip
                    .as_ref()
                    .map(|ip| format!("http://{ip}:{}", guard.port))
            })
            .flatten();

        let public_url = guard.public_url.lock().ok().and_then(|u| u.clone());
        let public_url_with_token = public_url.as_ref().map(|u| format!("{u}/?token={token}"));

        let tunnel_state = guard
            .tunnel_state
            .lock()
            .map(|t| t.clone())
            .unwrap_or_else(|_| "OFF".to_string());

        RemoteMonitorStatus {
            running: guard.running,
            port: guard.port,
            pin,
            token,
            local_url,
            local_url_with_token,
            tailscale_url,
            public_url,
            public_url_with_token,
            tunnel_state,
            cloudflared_installed: cf_installed,
            connected_clients: clients,
            remote_control_enabled,
            recent_actions,
        }
    }
}

#[derive(Deserialize)]
struct AuthRequest {
    pin: String,
}

#[derive(Deserialize)]
struct TokenQuery {
    token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TerminateAppRequest {
    process_name: String,
    pids: Vec<u32>,
    friendly_name: Option<String>,
}

#[derive(Deserialize)]
struct TriggerAuditRequest {
    symptom: Option<String>,
}

#[derive(Deserialize)]
struct PowerProfileRequest {
    mode: String,
}

struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn push_remote_action_log(
    shared: &RemoteSharedContext,
    action_type: &str,
    target_label: &str,
    success: bool,
    message: &str,
) {
    let entry = RemoteActionLog {
        id: Uuid::new_v4().simple().to_string()[..8].to_string(),
        timestamp: Local::now().format("%H:%M:%S").to_string(),
        action_type: action_type.to_string(),
        target_label: target_label.to_string(),
        success,
        message: message.to_string(),
    };
    if let Ok(mut guard) = shared.recent_actions.lock() {
        guard.push_front(entry.clone());
        while guard.len() > MAX_REMOTE_LOGS {
            guard.pop_back();
        }
    }
    let _ = shared.app_handle.emit(EVENT_REMOTE_ACTION_LOG, entry);
}

fn extract_cookie_token(headers: &HeaderMap) -> Option<&str> {
    let raw_cookie = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw_cookie.split(';') {
        let trimmed = part.trim();
        if let Some(val) = trimmed.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")) {
            let v = val.trim();
            if !v.is_empty() {
                return Some(v);
            }
        }
    }
    None
}

/// Extracts token in strict priority order:
/// 1. `Cookie: aegis_session=...`
/// 2. Header `X-Aegis-Token`
/// 3. Query `?token=...`
pub fn extract_provided_token<'a>(headers: &'a HeaderMap, query_token: Option<&'a str>) -> Option<&'a str> {
    if let Some(cookie_tok) = extract_cookie_token(headers) {
        return Some(cookie_tok);
    }
    if let Some(header_tok) = headers
        .get("x-aegis-token")
        .and_then(|v| v.to_str().ok())
        .filter(|s| !s.trim().is_empty())
    {
        return Some(header_tok.trim());
    }
    query_token.filter(|s| !s.trim().is_empty()).map(str::trim)
}

fn verify_token(shared: &RemoteSharedContext, headers: &HeaderMap, query: &TokenQuery) -> bool {
    let expected = shared.token.lock().map(|g| g.clone()).unwrap_or_default();
    let provided = extract_provided_token(headers, query.token.as_deref());
    is_valid_token(&expected, provided)
}

fn build_session_cookie(token: &str) -> Option<HeaderValue> {
    let val = format!("{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax");
    HeaderValue::from_str(&val).ok()
}

fn build_clear_cookie() -> HeaderValue {
    HeaderValue::from_static("aegis_session=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax")
}

pub fn is_valid_token(expected: &str, provided: Option<&str>) -> bool {
    match provided {
        Some(got) if !expected.is_empty() => net_guard::constant_time_str_eq(expected, got),
        _ => false,
    }
}

/// Strips spaces/non-digits from user PIN input (`"9 7 5 8 2 7"` -> `"975827"`) before comparing.
/// Extra digits are kept so a longer guess cannot be truncated into a valid 6-digit PIN.
pub fn sanitize_pin(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).take(12).collect()
}

pub fn is_valid_pin(expected: &str, provided: &str) -> bool {
    let clean = sanitize_pin(provided);
    net_guard::constant_time_digit_eq(expected, &clean, 6)
}

/// Validates whether a remote `terminate-app` request is permitted.
/// Rejects with `StatusCode::FORBIDDEN` when Remote Control is disabled or target is vital/self.
pub fn validate_terminate_request(
    allow_remote_control: bool,
    process_name: &str,
    pids: &[u32],
    self_pid: u32,
) -> Result<(), (StatusCode, &'static str)> {
    if !allow_remote_control {
        return Err((
            StatusCode::FORBIDDEN,
            "Read-Only mode is active on the PC. Enable Remote Control inside AegisPC.",
        ));
    }
    if process_name.trim().is_empty() {
        return Err((StatusCode::BAD_REQUEST, "Invalid process name."));
    }
    if is_protected_process(process_name) {
        return Err((
            StatusCode::FORBIDDEN,
            "Critical Windows processes are protected by the AegisPC Denylist.",
        ));
    }
    if pids.iter().any(|&pid| pid <= 4 || pid == self_pid) {
        return Err((
            StatusCode::FORBIDDEN,
            "Core system PIDs and AegisPC cannot be terminated remotely.",
        ));
    }
    Ok(())
}

pub fn parse_trycloudflare_url(line: &str) -> Option<String> {
    let marker = "https://";
    let mut rest = line;
    while let Some(idx) = rest.find(marker) {
        let candidate = &rest[idx..];
        let end = candidate
            .find(|c: char| c.is_whitespace() || c == '"' || c == '\'' || c == '|' || c == ')')
            .unwrap_or(candidate.len());
        let url = &candidate[..end];
        if url.contains(".trycloudflare.com") {
            return Some(url.trim_end_matches('/').to_string());
        }
        rest = &candidate[marker.len()..];
    }
    None
}

fn generate_six_digit_pin() -> String {
    let raw = Uuid::new_v4().as_u128() % 900_000 + 100_000;
    format!("{raw:06}")
}

fn detect_lan_and_tailscale_ips() -> (Option<String>, Option<String>) {
    let lan_ip = UdpSocket::bind("0.0.0.0:0").ok().and_then(|sock| {
        if sock.connect("8.8.8.8:80").is_ok() {
            sock.local_addr().ok().and_then(|addr| match addr.ip() {
                IpAddr::V4(v4) if !v4.is_loopback() => Some(v4.to_string()),
                _ => None,
            })
        } else {
            None
        }
    });

    let mut tailscale_ip = None;
    if let Ok(networks) = Networks::new_with_refreshed_list() {
        for (_name, data) in networks.iter() {
            for net in data.ip_networks() {
                if let IpAddr::V4(v4) = net.addr {
                    if is_tailscale_ipv4(v4) {
                        tailscale_ip = Some(v4.to_string());
                        break;
                    }
                }
            }
            if tailscale_ip.is_some() {
                break;
            }
        }
    }

    (lan_ip, tailscale_ip)
}

fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    net_guard::is_tailscale_ipv4(ip)
}

fn is_cloudflared_installed() -> bool {
    if hidden_command("cloudflared")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return true;
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let winget_path = std::path::PathBuf::from(local)
            .join("Microsoft\\WinGet\\Links\\cloudflared.exe");
        if winget_path.exists() {
            return true;
        }
    }
    false
}

fn pick_available_port(preferred: u16) -> Result<u16, String> {
    // Probe on loopback so the availability check does not briefly expose a WAN listener.
    if TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return Ok(preferred);
    }
    for port in (preferred + 1)..=(preferred + 30) {
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return Ok(port);
        }
    }
    TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| format!("Unable to open local HTTP port: {e}"))
}

fn build_snapshot(shared: &RemoteSharedContext) -> RemoteSnapshotPayload {
    let priv_info = collect_privilege_status();
    let telemetry = shared
        .app_handle
        .try_state::<TelemetryState>()
        .map(|s| s.get_latest());

    let (grouped, net, thermal) = shared
        .app_handle
        .try_state::<MonitorState>()
        .map(|m| m.sample_remote_details())
        .unwrap_or_else(|| {
            (
                crate::monitor::processes::GroupedProcessesSnapshot {
                    total_apps: 0,
                    total_processes: 0,
                    total_ram_gb: 0.0,
                    apps: Vec::new(),
                },
                crate::monitor::network::NetworkSnapshot {
                    measurement_mode: "ESTIMATED_STANDARD".to_string(),
                    estats_tracked_connections: 0,
                    total_download_bps: 0,
                    total_upload_bps: 0,
                    total_received_bytes: 0,
                    total_transmitted_bytes: 0,
                    adapters: Vec::new(),
                    connections: Vec::new(),
                    app_usage: Vec::new(),
                    established_count: 0,
                    listening_count: 0,
                },
                None,
            )
        });

    let agent_state = shared
        .agent_state_label
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| "MONITORING".to_string());
    let pending_action_plan_title = shared
        .pending_plan_title
        .lock()
        .ok()
        .and_then(|g| g.clone());
    let recent_remote_actions: Vec<RemoteActionLog> = shared
        .recent_actions
        .lock()
        .map(|q| q.iter().take(5).cloned().collect())
        .unwrap_or_default();

    let cpu_temp_c = thermal.as_ref().and_then(|t| t.cpu_temp_c);
    let gpu_temp_c = thermal.as_ref().and_then(|t| t.gpu_temp_c);
    let disk_temp_c = thermal.as_ref().and_then(|t| t.disk_temp_c);
    let highest_temp_c = [cpu_temp_c, gpu_temp_c, disk_temp_c]
        .into_iter()
        .flatten()
        .reduce(f32::max);
    let thermal_status = match highest_temp_c {
        Some(t) if t >= 82.0 => "HOT",
        Some(t) if t >= 68.0 => "WARM",
        Some(_) => "NORMAL",
        None => "UNKNOWN",
    }
    .to_string();

    let active_adapter_name = net
        .adapters
        .iter()
        .find(|a| a.is_active)
        .map(|a| a.name.clone());

    let download_mbps = (((net.total_download_bps as f64 * 8.0) / 1_000_000.0) * 100.0).round() / 100.0;
    let upload_mbps = (((net.total_upload_bps as f64 * 8.0) / 1_000_000.0) * 100.0).round() / 100.0;

    let top_heavy_apps: Vec<crate::monitor::processes::GroupedAppProcess> = grouped
        .apps
        .into_iter()
        .take(8)
        .map(|mut g| {
            if g.icon_data_url.is_none() {
                if let Some(ref k) = g.icon_key {
                    g.icon_data_url = crate::monitor::app_icons::get_app_icons_batch_impl(&[k.clone()])
                        .remove(k);
                }
            }
            g
        })
        .collect();

    // Cross-reference grouped PIDs & protected flag onto top network apps for safe remote termination
    let mut app_lookup: std::collections::HashMap<String, (Vec<u32>, bool, Option<String>)> =
        std::collections::HashMap::new();
    for g in &top_heavy_apps {
        app_lookup.insert(
            g.app_key.clone(),
            (g.pids.clone(), g.is_protected, g.icon_data_url.clone()),
        );
    }

    let top_network_apps: Vec<RemoteNetworkAppDto> = net
        .app_usage
        .into_iter()
        .take(6)
        .map(|n| {
            let (pids, protected, fallback_icon) = app_lookup
                .get(&n.app_key)
                .cloned()
                .unwrap_or_else(|| (Vec::new(), is_protected_process(&n.process_name), None));
            let resolved_icon = n.icon_data_url.or(fallback_icon).or_else(|| {
                n.icon_key.as_ref().and_then(|k| {
                    crate::monitor::app_icons::get_app_icons_batch_impl(&[k.clone()]).remove(k)
                })
            });
            RemoteNetworkAppDto {
                app_key: n.app_key,
                friendly_name: n.friendly_name,
                process_name: n.process_name,
                process_count: n.process_count,
                download_mbps: n.download_mbps,
                upload_mbps: n.upload_mbps,
                total_bps: n.total_bps,
                session_total_mb: n.session_total_mb,
                share_percent: n.share_percent,
                category_label: n.category_label,
                plain_status: n.plain_status,
                is_protected: protected,
                pids,
                icon_data_url: resolved_icon,
            }
        })
        .collect();

    let (
        health_score,
        cpu_percent,
        ram_percent,
        ram_used_gb,
        ram_total_gb,
        disk_free_gb,
        disk_total_gb,
        disk_free_percent,
        uptime_seconds,
    ) = match telemetry {
        Some(t) => (
            t.health_score,
            t.cpu_percent,
            t.ram_percent,
            t.ram_used_gb,
            t.ram_total_gb,
            t.disk_free_gb,
            t.disk_total_gb,
            t.disk_free_percent,
            t.uptime_seconds,
        ),
        None => (0, 0, 0, 0.0, 0.0, 0.0, 0.0, 0, 0),
    };

    RemoteSnapshotPayload {
        language: crate::i18n::active_lang().code().to_string(),
        hostname_masked: priv_info.computer_name_masked,
        os_version: priv_info.os_version,
        is_admin: priv_info.is_admin,
        remote_control_enabled: shared.allow_remote_control.load(Ordering::SeqCst),
        uptime_seconds,
        health_score,
        cpu_percent,
        ram_percent,
        ram_used_gb,
        ram_total_gb,
        disk_free_gb,
        disk_total_gb,
        disk_free_percent,
        gpu_name: None,
        gpu_percent: None,
        gpu_temp_c,
        cpu_temp_c,
        highest_temp_c,
        thermal_status,
        download_mbps,
        upload_mbps,
        total_download_bps: net.total_download_bps,
        total_upload_bps: net.total_upload_bps,
        active_adapter_name,
        network_mode: net.measurement_mode,
        top_heavy_apps,
        top_network_apps,
        agent_state,
        pending_action_plan_title,
        recent_remote_actions,
    }
}

/// Serves web UI, AND if `?token=` matches the active session token, immediately sets an
/// `HttpOnly` session cookie and redirects `302` to `/` so the browser URL stays clean.
async fn index_handler(
    State(shared): State<Arc<RemoteSharedContext>>,
    Query(query): Query<TokenQuery>,
) -> Response {
    if let Some(ref raw_token) = query.token {
        let expected = shared.token.lock().map(|g| g.clone()).unwrap_or_default();
        if is_valid_token(&expected, Some(raw_token.trim())) {
            let mut resp = (StatusCode::FOUND, [(header::LOCATION, "/")]).into_response();
            if let Some(cookie) = build_session_cookie(&expected) {
                resp.headers_mut().append(header::SET_COOKIE, cookie);
            }
            return resp;
        }
    }
    Html(MOBILE_HTML).into_response()
}

async fn favicon_handler() -> Response {
    const FAVICON_ICO: &[u8] = include_bytes!("../../icons/icon.ico");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/x-icon"), (header::CACHE_CONTROL, "public, max-age=86400")],
        FAVICON_ICO,
    )
        .into_response()
}

async fn logo_handler() -> Response {
    const LOGO_PNG: &[u8] = include_bytes!("../../icons/128x128.png");
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        LOGO_PNG,
    )
        .into_response()
}

async fn auth_handler(
    State(shared): State<Arc<RemoteSharedContext>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    Json(req): Json<AuthRequest>,
) -> Response {
    if !net_guard::allow_remote_peer(peer.ip()) {
        return net_guard::forbidden_peer_response();
    }

    let peer_key = peer.ip().to_string();
    {
        let Ok(mut attempts) = shared.pin_attempts.lock() else {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": "Auth lock error" })),
            )
                .into_response();
        };
        let limiter = attempts.entry(peer_key.clone()).or_insert_with(AttemptLimiter::default);
        if limiter.is_locked() {
            return (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({
                    "ok": false,
                    "error": "Too many incorrect PIN attempts. Wait 60 seconds and try again."
                })),
            )
                .into_response();
        }
    }

    let expected_pin = shared.pin.lock().map(|g| g.clone()).unwrap_or_default();
    if is_valid_pin(&expected_pin, &req.pin) {
        if let Ok(mut attempts) = shared.pin_attempts.lock() {
            attempts
                .entry(peer_key)
                .or_insert_with(AttemptLimiter::default)
                .record_success();
        }
        let token = shared.token.lock().map(|g| g.clone()).unwrap_or_default();
        let rc_enabled = shared.allow_remote_control.load(Ordering::SeqCst);
        let mut resp = (
            StatusCode::OK,
            Json(serde_json::json!({
                "ok": true,
                "token": token,
                "remoteControlEnabled": rc_enabled
            })),
        )
            .into_response();
        if let Some(cookie) = build_session_cookie(&token) {
            resp.headers_mut().append(header::SET_COOKIE, cookie);
        }
        return resp;
    }

    let locked = shared
        .pin_attempts
        .lock()
        .ok()
        .map(|mut attempts| {
            attempts
                .entry(peer_key)
                .or_insert_with(AttemptLimiter::default)
                .record_failure()
        })
        .unwrap_or(false);
    if locked {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({
                "ok": false,
                "error": "Too many incorrect PIN attempts. Wait 60 seconds and try again."
            })),
        )
            .into_response();
    }

    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({
            "ok": false,
            "error": "Incorrect PIN. Check the 6-digit PIN shown in AegisPC on your PC."
        })),
    )
        .into_response()
}

async fn logout_handler() -> Response {
    let mut resp = (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response();
    resp.headers_mut()
        .append(header::SET_COOKIE, build_clear_cookie());
    resp
}

async fn snapshot_handler(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    let shared_clone = Arc::clone(&shared);
    let snap = tokio::task::spawn_blocking(move || build_snapshot(&shared_clone)).await;
    match snap {
        Ok(payload) => (StatusCode::OK, Json(payload)).into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Snapshot error" })),
        )
            .into_response(),
    }
}

async fn stream_handler(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, StatusCode> {
    if !verify_token(&shared, &headers, &query) {
        return Err(StatusCode::UNAUTHORIZED);
    }

    shared.connected_clients.fetch_add(1, Ordering::Relaxed);
    let guard = ClientGuard(Arc::clone(&shared.connected_clients));
    let active_flag = Arc::clone(&shared.active_flag);

    let stream = futures_util::stream::unfold(
        (shared, guard, active_flag),
        |(shared, guard, active_flag)| async move {
            if !active_flag.load(Ordering::SeqCst) {
                return None;
            }
            let shared_ref = Arc::clone(&shared);
            let data = tokio::task::spawn_blocking(move || {
                serde_json::to_string(&build_snapshot(&shared_ref)).unwrap_or_default()
            })
            .await
            .unwrap_or_default();

            let event = Event::default().data(data);
            tokio::time::sleep(Duration::from_secs(2)).await;
            Some((Ok(event), (shared, guard, active_flag)))
        },
    );

    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

fn ensure_remote_control_allowed(shared: &RemoteSharedContext) -> Option<Response> {
    if !shared.allow_remote_control.load(Ordering::SeqCst) {
        return Some(
            (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "ok": false,
                    "error": "Read-Only mode is active on the PC. Enable Remote Control inside AegisPC."
                })),
            )
                .into_response(),
        );
    }
    None
}

async fn action_terminate_app(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(req): Json<TerminateAppRequest>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }

    let allow_rc = shared.allow_remote_control.load(Ordering::SeqCst);
    let label = req
        .friendly_name
        .clone()
        .unwrap_or_else(|| req.process_name.clone());

    if let Err((code, msg)) =
        validate_terminate_request(allow_rc, &req.process_name, &req.pids, std::process::id())
    {
        push_remote_action_log(&shared, "TERMINATE_APP", &label, false, msg);
        return (code, Json(serde_json::json!({ "ok": false, "error": msg }))).into_response();
    }

    let target_name = req.process_name.to_ascii_lowercase();
    let target_pids = req.pids.clone();
    let result = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let mut sys = System::new().map_err(|e| format!("Failed to access Windows processes: {e}"))?;
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            crate::monitor::processes::process_refresh_kind(),
        );
        let self_pid = std::process::id();

        let mut killed = 0usize;
        let candidates: Vec<Pid> = if !target_pids.is_empty() {
            target_pids.into_iter().map(Pid::from_u32).collect()
        } else {
            sys.processes()
                .iter()
                .filter(|(_, p)| crate::monitor::processes::is_real_process(p))
                .filter(|(_, p)| {
                    crate::monitor::processes::resolve_process_name(p).to_ascii_lowercase()
                        == target_name
                })
                .map(|(pid, _)| *pid)
                .collect()
        };

        for pid in candidates {
            let u = pid.as_u32();
            if u <= 4 || u == self_pid {
                continue;
            }
            if let Some(proc_info) = sys.process(pid) {
                let actual_name = crate::monitor::processes::resolve_process_name(proc_info);
                if is_protected_process(&actual_name) {
                    continue;
                }
                if proc_info.kill() {
                    killed += 1;
                }
            }
        }
        Ok(killed)
    })
    .await;

    match result {
        Ok(Ok(count)) => {
            let msg = if count > 0 {
                format!("{label} closed ({count} process(es)).")
            } else {
                format!("No {label} process could be stopped (it may have exited or require Administrator privileges).")
            };
            push_remote_action_log(&shared, "TERMINATE_APP", &label, count > 0, &msg);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "ok": count > 0,
                    "terminatedCount": count,
                    "message": msg
                })),
            )
                .into_response()
        }
        Ok(Err(e)) => {
            push_remote_action_log(&shared, "TERMINATE_APP", &label, false, &e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Task execution error" })),
        )
            .into_response(),
    }
}

async fn action_focus_boost(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    if let Some(resp) = ensure_remote_control_allowed(&shared) {
        return resp;
    }

    match tokio::task::spawn_blocking(run_safe_ram_trim_impl).await {
        Ok(Ok(res)) => {
            let msg = if res.freed_mb >= 10.0 {
                format!(
                    "+{:.0} MB RAM freed ({} processes).",
                    res.freed_mb, res.trimmed_processes
                )
            } else {
                format!(
                    "RAM is already optimal ({} processes checked).",
                    res.trimmed_processes
                )
            };
            push_remote_action_log(&shared, "FOCUS_BOOST", "RAM Memory", true, &msg);
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "ok": true,
                    "trimmedProcesses": res.trimmed_processes,
                    "freedMb": res.freed_mb,
                    "ramBeforeGb": res.ram_before_gb,
                    "ramAfterGb": res.ram_after_gb,
                    "message": msg
                })),
            )
                .into_response()
        }
        Ok(Err(e)) => {
            push_remote_action_log(&shared, "FOCUS_BOOST", "RAM Memory", false, &e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "RAM trim task error" })),
        )
            .into_response(),
    }
}

async fn action_flush_dns(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    if let Some(resp) = ensure_remote_control_allowed(&shared) {
        return resp;
    }

    let out = tokio::task::spawn_blocking(|| {
        hidden_command("ipconfig")
            .arg("/flushdns")
            .output()
            .map_err(|e| format!("Failed to run ipconfig: {e}"))
    })
    .await;

    match out {
        Ok(Ok(output)) if output.status.success() => {
            let msg = "Windows DNS cache flushed successfully.".to_string();
            push_remote_action_log(&shared, "FLUSH_DNS", "DNS Resolver", true, &msg);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "message": msg })),
            )
                .into_response()
        }
        Ok(Ok(_)) => {
            let msg = "Failed to flush DNS cache.".to_string();
            push_remote_action_log(&shared, "FLUSH_DNS", "DNS Resolver", false, &msg);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": msg })),
            )
                .into_response()
        }
        Ok(Err(e)) => {
            push_remote_action_log(&shared, "FLUSH_DNS", "DNS Resolver", false, &e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Task error" })),
        )
            .into_response(),
    }
}

#[cfg(target_os = "windows")]
fn lock_windows_workstation() -> Result<(), String> {
    use windows::Win32::System::Shutdown::LockWorkStation;
    unsafe { LockWorkStation() }.map_err(|e| format!("Failed to lock Windows screen: {e}"))
}

#[cfg(target_os = "linux")]
fn lock_windows_workstation() -> Result<(), String> {
    let status = crate::monitor::hidden_command("loginctl")
        .arg("lock-session")
        .status()
        .map_err(|e| format!("Failed to invoke loginctl lock-session: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("loginctl lock-session exited with status {status}."))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn lock_windows_workstation() -> Result<(), String> {
    Err("Screen lock is supported on Windows and systemd-logind Linux sessions only.".to_string())
}

async fn action_lock_pc(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    if let Some(resp) = ensure_remote_control_allowed(&shared) {
        return resp;
    }

    match tokio::task::spawn_blocking(lock_windows_workstation).await {
        Ok(Ok(())) => {
            let msg = "PC screen locked.".to_string();
            push_remote_action_log(&shared, "LOCK_PC", "Windows Session", true, &msg);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "message": msg })),
            )
                .into_response()
        }
        Ok(Err(e)) => {
            push_remote_action_log(&shared, "LOCK_PC", "Windows Session", false, &e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Task error" })),
        )
            .into_response(),
    }
}

async fn action_trigger_audit(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: Option<Json<TriggerAuditRequest>>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    if let Some(resp) = ensure_remote_control_allowed(&shared) {
        return resp;
    }

    let symptom = body
        .and_then(|b| b.symptom.clone())
        .unwrap_or_else(|| "deep_audit".to_string());
    let _ = ensure_main_window(&shared.app_handle);
    let _ = shared
        .app_handle
        .emit(EVENT_REMOTE_TRIGGER_AUDIT, serde_json::json!({ "symptom": symptom }));

    let msg = "AI Deep Audit triggered on PC. The plan will pause safely for your approval on the PC.".to_string();
    push_remote_action_log(&shared, "TRIGGER_AUDIT", "Aegis Agent", true, &msg);

    (
        StatusCode::OK,
        Json(serde_json::json!({ "ok": true, "message": msg })),
    )
        .into_response()
}

async fn action_power_profile(
    State(shared): State<Arc<RemoteSharedContext>>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(req): Json<PowerProfileRequest>,
) -> Response {
    if !verify_token(&shared, &headers, &query) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "ok": false, "error": "Unauthorized" })),
        )
            .into_response();
    }
    if let Some(resp) = ensure_remote_control_allowed(&shared) {
        return resp;
    }

    let Some(db_state) = shared.app_handle.try_state::<crate::db::DbState>() else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Local database is unavailable." })),
        )
            .into_response();
    };
    let db_cloned = db_state.inner().clone();
    let mode = req.mode.clone();

    match tokio::task::spawn_blocking(move || {
        crate::tools::tier2_mutating::set_power_profile_impl(&db_cloned, "REMOTE", &mode, true)
    })
    .await
    {
        Ok(Ok(plan)) => {
            let msg = crate::i18n::tr_owned(
                format!("PC Power Plan changed to {}.", plan.friendly_name),
                format!("Power Plan PC diubah ke {}.", plan.friendly_name),
            );
            push_remote_action_log(&shared, "POWER_PLAN", &plan.friendly_name, true, &msg);
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "plan": plan, "message": msg })),
            )
                .into_response()
        }
        Ok(Err(e)) => {
            push_remote_action_log(&shared, "POWER_PLAN", &req.mode, false, &e);
            (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": "Power plan task error" })),
        )
            .into_response(),
    }
}

fn spawn_cloudflared_tunnel(
    port: u16,
    public_url_arc: Arc<Mutex<Option<String>>>,
    tunnel_state_arc: Arc<Mutex<String>>,
) -> Result<Child, String> {
    let mut child = hidden_command("cloudflared")
        .args([
            "tunnel",
            "--url",
            &format!("http://127.0.0.1:{port}"),
            "--no-autoupdate",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start cloudflared: {e}"))?;

    if let Ok(mut ts) = tunnel_state_arc.lock() {
        *ts = "STARTING".to_string();
    }

    if let Some(stderr) = child.stderr.take() {
        let pub_arc = Arc::clone(&public_url_arc);
        let ts_arc = Arc::clone(&tunnel_state_arc);
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            for line in reader.lines().flatten() {
                if let Some(url) = parse_trycloudflare_url(&line) {
                    if let Ok(mut p) = pub_arc.lock() {
                        *p = Some(url);
                    }
                    if let Ok(mut t) = ts_arc.lock() {
                        *t = "CONNECTED".to_string();
                    }
                }
            }
        });
    }

    if let Some(stdout) = child.stdout.take() {
        let pub_arc = Arc::clone(&public_url_arc);
        let ts_arc = Arc::clone(&tunnel_state_arc);
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().flatten() {
                if let Some(url) = parse_trycloudflare_url(&line) {
                    if let Ok(mut p) = pub_arc.lock() {
                        *p = Some(url);
                    }
                    if let Ok(mut t) = ts_arc.lock() {
                        *t = "CONNECTED".to_string();
                    }
                }
            }
        });
    }

    Ok(child)
}

#[tauri::command]
pub async fn start_remote_monitor(
    app: AppHandle,
    state: TauriState<'_, RemoteMonitorState>,
    enable_tunnel: bool,
) -> Result<RemoteMonitorStatus, String> {
    let already_running = state.inner.lock().map(|g| g.running).unwrap_or(false);
    if already_running {
        if enable_tunnel {
            let need_tunnel = state
                .inner
                .lock()
                .map(|g| g.cloudflared_child.is_none())
                .unwrap_or(false);
            if need_tunnel && is_cloudflared_installed() {
                if let Ok(mut guard) = state.inner.lock() {
                    let pub_arc = Arc::clone(&guard.public_url);
                    let ts_arc = Arc::clone(&guard.tunnel_state);
                    match spawn_cloudflared_tunnel(guard.port, pub_arc, ts_arc) {
                        Ok(child) => guard.cloudflared_child = Some(child),
                        Err(_) => {
                            if let Ok(mut t) = guard.tunnel_state.lock() {
                                *t = "ERROR".to_string();
                            }
                        }
                    }
                }
            }
        } else if let Ok(mut guard) = state.inner.lock() {
            if let Some(mut child) = guard.cloudflared_child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            if let Ok(mut pub_url) = guard.public_url.lock() {
                *pub_url = None;
            }
            if let Ok(mut ts) = guard.tunnel_state.lock() {
                *ts = "OFF".to_string();
            }
        }
        return Ok(state.current_status());
    }

    let port = pick_available_port(DEFAULT_PORT)?;
    let (lan_ip, tailscale_ip) = detect_lan_and_tailscale_ips();
    let pin = generate_six_digit_pin();
    let token = Uuid::new_v4().simple().to_string();

    let agent_label = state
        .agent_state_label
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| "MONITORING".to_string());
    let pending_title = state
        .pending_plan_title
        .lock()
        .ok()
        .and_then(|g| g.clone());

    let active_flag = Arc::new(AtomicBool::new(true));
    let shared = Arc::new(RemoteSharedContext {
        pin: Mutex::new(pin),
        token: Mutex::new(token),
        connected_clients: Arc::new(AtomicUsize::new(0)),
        allow_remote_control: Arc::clone(&state.allow_remote_control),
        recent_actions: Arc::clone(&state.recent_actions),
        agent_state_label: Mutex::new(agent_label),
        pending_plan_title: Mutex::new(pending_title),
        app_handle: app,
        active_flag,
        pin_attempts: Mutex::new(HashMap::new()),
    });

    let router = Router::new()
        .route("/", get(index_handler))
        .route("/favicon.ico", get(favicon_handler))
        .route("/logo.png", get(logo_handler))
        .route("/api/auth", post(auth_handler))
        .route("/api/logout", post(logout_handler))
        .route("/api/snapshot", get(snapshot_handler))
        .route("/api/stream", get(stream_handler))
        .route("/api/action/terminate-app", post(action_terminate_app))
        .route("/api/action/focus-boost", post(action_focus_boost))
        .route("/api/action/flush-dns", post(action_flush_dns))
        .route("/api/action/lock-pc", post(action_lock_pc))
        .route("/api/action/trigger-audit", post(action_trigger_audit))
        .route("/api/action/power-profile", post(action_power_profile))
        .layer(middleware::from_fn(net_guard::remote_lan_middleware))
        .with_state(Arc::clone(&shared));

    let bind_ip = net_guard::lan_service_bind_ipv4();
    let listener = tokio::net::TcpListener::bind((bind_ip, port))
        .await
        .map_err(|e| format!("Failed to bind server on port {port}: {e}"))?;

    let (shutdown_tx, shutdown_rx) = oneshot::channel::<()>();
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

    let mut cf_child = None;
    let initial_tunnel_state = if enable_tunnel {
        if is_cloudflared_installed() {
            "STARTING".to_string()
        } else {
            "UNAVAILABLE".to_string()
        }
    } else {
        "OFF".to_string()
    };

    if let Ok(mut guard) = state.inner.lock() {
        let pub_arc = Arc::clone(&guard.public_url);
        let ts_arc = Arc::clone(&guard.tunnel_state);
        if let Ok(mut p) = pub_arc.lock() {
            *p = None;
        }
        if let Ok(mut t) = ts_arc.lock() {
            *t = initial_tunnel_state;
        }
        if enable_tunnel && is_cloudflared_installed() {
            if let Ok(child) = spawn_cloudflared_tunnel(port, pub_arc, ts_arc) {
                cf_child = Some(child);
            }
        }
        guard.running = true;
        guard.port = port;
        guard.local_ip = lan_ip;
        guard.tailscale_ip = tailscale_ip;
        guard.shutdown_tx = Some(shutdown_tx);
        guard.cloudflared_child = cf_child;
        guard.shared = Some(shared);
    }

    Ok(state.current_status())
}

#[tauri::command]
pub fn stop_remote_monitor(state: TauriState<'_, RemoteMonitorState>) -> RemoteMonitorStatus {
    state.shutdown_cleanly();
    state.current_status()
}

#[tauri::command]
pub fn get_remote_monitor_status(state: TauriState<'_, RemoteMonitorState>) -> RemoteMonitorStatus {
    state.current_status()
}

#[tauri::command]
pub fn regenerate_remote_pin(state: TauriState<'_, RemoteMonitorState>) -> RemoteMonitorStatus {
    if let Ok(guard) = state.inner.lock() {
        if let Some(ref shared) = guard.shared {
            if let Ok(mut p) = shared.pin.lock() {
                *p = generate_six_digit_pin();
            }
            if let Ok(mut t) = shared.token.lock() {
                *t = Uuid::new_v4().simple().to_string();
            }
            if let Ok(mut attempts) = shared.pin_attempts.lock() {
                attempts.clear();
            }
        }
    }
    state.current_status()
}

#[tauri::command]
pub fn set_remote_control_enabled(
    state: TauriState<'_, RemoteMonitorState>,
    enabled: bool,
) -> RemoteMonitorStatus {
    state.set_remote_control(enabled);
    state.current_status()
}

#[tauri::command]
pub fn sync_remote_agent_state(
    state: TauriState<'_, RemoteMonitorState>,
    agent_state: String,
    awaiting_plan_title: Option<String>,
) {
    state.sync_agent_state(agent_state, awaiting_plan_title);
}

#[cfg(test)]
mod tests {
    use super::{
        extract_provided_token, is_valid_pin, is_valid_token, parse_trycloudflare_url,
        sanitize_pin, validate_terminate_request,
    };
    use axum::http::{header, HeaderMap, HeaderValue, StatusCode};

    #[test]
    fn validates_pin_and_session_token_with_sanitization() {
        assert_eq!(sanitize_pin("9 7 5 8 2 7"), "975827");
        assert!(is_valid_pin("975827", "9 7 5 8 2 7"));
        assert!(is_valid_pin("482910", " 482-910 "));
        assert!(!is_valid_pin("482910", "48291"));
        assert!(!is_valid_pin("482910", "111111"));
        assert!(!is_valid_pin("482910", "4829101"));

        assert!(is_valid_token("abc123", Some("abc123")));
        assert!(!is_valid_token("abc123", Some("wrong")));
        assert!(!is_valid_token("abc123", None));
        assert!(!is_valid_token("", Some("")));
    }

    #[test]
    fn extracts_token_from_cookie_header_and_query_in_priority_order() {
        let mut h = HeaderMap::new();
        h.insert(
            header::COOKIE,
            HeaderValue::from_static("other=1; aegis_session=cookie_tok; foo=bar"),
        );
        h.insert("x-aegis-token", HeaderValue::from_static("header_tok"));
        assert_eq!(extract_provided_token(&h, Some("query_tok")), Some("cookie_tok"));

        let mut h2 = HeaderMap::new();
        h2.insert("x-aegis-token", HeaderValue::from_static("header_tok"));
        assert_eq!(extract_provided_token(&h2, Some("query_tok")), Some("header_tok"));

        let h3 = HeaderMap::new();
        assert_eq!(extract_provided_token(&h3, Some("query_tok")), Some("query_tok"));
        assert_eq!(extract_provided_token(&h3, None), None);
    }

    #[test]
    fn rejects_terminate_app_when_readonly_or_protected_windows_process() {
        // Read-only mode -> 403
        let readonly_res = validate_terminate_request(false, "notepad.exe", &[1234], 9999);
        assert_eq!(readonly_res.unwrap_err().0, StatusCode::FORBIDDEN);

        // Protected Windows processes -> 403
        assert_eq!(
            validate_terminate_request(true, "svchost.exe", &[888], 9999)
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            validate_terminate_request(true, "explorer.exe", &[1120], 9999)
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );

        // Self PID -> 403
        assert_eq!(
            validate_terminate_request(true, "aegis-pc.exe", &[9999], 9999)
                .unwrap_err()
                .0,
            StatusCode::FORBIDDEN
        );

        // Valid user app -> Ok
        assert!(validate_terminate_request(true, "notepad.exe", &[4520], 9999).is_ok());
    }

    #[test]
    fn parses_trycloudflare_url_from_cloudflared_logs() {
        let log = "2026-12-21T05:00:00Z INF |  https://aegis-swift-fox.trycloudflare.com  |";
        assert_eq!(
            parse_trycloudflare_url(log),
            Some("https://aegis-swift-fox.trycloudflare.com".to_string())
        );
        assert_eq!(parse_trycloudflare_url("no tunnel url here"), None);
    }

    #[test]
    fn pin_lockout_engages_after_repeated_failures() {
        let mut limiter = crate::net_guard::AttemptLimiter::default();
        let t0 = std::time::Instant::now();
        for _ in 0..4 {
            assert!(!limiter.record_failure_at(t0));
        }
        assert!(limiter.record_failure_at(t0));
        assert!(limiter.is_locked_at(t0 + std::time::Duration::from_secs(5)));
        assert!(!is_valid_pin("975827", "000000"));
        assert!(is_valid_pin("975827", "975827"));
    }

    #[test]
    fn remote_control_defaults_to_disabled() {
        let state = super::RemoteMonitorState::default();
        assert!(!state.allow_remote_control.load(std::sync::atomic::Ordering::SeqCst));
    }
}
