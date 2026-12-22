//! Performance telemetry collector: CPU per-core/clock/threads, RAM & commit charge,
//! Disk drives & live I/O throughput, and multi-vendor GPU utilization/VRAM.

use serde::Serialize;
use std::time::Instant;
use sysinfo::{DiskKind, Disks, ProcessesToUpdate, System};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskDriveInfo {
    pub mount_point: String,
    pub name: String,
    pub file_system: String,
    pub kind: String,
    pub total_gb: f64,
    pub free_gb: f64,
    pub used_percent: u8,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuDeviceInfo {
    pub name: String,
    pub vendor: String,
    pub utilization_percent: Option<f32>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    pub temperature_c: Option<f32>,
    pub fan_percent: Option<f32>,
    pub power_watts: Option<f32>,
    pub driver_version: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceSnapshot {
    pub cpu_brand: String,
    pub cpu_total_percent: f32,
    pub cpu_per_core: Vec<f32>,
    pub physical_cores: usize,
    pub logical_cores: usize,
    pub cpu_frequency_mhz: u64,
    pub process_count: usize,
    pub uptime_seconds: u64,
    pub ram_total_gb: f64,
    pub ram_used_gb: f64,
    pub ram_available_gb: f64,
    pub ram_percent: u8,
    pub commit_used_gb: f64,
    pub commit_total_gb: f64,
    pub disk_read_mb_s: f64,
    pub disk_write_mb_s: f64,
    pub disks: Vec<DiskDriveInfo>,
    pub gpus: Vec<GpuDeviceInfo>,
}

pub fn collect_performance(
    sys: &mut System,
    disks: &mut Disks,
    last_refresh: &mut Instant,
    gpus: Vec<GpuDeviceInfo>,
) -> PerformanceSnapshot {
    let elapsed = last_refresh.elapsed().as_secs_f64().max(0.25);
    *last_refresh = Instant::now();

    sys.refresh_cpu_usage();
    sys.refresh_processes(ProcessesToUpdate::All, true);
    disks.refresh(true);

    let cpus = sys.cpus();
    let cpu_brand = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| "Windows x86_64 Processor".to_string());
    let cpu_frequency_mhz = cpus.first().map(|c| c.frequency()).unwrap_or(0);
    let cpu_per_core: Vec<f32> = cpus
        .iter()
        .map(|c| (c.usage() * 10.0).round() / 10.0)
        .collect();
    let cpu_total_percent = (sys.global_cpu_usage() * 10.0).round() / 10.0;
    let logical_cores = cpus.len().max(1);
    let physical_cores = System::physical_core_count().unwrap_or(logical_cores);
    let process_count = sys.processes().len();
    let uptime_seconds = System::uptime().unwrap_or(0);

    let mut total_read_bytes: u64 = 0;
    let mut total_write_bytes: u64 = 0;
    for proc_info in sys.processes().values() {
        let du = proc_info.disk_usage();
        total_read_bytes = total_read_bytes.saturating_add(du.read_bytes);
        total_write_bytes = total_write_bytes.saturating_add(du.written_bytes);
    }
    const MIB: f64 = 1_048_576.0;
    let disk_read_mb_s = ((total_read_bytes as f64 / elapsed / MIB) * 100.0).round() / 100.0;
    let disk_write_mb_s = ((total_write_bytes as f64 / elapsed / MIB) * 100.0).round() / 100.0;

    let (ram_used_gb, ram_total_gb, ram_available_gb, ram_percent) = read_memory_detail();
    let (commit_used_gb, commit_total_gb) = read_commit_charge();

    const GIB: f64 = 1_073_741_824.0;
    let disk_list: Vec<DiskDriveInfo> = disks
        .iter()
        .map(|d| {
            let total = d.total_space();
            let avail = d.available_space();
            let total_gb = ((total as f64 / GIB) * 10.0).round() / 10.0;
            let free_gb = ((avail as f64 / GIB) * 10.0).round() / 10.0;
            let used_percent = if total > 0 {
                (((total.saturating_sub(avail)) as f64 / total as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8
            } else {
                0
            };
            let kind = match d.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => "HDD",
                DiskKind::Unknown(_) => "Unknown",
            }
            .to_string();
            let vol_name = d.name().to_string_lossy().into_owned();
            DiskDriveInfo {
                mount_point: d.mount_point().to_string_lossy().into_owned(),
                name: if vol_name.is_empty() {
                    "Local Disk".to_string()
                } else {
                    vol_name
                },
                file_system: d.file_system().to_string_lossy().into_owned(),
                kind,
                total_gb,
                free_gb,
                used_percent,
            }
        })
        .collect();

    PerformanceSnapshot {
        cpu_brand,
        cpu_total_percent,
        cpu_per_core,
        physical_cores,
        logical_cores,
        cpu_frequency_mhz,
        process_count,
        uptime_seconds,
        ram_total_gb,
        ram_used_gb,
        ram_available_gb,
        ram_percent,
        commit_used_gb,
        commit_total_gb,
        disk_read_mb_s,
        disk_write_mb_s,
        disks: disk_list,
        gpus,
    }
}

#[cfg(target_os = "windows")]
fn read_memory_detail() -> (f64, f64, f64, u8) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        const GIB: f64 = 1_073_741_824.0;
        let total = ((status.ullTotalPhys as f64 / GIB) * 10.0).round() / 10.0;
        let avail = ((status.ullAvailPhys as f64 / GIB) * 10.0).round() / 10.0;
        let used = ((status.ullTotalPhys.saturating_sub(status.ullAvailPhys) as f64 / GIB) * 10.0)
            .round()
            / 10.0;
        let pct = status.dwMemoryLoad.min(100) as u8;
        return (used, total, avail, pct);
    }
    (0.0, 0.0, 0.0, 0)
}

#[cfg(not(target_os = "windows"))]
fn read_memory_detail() -> (f64, f64, f64, u8) {
    (0.0, 0.0, 0.0, 0)
}

#[cfg(target_os = "windows")]
fn read_commit_charge() -> (f64, f64) {
    use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};

    let mut info = PERFORMANCE_INFORMATION {
        cb: std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    if unsafe { GetPerformanceInfo(&mut info, info.cb) }.is_ok() {
        const GIB: f64 = 1_073_741_824.0;
        let page = info.PageSize as f64;
        let used = ((info.CommitTotal as f64 * page / GIB) * 10.0).round() / 10.0;
        let limit = ((info.CommitLimit as f64 * page / GIB) * 10.0).round() / 10.0;
        return (used, limit);
    }
    (0.0, 0.0)
}

#[cfg(not(target_os = "windows"))]
fn read_commit_charge() -> (f64, f64) {
    (0.0, 0.0)
}

/// Queries GPU utilization, VRAM, temperature, fan, and wattage via `nvidia-smi`
/// plus universal WMI `Win32_VideoController` + GPU performance counters fallback.
/// All external invocations use `CREATE_NO_WINDOW`.
pub fn probe_gpus_blocking() -> Vec<GpuDeviceInfo> {
    let mut gpus = query_nvidia_smi();
    let wmi_gpus = query_wmi_video_controllers();

    for wmi_gpu in wmi_gpus {
        let already_present = gpus.iter().any(|g| {
            let a = g.name.to_ascii_lowercase();
            let b = wmi_gpu.name.to_ascii_lowercase();
            a.contains(&b) || b.contains(&a)
        });
        if already_present {
            // Enrich NVIDIA card with driver version if available
            if let Some(existing) = gpus.iter_mut().find(|g| {
                let a = g.name.to_ascii_lowercase();
                let b = wmi_gpu.name.to_ascii_lowercase();
                a.contains(&b) || b.contains(&a)
            }) {
                if existing.driver_version.is_none() {
                    existing.driver_version = wmi_gpu.driver_version;
                }
            }
        } else {
            gpus.push(wmi_gpu);
        }
    }

    gpus
}

fn query_nvidia_smi() -> Vec<GpuDeviceInfo> {
    let args = [
        "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,fan.speed,power.draw",
        "--format=csv,noheader,nounits",
    ];
    let primary = super::hidden_command("nvidia-smi").args(args).output();
    let output = match primary {
        Ok(out) if out.status.success() => out,
        _ => {
            let fallback_path = r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe";
            if !std::path::Path::new(fallback_path).exists() {
                return Vec::new();
            }
            match super::hidden_command(fallback_path).args(args).output() {
                Ok(out) if out.status.success() => out,
                _ => return Vec::new(),
            }
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout
        .lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
            if parts.len() < 7 {
                return None;
            }
            Some(GpuDeviceInfo {
                name: parts[0].to_string(),
                vendor: "NVIDIA".to_string(),
                utilization_percent: parts[1].parse::<f32>().ok(),
                vram_used_mb: parts[2].parse::<f64>().ok(),
                vram_total_mb: parts[3].parse::<f64>().ok(),
                temperature_c: parts[4].parse::<f32>().ok(),
                fan_percent: parts[5].parse::<f32>().ok(),
                power_watts: parts[6].parse::<f32>().ok(),
                driver_version: None,
                source: "NVML (nvidia-smi)".to_string(),
            })
        })
        .collect()
}

fn query_wmi_video_controllers() -> Vec<GpuDeviceInfo> {
    let script = concat!(
        "$gpus = Get-CimInstance Win32_VideoController -ErrorAction SilentlyContinue | ",
        "Select-Object Name, AdapterRAM, DriverVersion; ",
        "$util = $null; ",
        "try { ",
        "$c = (Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -ErrorAction Stop).CounterSamples; ",
        "$util = [math]::Round(($c | Measure-Object CookedValue -Sum).Sum, 1) ",
        "} catch {}; ",
        "$dedMb = $null; ",
        "try { ",
        "$m = (Get-Counter '\\GPU Adapter Memory(*)\\Dedicated Usage' -ErrorAction Stop).CounterSamples; ",
        "$dedMb = [math]::Round((($m | Measure-Object CookedValue -Sum).Sum / 1MB), 0) ",
        "} catch {}; ",
        "$gpus | ForEach-Object { ",
        "$ramMb = if ($_.AdapterRAM) { [math]::Round(($_.AdapterRAM / 1MB), 0) } else { $null }; ",
        "[PSCustomObject]@{ Name = $_.Name; VramTotalMb = $ramMb; VramUsedMb = $dedMb; Util = $util; Driver = $_.DriverVersion } ",
        "} | ConvertTo-Json -Compress"
    );

    let Ok(output) = super::hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
    else {
        return Vec::new();
    };

    if !output.status.success() {
        return Vec::new();
    }

    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if raw.is_empty() {
        return Vec::new();
    }

    let parsed: serde_json::Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(_) => return Vec::new(),
    };

    let items = match parsed {
        serde_json::Value::Array(arr) => arr,
        obj @ serde_json::Value::Object(_) => vec![obj],
        _ => return Vec::new(),
    };

    items
        .into_iter()
        .filter_map(|item| {
            let name = item.get("Name")?.as_str()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let lower = name.to_ascii_lowercase();
            let vendor = if lower.contains("nvidia") {
                "NVIDIA"
            } else if lower.contains("amd") || lower.contains("radeon") {
                "AMD"
            } else if lower.contains("intel") {
                "Intel"
            } else {
                "WDDM"
            }
            .to_string();

            Some(GpuDeviceInfo {
                name,
                vendor,
                utilization_percent: item
                    .get("Util")
                    .and_then(|v| v.as_f64())
                    .map(|v| v.clamp(0.0, 100.0) as f32),
                vram_used_mb: item.get("VramUsedMb").and_then(|v| v.as_f64()),
                vram_total_mb: item
                    .get("VramTotalMb")
                    .and_then(|v| v.as_f64())
                    .filter(|v| *v > 0.0),
                temperature_c: None,
                fan_percent: None,
                power_watts: None,
                driver_version: item
                    .get("Driver")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string()),
                source: "WMI / WDDM Counters".to_string(),
            })
        })
        .collect()
}
