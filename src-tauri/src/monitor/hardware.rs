//! Cached Hardware Specifications Profiler (`src-tauri/src/monitor/hardware.rs`).
//! Collected once per session via `OnceLock` so recurring telemetry & Fleet heartbeats
//! pay 0% CPU overhead. All external commands use `CREATE_NO_WINDOW`.

use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, UdpSocket};
use std::sync::OnceLock;
use sysinfo::{DiskKind, Disks, System};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDriveProfile {
    pub mount: String,
    pub model: String,
    pub kind: String,
    pub total_gb: f64,
    pub free_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HardwareProfile {
    pub computer_name: String,
    pub os_name: String,
    pub os_build: String,
    pub manufacturer: String,
    pub model: String,
    pub cpu_model: String,
    pub cpu_physical_cores: usize,
    pub cpu_logical_cores: usize,
    pub cpu_base_mhz: u64,
    pub ram_total_gb: f64,
    pub ram_type: String,
    pub ram_speed_mhz: Option<u32>,
    pub ram_summary: String,
    pub gpu_name: String,
    pub gpu_vram_gb: Option<f64>,
    pub storage_drives: Vec<StorageDriveProfile>,
    pub local_ipv4: Option<String>,
    pub is_admin: bool,
}

pub fn detect_primary_lan_ipv4() -> Option<String> {
    UdpSocket::bind("0.0.0.0:0").ok().and_then(|sock| {
        if sock.connect("8.8.8.8:80").is_ok() {
            sock.local_addr().ok().and_then(|addr| match addr.ip() {
                IpAddr::V4(v4) if !v4.is_loopback() => Some(v4.to_string()),
                _ => None,
            })
        } else {
            None
        }
    })
}

#[derive(Deserialize)]
struct RawWmiHardware {
    computer_name: Option<String>,
    os_name: Option<String>,
    os_build: Option<String>,
    manufacturer: Option<String>,
    model: Option<String>,
    ram_type_code: Option<u32>,
    ram_speed_mhz: Option<u32>,
    gpu_name: Option<String>,
    gpu_vram_bytes: Option<u64>,
    disk_models: Option<Vec<String>>,
}

fn map_smbios_ram_type(code: u32) -> &'static str {
    match code {
        24 => "DDR3",
        26 => "DDR4",
        34 => "DDR5",
        _ => "RAM",
    }
}

fn probe_wmi_hardware() -> Option<RawWmiHardware> {
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cs = Get-CimInstance Win32_ComputerSystem | Select-Object -First 1
$os = Get-CimInstance Win32_OperatingSystem | Select-Object -First 1
$mem = Get-CimInstance Win32_PhysicalMemory | Select-Object -First 1
$gpu = Get-CimInstance Win32_VideoController | Sort-Object AdapterRAM -Descending | Select-Object -First 1
$disks = @(Get-CimInstance Win32_DiskDrive | ForEach-Object { if ($_.Model) { $_.Model } })
[PSCustomObject]@{
    computer_name = if ($cs.Name) { $cs.Name } else { $env:COMPUTERNAME }
    os_name = if ($os.Caption) { ($os.Caption -replace 'Microsoft\s+', '').Trim() } else { 'Windows' }
    os_build = if ($os.BuildNumber) { [string]$os.BuildNumber } else { '' }
    manufacturer = if ($cs.Manufacturer) { $cs.Manufacturer.Trim() } else { 'PC' }
    model = if ($cs.Model) { $cs.Model.Trim() } else { 'Windows PC' }
    ram_type_code = if ($mem.SMBIOSMemoryType) { [uint32]$mem.SMBIOSMemoryType } else { 0 }
    ram_speed_mhz = if ($mem.ConfiguredClockSpeed) { [uint32]$mem.ConfiguredClockSpeed } elseif ($mem.Speed) { [uint32]$mem.Speed } else { 0 }
    gpu_name = if ($gpu.Name) { $gpu.Name.Trim() } else { '' }
    gpu_vram_bytes = if ($gpu.AdapterRAM) { [uint64]$gpu.AdapterRAM } else { 0 }
    disk_models = $disks
} | ConvertTo-Json -Compress -Depth 3
"#;

    let out = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str::<RawWmiHardware>(stdout.trim()).ok()
}

fn collect_hardware_profile_fresh() -> HardwareProfile {
    let wmi = probe_wmi_hardware();
    let mut cpu_model = "Unknown CPU".to_string();
    let mut cpu_physical_cores = 0usize;
    let mut cpu_logical_cores = 0usize;
    let mut cpu_base_mhz = 0u64;
    let mut ram_total_gb = 0.0f64;

    if let Ok(mut sys) = System::new() {
        sys.refresh_cpu_all();
        sys.refresh_memory();
        cpu_logical_cores = sys.cpus().len();
        cpu_physical_cores = System::physical_core_count().unwrap_or(cpu_logical_cores);
        if let Some(first) = sys.cpus().first() {
            let brand = first.brand().trim();
            if !brand.is_empty() {
                cpu_model = brand.to_string();
            }
            cpu_base_mhz = first.frequency();
        }
        ram_total_gb = ((sys.total_memory() as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
    }

    let disk_models = wmi
        .as_ref()
        .and_then(|w| w.disk_models.clone())
        .unwrap_or_default();

    let mut storage_drives = Vec::new();
    if let Ok(disks) = Disks::new_with_refreshed_list() {
        for (idx, disk) in disks.iter().enumerate() {
            let mount = disk.mount_point().to_string_lossy().trim_end_matches('\\').to_string();
            let total_gb = ((disk.total_space() as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
            let free_gb = ((disk.available_space() as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
            let kind = match disk.kind() {
                DiskKind::SSD => {
                    let m = disk_models.get(idx).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    if m.contains("nvme") { "NVMe" } else { "SSD" }
                }
                DiskKind::HDD => "HDD",
                DiskKind::Unknown(_) => "Storage",
            }
            .to_string();
            let model = disk_models
                .get(idx)
                .cloned()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| disk.name().to_string_lossy().into_owned());
            storage_drives.push(StorageDriveProfile {
                mount,
                model: if model.is_empty() { "Local Drive".to_string() } else { model },
                kind,
                total_gb,
                free_gb,
            });
        }
    }

    let computer_name = wmi
        .as_ref()
        .and_then(|w| w.computer_name.clone())
        .filter(|s| !s.trim().is_empty())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "WINDOWS-PC".to_string());

    let os_name = wmi
        .as_ref()
        .and_then(|w| w.os_name.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Windows 10/11".to_string());

    let os_build = wmi
        .as_ref()
        .and_then(|w| w.os_build.clone())
        .unwrap_or_default();

    let manufacturer = wmi
        .as_ref()
        .and_then(|w| w.manufacturer.clone())
        .unwrap_or_else(|| "PC".to_string());
    let model = wmi
        .as_ref()
        .and_then(|w| w.model.clone())
        .unwrap_or_else(|| "Windows PC".to_string());

    let ram_type = wmi
        .as_ref()
        .and_then(|w| w.ram_type_code)
        .map(map_smbios_ram_type)
        .unwrap_or("RAM")
        .to_string();
    let ram_speed_mhz = wmi
        .as_ref()
        .and_then(|w| w.ram_speed_mhz)
        .filter(|&v| v > 0);

    let ram_summary = match (ram_type.as_str(), ram_speed_mhz) {
        (rt, Some(spd)) if rt != "RAM" => format!("{:.0} GB {rt} {spd} MHz", ram_total_gb),
        (rt, None) if rt != "RAM" => format!("{:.0} GB {rt}", ram_total_gb),
        _ => format!("{:.0} GB RAM", ram_total_gb),
    };

    let gpu_name = wmi
        .as_ref()
        .and_then(|w| w.gpu_name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Integrated Graphics".to_string());

    let gpu_vram_gb = wmi
        .as_ref()
        .and_then(|w| w.gpu_vram_bytes)
        .filter(|&b| b >= 128 * 1_048_576)
        .map(|b| ((b as f64 / 1_073_741_824.0) * 10.0).round() / 10.0);

    HardwareProfile {
        computer_name,
        os_name,
        os_build,
        manufacturer,
        model,
        cpu_model,
        cpu_physical_cores,
        cpu_logical_cores,
        cpu_base_mhz,
        ram_total_gb,
        ram_type,
        ram_speed_mhz,
        ram_summary,
        gpu_name,
        gpu_vram_gb,
        storage_drives,
        local_ipv4: detect_primary_lan_ipv4(),
        is_admin: is_current_process_elevated(),
    }
}

pub fn get_hardware_profile_cached() -> HardwareProfile {
    static CACHE: OnceLock<HardwareProfile> = OnceLock::new();
    CACHE.get_or_init(collect_hardware_profile_fresh).clone()
}

#[tauri::command]
pub async fn get_hardware_profile() -> Result<HardwareProfile, String> {
    tokio::task::spawn_blocking(get_hardware_profile_cached)
        .await
        .map_err(|e| format!("Hardware profile task error: {e}"))
}
