//! AegisPC Fleet Monitor (`src-tauri/src/fleet/`)
//! Single-binary Server-Client LAN monitoring & safe Admin control engine.
//! - Exclusive role lock: `Standalone` | `Server` | `Client`
//! - Client-push HTTP heartbeat (no inbound firewall ports needed on client PCs)
//! - UDP LAN Auto-Discovery Beacon (port 19431, never broadcasts Join Code)
//! - Server Watchlist rule engine (GAME / SUSPICIOUS / CUSTOM / BANDWIDTH_HOG)
//! - Client enforces Protected Process Denylist + dual notification (Windows Toast + UI event)

pub mod client;
pub mod crypto;
pub mod server;

use crate::db::DbState;
use crate::i18n::{tr, tr_owned};
use crate::monitor::hardware::{get_hardware_profile_cached, HardwareProfile, StorageDriveProfile};
use crate::preferences::{load_preferences, save_preferences};
use crate::tools::denylist::is_protected_process;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Instant;
use tauri::{AppHandle, State};
use tokio::sync::oneshot;
use uuid::Uuid;

pub const DEFAULT_FLEET_HTTP_PORT: u16 = 19430;
pub const DEFAULT_FLEET_UDP_PORT: u16 = 19431;
pub const FLEET_BEACON_MAGIC: &str = "AEGIS_FLEET_V2";
pub const FLEET_DISCOVER_MAGIC: &str = "AEGIS_FLEET_DISCOVER_V2";
pub const JOIN_CODE_DIGITS: usize = crypto::JOIN_CODE_DIGITS;
pub const NODE_STALE_TIMEOUT_SECS: u64 = 10;
pub const FLEET_HMAC_WINDOW_SECS: i64 = 90;
pub const REJECT_COOLDOWN_SECS: i64 = 60;
pub const EVENT_FLEET_ADMIN_NOTICE: &str = "aegis://fleet-admin-notice";
pub const EVENT_FLEET_NODE_ALERT: &str = "aegis://fleet-node-alert";
pub const PENDING_REQUEST_TTL_SECS: u64 = 120;
const MAX_COMMAND_LOGS: usize = 120;
const MAX_ADMIN_NOTICES: usize = 40;

pub const GAME_KEYWORDS: &[&str] = &[
    "valorant",
    "riotclient",
    "steam",
    "roblox",
    "minecraft",
    "genshin",
    "dota2",
    "cs2",
    "epicgames",
    "gta",
    "pubg",
    "fortnite",
    "leagueclient",
    "bluestacks",
    "ldplayer",
];

pub const SUSPICIOUS_KEYWORDS: &[&str] = &[
    "torrent",
    "qbittorrent",
    "utorrent",
    "cheatengine",
    "ngrok",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FleetRole {
    Standalone,
    Server,
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetProcessLite {
    pub process_name: String,
    pub friendly_name: String,
    pub pids: Vec<u32>,
    pub process_count: usize,
    pub total_ram_mb: f64,
    pub total_cpu_percent: f32,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetNetworkAppLite {
    pub friendly_name: String,
    pub process_name: String,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub session_total_mb: f64,
    pub pids: Vec<u32>,
    pub is_protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetFlag {
    pub kind: String, // "GAME" | "SUSPICIOUS" | "CUSTOM" | "BANDWIDTH_HOG" | "HIGH_LOAD"
    pub app_name: String,
    pub process_name: String,
    pub detail: String,
    pub pids: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetCommand {
    pub id: String,
    pub action_type: String, // terminate_app | focus_boost | flush_dns | clean_temp_safe | set_power_profile | lock_pc | send_notice
    pub target_node_id: String,
    pub process_name: Option<String>,
    pub friendly_name: Option<String>,
    pub pids: Vec<u32>,
    pub reason: String,
    pub admin_name: String,
    pub title: Option<String>,
    pub message: Option<String>,
    pub power_mode: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetActionResult {
    pub command_id: String,
    pub action_type: String,
    pub success: bool,
    pub message: String,
    pub target_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetCommandLog {
    pub id: String,
    pub created_at: String,
    pub node_id: String,
    pub node_name: String,
    pub action_type: String,
    pub target_label: String,
    pub reason: String,
    pub status: String, // "QUEUED" | "DONE" | "FAILED" | "REJECTED"
    pub result_message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetNodeSnapshot {
    pub node_id: String,
    pub display_name: String,
    pub ip_address: String,
    pub status: String, // "ONLINE" | "OFFLINE"
    pub last_seen_at: String,
    pub seconds_since_seen: u64,
    pub health_score: u8,
    pub cpu_percent: u8,
    pub ram_percent: u8,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub disk_free_gb: f64,
    pub disk_free_percent: u8,
    pub download_mbps: f64,
    pub upload_mbps: f64,
    pub highest_temp_c: Option<f32>,
    pub uptime_seconds: u64,
    pub is_admin: bool,
    pub hardware: HardwareProfile,
    pub top_heavy_apps: Vec<FleetProcessLite>,
    pub top_network_apps: Vec<FleetNetworkAppLite>,
    pub active_window_title: Option<String>,
    pub flags: Vec<FleetFlag>,
    pub is_preview: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredFleetServer {
    pub server_id: String,
    pub server_name: String,
    pub ip: String,
    pub port: u16,
    pub node_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetAdminNotice {
    pub id: String,
    pub timestamp: String,
    pub action_type: String,
    pub title: String,
    pub message: String,
    pub admin_name: String,
    pub reason: String,
    pub success: bool,
}

fn escape_xml(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Strips PowerShell / XML metacharacters from remote-controlled display names.
pub fn sanitize_display_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(
                    c,
                    '$' | '`'
                        | '"'
                        | '\''
                        | '@'
                        | '{'
                        | '}'
                        | '('
                        | ')'
                        | ';'
                        | '|'
                        | '&'
                        | '<'
                        | '>'
                        | '\n'
                        | '\r'
                )
        })
        .take(64)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Fleet PC".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn sanitize_toast_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c, '$' | '`' | '@' | '{' | '}' | '<' | '>')
        })
        .take(max_chars)
        .collect::<String>()
        .replace(['\r', '\n'], " ")
}

/// Fires a guaranteed visible Windows 10/11 Action Center Toast Notification even in
/// unsigned, portable, dev, or Administrator builds where `tauri-plugin-notification`
/// can be silently suppressed due to an unregistered AppUserModelID.
#[cfg(target_os = "windows")]
pub(crate) fn show_windows_native_toast(title: String, message: String) {
    std::thread::Builder::new()
        .name("aegis-fleet-toast".to_string())
        .spawn(move || {
            let xml_title = escape_xml(&sanitize_toast_text(&title, 80));
            let xml_msg = escape_xml(&sanitize_toast_text(&message, 240));
            // User-controlled text is passed only through environment variables.
            // The script itself is a constant literal here-string, never expandable.
            const TOAST_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null
[Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime] | Out-Null
$title = [Environment]::GetEnvironmentVariable('AEGIS_TOAST_TITLE')
$msg = [Environment]::GetEnvironmentVariable('AEGIS_TOAST_MESSAGE')
$xmlStr = @'
<toast duration="short">
  <visual>
    <binding template="ToastGeneric">
      <text>__TITLE__</text>
      <text>__MESSAGE__</text>
    </binding>
  </visual>
  <audio src="ms-winsoundevent:Notification.Default" />
</toast>
'@
$xmlStr = $xmlStr.Replace('__TITLE__', $title).Replace('__MESSAGE__', $msg)
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml($xmlStr)
$toast = New-Object Windows.UI.Notifications.ToastNotification $xml
$appId = '{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe'
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier($appId).Show($toast)
"#;
            let _ = crate::monitor::hidden_command("powershell")
                .env("AEGIS_TOAST_TITLE", xml_title)
                .env("AEGIS_TOAST_MESSAGE", xml_msg)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    TOAST_SCRIPT,
                ])
                .output();
        })
        .ok();
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn show_windows_native_toast(_title: String, _message: String) {}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingJoinRequest {
    pub request_id: String,
    pub client_id: String,
    pub display_name: String,
    pub ip_address: String,
    pub device_model: String,
    pub os_name: String,
    pub is_admin: bool,
    pub requested_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetNodeAlert {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub message: String,
    pub node_name: String,
    pub ip_address: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PendingJoinDecision {
    Pending,
    Approved(String),
    Rejected,
}

pub(crate) struct StoredPendingJoin {
    pub info: PendingJoinRequest,
    pub hardware: HardwareProfile,
    pub created_at: Instant,
    pub decision: PendingJoinDecision,
    pub session_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedFleetClient {
    pub key: String,
    pub label: String,
    pub reason: String,
    pub blocked_at: String,
    pub expires_at_unix: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetStatusSnapshot {
    pub role: FleetRole,
    pub server_running: bool,
    pub server_id: Option<String>,
    pub server_name: Option<String>,
    pub server_ip: Option<String>,
    pub server_port: u16,
    pub join_code: Option<String>,
    pub auto_rotate_join_code: bool,
    pub preview_mode: bool,
    pub watchlist: Vec<String>,
    pub nodes: Vec<FleetNodeSnapshot>,
    pub pending_requests: Vec<PendingJoinRequest>,
    pub blocked_clients: Vec<BlockedFleetClient>,
    pub command_logs: Vec<FleetCommandLog>,
    pub client_connected: bool,
    pub client_waiting_approval: bool,
    pub client_server_name: Option<String>,
    pub client_server_url: Option<String>,
    pub client_display_name: Option<String>,
    pub client_last_heartbeat_at: Option<String>,
    pub client_error: Option<String>,
    pub client_admin_notices: Vec<FleetAdminNotice>,
    pub local_hardware: Option<HardwareProfile>,
}

pub(crate) struct RegisteredNode {
    pub token: String,
    pub snapshot: FleetNodeSnapshot,
    pub last_seen_instant: Instant,
    pub stale_alerted: bool,
    pub pending_commands: VecDeque<FleetCommand>,
}

pub(crate) struct ServerRuntime {
    pub server_id: String,
    pub server_name: String,
    pub server_ip: String,
    pub port: u16,
    pub join_code: String,
    pub join_salt: String,
    pub join_key_hex: String,
    pub auto_rotate_join_code: bool,
    pub nodes: HashMap<String, RegisteredNode>,
    pub pending_requests: HashMap<String, StoredPendingJoin>,
    pub blocked_clients: HashMap<String, BlockedFleetClient>,
    pub join_attempts: HashMap<String, crate::net_guard::AttemptLimiter>,
    pub shutdown_tx: Option<oneshot::Sender<()>>,
    pub beacon_stop: Arc<AtomicBool>,
}

impl ServerRuntime {
    pub fn rotate_join_secret(&mut self) {
        self.join_code = generate_join_code();
        self.join_salt = crypto::random_salt_hex();
        self.join_key_hex = crypto::join_key_hex(&normalize_join_code(&self.join_code), &self.join_salt)
            .unwrap_or_default();
    }
}

pub(crate) struct ClientRuntime {
    pub server_url: String,
    pub server_name: String,
    pub client_id: String,
    pub display_name: String,
    pub client_token: String,
    pub stop_flag: Arc<AtomicBool>,
    pub last_heartbeat_at: Option<String>,
    pub last_error: Option<String>,
    pub connected: bool,
    pub waiting_approval: bool,
}

pub(crate) struct FleetInner {
    pub role: FleetRole,
    pub server: Option<ServerRuntime>,
    pub client: Option<ClientRuntime>,
    pub preview_mode: bool,
    pub preview_nodes: Vec<FleetNodeSnapshot>,
    pub watchlist: Vec<String>,
    pub command_logs: VecDeque<FleetCommandLog>,
    pub client_admin_notices: VecDeque<FleetAdminNotice>,
}

#[derive(Clone)]
pub struct FleetState {
    pub(crate) inner: Arc<Mutex<FleetInner>>,
}

impl Default for FleetState {
    fn default() -> Self {
        let prefs = load_preferences();
        Self {
            inner: Arc::new(Mutex::new(FleetInner {
                role: FleetRole::Standalone,
                server: None,
                client: None,
                preview_mode: false,
                preview_nodes: Vec::new(),
                watchlist: prefs.fleet_watchlist,
                command_logs: VecDeque::with_capacity(MAX_COMMAND_LOGS),
                client_admin_notices: VecDeque::with_capacity(MAX_ADMIN_NOTICES),
            })),
        }
    }
}

pub fn generate_join_code() -> String {
    crypto::generate_join_code_v2()
}

pub fn normalize_join_code(raw: &str) -> String {
    raw.chars().filter(|c| c.is_ascii_digit()).collect()
}

pub fn constant_time_str_eq(a: &str, b: &str) -> bool {
    crate::net_guard::constant_time_str_eq(a, b)
}

pub fn validate_join_code(expected: &str, provided: &str) -> bool {
    let exp = normalize_join_code(expected);
    let got = normalize_join_code(provided);
    crate::net_guard::constant_time_digit_eq(&exp, &got, JOIN_CODE_DIGITS)
}

/// Computes lowercase hex HMAC-SHA256 over `"<timestamp_secs>.<body>"` using the per-client session token.
pub fn sign_fleet_payload(token: &str, timestamp_secs: i64, body: &[u8]) -> String {
    use ring::hmac;
    let key = hmac::Key::new(hmac::HMAC_SHA256, token.as_bytes());
    let mut ctx = hmac::Context::with_key(&key);
    ctx.update(timestamp_secs.to_string().as_bytes());
    ctx.update(b".");
    ctx.update(body);
    hex::encode(ctx.sign().as_ref())
}

/// Verifies both the anti-replay timestamp window (`±90s`) and constant-time HMAC-SHA256 signature.
pub fn verify_fleet_signature(
    token: &str,
    ts_header: &str,
    sig_header: &str,
    body: &[u8],
    now_unix: i64,
) -> bool {
    if token.is_empty() || ts_header.is_empty() || sig_header.is_empty() {
        return false;
    }
    let Ok(ts) = ts_header.trim().parse::<i64>() else {
        return false;
    };
    if (now_unix - ts).abs() > FLEET_HMAC_WINDOW_SECS {
        return false;
    }
    let expected = sign_fleet_payload(token, ts, body);
    constant_time_str_eq(&expected, sig_header.trim().to_ascii_lowercase().as_str())
}

pub fn is_client_blocked(
    blocked: &HashMap<String, BlockedFleetClient>,
    client_id: &str,
    ip_address: &str,
    now_unix: i64,
) -> bool {
    for key in [client_id, ip_address] {
        if let Some(entry) = blocked.get(key) {
            match entry.expires_at_unix {
                None => return true,
                Some(exp) if exp > now_unix => return true,
                _ => {}
            }
        }
    }
    false
}

/// Mutual exclusion lock check before starting Fleet Server.
pub fn ensure_can_start_server(role: FleetRole) -> Result<(), String> {
    if role == FleetRole::Client {
        return Err(tr(
            "Disconnect from Fleet Server first before starting Server mode.",
            "Putuskan koneksi dari Fleet Server terlebih dahulu sebelum memulai mode Server.",
        )
        .to_string());
    }
    Ok(())
}

/// Mutual exclusion lock check before connecting as Fleet Client.
pub fn ensure_can_connect_client(role: FleetRole) -> Result<(), String> {
    if role == FleetRole::Server {
        return Err(tr(
            "Stop Fleet Server first before connecting as Client.",
            "Hentikan Fleet Server terlebih dahulu sebelum terhubung sebagai Client.",
        )
        .to_string());
    }
    Ok(())
}

pub fn is_node_stale(elapsed_secs: u64) -> bool {
    elapsed_secs > NODE_STALE_TIMEOUT_SECS
}

/// Rule-based non-AI watchdog flagging games, suspicious/custom keywords, bandwidth hogs, and high load.
pub fn analyze_node_flags(
    heavy_apps: &[FleetProcessLite],
    net_apps: &[FleetNetworkAppLite],
    ram_percent: u8,
    watchlist: &[String],
) -> Vec<FleetFlag> {
    let mut flags: Vec<FleetFlag> = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();

    for app in heavy_apps {
        let haystack = format!(
            "{} {}",
            app.process_name.to_ascii_lowercase(),
            app.friendly_name.to_ascii_lowercase()
        );

        let is_game = GAME_KEYWORDS.iter().any(|kw| haystack.contains(kw));
        let is_susp = SUSPICIOUS_KEYWORDS.iter().any(|kw| haystack.contains(kw));
        let custom_match = watchlist
            .iter()
            .map(|w| w.trim().to_ascii_lowercase())
            .find(|w| !w.is_empty() && haystack.contains(w));

        if is_game {
            let key = format!("GAME:{}", app.process_name.to_ascii_lowercase());
            if seen_keys.insert(key) {
                flags.push(FleetFlag {
                    kind: "GAME".to_string(),
                    app_name: app.friendly_name.clone(),
                    process_name: app.process_name.clone(),
                    detail: format!("Game • {:.0} MB", app.total_ram_mb),
                    pids: app.pids.clone(),
                });
            }
        } else if is_susp || custom_match.is_some() {
            let kind = if is_susp { "SUSPICIOUS" } else { "CUSTOM" };
            let key = format!("{kind}:{}", app.process_name.to_ascii_lowercase());
            if seen_keys.insert(key) {
                flags.push(FleetFlag {
                    kind: kind.to_string(),
                    app_name: app.friendly_name.clone(),
                    process_name: app.process_name.clone(),
                    detail: format!("{:.0} MB • {:.0}% CPU", app.total_ram_mb, app.total_cpu_percent),
                    pids: app.pids.clone(),
                });
            }
        } else if app.total_cpu_percent >= 65.0 && !app.is_protected {
            let key = format!("CPU:{}", app.process_name.to_ascii_lowercase());
            if seen_keys.insert(key) {
                flags.push(FleetFlag {
                    kind: "HIGH_LOAD".to_string(),
                    app_name: app.friendly_name.clone(),
                    process_name: app.process_name.clone(),
                    detail: format!("CPU {:.0}%", app.total_cpu_percent),
                    pids: app.pids.clone(),
                });
            }
        }
    }

    for net in net_apps {
        let total = net.download_mbps + net.upload_mbps;
        if total >= 15.0 {
            let key = format!("NET:{}", net.process_name.to_ascii_lowercase());
            if seen_keys.insert(key) {
                flags.push(FleetFlag {
                    kind: "BANDWIDTH_HOG".to_string(),
                    app_name: net.friendly_name.clone(),
                    process_name: net.process_name.clone(),
                    detail: format!("↓ {:.1} Mbps", net.download_mbps),
                    pids: net.pids.clone(),
                });
            }
        }
    }

    if ram_percent >= 88 {
        flags.push(FleetFlag {
            kind: "HIGH_LOAD".to_string(),
            app_name: "RAM".to_string(),
            process_name: String::new(),
            detail: format!("RAM {ram_percent}%"),
            pids: Vec::new(),
        });
    }

    flags
}

/// Validates a remote terminate command strictly on the Client side.
pub fn validate_remote_terminate(
    process_name: &str,
    pids: &[u32],
    self_pid: u32,
) -> Result<(), String> {
    if is_protected_process(process_name) {
        return Err(tr(
            "Protected Windows system process cannot be terminated remotely.",
            "Process vital Windows dilindungi dan tidak dapat dihentikan dari jarak jauh.",
        )
        .to_string());
    }
    if pids.iter().any(|&p| p <= 4 || p == self_pid) && pids.len() == 1 {
        return Err(tr(
            "System or AegisPC process PID is protected.",
            "PID sistem atau AegisPC dilindungi.",
        )
        .to_string());
    }
    Ok(())
}

/// Generates 12 realistic virtual studio/lab nodes for testing & judge preview.
pub fn build_preview_nodes(watchlist: &[String]) -> Vec<FleetNodeSnapshot> {
    let specs: Vec<(&str, &str, &str, u8, u8, f64, f64, f64, &str, &str, f64, f64)> = vec![
        ("PC-STUDIO-01", "192.168.10.11", "i7-13700K • 32 GB • RTX 4070", 28, 54, 17.3, 32.0, 210.0, "Adobe Premiere Pro", "Adobe Premiere Pro.exe", 4.2, 0.8),
        ("PC-STUDIO-02", "192.168.10.12", "i5-12400 • 16 GB • RTX 3060", 42, 68, 10.9, 16.0, 118.0, "Figma Desktop", "Figma.exe", 2.1, 0.4),
        ("PC-STUDIO-03", "192.168.10.13", "Ryzen 5 5600 • 16 GB • RX 6600", 63, 74, 11.8, 16.0, 94.0, "Roblox", "RobloxPlayerBeta.exe", 6.8, 1.1),
        ("PC-STUDIO-04", "192.168.10.14", "i5-12400 • 16 GB • RTX 3060", 35, 91, 14.6, 16.0, 62.0, "Google Chrome", "chrome.exe", 3.4, 0.5),
        ("PC-STUDIO-05", "192.168.10.15", "i3-12100 • 8 GB • Intel UHD 730", 19, 49, 3.9, 8.0, 88.0, "Visual Studio Code", "Code.exe", 1.2, 0.3),
        ("PC-STUDIO-06", "192.168.10.16", "Ryzen 7 5800X • 32 GB • RTX 3070", 51, 61, 19.5, 32.0, 340.0, "Blender", "blender.exe", 0.9, 0.2),
        ("PC-STUDIO-07", "192.168.10.17", "i5-11400 • 16 GB • GTX 1660", 24, 52, 8.3, 16.0, 144.0, "Steam", "steam.exe", 38.4, 1.8),
        ("PC-STUDIO-08", "192.168.10.18", "i3-10100 • 8 GB • Intel UHD 630", 14, 45, 3.6, 8.0, 75.0, "Microsoft Edge", "msedge.exe", 1.7, 0.4),
        ("PC-STUDIO-09", "192.168.10.19", "i5-13400 • 16 GB • RTX 3050", 31, 58, 9.3, 16.0, 160.0, "Discord", "Discord.exe", 2.9, 1.4),
        ("PC-STUDIO-10", "192.168.10.20", "Ryzen 5 4600G • 16 GB • Radeon", 22, 41, 6.6, 16.0, 130.0, "Obsidian", "Obsidian.exe", 0.5, 0.1),
        ("PC-STUDIO-11", "192.168.10.21", "i5-12400 • 16 GB • RTX 3060", 72, 79, 12.6, 16.0, 48.0, "qBittorrent", "qbittorrent.exe", 19.2, 8.4),
        ("PC-STUDIO-12", "192.168.10.22", "i3-12100 • 8 GB • Intel UHD 730", 0, 0, 0.0, 8.0, 102.0, "explorer.exe", "explorer.exe", 0.0, 0.0),
    ];

    let now_str = Local::now().format("%H:%M:%S").to_string();
    specs
        .into_iter()
        .enumerate()
        .map(
            |(idx, (name, ip, short_spec, cpu, ram_pct, ram_used, ram_total, disk_free, top_name, top_proc, dl, ul))| {
                let offline = idx == 11;
                let parts: Vec<&str> = short_spec.split(" • ").collect();
                let cpu_model = parts.first().copied().unwrap_or("Intel Core").to_string();
                let gpu_name = parts.get(2).copied().unwrap_or("Integrated GPU").to_string();
                let heavy = if offline {
                    Vec::new()
                } else {
                    vec![
                        FleetProcessLite {
                            process_name: top_proc.to_string(),
                            friendly_name: top_name.to_string(),
                            pids: vec![4100 + idx as u32 * 10, 4101 + idx as u32 * 10],
                            process_count: if top_proc == "chrome.exe" { 18 } else { 2 },
                            total_ram_mb: if top_proc == "chrome.exe" { 3120.0 } else { 1420.0 + idx as f64 * 90.0 },
                            total_cpu_percent: cpu as f32 * 0.65,
                            is_protected: is_protected_process(top_proc),
                        },
                        FleetProcessLite {
                            process_name: "explorer.exe".to_string(),
                            friendly_name: "Windows Explorer".to_string(),
                            pids: vec![1200],
                            process_count: 1,
                            total_ram_mb: 168.0,
                            total_cpu_percent: 1.5,
                            is_protected: true,
                        },
                    ]
                };
                let net_apps = if offline {
                    Vec::new()
                } else {
                    vec![FleetNetworkAppLite {
                        friendly_name: top_name.to_string(),
                        process_name: top_proc.to_string(),
                        download_mbps: dl,
                        upload_mbps: ul,
                        session_total_mb: (dl * 42.5).round(),
                        pids: vec![4100 + idx as u32 * 10],
                        is_protected: is_protected_process(top_proc),
                    }]
                };
                let flags = if offline {
                    Vec::new()
                } else {
                    analyze_node_flags(&heavy, &net_apps, ram_pct, watchlist)
                };
                let health = if offline {
                    0
                } else {
                    (100i32 - (ram_pct as i32 / 3) - (cpu as i32 / 4) - (flags.len() as i32 * 8))
                        .clamp(28, 98) as u8
                };

                FleetNodeSnapshot {
                    node_id: format!("preview-node-{:02}", idx + 1),
                    display_name: name.to_string(),
                    ip_address: ip.to_string(),
                    status: if offline { "OFFLINE" } else { "ONLINE" }.to_string(),
                    last_seen_at: now_str.clone(),
                    seconds_since_seen: if offline { 185 } else { 1 },
                    health_score: health,
                    cpu_percent: cpu,
                    ram_percent: ram_pct,
                    ram_used_gb: ram_used,
                    ram_total_gb: ram_total,
                    disk_free_gb: disk_free,
                    disk_free_percent: ((disk_free / 512.0) * 100.0).clamp(5.0, 95.0) as u8,
                    download_mbps: dl,
                    upload_mbps: ul,
                    highest_temp_c: if offline { None } else { Some(54.0 + (cpu as f32 * 0.32)) },
                    uptime_seconds: if offline { 0 } else { 12_400 + idx as u64 * 1800 },
                    is_admin: idx % 3 != 1,
                    hardware: HardwareProfile {
                        computer_name: name.to_string(),
                        os_name: "Windows 11 Pro".to_string(),
                        os_build: "22631".to_string(),
                        manufacturer: if idx % 2 == 0 { "ASUS" } else { "Lenovo" }.to_string(),
                        model: if idx % 2 == 0 { "VivoBook Pro" } else { "ThinkCentre M70q" }.to_string(),
                        cpu_model,
                        cpu_physical_cores: if ram_total >= 32.0 { 8 } else if ram_total >= 16.0 { 6 } else { 4 },
                        cpu_logical_cores: if ram_total >= 32.0 { 16 } else if ram_total >= 16.0 { 12 } else { 8 },
                        cpu_base_mhz: 2600,
                        ram_total_gb: ram_total,
                        ram_type: if ram_total >= 32.0 { "DDR5" } else { "DDR4" }.to_string(),
                        ram_speed_mhz: Some(if ram_total >= 32.0 { 4800 } else { 3200 }),
                        ram_summary: format!("{:.0} GB {}", ram_total, if ram_total >= 32.0 { "DDR5 4800 MHz" } else { "DDR4 3200 MHz" }),
                        gpu_name,
                        gpu_vram_gb: if short_spec.contains("RTX") || short_spec.contains("RX") { Some(8.0) } else { None },
                        storage_drives: vec![StorageDriveProfile {
                            mount: "C:".to_string(),
                            model: "NVMe SSD 512GB".to_string(),
                            kind: "NVMe".to_string(),
                            total_gb: 512.0,
                            free_gb: disk_free,
                            ..Default::default()
                        }],
                        local_ipv4: Some(ip.to_string()),
                        is_admin: idx % 3 != 1,
                        motherboard: if idx % 2 == 0 {
                            "ASUSTeK PRIME B660M-A"
                        } else {
                            "LENOVO 31A2"
                        }
                        .to_string(),
                        bios_version: "1.24.0".to_string(),
                        architecture: "64-bit".to_string(),
                        ram_slots_used: Some(if ram_total >= 16.0 { 2 } else { 1 }),
                        default_gateway: Some("192.168.10.1".to_string()),
                        dns_servers: vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()],
                        network_adapters: vec![crate::monitor::hardware::NetworkAdapterProfile {
                            name: if idx % 3 == 0 { "Wi-Fi" } else { "Ethernet" }.to_string(),
                            description: if idx % 3 == 0 {
                                "Intel(R) Wi-Fi 6 AX201"
                            } else {
                                "Intel(R) Ethernet Connection I219-LM"
                            }
                            .to_string(),
                            kind: if idx % 3 == 0 { "Wi-Fi" } else { "Ethernet" }.to_string(),
                            ipv4: Some(ip.to_string()),
                            subnet_mask: Some("255.255.255.0".to_string()),
                            gateway: Some("192.168.10.1".to_string()),
                            mac_address: Some(format!("A4:BB:6D:12:34:{:02X}", idx + 10)),
                            link_speed_mbps: Some(if idx % 3 == 0 { 866 } else { 1000 }),
                            dns_servers: vec!["1.1.1.1".to_string(), "8.8.8.8".to_string()],
                            is_up: !offline,
                        }],
                        ..Default::default()
                    },
                    top_heavy_apps: heavy,
                    top_network_apps: net_apps,
                    active_window_title: if offline { None } else { Some(top_name.to_string()) },
                    flags,
                    is_preview: true,
                }
            },
        )
        .collect()
}

impl FleetState {
    pub fn shutdown_cleanly(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(mut srv) = guard.server.take() {
                srv.beacon_stop.store(true, Ordering::SeqCst);
                if let Some(tx) = srv.shutdown_tx.take() {
                    let _ = tx.send(());
                }
            }
            if let Some(cli) = guard.client.take() {
                cli.stop_flag.store(true, Ordering::SeqCst);
            }
            guard.role = FleetRole::Standalone;
        }
    }

    pub fn push_command_log(&self, db: Option<&DbState>, entry: FleetCommandLog) {
        if let Some(db_state) = db {
            let _ = db_state.insert_fleet_command_log(
                &entry.id,
                &entry.node_id,
                &entry.node_name,
                &entry.action_type,
                &entry.target_label,
                &entry.reason,
                &entry.status,
                &entry.result_message,
            );
        }
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(existing) = guard.command_logs.iter_mut().find(|l| l.id == entry.id) {
                existing.status = entry.status;
                existing.result_message = entry.result_message;
                return;
            }
            guard.command_logs.push_front(entry);
            while guard.command_logs.len() > MAX_COMMAND_LOGS {
                guard.command_logs.pop_back();
            }
        }
    }

    pub fn dispatch_command_internal(
        &self,
        db: Option<&DbState>,
        target_node_id: &str,
        action_type: &str,
        process_name: Option<String>,
        friendly_name: Option<String>,
        pids: Option<Vec<u32>>,
        reason: Option<String>,
        title: Option<String>,
        message: Option<String>,
        power_mode: Option<String>,
    ) -> Result<String, String> {
        let reason_text = reason.unwrap_or_else(|| {
            tr("AI Fleet Advisor action", "Tindakan AI Fleet Advisor").to_string()
        });
        let cmd_id = format!("fcmd-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let now = Local::now().format("%H:%M:%S").to_string();

        let mut preview_handled = false;
        let mut queued_name = String::new();
        let target_label = friendly_name
            .clone()
            .or_else(|| process_name.clone())
            .or_else(|| title.clone())
            .unwrap_or_else(|| action_type.to_string());

        if let Ok(mut guard) = self.inner.lock() {
            let admin_name = guard
                .server
                .as_ref()
                .map(|s| s.server_name.clone())
                .unwrap_or_else(|| "Admin".to_string());

            if let Some(pnode) = guard
                .preview_nodes
                .iter_mut()
                .find(|n| n.node_id == target_node_id)
            {
                queued_name = pnode.display_name.clone();
                if action_type == "terminate_app" {
                    let proc_n = process_name.clone().unwrap_or_default();
                    if is_protected_process(&proc_n) {
                        return Err(tr(
                            "Protected Windows system process cannot be terminated.",
                            "Process vital Windows dilindungi dan tidak dapat dihentikan.",
                        )
                        .to_string());
                    }
                    pnode.top_heavy_apps.retain(|a| a.process_name != proc_n);
                    pnode.top_network_apps.retain(|a| a.process_name != proc_n);
                    pnode.flags.retain(|f| f.process_name != proc_n);
                } else if action_type == "focus_boost" {
                    pnode.ram_percent = pnode.ram_percent.saturating_sub(14).max(24);
                }
                preview_handled = true;
            } else if let Some(ref mut srv) = guard.server {
                if let Some(node) = srv.nodes.get_mut(target_node_id) {
                    queued_name = node.snapshot.display_name.clone();
                    let cmd = FleetCommand {
                        id: cmd_id.clone(),
                        action_type: action_type.to_string(),
                        target_node_id: target_node_id.to_string(),
                        process_name,
                        friendly_name,
                        pids: pids.unwrap_or_default(),
                        reason: reason_text.clone(),
                        admin_name,
                        title,
                        message,
                        power_mode,
                        created_at: now.clone(),
                    };
                    node.pending_commands.push_back(cmd);
                } else {
                    return Err(tr(
                        "Target PC not found in Fleet.",
                        "PC target tidak ditemukan di Fleet.",
                    )
                    .to_string());
                }
            } else {
                return Err(tr("Fleet Server is not running.", "Fleet Server belum aktif.").to_string());
            }
        }

        let status = if preview_handled { "DONE" } else { "QUEUED" };
        let msg = if preview_handled {
            tr_owned(
                format!("[Preview] {action_type} simulated on {queued_name}."),
                format!("[Preview] {action_type} disimulasikan di {queued_name}."),
            )
        } else {
            tr_owned(
                format!("Queued {action_type} for {queued_name} (next heartbeat <= 3s)."),
                format!("Mengantrekan {action_type} untuk {queued_name} (heartbeat <= 3 dtk)."),
            )
        };

        self.push_command_log(
            db,
            FleetCommandLog {
                id: cmd_id,
                created_at: now,
                node_id: target_node_id.to_string(),
                node_name: queued_name,
                action_type: action_type.to_string(),
                target_label,
                reason: reason_text,
                status: status.to_string(),
                result_message: msg.clone(),
            },
        );
        Ok(msg)
    }

    pub fn snapshot(&self) -> FleetStatusSnapshot {
        let Ok(mut guard) = self.inner.lock() else {
            return FleetStatusSnapshot {
                role: FleetRole::Standalone,
                server_running: false,
                server_id: None,
                server_name: None,
                server_ip: None,
                server_port: DEFAULT_FLEET_HTTP_PORT,
                join_code: None,
                auto_rotate_join_code: true,
                preview_mode: false,
                watchlist: Vec::new(),
                nodes: Vec::new(),
                pending_requests: Vec::new(),
                blocked_clients: Vec::new(),
                command_logs: Vec::new(),
                client_connected: false,
                client_waiting_approval: false,
                client_server_name: None,
                client_server_url: None,
                client_display_name: None,
                client_last_heartbeat_at: None,
                client_error: None,
                client_admin_notices: Vec::new(),
                local_hardware: None,
            };
        };

        let mut nodes: Vec<FleetNodeSnapshot> = Vec::new();
        let mut pending_requests: Vec<PendingJoinRequest> = Vec::new();
        let mut blocked_clients: Vec<BlockedFleetClient> = Vec::new();
        let now_unix = chrono::Utc::now().timestamp();
        let (
            server_running,
            server_id,
            server_name,
            server_ip,
            server_port,
            join_code,
            auto_rotate_join_code,
        ) = if let Some(ref mut srv) = guard.server {
            srv.pending_requests
                .retain(|_, r| r.created_at.elapsed().as_secs() < PENDING_REQUEST_TTL_SECS);
            srv.blocked_clients
                .retain(|_, b| b.expires_at_unix.map(|exp| exp > now_unix).unwrap_or(true));
            blocked_clients = srv.blocked_clients.values().cloned().collect();
            for req in srv.pending_requests.values() {
                if req.decision == PendingJoinDecision::Pending {
                    pending_requests.push(req.info.clone());
                }
            }
            pending_requests.sort_by(|a, b| b.requested_at.cmp(&a.requested_at));
            for reg in srv.nodes.values_mut() {
                let secs = reg.last_seen_instant.elapsed().as_secs();
                reg.snapshot.seconds_since_seen = secs;
                if is_node_stale(secs) {
                    reg.snapshot.status = "OFFLINE".to_string();
                }
                nodes.push(reg.snapshot.clone());
            }
            (
                true,
                Some(srv.server_id.clone()),
                Some(srv.server_name.clone()),
                Some(srv.server_ip.clone()),
                srv.port,
                Some(srv.join_code.clone()),
                srv.auto_rotate_join_code,
            )
        } else {
            (false, None, None, None, DEFAULT_FLEET_HTTP_PORT, None, true)
        };

        if guard.preview_mode {
            for p in &guard.preview_nodes {
                nodes.push(p.clone());
            }
        }

        nodes.sort_by(|a, b| {
            let a_on = a.status == "ONLINE";
            let b_on = b.status == "ONLINE";
            b_on.cmp(&a_on)
                .then_with(|| b.flags.len().cmp(&a.flags.len()))
                .then_with(|| a.display_name.cmp(&b.display_name))
        });

        let (cli_conn, cli_wait, cli_srv_name, cli_srv_url, cli_disp, cli_hb, cli_err) =
            if let Some(ref cli) = guard.client {
                (
                    cli.connected,
                    cli.waiting_approval,
                    Some(cli.server_name.clone()),
                    Some(cli.server_url.clone()),
                    Some(cli.display_name.clone()),
                    cli.last_heartbeat_at.clone(),
                    cli.last_error.clone(),
                )
            } else {
                (false, false, None, None, None, None, None)
            };

        FleetStatusSnapshot {
            role: guard.role,
            server_running,
            server_id,
            server_name,
            server_ip,
            server_port,
            join_code,
            auto_rotate_join_code,
            preview_mode: guard.preview_mode,
            watchlist: guard.watchlist.clone(),
            nodes,
            pending_requests,
            blocked_clients,
            command_logs: guard.command_logs.iter().cloned().collect(),
            client_connected: cli_conn,
            client_waiting_approval: cli_wait,
            client_server_name: cli_srv_name,
            client_server_url: cli_srv_url,
            client_display_name: cli_disp,
            client_last_heartbeat_at: cli_hb,
            client_error: cli_err,
            client_admin_notices: guard.client_admin_notices.iter().cloned().collect(),
            local_hardware: Some(get_hardware_profile_cached()),
        }
    }
}

// ---------------------------------------------------------------------------
// Tauri Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_fleet_status(fleet: State<'_, FleetState>) -> FleetStatusSnapshot {
    fleet.snapshot()
}

#[tauri::command]
pub async fn start_fleet_server(
    app: AppHandle,
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    server_name: Option<String>,
    port: Option<u16>,
) -> Result<FleetStatusSnapshot, String> {
    server::start_server_impl(
        app,
        fleet.inner().clone(),
        db.inner().clone(),
        server_name,
        port,
    )
    .await?;
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn stop_fleet_server(fleet: State<'_, FleetState>) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(mut srv) = guard.server.take() {
            srv.beacon_stop.store(true, Ordering::SeqCst);
            if let Some(tx) = srv.shutdown_tx.take() {
                let _ = tx.send(());
            }
        }
        guard.preview_mode = false;
        guard.preview_nodes.clear();
        if guard.role == FleetRole::Server {
            guard.role = FleetRole::Standalone;
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn regenerate_fleet_join_code(fleet: State<'_, FleetState>) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            srv.rotate_join_secret();
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn set_fleet_preview_mode(
    fleet: State<'_, FleetState>,
    enabled: bool,
) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        guard.preview_mode = enabled;
        if enabled {
            let wl = guard.watchlist.clone();
            guard.preview_nodes = build_preview_nodes(&wl);
        } else {
            guard.preview_nodes.clear();
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn update_fleet_watchlist(
    fleet: State<'_, FleetState>,
    keywords: Vec<String>,
) -> Result<FleetStatusSnapshot, String> {
    let cleaned: Vec<String> = keywords
        .into_iter()
        .map(|k| k.trim().to_ascii_lowercase())
        .filter(|k| !k.is_empty() && k.len() <= 48)
        .collect();

    let mut prefs = load_preferences();
    prefs.fleet_watchlist = cleaned.clone();
    let _ = save_preferences(&prefs);

    if let Ok(mut guard) = fleet.inner.lock() {
        guard.watchlist = cleaned.clone();
        if let Some(ref mut srv) = guard.server {
            for reg in srv.nodes.values_mut() {
                reg.snapshot.flags = analyze_node_flags(
                    &reg.snapshot.top_heavy_apps,
                    &reg.snapshot.top_network_apps,
                    reg.snapshot.ram_percent,
                    &cleaned,
                );
            }
        }
        if guard.preview_mode {
            for p in &mut guard.preview_nodes {
                if p.status == "ONLINE" {
                    p.flags = analyze_node_flags(
                        &p.top_heavy_apps,
                        &p.top_network_apps,
                        p.ram_percent,
                        &cleaned,
                    );
                }
            }
        }
    }
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn remove_fleet_node(fleet: State<'_, FleetState>, node_id: String) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            srv.nodes.remove(&node_id);
        }
        guard.preview_nodes.retain(|n| n.node_id != node_id);
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn dispatch_fleet_command(
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    target_node_id: String,
    action_type: String,
    process_name: Option<String>,
    friendly_name: Option<String>,
    pids: Option<Vec<u32>>,
    reason: Option<String>,
    title: Option<String>,
    message: Option<String>,
    power_mode: Option<String>,
) -> Result<FleetStatusSnapshot, String> {
    let reason_text = reason
        .unwrap_or_else(|| tr("Admin maintenance action", "Tindakan perawatan Admin").to_string());
    let cmd_id = format!("fcmd-{}", &Uuid::new_v4().simple().to_string()[..10]);
    let now = Local::now().format("%H:%M:%S").to_string();

    let mut preview_handled = false;
    let mut queued_name = String::new();
    let target_label = friendly_name
        .clone()
        .or_else(|| process_name.clone())
        .or_else(|| title.clone())
        .unwrap_or_else(|| action_type.clone());

    if let Ok(mut guard) = fleet.inner.lock() {
        let admin_name = guard
            .server
            .as_ref()
            .map(|s| s.server_name.clone())
            .unwrap_or_else(|| "Admin".to_string());

        // Handle virtual 12-PC preview node immediately for realistic demo
        if let Some(pnode) = guard.preview_nodes.iter_mut().find(|n| n.node_id == target_node_id) {
            queued_name = pnode.display_name.clone();
            if action_type == "terminate_app" {
                let proc_n = process_name.clone().unwrap_or_default();
                if is_protected_process(&proc_n) {
                    return Err(tr(
                        "Protected Windows system process cannot be terminated.",
                        "Process vital Windows dilindungi dan tidak dapat dihentikan.",
                    )
                    .to_string());
                }
                pnode.top_heavy_apps.retain(|a| a.process_name != proc_n);
                pnode.top_network_apps.retain(|a| a.process_name != proc_n);
                pnode.flags.retain(|f| f.process_name != proc_n);
            } else if action_type == "focus_boost" {
                pnode.ram_percent = pnode.ram_percent.saturating_sub(14).max(24);
            }
            preview_handled = true;
        } else if let Some(ref mut srv) = guard.server {
            if let Some(node) = srv.nodes.get_mut(&target_node_id) {
                queued_name = node.snapshot.display_name.clone();
                let cmd = FleetCommand {
                    id: cmd_id.clone(),
                    action_type: action_type.clone(),
                    target_node_id: target_node_id.clone(),
                    process_name: process_name.clone(),
                    friendly_name: friendly_name.clone(),
                    pids: pids.unwrap_or_default(),
                    reason: reason_text.clone(),
                    admin_name,
                    title,
                    message,
                    power_mode,
                    created_at: now.clone(),
                };
                node.pending_commands.push_back(cmd);
            } else {
                return Err(tr("Target PC not found in Fleet.", "PC target tidak ditemukan di Fleet.").to_string());
            }
        } else {
            return Err(tr("Fleet Server is not running.", "Fleet Server belum aktif.").to_string());
        }
    }

    let status = if preview_handled { "DONE" } else { "QUEUED" };
    let msg = if preview_handled {
        tr_owned(
            format!("[Preview] {action_type} simulated on {queued_name}."),
            format!("[Preview] {action_type} disimulasikan di {queued_name}."),
        )
    } else {
        tr(
            "Queued for delivery on next Client heartbeat (<= 3s).",
            "Diantrekan untuk dikirim pada heartbeat Client berikutnya (<= 3 dtk).",
        )
        .to_string()
    };

    fleet.push_command_log(
        Some(db.inner()),
        FleetCommandLog {
            id: cmd_id,
            created_at: now,
            node_id: target_node_id,
            node_name: queued_name,
            action_type,
            target_label,
            reason: reason_text,
            status: status.to_string(),
            result_message: msg,
        },
    );
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn dispatch_fleet_bulk_command(
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    action_type: String,
    reason: Option<String>,
    title: Option<String>,
    message: Option<String>,
) -> Result<FleetStatusSnapshot, String> {
    let ids: Vec<String> = fleet
        .snapshot()
        .nodes
        .into_iter()
        .filter(|n| n.status == "ONLINE")
        .map(|n| n.node_id)
        .collect();

    for id in ids {
        let _ = dispatch_fleet_command(
            fleet.clone(),
            db.clone(),
            id,
            action_type.clone(),
            None,
            None,
            None,
            reason.clone(),
            title.clone(),
            message.clone(),
            None,
        );
    }
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn approve_fleet_join_request(
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    request_id: String,
) -> Result<FleetStatusSnapshot, String> {
    let now = Local::now().format("%H:%M:%S").to_string();
    let approved_info: (String, String, String, String, bool, String) = {
        let mut guard = fleet
            .inner
            .lock()
            .map_err(|_| "Fleet state lock error".to_string())?;
        let Some(ref mut srv) = guard.server else {
            return Err(tr("Fleet Server is not running.", "Fleet Server belum aktif.").to_string());
        };
        let Some(req) = srv.pending_requests.get_mut(&request_id) else {
            return Err(tr(
                "Join request not found or expired.",
                "Permintaan bergabung tidak ditemukan atau kedaluwarsa.",
            )
            .to_string());
        };
        let token = req.session_key.clone();
        if token.is_empty() {
            return Err(tr(
                "Join handshake is incomplete. Ask the Client to reconnect.",
                "Handshake gabung belum lengkap. Minta Client untuk terhubung ulang.",
            )
            .to_string());
        }
        let info = req.info.clone();
        let hw = req.hardware.clone();
        let hw_json = serde_json::to_string(&hw).unwrap_or_else(|_| "{}".to_string());
        let os_summary = format!("{} ({})", hw.os_name, hw.os_build);
        let snap = FleetNodeSnapshot {
            node_id: info.client_id.clone(),
            display_name: info.display_name.clone(),
            ip_address: info.ip_address.clone(),
            status: "ONLINE".to_string(),
            last_seen_at: now.clone(),
            seconds_since_seen: 0,
            health_score: 100,
            cpu_percent: 0,
            ram_percent: 0,
            ram_used_gb: 0.0,
            ram_total_gb: hw.ram_total_gb,
            disk_free_gb: hw.storage_drives.first().map(|d| d.free_gb).unwrap_or(0.0),
            disk_free_percent: 50,
            download_mbps: 0.0,
            upload_mbps: 0.0,
            highest_temp_c: None,
            uptime_seconds: 0,
            is_admin: info.is_admin,
            hardware: hw,
            top_heavy_apps: Vec::new(),
            top_network_apps: Vec::new(),
            active_window_title: None,
            flags: Vec::new(),
            is_preview: false,
        };
        srv.nodes.insert(
            info.client_id.clone(),
            RegisteredNode {
                token: token.clone(),
                snapshot: snap,
                last_seen_instant: Instant::now(),
                stale_alerted: false,
                pending_commands: VecDeque::new(),
            },
        );
        req.decision = PendingJoinDecision::Approved(token);
        (
            info.client_id,
            info.display_name,
            info.ip_address,
            os_summary,
            info.is_admin,
            hw_json,
        )
    };

    let (client_id, display_name, ip_address, os_summary, is_admin, hw_json) = approved_info;
    let _ = db.upsert_fleet_node(
        &client_id,
        &display_name,
        &ip_address,
        &os_summary,
        &hw_json,
        is_admin,
        "ONLINE",
        100,
    );
    fleet.push_command_log(
        Some(db.inner()),
        FleetCommandLog {
            id: format!("join-{}", &request_id[..request_id.len().min(8)]),
            created_at: now,
            node_id: client_id,
            node_name: display_name,
            action_type: "join_approved".to_string(),
            target_label: "Join Request".to_string(),
            reason: String::new(),
            status: "DONE".to_string(),
            result_message: tr(
                "Approved by Admin. Client connected.",
                "Disetujui oleh Admin. Client terhubung.",
            )
            .to_string(),
        },
    );
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn reject_fleet_join_request(
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    request_id: String,
) -> Result<FleetStatusSnapshot, String> {
    let now = Local::now().format("%H:%M:%S").to_string();
    let info = {
        let mut guard = fleet
            .inner
            .lock()
            .map_err(|_| "Fleet state lock error".to_string())?;
        let Some(ref mut srv) = guard.server else {
            return Err(tr("Fleet Server is not running.", "Fleet Server belum aktif.").to_string());
        };
        let Some(req) = srv.pending_requests.get_mut(&request_id) else {
            return Err(tr(
                "Join request not found or expired.",
                "Permintaan bergabung tidak ditemukan atau kedaluwarsa.",
            )
            .to_string());
        };
        req.decision = PendingJoinDecision::Rejected;
        let info = req.info.clone();
        // Auto-apply a 60s anti-spam cooldown so rejected clients cannot spam Join Requests.
        let exp = chrono::Utc::now().timestamp() + REJECT_COOLDOWN_SECS;
        srv.blocked_clients.insert(
            info.client_id.clone(),
            BlockedFleetClient {
                key: info.client_id.clone(),
                label: info.display_name.clone(),
                reason: tr("Rejected (60s cooldown)", "Ditolak (cooldown 60 dtk)").to_string(),
                blocked_at: now.clone(),
                expires_at_unix: Some(exp),
            },
        );
        info
    };

    fleet.push_command_log(
        Some(db.inner()),
        FleetCommandLog {
            id: format!("rej-{}", &request_id[..request_id.len().min(8)]),
            created_at: now,
            node_id: info.client_id,
            node_name: info.display_name,
            action_type: "join_rejected".to_string(),
            target_label: "Join Request".to_string(),
            reason: String::new(),
            status: "REJECTED".to_string(),
            result_message: tr(
                "Connection request rejected by Admin.",
                "Permintaan koneksi ditolak oleh Admin.",
            )
            .to_string(),
        },
    );
    Ok(fleet.snapshot())
}

#[tauri::command]
pub fn block_fleet_client(
    fleet: State<'_, FleetState>,
    key: String,
    label: String,
    duration_mins: Option<i64>,
) -> FleetStatusSnapshot {
    let trimmed = key.trim().to_string();
    if trimmed.is_empty() {
        return fleet.snapshot();
    }
    let now = Local::now().format("%H:%M:%S").to_string();
    let expires_at_unix = duration_mins
        .filter(|&m| m > 0)
        .map(|m| chrono::Utc::now().timestamp() + m.saturating_mul(60));
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            srv.blocked_clients.insert(
                trimmed.clone(),
                BlockedFleetClient {
                    key: trimmed.clone(),
                    label: label.trim().to_string(),
                    reason: tr("Blocked by Admin", "Diblokir oleh Admin").to_string(),
                    blocked_at: now,
                    expires_at_unix,
                },
            );
            srv.pending_requests
                .retain(|_, r| r.info.client_id != trimmed && r.info.ip_address != trimmed);
            if let Some(reg) = srv.nodes.get_mut(&trimmed) {
                reg.token.clear();
                reg.snapshot.status = "OFFLINE".to_string();
            }
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn unblock_fleet_client(fleet: State<'_, FleetState>, key: String) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            srv.blocked_clients.remove(key.trim());
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub fn set_fleet_auto_rotate(fleet: State<'_, FleetState>, enabled: bool) -> FleetStatusSnapshot {
    if let Ok(mut guard) = fleet.inner.lock() {
        if let Some(ref mut srv) = guard.server {
            srv.auto_rotate_join_code = enabled;
        }
    }
    fleet.snapshot()
}

#[tauri::command]
pub async fn discover_fleet_servers(
    timeout_ms: Option<u64>,
) -> Result<Vec<DiscoveredFleetServer>, String> {
    client::discover_servers_impl(timeout_ms.unwrap_or(2400)).await
}

#[tauri::command]
pub async fn connect_fleet_client(
    app: AppHandle,
    fleet: State<'_, FleetState>,
    server_url: String,
    join_code: String,
    display_name: Option<String>,
) -> Result<FleetStatusSnapshot, String> {
    client::connect_client_impl(
        app,
        fleet.inner().clone(),
        server_url,
        join_code,
        display_name,
    )
    .await?;
    Ok(fleet.snapshot())
}

#[tauri::command]
pub async fn disconnect_fleet_client(
    fleet: State<'_, FleetState>,
) -> Result<FleetStatusSnapshot, String> {
    client::disconnect_client_impl(fleet.inner().clone()).await;
    Ok(fleet.snapshot())
}

pub fn compute_directed_broadcast(ip: std::net::Ipv4Addr, prefix: u8) -> std::net::Ipv4Addr {
    let ip_u32 = u32::from(ip);
    let mask = if prefix == 0 {
        0u32
    } else if prefix >= 32 {
        u32::MAX
    } else {
        u32::MAX << (32 - prefix)
    };
    std::net::Ipv4Addr::from(ip_u32 | !mask)
}

fn is_routable_lan_ipv4(ip: std::net::Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !ip.is_multicast()
}

/// Returns directed subnet broadcast addresses (e.g., `172.20.2.255`) for every active LAN IPv4
/// interface, plus `255.255.255.255` as a fallback.
pub fn collect_local_ipv4_broadcasts() -> Vec<std::net::Ipv4Addr> {
    let mut out: Vec<std::net::Ipv4Addr> = Vec::new();
    if let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() {
        for (_name, data) in &networks {
            for net in data.ip_networks() {
                if let std::net::IpAddr::V4(v4) = net.addr {
                    if is_routable_lan_ipv4(v4) && net.prefix > 0 && net.prefix < 32 {
                        let bcast = compute_directed_broadcast(v4, net.prefix);
                        if !out.contains(&bcast) {
                            out.push(bcast);
                        }
                    }
                }
            }
        }
    }
    if let Some(primary) = crate::monitor::hardware::detect_primary_lan_ipv4()
        .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
    {
        if is_routable_lan_ipv4(primary) {
            let guessed = compute_directed_broadcast(primary, 24);
            if !out.contains(&guessed) {
                out.push(guessed);
            }
        }
    }
    let limited = std::net::Ipv4Addr::BROADCAST;
    if !out.contains(&limited) {
        out.push(limited);
    }
    out
}

/// Returns unique local `/24` subnet prefixes (prioritizing primary LAN IPv4, capped at 3)
/// for fast parallel HTTP `/fleet/info` fallback sweeps when UDP broadcasts are filtered.
pub fn collect_local_subnet_24_bases() -> Vec<[u8; 3]> {
    let mut bases: Vec<[u8; 3]> = Vec::new();
    let mut push_ip = |ip: std::net::Ipv4Addr| {
        if !is_routable_lan_ipv4(ip) {
            return;
        }
        let oct = ip.octets();
        let base = [oct[0], oct[1], oct[2]];
        if !bases.contains(&base) {
            bases.push(base);
        }
    };

    if let Some(primary) = crate::monitor::hardware::detect_primary_lan_ipv4()
        .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
    {
        push_ip(primary);
    }

    if let Ok(networks) = sysinfo::Networks::new_with_refreshed_list() {
        for (_name, data) in &networks {
            for net in data.ip_networks() {
                if let std::net::IpAddr::V4(v4) = net.addr {
                    if v4.is_private() {
                        push_ip(v4);
                    }
                }
            }
        }
    }
    bases.truncate(3);
    bases
}

#[cfg(test)]
mod tests {
    use super::{
        analyze_node_flags, compute_directed_broadcast, ensure_can_connect_client,
        ensure_can_start_server, is_node_stale, validate_join_code, validate_remote_terminate,
        FleetProcessLite, FleetRole, NODE_STALE_TIMEOUT_SECS,
    };

    #[test]
    fn computes_directed_broadcast_for_lan_subnets() {
        assert_eq!(
            compute_directed_broadcast(std::net::Ipv4Addr::new(172, 20, 2, 11), 24),
            std::net::Ipv4Addr::new(172, 20, 2, 255)
        );
        assert_eq!(
            compute_directed_broadcast(std::net::Ipv4Addr::new(192, 168, 10, 42), 23),
            std::net::Ipv4Addr::new(192, 168, 11, 255)
        );
        assert_eq!(
            compute_directed_broadcast(std::net::Ipv4Addr::new(10, 0, 5, 1), 16),
            std::net::Ipv4Addr::new(10, 0, 255, 255)
        );
    }

    #[test]
    fn enforces_mutual_exclusion_role_lock() {
        assert!(ensure_can_start_server(FleetRole::Standalone).is_ok());
        assert!(ensure_can_start_server(FleetRole::Client).is_err());

        assert!(ensure_can_connect_client(FleetRole::Standalone).is_ok());
        assert!(ensure_can_connect_client(FleetRole::Server).is_err());
    }

    #[test]
    fn detects_games_and_custom_watchlist_flags() {
        let apps = vec![
            FleetProcessLite {
                process_name: "RobloxPlayerBeta.exe".to_string(),
                friendly_name: "Roblox".to_string(),
                pids: vec![2001],
                process_count: 1,
                total_ram_mb: 1200.0,
                total_cpu_percent: 25.0,
                is_protected: false,
            },
            FleetProcessLite {
                process_name: "VALORANT-Win64-Shipping.exe".to_string(),
                friendly_name: "VALORANT".to_string(),
                pids: vec![3001],
                process_count: 1,
                total_ram_mb: 2400.0,
                total_cpu_percent: 50.0,
                is_protected: false,
            },
            FleetProcessLite {
                process_name: "customtool.exe".to_string(),
                friendly_name: "Custom Tool".to_string(),
                pids: vec![4001],
                process_count: 1,
                total_ram_mb: 220.0,
                total_cpu_percent: 12.0,
                is_protected: false,
            },
        ];

        let flags = analyze_node_flags(&apps, &[], 55, &["customtool".to_string()]);
        assert!(flags.iter().any(|f| f.kind == "GAME" && f.app_name == "Roblox"));
        assert!(flags.iter().any(|f| f.kind == "GAME" && f.app_name == "VALORANT"));
        assert!(flags.iter().any(|f| f.kind == "CUSTOM" && f.app_name == "Custom Tool"));
    }

    #[test]
    fn blocks_remote_terminate_of_protected_windows_processes() {
        assert!(validate_remote_terminate("explorer.exe", &[1200], 9999).is_err());
        assert!(validate_remote_terminate("SVCHOST.EXE", &[888], 9999).is_err());
        assert!(validate_remote_terminate("unknown.exe", &[4], 9999).is_err());
        assert!(validate_remote_terminate("aegis-pc.exe", &[9999], 9999).is_err());
        assert!(validate_remote_terminate("RobloxPlayerBeta.exe", &[4200], 9999).is_ok());
    }

    #[test]
    fn validates_join_codes_and_stale_timeout() {
        assert!(validate_join_code("482915001122", "482-915-001-122"));
        assert!(validate_join_code("482915001122", " 482 915 001 122 "));
        assert!(!validate_join_code("482915001122", "482915001123"));
        assert!(!validate_join_code("482915", "482915"));
        assert!(!validate_join_code("482915001122", "482915"));

        assert!(!is_node_stale(NODE_STALE_TIMEOUT_SECS));
        assert!(is_node_stale(NODE_STALE_TIMEOUT_SECS + 1));
    }

    #[test]
    fn verifies_hmac_signature_replay_window_and_blocklist() {
        let token = "tok-secret-123456";
        let body = br#"{"nodeId":"pc-1","cpuPercent":22}"#;
        let now = 1_700_000_000i64;
        let sig = super::sign_fleet_payload(token, now, body);
        assert!(super::verify_fleet_signature(token, &now.to_string(), &sig, body, now + 30));
        assert!(!super::verify_fleet_signature(token, &now.to_string(), &sig, body, now + 180));
        assert!(!super::verify_fleet_signature(token, &now.to_string(), &sig, br#"tampered"#, now));
        assert!(!super::verify_fleet_signature("wrong-tok", &now.to_string(), &sig, body, now));

        let mut blocked = std::collections::HashMap::new();
        blocked.insert(
            "node-bad".to_string(),
            super::BlockedFleetClient {
                key: "node-bad".to_string(),
                label: "PC-BAD".to_string(),
                reason: "Cooldown".to_string(),
                blocked_at: "12:00:00".to_string(),
                expires_at_unix: Some(now + 60),
            },
        );
        assert!(super::is_client_blocked(&blocked, "node-bad", "10.0.0.5", now + 30));
        assert!(!super::is_client_blocked(&blocked, "node-bad", "10.0.0.5", now + 90));
    }

    #[test]
    fn rejects_unsigned_or_empty_fleet_signatures() {
        let token = "session-key-hex";
        let body = br#"{"nodeId":"pc-1"}"#;
        let now = 1_700_000_000i64;
        let sig = super::sign_fleet_payload(token, now, body);
        assert!(!super::verify_fleet_signature(token, "", &sig, body, now));
        assert!(!super::verify_fleet_signature(token, &now.to_string(), "", body, now));
        assert!(!super::verify_fleet_signature("", &now.to_string(), &sig, body, now));
        assert!(super::verify_fleet_signature(token, &now.to_string(), &sig, body, now));
    }

    #[test]
    fn sanitizes_display_names_and_blocks_powershell_expansion() {
        let hostile = r#"Lab$(Write-Output pwned)`nPC"#;
        let clean = super::sanitize_display_name(hostile);
        assert!(!clean.contains('$'));
        assert!(!clean.contains('`'));
        assert!(!clean.contains('('));
        assert!(!clean.contains(')'));
        assert_eq!(super::sanitize_display_name("  Studio-01  "), "Studio-01");
        assert_eq!(super::sanitize_display_name("$$$"), "Fleet PC");
        let toast = super::sanitize_toast_text("Admin$(calc) notice", 240);
        assert!(!toast.contains('$'));
        assert!(!toast.contains('`'));
    }
}
