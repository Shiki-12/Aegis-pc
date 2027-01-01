//! Real Windows Telemetry Daemon:
//! - Exact 1:1 Task Manager RAM via Win32 `GlobalMemoryStatusEx`
//! - Persistent `sysinfo::System` CPU sampling with startup warm-up (anti 0%)
//! - Drive C: capacity via `sysinfo::Disks`
//! - Lightweight cached Startup (HKCU Run + Startup folder) & bounded %TEMP% scan
//! - Top processes list tagged against `denylist.rs`

use crate::tools::denylist::is_protected_process;
use crate::window_shell::MAIN_WINDOW_LABEL;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::{
    atomic::{AtomicU64, AtomicU8, Ordering},
    Arc, Mutex,
};
use std::time::Duration;
use sysinfo::{Disks, ProcessesToUpdate, System};
use tauri::{AppHandle, Emitter, Manager};

pub const EVENT_TELEMETRY_UPDATE: &str = "aegis://telemetry-update";
pub const EVENT_PROACTIVE_ALERT: &str = "aegis://proactive-alert";
const HISTORY_CAPACITY: usize = 16;
const ALERT_COOLDOWN_SECS: u64 = 15 * 60;
const RAM_SUSTAINED_SECS: u64 = 30;
const CRASH_POLL_INTERVAL_SECS: u64 = 30;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProactiveAlertPayload {
    pub kind: String,
    pub title: String,
    pub message: String,
    pub timestamp: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TelemetryPoint {
    pub label: String,
    pub cpu_percent: u8,
    pub ram_percent: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HygieneMetrics {
    pub startup_score: u8,
    pub startup_items_count: usize,
    pub cache_score: u8,
    pub reclaimable_gb: f64,
    pub health_score: u8,
    pub last_scanned_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveTelemetrySnapshot {
    pub cpu_percent: u8,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    pub ram_percent: u8,
    pub disk_free_gb: f64,
    pub disk_total_gb: f64,
    pub disk_free_percent: u8,
    pub health_score: u8,
    pub uptime_seconds: u64,
    pub history: Vec<TelemetryPoint>,
    pub hygiene: HygieneMetrics,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub memory_mb: f64,
    pub cpu_percent: f32,
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DaemonStatus {
    pub running: bool,
    pub sample_interval_secs: u64,
}

pub fn default_status() -> DaemonStatus {
    DaemonStatus {
        running: true,
        sample_interval_secs: 2,
    }
}

struct TelemetryInner {
    system: Option<System>,
    disks: Option<Disks>,
    history: VecDeque<TelemetryPoint>,
    hygiene: HygieneMetrics,
    latest: LiveTelemetrySnapshot,
}

#[derive(Clone)]
pub struct TelemetryState {
    inner: Arc<Mutex<TelemetryInner>>,
    pub active_interval_secs: Arc<AtomicU64>,
    pub ram_threshold_percent: Arc<AtomicU8>,
    pub disk_threshold_gb: Arc<AtomicU64>,
}

impl Default for TelemetryState {
    fn default() -> Self {
        let mut system = System::new().ok();
        if let Some(ref mut sys) = system {
            sys.refresh_cpu_usage();
        }
        let disks = Disks::new_with_refreshed_list().ok();
        let hygiene = collect_hygiene_metrics(15, 20, 40);
        let initial = sample_snapshot(system.as_mut(), disks.as_ref(), &VecDeque::new(), &hygiene);
        let mut history = VecDeque::with_capacity(HISTORY_CAPACITY);
        history.push_back(TelemetryPoint {
            label: "Now".to_string(),
            cpu_percent: initial.cpu_percent,
            ram_percent: initial.ram_percent,
        });

        let latest = LiveTelemetrySnapshot {
            history: history.iter().cloned().collect(),
            ..initial
        };

        Self {
            inner: Arc::new(Mutex::new(TelemetryInner {
                system,
                disks,
                history,
                hygiene,
                latest,
            })),
            active_interval_secs: Arc::new(AtomicU64::new(2)),
            ram_threshold_percent: Arc::new(AtomicU8::new(85)),
            disk_threshold_gb: Arc::new(AtomicU64::new(10)),
        }
    }
}

impl TelemetryState {
    pub fn get_latest(&self) -> LiveTelemetrySnapshot {
        self.inner
            .lock()
            .map(|guard| guard.latest.clone())
            .unwrap_or_else(|_| {
                let mut sys = System::new().ok();
                let disks = Disks::new_with_refreshed_list().ok();
                let hygiene = HygieneMetrics {
                    startup_score: 90,
                    startup_items_count: 0,
                    cache_score: 90,
                    reclaimable_gb: 0.0,
                    health_score: 90,
                    last_scanned_at: "Now".to_string(),
                };
                sample_snapshot(sys.as_mut(), disks.as_ref(), &VecDeque::new(), &hygiene)
            })
    }

    pub fn refresh_hygiene_now(&self) -> LiveTelemetrySnapshot {
        if let Ok(mut guard) = self.inner.lock() {
            let cpu = guard.latest.cpu_percent;
            let ram = guard.latest.ram_percent;
            let disk_free_pct = guard.latest.disk_free_percent;
            guard.hygiene = collect_hygiene_metrics(cpu, ram, disk_free_pct);
            guard.latest.hygiene = guard.hygiene.clone();
            guard.latest.health_score = guard.hygiene.health_score;
            return guard.latest.clone();
        }
        self.get_latest()
    }

    pub fn get_top_processes(&self, limit: usize) -> Vec<ProcessEntry> {
        let cap = limit.clamp(1, 25);
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(ref mut sys) = guard.system {
                sys.refresh_processes_specifics(
                    ProcessesToUpdate::All,
                    true,
                    crate::monitor::processes::process_refresh_kind(),
                );
                let mut entries: Vec<ProcessEntry> = sys
                    .processes()
                    .iter()
                    .filter(|(_, proc_info)| crate::monitor::processes::is_real_process(proc_info))
                    .map(|(pid, proc_info)| {
                        let name = crate::monitor::processes::resolve_process_name(proc_info);
                        let memory_mb =
                            ((proc_info.memory() as f64 / 1_048_576.0) * 10.0).round() / 10.0;
                        let cpu_percent = (proc_info.cpu_usage() * 10.0).round() / 10.0;
                        let is_protected = is_protected_process(&name);
                        ProcessEntry {
                            pid: pid.as_u32(),
                            name,
                            memory_mb,
                            cpu_percent,
                            is_protected,
                        }
                    })
                    .collect();

                entries.sort_by(|a, b| {
                    b.memory_mb
                        .partial_cmp(&a.memory_mb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                entries.truncate(cap);
                return entries;
            }
        }
        Vec::new()
    }

    pub fn start_background_loop(&self, app: AppHandle) {
        let inner = Arc::clone(&self.inner);
        let interval_atomic = Arc::clone(&self.active_interval_secs);
        let ram_threshold_atomic = Arc::clone(&self.ram_threshold_percent);
        let disk_threshold_atomic = Arc::clone(&self.disk_threshold_gb);

        tauri::async_runtime::spawn(async move {
            // Warm up sysinfo CPU delta once so the first reading is non-zero and accurate.
            tokio::time::sleep(Duration::from_millis(320)).await;
            if let Ok(mut guard) = inner.lock() {
                if let Some(ref mut sys) = guard.system {
                    sys.refresh_cpu_usage();
                }
                if let Some(ref mut disks) = guard.disks {
                    disks.refresh(true);
                }
                let cpu_pct = guard.system.as_ref().map(read_cpu_percent).unwrap_or(0);
                let (ram_used, ram_total, ram_pct) = read_system_memory();
                let (disk_free, disk_total, disk_free_pct) =
                    read_system_drive(guard.disks.as_ref());
                guard.hygiene = collect_hygiene_metrics(cpu_pct, ram_pct, disk_free_pct);
                let point = TelemetryPoint {
                    label: "Now".to_string(),
                    cpu_percent: cpu_pct,
                    ram_percent: ram_pct,
                };
                if guard.history.len() >= HISTORY_CAPACITY {
                    guard.history.pop_front();
                }
                guard.history.push_back(point);
                guard.latest = LiveTelemetrySnapshot {
                    cpu_percent: cpu_pct,
                    ram_used_gb: ram_used,
                    ram_total_gb: ram_total,
                    ram_percent: ram_pct,
                    disk_free_gb: disk_free,
                    disk_total_gb: disk_total,
                    disk_free_percent: disk_free_pct,
                    health_score: guard.hygiene.health_score,
                    uptime_seconds: System::uptime().unwrap_or(0),
                    history: guard.history.iter().cloned().collect(),
                    hygiene: guard.hygiene.clone(),
                };
            }

            let mut tick_count: u64 = 0;
            let mut ram_high_started: Option<std::time::Instant> = None;
            let mut last_ram_alert: Option<std::time::Instant> = None;
            let mut last_disk_alert: Option<std::time::Instant> = None;
            let mut last_crash_alert: Option<std::time::Instant> = None;
            let mut last_crash_probe = std::time::Instant::now();
            let mut last_seen_crash_record: Option<u64> = None;
            let mut last_db_sample = std::time::Instant::now()
                .checked_sub(Duration::from_secs(10))
                .unwrap_or_else(std::time::Instant::now);

            loop {
                let window_visible = app.get_webview_window(MAIN_WINDOW_LABEL).is_some();
                let active_secs = interval_atomic.load(Ordering::Relaxed).clamp(1, 10);
                let sleep_secs = if window_visible { active_secs } else { 5 };
                tokio::time::sleep(Duration::from_secs(sleep_secs)).await;
                tick_count = tick_count.wrapping_add(1);

                let tick_start = std::time::Instant::now();
                let emitted_snapshot = if let Ok(mut guard) = inner.lock() {
                    if let Some(ref mut sys) = guard.system {
                        sys.refresh_cpu_usage();
                    }
                    if tick_count % 5 == 0 {
                        if let Some(ref mut disks) = guard.disks {
                            disks.refresh(true);
                        }
                    }
                    let cpu_pct = guard.system.as_ref().map(read_cpu_percent).unwrap_or(0);
                    let (ram_used, ram_total, ram_pct) = read_system_memory();
                    let (disk_free, disk_total, disk_free_pct) =
                        read_system_drive(guard.disks.as_ref());

                    if tick_count % 15 == 0 {
                        guard.hygiene = collect_hygiene_metrics(cpu_pct, ram_pct, disk_free_pct);
                    } else {
                        guard.hygiene.health_score = compute_health_score(
                            cpu_pct,
                            ram_pct,
                            disk_free_pct,
                            guard.hygiene.startup_score,
                            guard.hygiene.cache_score,
                        );
                    }

                    if guard.history.len() >= HISTORY_CAPACITY {
                        guard.history.pop_front();
                    }
                    guard.history.push_back(TelemetryPoint {
                        label: chrono::Local::now().format("%H:%M:%S").to_string(),
                        cpu_percent: cpu_pct,
                        ram_percent: ram_pct,
                    });

                    let snap = LiveTelemetrySnapshot {
                        cpu_percent: cpu_pct,
                        ram_used_gb: ram_used,
                        ram_total_gb: ram_total,
                        ram_percent: ram_pct,
                        disk_free_gb: disk_free,
                        disk_total_gb: disk_total,
                        disk_free_percent: disk_free_pct,
                        health_score: guard.hygiene.health_score,
                        uptime_seconds: System::uptime().unwrap_or(0),
                        history: guard.history.iter().cloned().collect(),
                        hygiene: guard.hygiene.clone(),
                    };
                    guard.latest = snap.clone();
                    Some(snap)
                } else {
                    None
                };

                crate::monitor::perf::record_timing("telemetry", tick_start.elapsed());

                if let Some(snap) = emitted_snapshot {
                    crate::window_shell::update_tray_live_status(
                        &app,
                        snap.cpu_percent,
                        snap.ram_percent,
                    );
                    if window_visible {
                        let _ = app.emit(EVENT_TELEMETRY_UPDATE, snap.clone());
                    }

                    // Persist lightweight sample to SQLite every ~10 seconds (auto-pruned at 2,000 rows)
                    if last_db_sample.elapsed() >= Duration::from_secs(10) {
                        last_db_sample = std::time::Instant::now();
                        if let Some(db_state) = app.try_state::<crate::db::DbState>() {
                            let db_cloned = db_state.inner().clone();
                            let cpu = snap.cpu_percent;
                            let ram = snap.ram_percent;
                            let disk = snap.disk_free_gb;
                            let score = snap.health_score;
                            tauri::async_runtime::spawn(async move {
                                let _ = tokio::task::spawn_blocking(move || {
                                    db_cloned.record_telemetry_sample(cpu, ram, disk, score)
                                })
                                .await;
                            });
                        }
                    }

                    // Proactive Alert 1: Sustained RAM >= threshold for >= 30 seconds
                    let ram_limit = ram_threshold_atomic.load(Ordering::Relaxed);
                    if snap.ram_percent >= ram_limit {
                        let started = ram_high_started.get_or_insert_with(std::time::Instant::now);
                        let cooldown_ok = last_ram_alert
                            .map(|t| t.elapsed() >= Duration::from_secs(ALERT_COOLDOWN_SECS))
                            .unwrap_or(true);
                        if started.elapsed() >= Duration::from_secs(RAM_SUSTAINED_SECS) && cooldown_ok
                        {
                            last_ram_alert = Some(std::time::Instant::now());
                            let is_id = crate::i18n::active_lang().is_id();
                            emit_proactive_alert(
                                &app,
                                "RAM_HIGH",
                                if is_id {
                                    "AegisPC — RAM Hampir Penuh"
                                } else {
                                    "AegisPC — High Memory Usage"
                                },
                                &if is_id {
                                    format!(
                                        "Pemakaian RAM bertahan di {}% selama >30 detik. Klik Focus Boost atau tinjau Process berat.",
                                        snap.ram_percent
                                    )
                                } else {
                                    format!(
                                        "RAM usage stayed at {}% for over 30 seconds. Run Focus Boost or review heavy processes.",
                                        snap.ram_percent
                                    )
                                },
                            );
                        }
                    } else {
                        ram_high_started = None;
                    }

                    // Proactive Alert 2: Low System Drive C: (< threshold GB or < 10%)
                    let disk_limit = disk_threshold_atomic.load(Ordering::Relaxed) as f64;
                    if snap.disk_total_gb > 0.0
                        && (snap.disk_free_gb < disk_limit || snap.disk_free_percent < 10)
                    {
                        let cooldown_ok = last_disk_alert
                            .map(|t| t.elapsed() >= Duration::from_secs(ALERT_COOLDOWN_SECS))
                            .unwrap_or(true);
                        if cooldown_ok {
                            last_disk_alert = Some(std::time::Instant::now());
                            let is_id = crate::i18n::active_lang().is_id();
                            emit_proactive_alert(
                                &app,
                                "DISK_LOW",
                                if is_id {
                                    "AegisPC — Ruang Disk Sistem Menipis"
                                } else {
                                    "AegisPC — Low System Disk Space"
                                },
                                &if is_id {
                                    if cfg!(target_os = "windows") {
                                        format!(
                                            "Drive C: hanya tersisa {:.1} GB ({}%). Buka tab Perawatan -> Cleaner untuk membersihkan Cache aman.",
                                            snap.disk_free_gb, snap.disk_free_percent
                                        )
                                    } else {
                                        format!(
                                            "Partisi / hanya tersisa {:.1} GB ({}%). Buka tab Perawatan -> Cleaner untuk membersihkan Cache aman.",
                                            snap.disk_free_gb, snap.disk_free_percent
                                        )
                                    }
                                } else if cfg!(target_os = "windows") {
                                    format!(
                                        "Drive C: has only {:.1} GB ({}%) free. Open Maintenance -> Cleaner to remove safe cache files.",
                                        snap.disk_free_gb, snap.disk_free_percent
                                    )
                                } else {
                                    format!(
                                        "Root filesystem / has only {:.1} GB ({}%) free. Open Maintenance -> Cleaner to remove safe cache files.",
                                        snap.disk_free_gb, snap.disk_free_percent
                                    )
                                },
                            );
                        }
                    }

                    // Proactive Alert 3: Lightweight crash check every 30 seconds
                    if last_crash_probe.elapsed() >= Duration::from_secs(CRASH_POLL_INTERVAL_SECS) {
                        last_crash_probe = std::time::Instant::now();
                        let crash = tokio::task::spawn_blocking(
                            crate::tools::tier1_readonly::detect_latest_crash_event_lightweight,
                        )
                        .await
                        .ok()
                        .flatten();

                        if let Some((rec_id, ev_id, app_label)) = crash {
                            if last_seen_crash_record != Some(rec_id) {
                                let is_first_probe = last_seen_crash_record.is_none();
                                last_seen_crash_record = Some(rec_id);
                                let cooldown_ok = last_crash_alert
                                    .map(|t| t.elapsed() >= Duration::from_secs(ALERT_COOLDOWN_SECS))
                                    .unwrap_or(true);
                                if !is_first_probe && cooldown_ok {
                                    last_crash_alert = Some(std::time::Instant::now());
                                    let is_id = crate::i18n::active_lang().is_id();
                                    emit_proactive_alert(
                                        &app,
                                        "APP_CRASH",
                                        if is_id {
                                            "AegisPC — Crash Aplikasi Terdeteksi"
                                        } else {
                                            "AegisPC — Application Crash Detected"
                                        },
                                        &if cfg!(target_os = "windows") {
                                            if is_id {
                                                format!(
                                                    "Windows mencatat error baru pada {app_label} (Event ID {ev_id}). Buka Perawatan -> Crash & Log untuk penjelasan mudah."
                                                )
                                            } else {
                                                format!(
                                                    "Windows logged a new error for {app_label} (Event ID {ev_id}). Open Maintenance -> Crash & Logs for details."
                                                )
                                            }
                                        } else if is_id {
                                            format!(
                                                "Sistem mencatat error baru pada {app_label} (Event ID {ev_id}). Buka Perawatan -> Crash & Log untuk penjelasan mudah."
                                            )
                                        } else {
                                            format!(
                                                "System logs recorded a new error for {app_label} (Event ID {ev_id}). Open Maintenance -> Crash & Logs for details."
                                            )
                                        },
                                    );
                                }
                            }
                        }
                    }
                }
            }
        });
    }
}

fn emit_proactive_alert(app: &AppHandle, kind: &str, title: &str, message: &str) {
    let payload = ProactiveAlertPayload {
        kind: kind.to_string(),
        title: title.to_string(),
        message: message.to_string(),
        timestamp: chrono::Local::now().format("%H:%M:%S").to_string(),
    };
    let _ = app.emit(EVENT_PROACTIVE_ALERT, payload);

    use tauri_plugin_notification::NotificationExt;
    let _ = app
        .notification()
        .builder()
        .title(title)
        .body(message)
        .show();
}

fn read_cpu_percent(system: &System) -> u8 {
    system.global_cpu_usage().round().clamp(0.0, 100.0) as u8
}

/// Exact 1:1 Task Manager RAM telemetry via Win32 `GlobalMemoryStatusEx`.
#[cfg(target_os = "windows")]
fn read_system_memory() -> (f64, f64, u8) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };

    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        const GIB: f64 = 1_073_741_824.0;
        let total_gb = ((status.ullTotalPhys as f64 / GIB) * 10.0).round() / 10.0;
        let used_bytes = status.ullTotalPhys.saturating_sub(status.ullAvailPhys);
        let used_gb = ((used_bytes as f64 / GIB) * 10.0).round() / 10.0;
        let percent = status.dwMemoryLoad.min(100) as u8;
        return (used_gb, total_gb, percent);
    }

    (0.0, 0.0, 0)
}

/// Parses `/proc/meminfo`-style key/value kB lines into (total_bytes, available_bytes).
pub(crate) fn parse_meminfo_total_available(raw: &str) -> Option<(u64, u64)> {
    let mut total_kb: Option<u64> = None;
    let mut available_kb: Option<u64> = None;
    let mut free_kb: Option<u64> = None;
    let mut buffers_kb: u64 = 0;
    let mut cached_kb: u64 = 0;

    for line in raw.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let mut fields = value.split_whitespace();
        let Some(num) = fields.next().and_then(|v| v.parse::<u64>().ok()) else {
            continue;
        };
        match key.trim() {
            "MemTotal" => total_kb = Some(num),
            "MemAvailable" => available_kb = Some(num),
            "MemFree" => free_kb = Some(num),
            "Buffers" => buffers_kb = num,
            "Cached" => cached_kb = num,
            _ => {}
        }
    }

    let total_kb = total_kb?;
    let available_kb = available_kb.unwrap_or_else(|| {
        free_kb.unwrap_or(0)
            .saturating_add(buffers_kb)
            .saturating_add(cached_kb)
    });
    Some((
        total_kb.saturating_mul(1024),
        available_kb.min(total_kb).saturating_mul(1024),
    ))
}

#[cfg(not(target_os = "windows"))]
fn read_system_memory() -> (f64, f64, u8) {
    let parsed = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|raw| parse_meminfo_total_available(&raw));
    if let Some((total_bytes, avail_bytes)) = parsed {
        const GIB: f64 = 1_073_741_824.0;
        let total_gb = ((total_bytes as f64 / GIB) * 10.0).round() / 10.0;
        let used = total_bytes.saturating_sub(avail_bytes);
        let used_gb = ((used as f64 / GIB) * 10.0).round() / 10.0;
        let percent = if total_bytes > 0 {
            ((used as f64 / total_bytes as f64) * 100.0).round().clamp(0.0, 100.0) as u8
        } else {
            0
        };
        return (used_gb, total_gb, percent);
    }

    // Fallback for non-Linux Unix targets (and rare /proc-less environments).
    if let Ok(mut sys) = System::new() {
        sys.refresh_memory();
        let total = sys.total_memory();
        let used = sys.used_memory();
        if total > 0 {
            const GIB: f64 = 1_073_741_824.0;
            let total_gb = ((total as f64 / GIB) * 10.0).round() / 10.0;
            let used_gb = ((used as f64 / GIB) * 10.0).round() / 10.0;
            let percent = ((used as f64 / total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u8;
            return (used_gb, total_gb, percent);
        }
    }
    (0.0, 0.0, 0)
}

#[cfg(target_os = "windows")]
fn preferred_mount_point() -> &'static str {
    "C:\\"
}

#[cfg(not(target_os = "windows"))]
fn preferred_mount_point() -> &'static str {
    "/"
}

fn read_system_drive(disks: Option<&Disks>) -> (f64, f64, u8) {
    let Some(disks) = disks else {
        return (0.0, 0.0, 0);
    };
    const GIB: f64 = 1_073_741_824.0;
    let preferred = preferred_mount_point();
    let target = disks
        .iter()
        .find(|d| d.mount_point().to_string_lossy().eq_ignore_ascii_case(preferred))
        .or_else(|| disks.first());

    if let Some(disk) = target {
        let total = disk.total_space();
        let avail = disk.available_space();
        let total_gb = ((total as f64 / GIB) * 10.0).round() / 10.0;
        let free_gb = ((avail as f64 / GIB) * 10.0).round() / 10.0;
        let free_pct = if total > 0 {
            ((avail as f64 / total as f64) * 100.0).round().clamp(0.0, 100.0) as u8
        } else {
            0
        };
        return (free_gb, total_gb, free_pct);
    }

    (0.0, 0.0, 0)
}

#[cfg(target_os = "windows")]
fn count_hkcu_run_entries() -> usize {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryInfoKeyW, HKEY, HKEY_CURRENT_USER, KEY_READ,
    };

    unsafe {
        let mut hkey = HKEY::default();
        let open_err = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            Some(0),
            KEY_READ,
            &mut hkey,
        );
        if open_err.is_err() {
            return 0;
        }

        let mut value_count = 0u32;
        let query_err = RegQueryInfoKeyW(
            hkey,
            None,
            None,
            None,
            None,
            None,
            None,
            Some(&mut value_count),
            None,
            None,
            None,
            None,
        );
        let _ = RegCloseKey(hkey);

        if query_err.is_ok() {
            value_count as usize
        } else {
            0
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn count_hkcu_run_entries() -> usize {
    0
}

#[cfg(target_os = "windows")]
fn count_startup_folder_entries() -> usize {
    let Some(app_data) = dirs::data_dir() else {
        return 0;
    };
    let startup_dir = app_data.join("Microsoft\\Windows\\Start Menu\\Programs\\Startup");
    std::fs::read_dir(startup_dir)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| {
                    let name = e.file_name();
                    !name.to_string_lossy().eq_ignore_ascii_case("desktop.ini")
                })
                .count()
        })
        .unwrap_or(0)
}

#[cfg(not(target_os = "windows"))]
fn count_startup_folder_entries() -> usize {
    crate::platform::xdg::count_enabled_autostart_entries()
}

/// Bounded non-blocking directory size estimate (max depth 2, max 1200 entries)
/// so idle CPU remains well below 1.5%.
fn estimate_temp_reclaimable_gb() -> f64 {
    #[cfg(target_os = "windows")]
    let scan_dir = std::env::temp_dir();
    #[cfg(not(target_os = "windows"))]
    let scan_dir = crate::platform::paths::cache_dir()
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let mut visited = 0usize;
    let total_bytes = sum_dir_bounded(&scan_dir, 0, 2, &mut visited, 1_200);
    ((total_bytes as f64 / 1_073_741_824.0) * 100.0).round() / 100.0
}

fn sum_dir_bounded(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    visited: &mut usize,
    max_entries: usize,
) -> u64 {
    if depth > max_depth || *visited >= max_entries {
        return 0;
    }

    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };

    let mut total = 0u64;
    for entry in entries.flatten() {
        if *visited >= max_entries {
            break;
        }
        *visited += 1;

        if let Ok(meta) = entry.metadata() {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() && depth < max_depth {
                total = total.saturating_add(sum_dir_bounded(
                    &entry.path(),
                    depth + 1,
                    max_depth,
                    visited,
                    max_entries,
                ));
            }
        }
    }
    total
}

fn collect_hygiene_metrics(cpu_pct: u8, ram_pct: u8, disk_free_pct: u8) -> HygieneMetrics {
    let startup_count = if cfg!(target_os = "windows") {
        count_hkcu_run_entries() + count_startup_folder_entries()
    } else {
        count_startup_folder_entries()
    };
    let startup_score = (100usize.saturating_sub(startup_count * 4)).clamp(45, 100) as u8;

    let reclaimable_gb = estimate_temp_reclaimable_gb();
    let cache_penalty = (reclaimable_gb * 8.0).round() as u8;
    let cache_score = 100u8.saturating_sub(cache_penalty).clamp(45, 100);

    let health_score =
        compute_health_score(cpu_pct, ram_pct, disk_free_pct, startup_score, cache_score);

    HygieneMetrics {
        startup_score,
        startup_items_count: startup_count,
        cache_score,
        reclaimable_gb,
        health_score,
        last_scanned_at: chrono::Local::now().format("%H:%M:%S").to_string(),
    }
}

pub fn compute_health_score(
    cpu_pct: u8,
    ram_pct: u8,
    disk_free_pct: u8,
    startup_score: u8,
    cache_score: u8,
) -> u8 {
    let ram_health = 100f64 - (ram_pct as f64 * 0.72);
    let cpu_health = 100f64 - (cpu_pct as f64 * 0.45);
    let disk_health = (disk_free_pct as f64 * 2.5).clamp(25.0, 100.0);
    let hygiene_avg = (startup_score as f64 + cache_score as f64) / 2.0;

    let weighted = ram_health * 0.38 + cpu_health * 0.22 + disk_health * 0.18 + hygiene_avg * 0.22;
    weighted.round().clamp(15.0, 100.0) as u8
}

fn sample_snapshot(
    system: Option<&mut System>,
    disks: Option<&Disks>,
    history: &VecDeque<TelemetryPoint>,
    hygiene: &HygieneMetrics,
) -> LiveTelemetrySnapshot {
    let cpu_pct = system.map(|s| read_cpu_percent(s)).unwrap_or(0);
    let (ram_used, ram_total, ram_pct) = read_system_memory();
    let (disk_free, disk_total, disk_free_pct) = read_system_drive(disks);
    let health_score = compute_health_score(
        cpu_pct,
        ram_pct,
        disk_free_pct,
        hygiene.startup_score,
        hygiene.cache_score,
    );

    LiveTelemetrySnapshot {
        cpu_percent: cpu_pct,
        ram_used_gb: ram_used,
        ram_total_gb: ram_total,
        ram_percent: ram_pct,
        disk_free_gb: disk_free,
        disk_total_gb: disk_total,
        disk_free_percent: disk_free_pct,
        health_score,
        uptime_seconds: System::uptime().unwrap_or(0),
        history: history.iter().cloned().collect(),
        hygiene: hygiene.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::compute_health_score;

    #[test]
    fn health_score_stays_within_bounds() {
        assert!(compute_health_score(10, 40, 50, 95, 95) >= 70);
        assert!(compute_health_score(95, 95, 5, 45, 45) <= 45);
    }

    #[test]
    fn parses_linux_meminfo() {
        let sample = "MemTotal:       16384000 kB\nMemFree:         2000000 kB\nMemAvailable:    8192000 kB\nBuffers:          100000 kB\nCached:          3000000 kB\n";
        let (total, avail) =
            super::parse_meminfo_total_available(sample).expect("meminfo should parse");
        assert_eq!(total, 16_384_000 * 1024);
        assert_eq!(avail, 8_192_000 * 1024);
    }

    #[test]
    fn rejects_malformed_or_truncated_meminfo() {
        assert!(super::parse_meminfo_total_available("").is_none());
        assert!(super::parse_meminfo_total_available("MemTotal:\nMemAvailable: nope\n").is_none());
        assert!(super::parse_meminfo_total_available("MemAvailable: 1000 kB\n").is_none());
        let fallback = "MemTotal: 2048 kB\nMemFree: 512 kB\nBuffers: 128 kB\nCached: 256 kB\n";
        let (total, avail) =
            super::parse_meminfo_total_available(fallback).expect("fallback meminfo");
        assert_eq!(total, 2048 * 1024);
        assert_eq!(avail, (512 + 128 + 256) * 1024);
    }
}
