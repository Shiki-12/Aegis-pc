//! Full Windows System Monitor & Task Manager Engine (`src-tauri/src/monitor/`).
//! - Zero console flashes (`CREATE_NO_WINDOW = 0x08000000`)
//! - Zero idle overhead (only refreshes on demand / when Details tab or Remote stream is active)
//! - TTL caching for expensive probes (GPU / Thermal / SMART / Startup & Services)

pub mod app_icons;
pub mod hardware;
pub mod network;
pub mod perf;
pub mod performance;
pub mod processes;
pub mod startup_services;
pub mod thermal;

use network::{
    collect_network, count_connections_by_pid, AppNetworkLeaderboard, NetworkBandwidthTracker,
    NetworkSnapshot,
};
use performance::{collect_performance, probe_gpus_blocking, GpuDeviceInfo, PerformanceSnapshot};
use processes::{
    collect_processes, group_heavy_processes, open_process_location_impl,
    read_physical_memory_bytes, restart_process_safe_impl, run_safe_ram_trim_impl,
    terminate_app_group_impl, terminate_process_safe_impl, GroupedProcessesSnapshot,
    ProcessesSnapshot, RamTrimResult,
};
use startup_services::{
    collect_startup_and_services, control_windows_service_impl, toggle_startup_app_impl,
    StartupServicesSnapshot,
};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Disks, Networks, System};
use tauri::State;
use thermal::{
    build_sensor_diagnostics, probe_storage_smart_blocking, probe_thermal_blocking,
    SensorSourceDiagnostic, ThermalSensor, ThermalSnapshot,
};

const GPU_CACHE_TTL: Duration = Duration::from_secs(4);
const THERMAL_CACHE_TTL: Duration = Duration::from_secs(4);
const SMART_CACHE_TTL: Duration = Duration::from_secs(15);
const STARTUP_SERVICES_CACHE_TTL: Duration = Duration::from_secs(12);

/// Spawns external commands on Windows with `CREATE_NO_WINDOW` (`0x08000000`) so no console flashes.
/// On Linux, well-known diagnostic binaries are resolved to fixed absolute paths first.
pub fn hidden_command(program: &str) -> Command {
    #[cfg(target_os = "linux")]
    let program = crate::platform::argv::resolve_linux_program(program);
    #[cfg(not(target_os = "linux"))]
    let program = program.to_string();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new(program);
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd
    }
    #[cfg(not(target_os = "windows"))]
    {
        Command::new(program)
    }
}

struct MonitorInner {
    sys: Option<System>,
    disks: Option<Disks>,
    networks: Option<Networks>,
    net_tracker: NetworkBandwidthTracker,
    last_perf_refresh: Instant,
    last_proc_refresh: Instant,
    last_net_refresh: Instant,
    cached_gpus: Option<(Instant, Vec<GpuDeviceInfo>)>,
    cached_thermal: Option<(Instant, ThermalSnapshot)>,
    cached_smart: Option<(Instant, Vec<ThermalSensor>)>,
    cached_startup_services: Option<(Instant, StartupServicesSnapshot)>,
}

#[derive(Clone)]
pub struct MonitorState {
    inner: Arc<Mutex<MonitorInner>>,
}

impl Default for MonitorState {
    fn default() -> Self {
        let mut sys = System::new().ok();
        if let Some(ref mut s) = sys {
            s.refresh_cpu_usage();
        }
        let disks = Disks::new_with_refreshed_list().ok();
        let networks = Networks::new_with_refreshed_list().ok();

        Self {
            inner: Arc::new(Mutex::new(MonitorInner {
                sys,
                disks,
                networks,
                net_tracker: NetworkBandwidthTracker::default(),
                last_perf_refresh: Instant::now(),
                last_proc_refresh: Instant::now(),
                last_net_refresh: Instant::now(),
                cached_gpus: None,
                cached_thermal: None,
                cached_smart: None,
                cached_startup_services: None,
            })),
        }
    }
}

impl MonitorState {
    fn get_cached_or_probe_gpus(&self) -> Vec<GpuDeviceInfo> {
        if let Ok(guard) = self.inner.lock() {
            if let Some((ts, ref cached)) = guard.cached_gpus {
                if ts.elapsed() < GPU_CACHE_TTL {
                    return cached.clone();
                }
            }
        }

        let probed = probe_gpus_blocking();
        if let Ok(mut guard) = self.inner.lock() {
            guard.cached_gpus = Some((Instant::now(), probed.clone()));
        }
        probed
    }

    fn get_cached_or_probe_smart(&self, force: bool) -> Vec<ThermalSensor> {
        if !force {
            if let Ok(guard) = self.inner.lock() {
                if let Some((ts, ref cached)) = guard.cached_smart {
                    if ts.elapsed() < SMART_CACHE_TTL {
                        return cached.clone();
                    }
                }
            }
        }

        let probed = probe_storage_smart_blocking();
        if let Ok(mut guard) = self.inner.lock() {
            guard.cached_smart = Some((Instant::now(), probed.clone()));
        }
        probed
    }

    pub fn invalidate_startup_services_cache(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.cached_startup_services = None;
        }
    }

    /// Lightweight snapshot helper for the embedded Remote Phone Monitor SSE stream.
    pub fn sample_remote_details(&self) -> (GroupedProcessesSnapshot, NetworkSnapshot, Option<ThermalSnapshot>) {
        let net_counts = count_connections_by_pid();
        let (proc_snap, net_snap, thermal_opt) = if let Ok(mut guard) = self.inner.lock() {
            let mut sys = guard.sys.take().or_else(|| System::new().ok());
            let mut networks = guard.networks.take().or_else(|| Networks::new_with_refreshed_list().ok());

            let net = if let (Some(ref mut nets), Some(ref s)) = (networks.as_mut(), sys.as_ref()) {
                let mut last_n = guard.last_net_refresh;
                let mut tracker = std::mem::take(&mut guard.net_tracker);
                let out = collect_network(nets, &mut last_n, s, &mut tracker);
                guard.last_net_refresh = last_n;
                guard.net_tracker = tracker;
                Some(out)
            } else {
                None
            };

            let procs = if let Some(ref mut s) = sys {
                let mut last_p = guard.last_proc_refresh;
                let out = collect_processes(s, &mut last_p, &net_counts);
                guard.last_proc_refresh = last_p;
                Some(out)
            } else {
                None
            };

            let cached_th = guard.cached_thermal.as_ref().map(|(_, t)| t.clone());
            guard.sys = sys;
            guard.networks = networks;
            (procs, net, cached_th)
        } else {
            (None, None, None)
        };

        let (_, total_ram_bytes) = read_physical_memory_bytes();
        let total_ram_gb = ((total_ram_bytes as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
        let last_bps = self
            .inner
            .lock()
            .map(|g| g.net_tracker.last_app_bps.clone())
            .unwrap_or_default();

        let grouped = proc_snap
            .map(|p| group_heavy_processes(&p, total_ram_gb, &last_bps))
            .unwrap_or(GroupedProcessesSnapshot {
                total_apps: 0,
                total_processes: 0,
                total_ram_gb,
                apps: Vec::new(),
            });

        let network = net_snap.unwrap_or(NetworkSnapshot {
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
        });

        (grouped, network, thermal_opt)
    }
}

#[tauri::command]
pub async fn get_details_performance(
    state: State<'_, MonitorState>,
) -> Result<PerformanceSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    let gpus = {
        let inner_for_gpu = Arc::clone(&state.inner);
        tokio::task::spawn_blocking(move || {
            let dummy = MonitorState {
                inner: inner_for_gpu,
            };
            dummy.get_cached_or_probe_gpus()
        })
        .await
        .map_err(|e| format!("GPU probe task error: {e}"))?
    };

    tokio::task::spawn_blocking(move || {
        let mut guard = inner
            .lock()
            .map_err(|_| "MonitorState lock poisoned".to_string())?;
        let sys_opt = guard.sys.take();
        let disks_opt = guard.disks.take();
        let mut sys = sys_opt
            .or_else(|| System::new().ok())
            .ok_or_else(|| "Failed to initialize sysinfo System".to_string())?;
        let mut disks = disks_opt
            .or_else(|| Disks::new_with_refreshed_list().ok())
            .ok_or_else(|| "Failed to initialize sysinfo Disks".to_string())?;

        let mut last = guard.last_perf_refresh;
        let snap = collect_performance(&mut sys, &mut disks, &mut last, gpus);
        guard.last_perf_refresh = last;
        guard.sys = Some(sys);
        guard.disks = Some(disks);
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Performance task error: {e}"))?
}

#[tauri::command]
pub async fn get_details_processes(
    state: State<'_, MonitorState>,
) -> Result<ProcessesSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let net_counts = count_connections_by_pid();
        let mut guard = inner
            .lock()
            .map_err(|_| "MonitorState lock poisoned".to_string())?;
        let mut sys = guard
            .sys
            .take()
            .or_else(|| System::new().ok())
            .ok_or_else(|| "Failed to initialize sysinfo System".to_string())?;
        let mut last = guard.last_proc_refresh;
        let snap = collect_processes(&mut sys, &mut last, &net_counts);
        guard.last_proc_refresh = last;
        guard.sys = Some(sys);
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Processes task error: {e}"))?
}

#[tauri::command]
pub async fn get_grouped_heavy_processes(
    state: State<'_, MonitorState>,
) -> Result<GroupedProcessesSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let net_counts = count_connections_by_pid();
        let mut guard = inner
            .lock()
            .map_err(|_| "MonitorState lock poisoned".to_string())?;
        let mut sys = guard
            .sys
            .take()
            .or_else(|| System::new().ok())
            .ok_or_else(|| "Failed to initialize sysinfo System".to_string())?;
        let mut last = guard.last_proc_refresh;
        let proc_snap = collect_processes(&mut sys, &mut last, &net_counts);
        guard.last_proc_refresh = last;
        guard.sys = Some(sys);

        let app_net = guard.net_tracker.last_app_bps.clone();
        let (_, total_ram_bytes) = read_physical_memory_bytes();
        let total_ram_gb = ((total_ram_bytes as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
        let res = group_heavy_processes(&proc_snap, total_ram_gb, &app_net);
        perf::record_timing("processes", started.elapsed());
        Ok(res)
    })
    .await
    .map_err(|e| format!("Grouped processes task error: {e}"))?
}

#[tauri::command]
pub async fn run_safe_ram_trim() -> Result<RamTrimResult, String> {
    tokio::task::spawn_blocking(run_safe_ram_trim_impl)
        .await
        .map_err(|e| format!("RAM trim task error: {e}"))?
}

#[tauri::command]
pub async fn get_details_network(
    state: State<'_, MonitorState>,
) -> Result<NetworkSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let mut guard = inner
            .lock()
            .map_err(|_| "MonitorState lock poisoned".to_string())?;
        let mut networks = guard
            .networks
            .take()
            .or_else(|| Networks::new_with_refreshed_list().ok())
            .ok_or_else(|| "Failed to initialize sysinfo Networks".to_string())?;
        let sys = guard
            .sys
            .take()
            .or_else(|| System::new().ok())
            .ok_or_else(|| "Failed to initialize sysinfo System".to_string())?;
        let mut last = guard.last_net_refresh;
        let mut tracker = std::mem::take(&mut guard.net_tracker);
        let snap = collect_network(&mut networks, &mut last, &sys, &mut tracker);
        guard.last_net_refresh = last;
        guard.networks = Some(networks);
        guard.sys = Some(sys);
        guard.net_tracker = tracker;
        perf::record_timing("network", started.elapsed());
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Network task error: {e}"))?
}

#[tauri::command]
pub async fn get_app_icons_batch(
    keys: Vec<String>,
) -> Result<std::collections::HashMap<String, String>, String> {
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let icons = app_icons::get_app_icons_batch_impl(&keys);
        perf::record_timing("icons", started.elapsed());
        icons
    })
    .await
    .map_err(|e| format!("Icons batch task error: {e}"))
}

#[tauri::command]
pub async fn get_perf_diagnostics() -> Result<perf::PerfDiagnosticsSnapshot, String> {
    tokio::task::spawn_blocking(perf::collect_perf_diagnostics)
        .await
        .map_err(|e| format!("Perf diagnostics task error: {e}"))
}

#[tauri::command]
pub async fn get_app_network_leaderboard(
    state: State<'_, MonitorState>,
) -> Result<AppNetworkLeaderboard, String> {
    let snap = get_details_network(state).await?;
    Ok(AppNetworkLeaderboard {
        measurement_mode: snap.measurement_mode,
        estats_tracked_connections: snap.estats_tracked_connections,
        total_download_bps: snap.total_download_bps,
        total_upload_bps: snap.total_upload_bps,
        apps: snap.app_usage,
    })
}

#[tauri::command]
pub async fn get_sensor_diagnostics(
    state: State<'_, MonitorState>,
) -> Result<Vec<SensorSourceDiagnostic>, String> {
    let snap = get_details_thermal(state, Some(false)).await?;
    Ok(build_sensor_diagnostics(&snap))
}

#[tauri::command]
pub async fn get_details_thermal(
    state: State<'_, MonitorState>,
    force_refresh: Option<bool>,
) -> Result<ThermalSnapshot, String> {
    let force = force_refresh.unwrap_or(false);
    if !force {
        if let Ok(guard) = state.inner.lock() {
            if let Some((ts, ref cached)) = guard.cached_thermal {
                if ts.elapsed() < THERMAL_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
    }

    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let started = Instant::now();
        let helper = MonitorState {
            inner: Arc::clone(&inner),
        };
        let gpus = helper.get_cached_or_probe_gpus();
        let smart_sensors = helper.get_cached_or_probe_smart(force);
        let snap = probe_thermal_blocking(&gpus, smart_sensors);
        if let Ok(mut guard) = inner.lock() {
            guard.cached_thermal = Some((Instant::now(), snap.clone()));
        }
        perf::record_timing("thermal", started.elapsed());
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Thermal task error: {e}"))?
}

#[tauri::command]
pub async fn get_details_startup_services(
    state: State<'_, MonitorState>,
    force_refresh: Option<bool>,
) -> Result<StartupServicesSnapshot, String> {
    let force = force_refresh.unwrap_or(false);
    if !force {
        if let Ok(guard) = state.inner.lock() {
            if let Some((ts, ref cached)) = guard.cached_startup_services {
                if ts.elapsed() < STARTUP_SERVICES_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }
    }

    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let snap = collect_startup_and_services();
        if let Ok(mut guard) = inner.lock() {
            guard.cached_startup_services = Some((Instant::now(), snap.clone()));
        }
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Startup/Services task error: {e}"))?
}

#[tauri::command]
pub async fn open_process_location(pid: u32) -> Result<String, String> {
    tokio::task::spawn_blocking(move || open_process_location_impl(pid))
        .await
        .map_err(|e| format!("Open location task error: {e}"))?
}

#[tauri::command]
pub async fn terminate_process_safe(pid: u32, name: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || terminate_process_safe_impl(pid, &name))
        .await
        .map_err(|e| format!("Terminate process task error: {e}"))?
}

#[tauri::command]
pub async fn terminate_app_group(
    process_name: String,
    pids: Vec<u32>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || terminate_app_group_impl(&process_name, pids))
        .await
        .map_err(|e| format!("Terminate app group task error: {e}"))?
}

#[tauri::command]
pub async fn restart_process_safe(pid: u32, name: String) -> Result<String, String> {
    tokio::task::spawn_blocking(move || restart_process_safe_impl(pid, &name))
        .await
        .map_err(|e| format!("Restart process task error: {e}"))?
}

#[tauri::command]
pub async fn toggle_startup_app(
    state: State<'_, MonitorState>,
    id: String,
    enabled: bool,
) -> Result<String, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let res = toggle_startup_app_impl(&id, enabled)?;
        if let Ok(mut guard) = inner.lock() {
            guard.cached_startup_services = None;
        }
        Ok(res)
    })
    .await
    .map_err(|e| format!("Toggle startup task error: {e}"))?
}

#[tauri::command]
pub async fn control_windows_service(
    state: State<'_, MonitorState>,
    service_name: String,
    action: String,
) -> Result<String, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let res = control_windows_service_impl(&service_name, &action)?;
        if let Ok(mut guard) = inner.lock() {
            guard.cached_startup_services = None;
        }
        Ok(res)
    })
    .await
    .map_err(|e| format!("Control service task error: {e}"))?
}
