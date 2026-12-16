//! Full Windows System Monitor & Task Manager Engine (`src-tauri/src/monitor/`).
//! - Zero console flashes (`CREATE_NO_WINDOW = 0x08000000`)
//! - Zero idle overhead (only refreshes on demand / when Details tab is open)
//! - TTL caching for expensive probes (GPU / Thermal / SMART / Startup & Services)

pub mod network;
pub mod performance;
pub mod processes;
pub mod startup_services;
pub mod thermal;

use network::{collect_network, count_connections_by_pid, NetworkSnapshot};
use performance::{collect_performance, probe_gpus_blocking, GpuDeviceInfo, PerformanceSnapshot};
use processes::{
    collect_processes, open_process_location_impl, terminate_process_safe_impl, ProcessesSnapshot,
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
use thermal::{probe_storage_smart_blocking, probe_thermal_blocking, ThermalSensor, ThermalSnapshot};

const GPU_CACHE_TTL: Duration = Duration::from_secs(4);
const THERMAL_CACHE_TTL: Duration = Duration::from_secs(4);
const SMART_CACHE_TTL: Duration = Duration::from_secs(15);
const STARTUP_SERVICES_CACHE_TTL: Duration = Duration::from_secs(12);

/// Spawns external commands on Windows with `CREATE_NO_WINDOW` (`0x08000000`) so no console flashes.
pub fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

struct MonitorInner {
    sys: Option<System>,
    disks: Option<Disks>,
    networks: Option<Networks>,
    last_perf_refresh: Instant,
    last_proc_refresh: Instant,
    last_net_refresh: Instant,
    cached_gpus: Option<(Instant, Vec<GpuDeviceInfo>)>,
    cached_thermal: Option<(Instant, ThermalSnapshot)>,
    cached_smart: Option<(Instant, Vec<ThermalSensor>)>,
    cached_startup_services: Option<(Instant, StartupServicesSnapshot)>,
}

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
}

#[tauri::command]
pub async fn get_details_performance(
    state: State<'_, MonitorState>,
) -> Result<PerformanceSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    let gpus = {
        let state_ref = state.inner();
        let inner_for_gpu = Arc::clone(&state_ref.inner);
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
            .ok_or_else(|| "Gagal inisialisasi sysinfo System".to_string())?;
        let mut disks = disks_opt
            .or_else(|| Disks::new_with_refreshed_list().ok())
            .ok_or_else(|| "Gagal inisialisasi sysinfo Disks".to_string())?;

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
            .ok_or_else(|| "Gagal inisialisasi sysinfo System".to_string())?;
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
pub async fn get_details_network(
    state: State<'_, MonitorState>,
) -> Result<NetworkSnapshot, String> {
    let inner = Arc::clone(&state.inner);
    tokio::task::spawn_blocking(move || {
        let mut guard = inner
            .lock()
            .map_err(|_| "MonitorState lock poisoned".to_string())?;
        let mut networks = guard
            .networks
            .take()
            .or_else(|| Networks::new_with_refreshed_list().ok())
            .ok_or_else(|| "Gagal inisialisasi sysinfo Networks".to_string())?;
        let sys = guard
            .sys
            .take()
            .or_else(|| System::new().ok())
            .ok_or_else(|| "Gagal inisialisasi sysinfo System".to_string())?;
        let mut last = guard.last_net_refresh;
        let snap = collect_network(&mut networks, &mut last, &sys);
        guard.last_net_refresh = last;
        guard.networks = Some(networks);
        guard.sys = Some(sys);
        Ok(snap)
    })
    .await
    .map_err(|e| format!("Network task error: {e}"))?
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
        let helper = MonitorState {
            inner: Arc::clone(&inner),
        };
        let gpus = helper.get_cached_or_probe_gpus();
        let smart_sensors = helper.get_cached_or_probe_smart(force);
        let snap = probe_thermal_blocking(&gpus, smart_sensors);
        if let Ok(mut guard) = inner.lock() {
            guard.cached_thermal = Some((Instant::now(), snap.clone()));
        }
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
