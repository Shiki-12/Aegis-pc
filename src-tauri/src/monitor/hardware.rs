//! 3-Layer Resilient Hardware Specifications Profiler (`src-tauri/src/monitor/hardware.rs`).
//!
//! Layer 1 — Native Win32 API & Wide-Char Registry (<10ms, 100% Standard Mode, UTF-16 Unicode safe):
//!   - `GetComputerNameExW`, `HKLM\...\CurrentVersion` (exact `winver` + Windows 11 fix)
//!   - `HKLM\HARDWARE\DESCRIPTION\System\BIOS` (manufacturer, model, baseboard, BIOS)
//!   - `HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0` (CPU brand, base MHz)
//!   - `GetPhysicallyInstalledSystemMemory` & `GlobalMemoryStatusEx` (installed vs usable RAM)
//!   - `EnumDisplayDevicesW` & `EnumDisplaySettingsW` (resolution, refresh rate, scale, orientation)
//!   - Display Class Registry (64-bit GPU VRAM, driver version & date)
//!   - `GetSystemPowerStatus` (live battery/AC & Laptop vs Desktop detection)
//!
//! Layer 2 — Isolated UTF-8 PowerShell CIM Queries (every sub-query wrapped in its own `try/catch`):
//!   - RAM modules, DDR type, clock speed & slots
//!   - Drive letter (`C:`, `D:`) -> physical disk model via CIM associators (works in Standard Mode!)
//!   - Optional `Get-PhysicalDisk` health, CPU cache/virtualization, battery design/cycle wear, adapters
//!
//! Layer 3 — AI Privacy & Anchor:
//!   - `to_sanitized_llm_profile()` strips `device_id` and `product_id` before sending JSON to LLMs.
//!   - `format_hardware_anchor_summary()` gives Aegis concise, accurate real specs (never fakes data).

use crate::db::DbState;
use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, UdpSocket};
use std::sync::{OnceLock, RwLock};
use sysinfo::{DiskKind, Disks, System};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageDriveProfile {
    pub mount: String,
    pub model: String,
    pub kind: String,
    pub total_gb: f64,
    pub free_gb: f64,
    #[serde(default)]
    pub interface_type: Option<String>,
    #[serde(default)]
    pub health_status: Option<String>,
    #[serde(default)]
    pub free_percent: Option<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkAdapterProfile {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub ipv4: Option<String>,
    pub subnet_mask: Option<String>,
    pub gateway: Option<String>,
    pub mac_address: Option<String>,
    pub link_speed_mbps: Option<u64>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    pub is_up: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RamModuleInfo {
    pub bank_label: String,
    pub capacity_gb: f64,
    pub speed_mhz: Option<u32>,
    pub manufacturer: String,
    pub form_factor: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuDeviceProfile {
    pub name: String,
    pub vram_gb: Option<f64>,
    pub driver_version: Option<String>,
    pub driver_date: Option<String>,
    pub video_processor: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplayProfile {
    pub name: String,
    pub width_px: u32,
    pub height_px: u32,
    pub refresh_rate_hz: Option<u32>,
    #[serde(default)]
    pub scale_percent: Option<u32>,
    #[serde(default)]
    pub orientation: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatteryHealthInfo {
    pub status: String,
    pub charge_percent: Option<u8>,
    pub design_capacity_mwh: Option<u64>,
    pub full_charge_capacity_mwh: Option<u64>,
    pub health_percent: Option<u8>,
    pub cycle_count: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
    #[serde(default)]
    pub motherboard: String,
    #[serde(default)]
    pub bios_version: String,
    #[serde(default)]
    pub architecture: String,
    #[serde(default)]
    pub ram_slots_used: Option<usize>,
    #[serde(default)]
    pub default_gateway: Option<String>,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    #[serde(default)]
    pub network_adapters: Vec<NetworkAdapterProfile>,
    #[serde(default)]
    pub system_type: String,
    #[serde(default)]
    pub os_architecture: String,
    #[serde(default)]
    pub os_display_version: String,
    #[serde(default)]
    pub os_version_full: String,
    #[serde(default)]
    pub os_install_date: Option<String>,
    #[serde(default)]
    pub uptime_seconds: u64,
    #[serde(default)]
    pub motherboard_manufacturer: String,
    #[serde(default)]
    pub motherboard_product: String,
    #[serde(default)]
    pub bios_vendor: String,
    #[serde(default)]
    pub bios_release_date: String,
    #[serde(default)]
    pub cpu_max_mhz: Option<u64>,
    #[serde(default)]
    pub cpu_l2_cache_kb: Option<u64>,
    #[serde(default)]
    pub cpu_l3_cache_kb: Option<u64>,
    #[serde(default)]
    pub virtualization_enabled: Option<bool>,
    #[serde(default)]
    pub ram_installed_gb: Option<f64>,
    #[serde(default)]
    pub ram_slots_total: Option<u32>,
    #[serde(default)]
    pub ram_modules: Vec<RamModuleInfo>,
    #[serde(default)]
    pub gpus: Vec<GpuDeviceProfile>,
    #[serde(default)]
    pub displays: Vec<DisplayProfile>,
    #[serde(default)]
    pub battery: Option<BatteryHealthInfo>,
    #[serde(default)]
    pub primary_adapter_name: Option<String>,
    #[serde(default)]
    pub link_speed_mbps: Option<u64>,
    #[serde(default)]
    pub partial_due_to_standard_mode: bool,
    /// Sensitive Windows identifiers — shown only when user clicks "Show Windows IDs".
    /// ALWAYS stripped by `to_sanitized_llm_profile()` before sending to any LLM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub product_id: Option<String>,
}

impl HardwareProfile {
    /// Returns a privacy-safe copy for LLM tool calls (strips `device_id` and `product_id`).
    pub fn to_sanitized_llm_profile(&self) -> Self {
        let mut clean = self.clone();
        clean.device_id = None;
        clean.product_id = None;
        clean
    }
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

/// Corrects Microsoft's legacy `ProductName` registry quirk (`Windows 10` on Windows 11 builds >= 22000)
/// and formats a crisp `winver`-style string.
pub fn format_windows_os_version(
    raw_product_name: &str,
    display_version: &str,
    build_number: &str,
    ubr: Option<u32>,
) -> (String, String, String) {
    let build_num: u32 = build_number.trim().parse().unwrap_or(0);
    let mut os_name = raw_product_name
        .trim()
        .trim_start_matches("Microsoft ")
        .trim()
        .to_string();
    if os_name.is_empty() {
        os_name = if build_num >= 22000 {
            "Windows 11".to_string()
        } else {
            "Windows 10".to_string()
        };
    } else if build_num >= 22000 && os_name.contains("Windows 10") {
        os_name = os_name.replace("Windows 10", "Windows 11");
    }

    let os_build = match (build_number.trim(), ubr) {
        (b, Some(u)) if !b.is_empty() => format!("{b}.{u}"),
        (b, None) if !b.is_empty() => b.to_string(),
        _ => String::new(),
    };

    let dv = display_version.trim();
    let mut full = os_name.clone();
    if !dv.is_empty() {
        full.push(' ');
        full.push_str(dv);
    }
    if !os_build.is_empty() {
        full.push_str(&format!(" (OS Build {os_build})"));
    }
    (os_name, os_build, full)
}

pub fn classify_system_type(chassis_types: &[u32], has_battery: bool, model_name: &str) -> &'static str {
    if chassis_types
        .iter()
        .any(|c| matches!(c, 8 | 9 | 10 | 11 | 12 | 14 | 18 | 21 | 30 | 31 | 32))
    {
        return "Laptop";
    }
    if chassis_types.iter().any(|c| matches!(c, 15 | 16 | 35 | 36)) {
        return "Workstation";
    }
    if has_battery {
        return "Laptop";
    }
    let lower = model_name.to_ascii_lowercase();
    const LAPTOP_KEYWORDS: &[&str] = &[
        "notebook", "laptop", "thinkpad", "ideapad", "vivobook", "zenbook", "probook",
        "elitebook", "zbook", "pavilion", "envy", "spectre", "victus", "omen",
        "inspiron", "latitude", "vostro", "xps", "surface", "loq", "legion", "rog",
        "tuf", "zephyrus", "predator", "nitro", "swift", "spin", "matebook", "magicbook",
        "gram", "stealth", "blade", "ultrabook", "2-in-1",
    ];
    if LAPTOP_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return "Laptop";
    }
    "Desktop"
}

fn map_smbios_ram_type(code: u32) -> &'static str {
    match code {
        24 => "DDR3",
        26 => "DDR4",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => "RAM",
    }
}

fn map_ram_form_factor(code: u32) -> &'static str {
    match code {
        8 => "DIMM",
        12 => "SODIMM",
        _ => "Module",
    }
}

fn map_battery_status(code: u32) -> &'static str {
    match code {
        1 => "Discharging",
        2 => "AC Connected",
        3 => "Fully Charged",
        4 => "Low",
        5 => "Critical",
        6 | 7 | 8 | 9 => "Charging",
        _ => "Unknown",
    }
}

// ---------------------------------------------------------------------------
// Layer 1: Native Windows Registry & Win32 Wide-Char APIs (100% Standard Mode)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Layer1RegistryData {
    computer_name: String,
    product_name: String,
    display_version: String,
    build_number: String,
    ubr: Option<u32>,
    install_date: Option<String>,
    product_id: Option<String>,
    device_id: Option<String>,
    manufacturer: String,
    model: String,
    mb_manufacturer: String,
    mb_product: String,
    bios_vendor: String,
    bios_version: String,
    bios_release_date: String,
    cpu_model: String,
    cpu_base_mhz: u64,
    installed_ram_gb: Option<f64>,
    usable_ram_gb: f64,
    gpus: Vec<GpuDeviceProfile>,
    displays: Vec<DisplayProfile>,
    has_battery: bool,
    battery_charge_percent: Option<u8>,
    battery_ac_online: bool,
}

#[cfg(target_os = "windows")]
mod win_native {
    use super::{DisplayProfile, GpuDeviceProfile, Layer1RegistryData};
    use chrono::{DateTime, Utc};
    use windows::core::PCWSTR;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, EnumDisplaySettingsW, DEVMODEW, DISPLAY_DEVICEW,
        DISPLAY_DEVICE_ACTIVE, ENUM_CURRENT_SETTINGS,
    };
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, REG_BINARY, REG_DWORD, REG_QWORD, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::System::SystemInformation::{
        ComputerNameDnsHostname, GetComputerNameExW, GetPhysicallyInstalledSystemMemory,
        GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };

    fn to_wide_null(s: &str) -> Vec<u16> {
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v
    }

    fn open_key(root: HKEY, subkey: &str) -> Option<HKEY> {
        let wide = to_wide_null(subkey);
        let mut hkey = HKEY::default();
        let res = unsafe { RegOpenKeyExW(root, PCWSTR(wide.as_ptr()), Some(0), KEY_READ, &mut hkey) };
        if res.is_ok() {
            Some(hkey)
        } else {
            None
        }
    }

    fn reg_read_string(hkey: HKEY, name: &str) -> Option<String> {
        let wide_name = to_wide_null(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut ty),
                None,
                Some(&mut size),
            )
        };
        if res.is_err() || size < 2 || ty != REG_SZ {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let res2 = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if res2.is_err() {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&w| w != 0)
            .collect();
        let s = String::from_utf16_lossy(&u16s).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }

    fn reg_read_u32(hkey: HKEY, name: &str) -> Option<u32> {
        let wide_name = to_wide_null(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut val = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut ty),
                Some((&raw mut val).cast()),
                Some(&mut size),
            )
        };
        if res.is_ok() && ty == REG_DWORD {
            Some(val)
        } else {
            None
        }
    }

    fn reg_read_u64_flexible(hkey: HKEY, name: &str) -> Option<u64> {
        let wide_name = to_wide_null(name);
        let mut ty = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 8];
        let mut size = 8u32;
        let res = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wide_name.as_ptr()),
                None,
                Some(&mut ty),
                Some(buf.as_mut_ptr()),
                Some(&mut size),
            )
        };
        if res.is_err() {
            return None;
        }
        if ty == REG_QWORD && size >= 8 {
            Some(u64::from_le_bytes(buf))
        } else if ty == REG_BINARY && size == 8 {
            Some(u64::from_le_bytes(buf))
        } else if (ty == REG_DWORD || ty == REG_BINARY) && size == 4 {
            Some(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as u64)
        } else {
            None
        }
    }

    fn read_unicode_hostname() -> String {
        let mut size = 0u32;
        let _ = unsafe { GetComputerNameExW(ComputerNameDnsHostname, None, &mut size) };
        if size > 0 {
            let mut buf = vec![0u16; size as usize + 1];
            let mut out_len = buf.len() as u32;
            if unsafe {
                GetComputerNameExW(
                    ComputerNameDnsHostname,
                    Some(windows::core::PWSTR(buf.as_mut_ptr())),
                    &mut out_len,
                )
            }
            .is_ok()
            {
                let name = String::from_utf16_lossy(&buf[..out_len as usize])
                    .trim()
                    .to_string();
                if !name.is_empty() {
                    return name;
                }
            }
        }
        std::env::var("COMPUTERNAME").unwrap_or_else(|_| "WINDOWS-PC".to_string())
    }

    fn read_dpi_scale_percent() -> Option<u32> {
        if let Some(hk) = open_key(HKEY_CURRENT_USER, r"Control Panel\Desktop\WindowMetrics") {
            let dpi = reg_read_u32(hk, "AppliedDPI");
            unsafe {
                let _ = RegCloseKey(hk);
            }
            if let Some(d) = dpi.filter(|&v| v >= 72 && v <= 480) {
                return Some(((d as f64 / 96.0) * 100.0).round() as u32);
            }
        }
        None
    }

    fn read_active_displays() -> Vec<DisplayProfile> {
        let mut displays = Vec::new();
        let scale_percent = read_dpi_scale_percent();
        let mut idx = 0u32;
        loop {
            let mut dev = DISPLAY_DEVICEW {
                cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                ..Default::default()
            };
            let ok = unsafe { EnumDisplayDevicesW(None, idx, &mut dev, 0) }.as_bool();
            if !ok {
                break;
            }
            idx += 1;
            if (dev.StateFlags & DISPLAY_DEVICE_ACTIVE).0 == 0 {
                continue;
            }
            let dev_name_len = dev
                .DeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(dev.DeviceName.len());
            let mut dm = DEVMODEW {
                dmSize: std::mem::size_of::<DEVMODEW>() as u16,
                ..Default::default()
            };
            let got = unsafe {
                EnumDisplaySettingsW(
                    PCWSTR(dev.DeviceName.as_ptr()),
                    ENUM_CURRENT_SETTINGS,
                    &mut dm,
                )
            }
            .as_bool();
            if got && dm.dmPelsWidth >= 640 && dm.dmPelsHeight >= 480 {
                let desc_len = dev
                    .DeviceString
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(dev.DeviceString.len());
                let name = String::from_utf16_lossy(&dev.DeviceString[..desc_len])
                    .trim()
                    .to_string();
                let orientation = if dm.dmPelsWidth >= dm.dmPelsHeight {
                    "Landscape"
                } else {
                    "Portrait"
                }
                .to_string();
                displays.push(DisplayProfile {
                    name: if name.is_empty() {
                        format!("Display {idx}")
                    } else {
                        name
                    },
                    width_px: dm.dmPelsWidth,
                    height_px: dm.dmPelsHeight,
                    refresh_rate_hz: (dm.dmDisplayFrequency > 0).then_some(dm.dmDisplayFrequency),
                    scale_percent,
                    orientation: Some(orientation),
                });
            }
            let _ = dev_name_len;
        }
        displays
    }

    fn read_registry_gpus() -> Vec<GpuDeviceProfile> {
        let mut gpus = Vec::new();
        let class_path = r"SYSTEM\ControlSet001\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
        let Some(root) = open_key(HKEY_LOCAL_MACHINE, class_path) else {
            return gpus;
        };

        let mut index = 0u32;
        loop {
            let mut sub_buf = [0u16; 64];
            let mut sub_len = sub_buf.len() as u32;
            let res = unsafe {
                RegEnumKeyExW(
                    root,
                    index,
                    Some(windows::core::PWSTR(sub_buf.as_mut_ptr())),
                    &mut sub_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            index += 1;
            if res.is_err() {
                break;
            }
            let sub_name = String::from_utf16_lossy(&sub_buf[..sub_len as usize]);
            if sub_name.len() != 4 || !sub_name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let full_sub = format!(r"{class_path}\{sub_name}");
            if let Some(hk) = open_key(HKEY_LOCAL_MACHINE, &full_sub) {
                let desc = reg_read_string(hk, "DriverDesc")
                    .or_else(|| reg_read_string(hk, "HardwareInformation.AdapterString"));
                if let Some(name) = desc {
                    let vram_bytes = reg_read_u64_flexible(hk, "HardwareInformation.qwMemorySize")
                        .or_else(|| reg_read_u64_flexible(hk, "HardwareInformation.MemorySize"));
                    let vram_gb = vram_bytes
                        .filter(|&b| b >= 128 * 1_048_576)
                        .map(|b| ((b as f64 / 1_073_741_824.0) * 10.0).round() / 10.0);
                    let driver_version = reg_read_string(hk, "DriverVersion");
                    let driver_date = reg_read_string(hk, "DriverDate");
                    let chip = reg_read_string(hk, "HardwareInformation.ChipType");
                    gpus.push(GpuDeviceProfile {
                        name,
                        vram_gb,
                        driver_version,
                        driver_date,
                        video_processor: chip,
                    });
                }
                unsafe {
                    let _ = RegCloseKey(hk);
                }
            }
        }
        unsafe {
            let _ = RegCloseKey(root);
        }

        // Drop generic Microsoft Basic Display Adapter when a real GPU exists
        let has_real = gpus
            .iter()
            .any(|g| !g.name.to_ascii_lowercase().contains("basic display"));
        if has_real {
            gpus.retain(|g| !g.name.to_ascii_lowercase().contains("basic display"));
        }
        gpus
    }

    pub fn collect_layer1() -> Layer1RegistryData {
        let mut data = Layer1RegistryData {
            computer_name: read_unicode_hostname(),
            ..Default::default()
        };

        // Windows CurrentVersion
        if let Some(hk) = open_key(
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        ) {
            data.product_name = reg_read_string(hk, "ProductName").unwrap_or_default();
            data.display_version = reg_read_string(hk, "DisplayVersion")
                .or_else(|| reg_read_string(hk, "ReleaseId"))
                .unwrap_or_default();
            data.build_number = reg_read_string(hk, "CurrentBuildNumber")
                .or_else(|| reg_read_string(hk, "CurrentBuild"))
                .unwrap_or_default();
            data.ubr = reg_read_u32(hk, "UBR");
            data.product_id = reg_read_string(hk, "ProductId");
            if let Some(ts) = reg_read_u32(hk, "InstallDate") {
                if let Some(dt) = DateTime::<Utc>::from_timestamp(i64::from(ts), 0) {
                    data.install_date = Some(dt.format("%Y-%m-%d").to_string());
                }
            }
            unsafe {
                let _ = RegCloseKey(hk);
            }
        }

        // Device ID (MachineGuid)
        if let Some(hk) = open_key(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Cryptography") {
            data.device_id = reg_read_string(hk, "MachineGuid");
            unsafe {
                let _ = RegCloseKey(hk);
            }
        }

        // BIOS & System Identity (Standard Mode friendly!)
        if let Some(hk) = open_key(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\BIOS") {
            data.manufacturer = reg_read_string(hk, "SystemManufacturer").unwrap_or_default();
            data.model = reg_read_string(hk, "SystemProductName").unwrap_or_default();
            data.mb_manufacturer = reg_read_string(hk, "BaseBoardManufacturer").unwrap_or_default();
            data.mb_product = reg_read_string(hk, "BaseBoardProduct").unwrap_or_default();
            data.bios_vendor = reg_read_string(hk, "BIOSVendor").unwrap_or_default();
            data.bios_version = reg_read_string(hk, "BIOSVersion").unwrap_or_default();
            data.bios_release_date = reg_read_string(hk, "BIOSReleaseDate").unwrap_or_default();
            unsafe {
                let _ = RegCloseKey(hk);
            }
        }

        // CPU Name & Base Clock
        if let Some(hk) = open_key(
            HKEY_LOCAL_MACHINE,
            r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        ) {
            data.cpu_model = reg_read_string(hk, "ProcessorNameString").unwrap_or_default();
            data.cpu_base_mhz = reg_read_u32(hk, "~MHz").map(u64::from).unwrap_or(0);
            unsafe {
                let _ = RegCloseKey(hk);
            }
        }

        // Installed RAM vs Usable RAM
        let mut installed_kb = 0u64;
        if unsafe { GetPhysicallyInstalledSystemMemory(&mut installed_kb) }.is_ok()
            && installed_kb >= 512 * 1024
        {
            data.installed_ram_gb =
                Some(((installed_kb as f64 / 1_048_576.0) * 10.0).round() / 10.0);
        }

        let mut mem_status = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut mem_status) }.is_ok() {
            data.usable_ram_gb =
                ((mem_status.ullTotalPhys as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
        }

        // GPUs & Displays (instant Win32 APIs)
        data.gpus = read_registry_gpus();
        data.displays = read_active_displays();

        // Battery presence & live status
        let mut pwr = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut pwr) }.is_ok() {
            data.has_battery = pwr.BatteryFlag != 128 && pwr.BatteryFlag != 255;
            data.battery_ac_online = pwr.ACLineStatus == 1;
            if data.has_battery && pwr.BatteryLifePercent <= 100 {
                data.battery_charge_percent = Some(pwr.BatteryLifePercent);
            }
        }

        data
    }
}

#[cfg(not(target_os = "windows"))]
mod win_native {
    use super::Layer1RegistryData;

    #[cfg(target_os = "linux")]
    fn read_trimmed(path: &str) -> String {
        std::fs::read_to_string(path)
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    #[cfg(target_os = "linux")]
    fn is_placeholder_dmi(value: &str) -> bool {
        let lower = value.trim().to_ascii_lowercase();
        lower.is_empty()
            || matches!(
                lower.as_str(),
                "none"
                    | "unknown"
                    | "default string"
                    | "system manufacturer"
                    | "system product name"
                    | "to be filled by o.e.m."
                    | "to be filled by oem"
            )
    }

    pub fn collect_layer1() -> Layer1RegistryData {
        #[cfg(target_os = "linux")]
        {
            let raw_vendor = read_trimmed("/sys/class/dmi/id/sys_vendor");
            let raw_model = read_trimmed("/sys/class/dmi/id/product_name");
            let raw_board_vendor = read_trimmed("/sys/class/dmi/id/board_vendor");
            let raw_board_name = read_trimmed("/sys/class/dmi/id/board_name");
            let raw_bios_vendor = read_trimmed("/sys/class/dmi/id/bios_vendor");
            let raw_bios_version = read_trimmed("/sys/class/dmi/id/bios_version");
            let raw_bios_date = read_trimmed("/sys/class/dmi/id/bios_date");
            let host = sysinfo::System::host_name()
                .ok()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| std::env::var("HOSTNAME").ok())
                .unwrap_or_else(|| "PC".to_string());
            let clean = |value: String| {
                if is_placeholder_dmi(&value) {
                    String::new()
                } else {
                    value
                }
            };
            Layer1RegistryData {
                computer_name: host,
                manufacturer: clean(raw_vendor),
                model: clean(raw_model),
                mb_manufacturer: clean(raw_board_vendor),
                mb_product: clean(raw_board_name),
                bios_vendor: clean(raw_bios_vendor),
                bios_version: clean(raw_bios_version),
                bios_release_date: clean(raw_bios_date),
                ..Default::default()
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Layer1RegistryData {
                computer_name: std::env::var("HOSTNAME").unwrap_or_else(|_| "PC".to_string()),
                ..Default::default()
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn resolve_os_version(l1: &Layer1RegistryData) -> (String, String, String) {
    format_windows_os_version(
        &l1.product_name,
        &l1.display_version,
        &l1.build_number,
        l1.ubr,
    )
}

#[cfg(not(target_os = "windows"))]
fn resolve_os_version(_l1: &Layer1RegistryData) -> (String, String, String) {
    let os_name = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|content| crate::platform::parse_os_release_pretty(&content))
        .or_else(|| {
            sysinfo::System::long_os_version()
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| {
            if cfg!(target_os = "linux") {
                "Linux".to_string()
            } else {
                std::env::consts::OS.to_string()
            }
        });
    let kernel = sysinfo::System::kernel_version().unwrap_or_default();
    let full = if kernel.trim().is_empty() {
        os_name.clone()
    } else {
        format!("{os_name} (Kernel {kernel})")
    };
    (os_name, kernel, full)
}

// ---------------------------------------------------------------------------
// Layer 2: Isolated UTF-8 PowerShell CIM Queries (Per-query try/catch!)
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RawRamModule {
    bank_label: Option<String>,
    capacity_bytes: Option<u64>,
    speed_mhz: Option<u32>,
    manufacturer: Option<String>,
    form_factor_code: Option<u32>,
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct LinuxRamModule {
    bank_label: Option<String>,
    capacity_bytes: Option<u64>,
    speed_mhz: Option<u32>,
    manufacturer: Option<String>,
    form_factor: Option<String>,
}

#[cfg(target_os = "linux")]
impl From<LinuxRamModule> for RawRamModule {
    fn from(linux: LinuxRamModule) -> Self {
        RawRamModule {
            bank_label: linux.bank_label,
            capacity_bytes: linux.capacity_bytes,
            speed_mhz: linux.speed_mhz,
            manufacturer: linux.manufacturer,
            form_factor_code: None,
        }
    }
}

#[derive(Deserialize)]
struct RawDriveMapEntry {
    drive_letter: Option<String>,
    model: Option<String>,
    interface_type: Option<String>,
    health_status: Option<String>,
}

#[derive(Deserialize)]
struct RawWmiAdapter {
    name: Option<String>,
    description: Option<String>,
    kind: Option<String>,
    ipv4: Option<String>,
    subnet_mask: Option<String>,
    gateway: Option<String>,
    mac_address: Option<String>,
    link_speed_mbps: Option<u64>,
    dns_servers: Option<Vec<String>>,
    is_up: Option<bool>,
}

#[derive(Deserialize)]
struct RawBattery {
    status_code: Option<u32>,
    charge_percent: Option<u32>,
    design_mwh: Option<u64>,
    full_mwh: Option<u64>,
    cycle_count: Option<u32>,
}

#[derive(Deserialize)]
struct RawGpuItem {
    name: Option<String>,
    vram_bytes: Option<u64>,
    driver_version: Option<String>,
    driver_date: Option<String>,
    video_processor: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawWmiExtended {
    os_arch: Option<String>,
    chassis_types: Option<Vec<u32>>,
    cpu_max_mhz: Option<u64>,
    cpu_l2_kb: Option<u64>,
    cpu_l3_kb: Option<u64>,
    virtualization: Option<bool>,
    ram_type_code: Option<u32>,
    ram_speed_mhz: Option<u32>,
    ram_slots_used: Option<usize>,
    ram_slots_total: Option<u32>,
    ram_modules: Option<Vec<RawRamModule>>,
    drive_map: Option<Vec<RawDriveMapEntry>>,
    gpus: Option<Vec<RawGpuItem>>,
    battery: Option<RawBattery>,
    adapters: Option<Vec<RawWmiAdapter>>,
}

#[cfg(target_os = "windows")]
fn probe_layer2_cim_isolated() -> Option<RawWmiExtended> {
    let script = r#"
$OutputEncoding = [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$ErrorActionPreference = 'SilentlyContinue'

$osArch = $null
try { $os = Get-CimInstance Win32_OperatingSystem | Select-Object -First 1; if ($os.OSArchitecture) { $osArch = $os.OSArchitecture.Trim() } } catch {}

$chassis = @()
try { $enc = Get-CimInstance Win32_SystemEnclosure | Select-Object -First 1; if ($enc.ChassisTypes) { $chassis = @($enc.ChassisTypes | ForEach-Object { [uint32]$_ }) } } catch {}

$cpuMax = $null; $cpuL2 = $null; $cpuL3 = $null; $cpuVirt = $null
try {
    $cpu = Get-CimInstance Win32_Processor | Select-Object -First 1
    if ($cpu) {
        if ($cpu.MaxClockSpeed) { $cpuMax = [uint64]$cpu.MaxClockSpeed }
        if ($cpu.L2CacheSize) { $cpuL2 = [uint64]$cpu.L2CacheSize }
        if ($cpu.L3CacheSize) { $cpuL3 = [uint64]$cpu.L3CacheSize }
        if ($cpu.VirtualizationFirmwareEnabled -ne $null) { $cpuVirt = [bool]$cpu.VirtualizationFirmwareEnabled }
    }
} catch {}

$ramType = 0; $ramSpeed = 0; $ramUsed = 0; $ramTotalSlots = $null; $ramMods = @()
try {
    $mems = @(Get-CimInstance Win32_PhysicalMemory)
    $ramUsed = $mems.Count
    $first = $mems | Select-Object -First 1
    if ($first) {
        if ($first.SMBIOSMemoryType) { $ramType = [uint32]$first.SMBIOSMemoryType }
        if ($first.ConfiguredClockSpeed) { $ramSpeed = [uint32]$first.ConfiguredClockSpeed }
        elseif ($first.Speed) { $ramSpeed = [uint32]$first.Speed }
    }
    foreach ($m in $mems) {
        $ramMods += [PSCustomObject]@{
            bank_label = if ($m.DeviceLocator) { $m.DeviceLocator.Trim() } elseif ($m.BankLabel) { $m.BankLabel.Trim() } else { 'Slot' }
            capacity_bytes = if ($m.Capacity) { [uint64]$m.Capacity } else { 0 }
            speed_mhz = if ($m.ConfiguredClockSpeed) { [uint32]$m.ConfiguredClockSpeed } elseif ($m.Speed) { [uint32]$m.Speed } else { 0 }
            manufacturer = if ($m.Manufacturer) { $m.Manufacturer.Trim() } else { '' }
            form_factor_code = if ($m.FormFactor) { [uint32]$m.FormFactor } else { 0 }
        }
    }
} catch {}
try {
    $arr = Get-CimInstance Win32_PhysicalMemoryArray | Measure-Object -Property MemoryDevices -Sum
    if ($arr -and $arr.Sum -gt 0) { $ramTotalSlots = [uint32]$arr.Sum }
} catch {}

$physHealth = @{}
try {
    Get-PhysicalDisk | ForEach-Object {
        if ($_.FriendlyName) { $physHealth[$_.FriendlyName.Trim().ToLower()] = @{ health = [string]$_.HealthStatus; bus = [string]$_.BusType } }
    }
} catch {}

$driveMap = @()
try {
    $drives = @(Get-CimInstance Win32_DiskDrive)
    foreach ($disk in $drives) {
        $mName = if ($disk.Model) { $disk.Model.Trim() } else { '' }
        $ph = $physHealth[$mName.ToLower()]
        $iface = if ($ph -and $ph.bus) { $ph.bus } elseif ($disk.InterfaceType) { $disk.InterfaceType.Trim() } else { $null }
        $health = if ($ph -and $ph.health) { $ph.health } else { $null }
        try {
            $parts = Get-CimAssociatedInstance -InputObject $disk -ResultClassName Win32_DiskPartition
            foreach ($p in $parts) {
                $ldisks = Get-CimAssociatedInstance -InputObject $p -ResultClassName Win32_LogicalDisk
                foreach ($ld in $ldisks) {
                    if ($ld.DeviceID) {
                        $driveMap += [PSCustomObject]@{
                            drive_letter = [string]$ld.DeviceID
                            model = $mName
                            interface_type = $iface
                            health_status = $health
                        }
                    }
                }
            }
        } catch {}
    }
} catch {}

$gpus = @()
try {
    $gpuList = @(Get-CimInstance Win32_VideoController)
    foreach ($g in $gpuList) {
        if (-not $g.Name) { continue }
        $dDate = if ($g.DriverDate) { $g.DriverDate.ToString('yyyy-MM-dd', [System.Globalization.CultureInfo]::InvariantCulture) } else { $null }
        $gpus += [PSCustomObject]@{
            name = $g.Name.Trim()
            vram_bytes = if ($g.AdapterRAM) { [uint64]$g.AdapterRAM } else { 0 }
            driver_version = if ($g.DriverVersion) { $g.DriverVersion.Trim() } else { $null }
            driver_date = $dDate
            video_processor = if ($g.VideoProcessor) { $g.VideoProcessor.Trim() } else { $null }
        }
    }
} catch {}

$batObj = $null
try {
    $bat = Get-CimInstance Win32_Battery | Select-Object -First 1
    if ($bat) {
        $design = $null; $full = $null; $cycles = $null
        try { $st = Get-CimInstance -Namespace root\wmi -ClassName BatteryStaticData | Select-Object -First 1; if ($st.DesignedCapacity) { $design = [uint64]$st.DesignedCapacity } } catch {}
        try { $fc = Get-CimInstance -Namespace root\wmi -ClassName BatteryFullChargedCapacity | Select-Object -First 1; if ($fc.FullChargedCapacity) { $full = [uint64]$fc.FullChargedCapacity } } catch {}
        try { $cy = Get-CimInstance -Namespace root\wmi -ClassName BatteryCycleCount | Select-Object -First 1; if ($cy.CycleCount) { $cycles = [uint32]$cy.CycleCount } } catch {}
        $batObj = [PSCustomObject]@{
            status_code = if ($bat.BatteryStatus -ne $null) { [uint32]$bat.BatteryStatus } else { 0 }
            charge_percent = if ($bat.EstimatedChargeRemaining -ne $null) { [uint32]$bat.EstimatedChargeRemaining } else { $null }
            design_mwh = $design
            full_mwh = $full
            cycle_count = $cycles
        }
    }
} catch {}

$adapters = @()
try {
    $configs = Get-CimInstance Win32_NetworkAdapterConfiguration -Filter 'IPEnabled = TRUE'
    $physMap = @{}
    Get-CimInstance Win32_NetworkAdapter | ForEach-Object { if ($_.Index -ne $null) { $physMap[[string]$_.Index] = $_ } }
    foreach ($cfg in $configs) {
        $na = $physMap[[string]$cfg.Index]
        $desc = if ($cfg.Description) { $cfg.Description.Trim() } else { '' }
        $netName = if ($na.NetConnectionID) { $na.NetConnectionID.Trim() } else { $desc }
        $dl = "$netName $desc".ToLower()
        if ($dl -match 'loopback|teredo|isatap|wan miniport|npcap') { continue }
        $kind = if ($dl -match 'wi-fi|wifi|wireless|802\.11') { 'Wi-Fi' }
                elseif ($dl -match 'virtual|hyper-v|vmware|virtualbox|tailscale|docker|wsl|vpn|tap-|tun') { 'Virtual' }
                elseif ($dl -match 'ethernet|lan|realtek pcie|intel\(r\) ethernet|killer e') { 'Ethernet' }
                else { 'Other' }
        $ipv4 = @($cfg.IPAddress | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' }) | Select-Object -First 1
        $mask = @($cfg.IPSubnet | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' }) | Select-Object -First 1
        $gw = @($cfg.DefaultIPGateway | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' }) | Select-Object -First 1
        $dns = @($cfg.DNSServerSearchOrder | Where-Object { $_ -match '^\d+\.\d+\.\d+\.\d+$' })
        $speedMbps = if ($na.Speed -and [uint64]$na.Speed -gt 0 -and [uint64]$na.Speed -lt 1000000000000) {
            [uint64][math]::Round([double]$na.Speed / 1000000)
        } else { 0 }
        $adapters += [PSCustomObject]@{
            name = $netName
            description = $desc
            kind = $kind
            ipv4 = if ($ipv4) { [string]$ipv4 } else { $null }
            subnet_mask = if ($mask) { [string]$mask } else { $null }
            gateway = if ($gw) { [string]$gw } else { $null }
            mac_address = if ($cfg.MACAddress) { [string]$cfg.MACAddress } else { $null }
            link_speed_mbps = $speedMbps
            dns_servers = $dns
            is_up = $true
        }
    }
} catch {}

[PSCustomObject]@{
    os_arch = $osArch
    chassis_types = $chassis
    cpu_max_mhz = $cpuMax
    cpu_l2_kb = $cpuL2
    cpu_l3_kb = $cpuL3
    virtualization = $cpuVirt
    ram_type_code = $ramType
    ram_speed_mhz = $ramSpeed
    ram_slots_used = $ramUsed
    ram_slots_total = $ramTotalSlots
    ram_modules = $ramMods
    drive_map = $driveMap
    gpus = $gpus
    battery = $batObj
    adapters = $adapters
} | ConvertTo-Json -Compress -Depth 5
"#;

    let out = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<RawWmiExtended>(trimmed).ok()
}

#[cfg(target_os = "linux")]
fn probe_layer2_cim_isolated() -> Option<RawWmiExtended> {
    // Linux Layer 2: read DMI memory tables once via the privileged polkit helper
    // (`com.aegispc.Helper1`) when installed, otherwise direct `dmidecode`.
    // When unavailable, falls back gracefully to /proc/meminfo total (Layer 1).
    let (mem_text, arr_text) = read_linux_dmi_memory_texts()?;
    let ram_modules = parse_dmidecode_memory_text(&mem_text);
    if ram_modules.is_empty() {
        return None;
    }
    let ram_slots_used = ram_modules.len();
    let ram_slots_total = parse_dmidecode_slot_count(&arr_text);
    let ram_speed_mhz = ram_modules
        .iter()
        .filter_map(|m| m.speed_mhz)
        .max();
    let ram_type_code = ram_modules
        .first()
        .and_then(|m| m.form_factor.as_ref())
        .and_then(|s| parse_ddr_type_code(s));
    
    Some(RawWmiExtended {
        ram_modules: Some(ram_modules.into_iter().map(|m| m.into()).collect()),
        ram_slots_used: Some(ram_slots_used),
        ram_slots_total,
        ram_speed_mhz,
        ram_type_code,
        ..Default::default()
    })
}

#[cfg(target_os = "linux")]
fn read_linux_dmi_memory_texts() -> Option<(String, String)> {
    // Pass interactive=false during automatic cached probes so app startup
    // never pops up an unexpected polkit password dialog; cached auth tickets
    // or local polkit rules still return full DMI memory stick details.
    if crate::platform::helper::probe_helper_status().available {
        if let Ok((mem_text, arr_text)) = crate::platform::helper::call_read_dmi_memory(false) {
            return Some((mem_text, arr_text));
        }
    }
    let mem_out = hidden_command("dmidecode")
        .args(["-t", "memory"])
        .output()
        .ok()
        .filter(|out| out.status.success())?;
    let arr_text = hidden_command("dmidecode")
        .args(["-t", "16"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    Some((
        String::from_utf8_lossy(&mem_out.stdout).into_owned(),
        arr_text,
    ))
}

#[cfg(target_os = "linux")]
fn parse_dmidecode_memory_text(text: &str) -> Vec<LinuxRamModule> {
    let mut modules = Vec::new();
    let mut current = LinuxRamModule::default();
    let mut in_device = false;
    
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Memory Device") {
            if in_device && current.capacity_bytes.unwrap_or(0) > 0 {
                modules.push(current);
            }
            current = LinuxRamModule::default();
            in_device = true;
            continue;
        }
        if !in_device {
            continue;
        }
        if let Some(value) = trimmed.strip_prefix("Locator: ") {
            current.bank_label = Some(value.to_string());
        } else if let Some(value) = trimmed.strip_prefix("Size: ") {
            if !value.contains("No Module Installed") {
                current.capacity_bytes = parse_dmidecode_size(value);
            }
        } else if let Some(value) = trimmed.strip_prefix("Speed: ") {
            if let Some(mhz) = value.split_whitespace().next().and_then(|s| s.parse::<u32>().ok()) {
                if mhz > 0 {
                    current.speed_mhz = Some(mhz);
                }
            }
        } else if let Some(value) = trimmed.strip_prefix("Manufacturer: ") {
            if !value.is_empty() && value != "Unknown" && value != "NO DIMM" {
                current.manufacturer = Some(value.to_string());
            }
        } else if let Some(value) = trimmed.strip_prefix("Type: ") {
            current.form_factor = Some(value.to_string());
        } else if let Some(value) = trimmed.strip_prefix("Form Factor: ") {
            if current.form_factor.is_none() {
                current.form_factor = Some(value.to_string());
            }
        }
    }
    if in_device && current.capacity_bytes.unwrap_or(0) > 0 {
        modules.push(current);
    }
    modules
}

#[cfg(target_os = "linux")]
fn parse_dmidecode_size(value: &str) -> Option<u64> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let number: u64 = parts[0].parse().ok()?;
    let multiplier = match parts[1] {
        "MB" => 1_048_576,
        "GB" => 1_073_741_824,
        "TB" => 1_099_511_627_776,
        _ => return None,
    };
    Some(number * multiplier)
}

#[cfg(target_os = "linux")]
fn parse_dmidecode_slot_count(text: &str) -> Option<u32> {
    for line in text.lines() {
        if let Some(value) = line.trim().strip_prefix("Number Of Devices: ") {
            if let Ok(count) = value.parse::<u32>() {
                return Some(count);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn parse_ddr_type_code(type_str: &str) -> Option<u32> {
    match type_str {
        "DDR" => Some(20),
        "DDR2" => Some(21),
        "DDR3" => Some(24),
        "DDR4" => Some(26),
        "DDR5" => Some(34),
        "LPDDR4" => Some(30),
        "LPDDR5" => Some(33),
        _ => None,
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn probe_layer2_cim_isolated() -> Option<RawWmiExtended> {
    None
}

fn collect_hardware_profile_fresh() -> HardwareProfile {
    let is_admin = is_current_process_elevated();
    let l1 = win_native::collect_layer1();
    let l2 = probe_layer2_cim_isolated();

    let mut cpu_physical_cores = 0usize;
    let mut cpu_logical_cores = 0usize;
    let mut sysinfo_cpu_model = String::new();
    let mut sysinfo_cpu_mhz = 0u64;
    let mut sysinfo_ram_gb = 0.0f64;
    let uptime_seconds = System::uptime().unwrap_or(0);

    if let Ok(mut sys) = System::new() {
        sys.refresh_cpu_all();
        sys.refresh_memory();
        cpu_logical_cores = sys.cpus().len();
        cpu_physical_cores = System::physical_core_count().unwrap_or(cpu_logical_cores);
        if let Some(first) = sys.cpus().first() {
            sysinfo_cpu_model = first.brand().trim().to_string();
            sysinfo_cpu_mhz = first.frequency();
        }
        sysinfo_ram_gb = ((sys.total_memory() as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
    }

    let (os_name, os_build, os_version_full) = resolve_os_version(&l1);

    let architecture = l2
        .as_ref()
        .and_then(|w| w.os_arch.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "64-bit".to_string());

    let manufacturer = if !l1.manufacturer.is_empty() {
        l1.manufacturer.clone()
    } else {
        String::new()
    };
    let model = if !l1.model.is_empty() {
        l1.model.clone()
    } else {
        String::new()
    };

    let cpu_model = if !l1.cpu_model.is_empty() {
        l1.cpu_model
    } else if !sysinfo_cpu_model.is_empty() {
        sysinfo_cpu_model
    } else {
        "Processor".to_string()
    };
    let cpu_base_mhz = if l1.cpu_base_mhz > 0 {
        l1.cpu_base_mhz
    } else {
        sysinfo_cpu_mhz
    };

    // Map drive letters (C:, D:) -> real physical model names
    let mut drive_lookup: HashMap<String, &RawDriveMapEntry> = HashMap::new();
    if let Some(list) = l2.as_ref().and_then(|w| w.drive_map.as_ref()) {
        for entry in list {
            if let Some(ref letter) = entry.drive_letter {
                drive_lookup.insert(letter.trim().to_ascii_uppercase(), entry);
            }
        }
    }

    let mut storage_drives = Vec::new();
    if let Ok(disks) = Disks::new_with_refreshed_list() {
        for disk in disks.iter() {
            let mount = disk
                .mount_point()
                .to_string_lossy()
                .trim_end_matches('\\')
                .to_string();
            let total_bytes = disk.total_space();
            let free_bytes = disk.available_space();
            let total_gb = ((total_bytes as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
            let free_gb = ((free_bytes as f64 / 1_073_741_824.0) * 10.0).round() / 10.0;
            let free_percent = if total_bytes > 0 {
                Some(
                    ((free_bytes as f64 / total_bytes as f64) * 100.0)
                        .round()
                        .clamp(0.0, 100.0) as u8,
                )
            } else {
                None
            };

            let meta = drive_lookup.get(&mount.to_ascii_uppercase()).copied();
            let model_str = meta
                .and_then(|m| m.model.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    let vol = disk.name().to_string_lossy().trim().to_string();
                    if !vol.is_empty() {
                        vol
                    } else {
                        String::new()
                    }
                });
            let iface = meta.and_then(|m| m.interface_type.clone());
            let kind = {
                let ml = model_str.to_ascii_lowercase();
                let il = iface.as_deref().unwrap_or("").to_ascii_lowercase();
                if ml.contains("nvme") || il.contains("nvme") {
                    "NVMe"
                } else if matches!(disk.kind(), DiskKind::SSD) || ml.contains("ssd") {
                    "SSD"
                } else if matches!(disk.kind(), DiskKind::HDD) {
                    "HDD"
                } else {
                    "Drive"
                }
            }
            .to_string();

            storage_drives.push(StorageDriveProfile {
                mount,
                model: model_str,
                kind,
                total_gb,
                free_gb,
                interface_type: iface,
                health_status: meta.and_then(|m| m.health_status.clone()),
                free_percent,
            });
        }
    }

    // RAM Modules & Installed vs Usable
    let ram_total_gb = if l1.usable_ram_gb > 0.0 {
        l1.usable_ram_gb
    } else {
        sysinfo_ram_gb
    };
    let ram_type = l2
        .as_ref()
        .and_then(|w| w.ram_type_code)
        .map(map_smbios_ram_type)
        .unwrap_or("RAM")
        .to_string();
    let ram_speed_mhz = l2
        .as_ref()
        .and_then(|w| w.ram_speed_mhz)
        .filter(|&v| v > 0);
    let ram_slots_used = l2
        .as_ref()
        .and_then(|w| w.ram_slots_used)
        .filter(|&c| c > 0);
    let ram_slots_total = l2
        .as_ref()
        .and_then(|w| w.ram_slots_total)
        .filter(|&c| c > 0)
        .map(|total| total.max(ram_slots_used.unwrap_or(0) as u32));

    let ram_modules: Vec<RamModuleInfo> = l2
        .as_ref()
        .and_then(|w| w.ram_modules.as_ref())
        .map(|list| {
            list.iter()
                .map(|m| {
                    #[cfg(target_os = "linux")]
                    let form_factor = {
                        // On Linux, dmidecode gives us the Type field directly (DDR4, DDR5, etc)
                        // We should display that as the form_factor
                        let ff_code = m.form_factor_code.unwrap_or(0);
                        if ff_code == 0 {
                            "DIMM".to_string()
                        } else {
                            map_ram_form_factor(ff_code).to_string()
                        }
                    };
                    #[cfg(not(target_os = "linux"))]
                    let form_factor = map_ram_form_factor(m.form_factor_code.unwrap_or(0)).to_string();
                    
                    RamModuleInfo {
                        bank_label: m.bank_label.clone().unwrap_or_else(|| "Slot".to_string()),
                        capacity_gb: ((m.capacity_bytes.unwrap_or(0) as f64 / 1_073_741_824.0) * 10.0)
                            .round()
                            / 10.0,
                        speed_mhz: m.speed_mhz.filter(|&v| v > 0),
                        manufacturer: m.manufacturer.clone().unwrap_or_default(),
                        form_factor,
                    }
                })
                .collect()
        })
        .unwrap_or_default();

    let mod_sum: f64 = ram_modules.iter().map(|m| m.capacity_gb).sum();
    let ram_installed_gb = if mod_sum >= 1.0 {
        Some((mod_sum * 10.0).round() / 10.0)
    } else {
        l1.installed_ram_gb
    };

    let ram_summary = match (ram_installed_gb, ram_type.as_str(), ram_speed_mhz) {
        (Some(inst), rt, Some(spd)) if rt != "RAM" && (inst - ram_total_gb).abs() > 0.3 => {
            format!("{inst:.1} GB ({ram_total_gb:.1} GB usable) {rt} {spd} MHz")
        }
        (_, rt, Some(spd)) if rt != "RAM" => format!("{ram_total_gb:.1} GB {rt} {spd} MHz"),
        (_, rt, None) if rt != "RAM" => format!("{ram_total_gb:.1} GB {rt}"),
        _ => format!("{ram_total_gb:.1} GB RAM"),
    };

    // Merge Registry GPUs (accurate 64-bit VRAM!) with CIM GPUs if registry returned none
    let gpus = if !l1.gpus.is_empty() {
        l1.gpus
    } else {
        l2.as_ref()
            .and_then(|w| w.gpus.as_ref())
            .map(|list| {
                list.iter()
                    .filter_map(|g| {
                        let name = g.name.clone()?;
                        if name.trim().is_empty() {
                            return None;
                        }
                        Some(GpuDeviceProfile {
                            name,
                            vram_gb: g
                                .vram_bytes
                                .filter(|&b| b >= 128 * 1_048_576)
                                .map(|b| ((b as f64 / 1_073_741_824.0) * 10.0).round() / 10.0),
                            driver_version: g.driver_version.clone(),
                            driver_date: g.driver_date.clone(),
                            video_processor: g.video_processor.clone(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    let primary_gpu = gpus.first();
    let gpu_name = primary_gpu.map(|g| g.name.clone()).unwrap_or_default();
    let gpu_vram_gb = primary_gpu.and_then(|g| g.vram_gb);

    // Battery (combine Layer 1 Win32 live status with Layer 2 wear/cycles)
    let battery = match (l2.as_ref().and_then(|w| w.battery.as_ref()), l1.has_battery) {
        (Some(b), _) => {
            let health_percent = match (b.design_mwh, b.full_mwh) {
                (Some(d), Some(f)) if d > 0 => {
                    Some(((f as f64 / d as f64) * 100.0).round().clamp(0.0, 100.0) as u8)
                }
                _ => None,
            };
            Some(BatteryHealthInfo {
                status: map_battery_status(b.status_code.unwrap_or(0)).to_string(),
                charge_percent: b
                    .charge_percent
                    .map(|p| p.min(100) as u8)
                    .or(l1.battery_charge_percent),
                design_capacity_mwh: b.design_mwh.filter(|&v| v > 0),
                full_charge_capacity_mwh: b.full_mwh.filter(|&v| v > 0),
                health_percent,
                cycle_count: b.cycle_count.filter(|&v| v > 0),
            })
        }
        (None, true) => Some(BatteryHealthInfo {
            status: if l1.battery_ac_online {
                "AC Connected"
            } else {
                "Discharging"
            }
            .to_string(),
            charge_percent: l1.battery_charge_percent,
            design_capacity_mwh: None,
            full_charge_capacity_mwh: None,
            health_percent: None,
            cycle_count: None,
        }),
        (None, false) => None,
    };

    let chassis_slice = l2
        .as_ref()
        .and_then(|w| w.chassis_types.as_deref())
        .unwrap_or(&[]);
    let system_type = classify_system_type(chassis_slice, battery.is_some(), &model).to_string();

    let mut network_adapters: Vec<NetworkAdapterProfile> = l2
        .as_ref()
        .and_then(|w| w.adapters.as_ref())
        .map(|list| {
            list.iter()
                .map(|a| NetworkAdapterProfile {
                    name: a.name.clone().unwrap_or_else(|| "Adapter".to_string()),
                    description: a.description.clone().unwrap_or_default(),
                    kind: a.kind.clone().unwrap_or_else(|| "Other".to_string()),
                    ipv4: a.ipv4.clone(),
                    subnet_mask: a.subnet_mask.clone(),
                    gateway: a.gateway.clone(),
                    mac_address: a.mac_address.clone(),
                    link_speed_mbps: a.link_speed_mbps.filter(|&s| s > 0),
                    dns_servers: a.dns_servers.clone().unwrap_or_default(),
                    is_up: a.is_up.unwrap_or(true),
                })
                .collect()
        })
        .unwrap_or_default();

    network_adapters.sort_by_key(|a| {
        let kind_rank = match a.kind.as_str() {
            "Ethernet" => 0,
            "Wi-Fi" => 1,
            "Other" => 2,
            _ => 3,
        };
        let gw_rank = if a.gateway.is_some() { 0 } else { 1 };
        (gw_rank, kind_rank)
    });

    let primary_adapter = network_adapters
        .iter()
        .find(|a| a.gateway.is_some())
        .or_else(|| network_adapters.first());
    let default_gateway = primary_adapter.and_then(|a| a.gateway.clone());
    let dns_servers = primary_adapter
        .map(|a| a.dns_servers.clone())
        .unwrap_or_default();
    let primary_adapter_name = primary_adapter.map(|a| {
        if !a.description.is_empty() {
            a.description.clone()
        } else {
            a.name.clone()
        }
    });
    let link_speed_mbps = primary_adapter.and_then(|a| a.link_speed_mbps);

    let motherboard = format!("{} {}", l1.mb_manufacturer, l1.mb_product)
        .trim()
        .to_string();

    let missing_advanced = storage_drives.iter().any(|d| d.health_status.is_none())
        || battery
            .as_ref()
            .map(|b| b.health_percent.is_none())
            .unwrap_or(false)
        || ram_slots_total.is_none();
    let partial_due_to_standard_mode = !is_admin && missing_advanced;

    HardwareProfile {
        computer_name: l1.computer_name,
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
        local_ipv4: detect_primary_lan_ipv4()
            .or_else(|| primary_adapter.and_then(|a| a.ipv4.clone())),
        is_admin,
        motherboard,
        bios_version: l1.bios_version,
        architecture: architecture.clone(),
        ram_slots_used,
        default_gateway,
        dns_servers,
        network_adapters,
        system_type,
        os_architecture: architecture,
        os_display_version: l1.display_version,
        os_version_full,
        os_install_date: l1.install_date,
        uptime_seconds,
        motherboard_manufacturer: l1.mb_manufacturer,
        motherboard_product: l1.mb_product,
        bios_vendor: l1.bios_vendor,
        bios_release_date: l1.bios_release_date,
        cpu_max_mhz: l2.as_ref().and_then(|w| w.cpu_max_mhz),
        cpu_l2_cache_kb: l2.as_ref().and_then(|w| w.cpu_l2_kb),
        cpu_l3_cache_kb: l2.as_ref().and_then(|w| w.cpu_l3_kb),
        virtualization_enabled: l2.as_ref().and_then(|w| w.virtualization),
        ram_installed_gb,
        ram_slots_total,
        ram_modules,
        gpus,
        displays: l1.displays,
        battery,
        primary_adapter_name,
        link_speed_mbps,
        partial_due_to_standard_mode,
        device_id: l1.device_id,
        product_id: l1.product_id,
    }
}

/// Concise 3-line anchor summary injected into AI prompts (zero sensitive IDs, zero invented facts).
pub fn format_hardware_anchor_summary(hw: &HardwareProfile) -> String {
    let sys_type = if hw.system_type.is_empty() {
        classify_system_type(&[], hw.battery.is_some(), &hw.model)
    } else {
        hw.system_type.as_str()
    };

    let os_label = if !hw.os_version_full.is_empty() {
        hw.os_version_full.clone()
    } else if !hw.os_build.is_empty() {
        format!("{} (Build {})", hw.os_name, hw.os_build)
    } else {
        hw.os_name.clone()
    };

    let host_label = match (hw.manufacturer.trim(), hw.model.trim()) {
        (m, md) if !m.is_empty() && !md.is_empty() => format!("{md} ({m})"),
        (_, md) if !md.is_empty() => md.to_string(),
        (m, _) if !m.is_empty() => m.to_string(),
        _ => hw.computer_name.clone(),
    };

    let ram_part = match (hw.ram_installed_gb, hw.ram_slots_used, hw.ram_slots_total) {
        (Some(inst), Some(used), Some(total)) => format!(
            "RAM: {:.1} GB usable / {:.1} GB installed ({} {}, {}/{} slots used)",
            hw.ram_total_gb,
            inst,
            hw.ram_type,
            hw.ram_speed_mhz
                .map(|m| format!("{m} MHz"))
                .unwrap_or_default(),
            used,
            total
        ),
        (Some(inst), _, _) => format!(
            "RAM: {:.1} GB usable / {:.1} GB installed ({})",
            hw.ram_total_gb, inst, hw.ram_type
        ),
        _ => format!("RAM: {}", hw.ram_summary),
    };

    let gpu_part = if !hw.gpu_name.is_empty() {
        match hw.gpu_vram_gb {
            Some(vram) => format!("GPU: {} ({:.1} GB VRAM)", hw.gpu_name, vram),
            None => format!("GPU: {}", hw.gpu_name),
        }
    } else {
        String::new()
    };

    let display_part = hw
        .displays
        .first()
        .map(|d| {
            format!(
                "Display: {}x{}{}",
                d.width_px,
                d.height_px,
                d.refresh_rate_hz
                    .map(|hz| format!(" @ {hz}Hz"))
                    .unwrap_or_default()
            )
        })
        .unwrap_or_default();

    let storage_part = hw
        .storage_drives
        .iter()
        .find(|d| d.mount.to_ascii_uppercase().starts_with('C'))
        .or_else(|| hw.storage_drives.first())
        .map(|d| {
            let model = if d.model.is_empty() { &d.kind } else { &d.model };
            format!(
                "Storage: {} {} ({:.1}/{:.1} GB free)",
                d.mount, model, d.free_gb, d.total_gb
            )
        })
        .unwrap_or_default();

    let mut line3_parts = Vec::new();
    if !gpu_part.is_empty() {
        line3_parts.push(gpu_part);
    }
    if !display_part.is_empty() {
        line3_parts.push(display_part);
    }
    if !storage_part.is_empty() {
        line3_parts.push(storage_part);
    }
    if let Some(ref bat) = hw.battery {
        if let Some(hp) = bat.health_percent {
            line3_parts.push(format!("Battery: {hp}% health ({})", bat.status));
        } else {
            line3_parts.push(format!("Battery: {}", bat.status));
        }
    }

    vec![
        format!("Device: {} — {} | OS: {}", sys_type, host_label, os_label),
        format!(
            "CPU: {} ({}C/{}T) | {}",
            hw.cpu_model, hw.cpu_physical_cores, hw.cpu_logical_cores, ram_part
        ),
        line3_parts.join(" | "),
    ]
    .join("\n")
}

fn cache_slot() -> &'static RwLock<Option<HardwareProfile>> {
    static CACHE: OnceLock<RwLock<Option<HardwareProfile>>> = OnceLock::new();
    CACHE.get_or_init(|| RwLock::new(None))
}

pub fn get_hardware_profile_cached() -> HardwareProfile {
    if let Ok(guard) = cache_slot().read() {
        if let Some(ref cached) = *guard {
            return cached.clone();
        }
    }
    let fresh = collect_hardware_profile_fresh();
    if let Ok(mut guard) = cache_slot().write() {
        *guard = Some(fresh.clone());
    }
    fresh
}

pub fn refresh_hardware_profile_cached() -> HardwareProfile {
    let fresh = collect_hardware_profile_fresh();
    if let Ok(mut guard) = cache_slot().write() {
        *guard = Some(fresh.clone());
    }
    fresh
}

#[tauri::command]
pub async fn get_hardware_profile(
    db: tauri::State<'_, DbState>,
) -> Result<HardwareProfile, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let profile = get_hardware_profile_cached();
        if let Ok(json) = serde_json::to_string(&profile.to_sanitized_llm_profile()) {
            let _ = db_cloned.save_hardware_snapshot(&json);
        }
        profile
    })
    .await
    .map_err(|e| format!("Hardware profile task error: {e}"))
}

#[tauri::command]
pub async fn refresh_hardware_profile(
    db: tauri::State<'_, DbState>,
) -> Result<HardwareProfile, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let profile = refresh_hardware_profile_cached();
        if let Ok(json) = serde_json::to_string(&profile.to_sanitized_llm_profile()) {
            let _ = db_cloned.save_hardware_snapshot(&json);
        }
        profile
    })
    .await
    .map_err(|e| format!("Refresh hardware profile task error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{
        classify_system_type, format_hardware_anchor_summary, format_windows_os_version,
        BatteryHealthInfo, HardwareProfile, StorageDriveProfile,
    };

    #[test]
    fn corrects_windows_11_product_name_and_formats_winver() {
        let (name11, build11, full11) =
            format_windows_os_version("Windows 10 Pro", "24H2", "26100", Some(2605));
        assert_eq!(name11, "Windows 11 Pro");
        assert_eq!(build11, "26100.2605");
        assert_eq!(full11, "Windows 11 Pro 24H2 (OS Build 26100.2605)");

        let (name10, build10, full10) =
            format_windows_os_version("Microsoft Windows 10 Pro", "22H2", "19045", Some(5247));
        assert_eq!(name10, "Windows 10 Pro");
        assert_eq!(build10, "19045.5247");
        assert_eq!(full10, "Windows 10 Pro 22H2 (OS Build 19045.5247)");
    }

    #[test]
    fn detects_laptop_from_model_name_chassis_and_battery() {
        assert_eq!(classify_system_type(&[], false, "HP 245 G7 Notebook PC"), "Laptop");
        assert_eq!(classify_system_type(&[], true, "Custom PC"), "Laptop");
        assert_eq!(classify_system_type(&[10], false, "Generic"), "Laptop");
        assert_eq!(classify_system_type(&[3], false, "OptiPlex 7470"), "Desktop");
    }

    #[test]
    fn handles_unicode_hostname_and_strips_sensitive_ids_for_llm() {
        let profile = HardwareProfile {
            computer_name: "DEKSTOP-自分で".to_string(),
            system_type: "Laptop".to_string(),
            manufacturer: "HP".to_string(),
            model: "HP 245 G7 Notebook PC".to_string(),
            os_name: "Windows 10 Pro".to_string(),
            os_build: "19045.5247".to_string(),
            os_version_full: "Windows 10 Pro 22H2 (OS Build 19045.5247)".to_string(),
            cpu_model: "AMD Ryzen 5 3500U".to_string(),
            cpu_physical_cores: 4,
            cpu_logical_cores: 8,
            ram_total_gb: 13.9,
            ram_installed_gb: Some(16.0),
            ram_type: "DDR4".to_string(),
            ram_speed_mhz: Some(2667),
            ram_slots_used: Some(2),
            ram_slots_total: Some(2),
            gpu_name: "AMD Radeon(TM) Vega 8 Graphics".to_string(),
            gpu_vram_gb: Some(2.0),
            storage_drives: vec![StorageDriveProfile {
                mount: "C:".to_string(),
                model: "PM981a NVMe Samsung 512GB".to_string(),
                kind: "NVMe".to_string(),
                total_gb: 426.1,
                free_gb: 65.9,
                ..Default::default()
            }],
            battery: Some(BatteryHealthInfo {
                status: "AC Connected".to_string(),
                charge_percent: Some(96),
                health_percent: Some(84),
                ..Default::default()
            }),
            device_id: Some("SECRET-DEVICE-GUID-1234".to_string()),
            product_id: Some("00330-80000-00000-AA123".to_string()),
            ..Default::default()
        };

        let json_roundtrip = serde_json::to_string(&profile).expect("serialize unicode");
        let parsed: HardwareProfile = serde_json::from_str(&json_roundtrip).expect("deserialize");
        assert_eq!(parsed.computer_name, "DEKSTOP-自分で");

        let safe = profile.to_sanitized_llm_profile();
        assert!(safe.device_id.is_none());
        assert!(safe.product_id.is_none());
        let safe_json = serde_json::to_string(&safe).expect("serialize safe");
        assert!(!safe_json.contains("SECRET-DEVICE-GUID-1234"));
        assert!(!safe_json.contains("00330-80000-00000-AA123"));

        let anchor = format_hardware_anchor_summary(&safe);
        assert!(anchor.contains("HP 245 G7 Notebook PC"));
        assert!(anchor.contains("13.9 GB usable / 16.0 GB installed"));
        assert!(anchor.contains("PM981a NVMe Samsung 512GB"));
        assert!(!anchor.contains("SECRET-DEVICE-GUID-1234"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn parses_dmidecode_memory_and_slot_count_fixtures() {
        let mem_sample = "\
# dmidecode 3.6
Handle 0x0011, DMI type 17, 92 bytes
Memory Device
\tLocator: ChannelA-DIMM0
\tSize: 16 GB
\tSpeed: 4800 MT/s
\tManufacturer: Samsung
\tType: DDR5

Handle 0x0012, DMI type 17, 92 bytes
Memory Device
\tLocator: ChannelB-DIMM0
\tSize: No Module Installed
\tType: Unknown
";
        let arr_sample = "\
Handle 0x0010, DMI type 16, 23 bytes
Physical Memory Array
\tNumber Of Devices: 2
";
        let modules = super::parse_dmidecode_memory_text(mem_sample);
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].bank_label.as_deref(), Some("ChannelA-DIMM0"));
        assert_eq!(modules[0].capacity_bytes, Some(16 * 1_073_741_824));
        assert_eq!(modules[0].speed_mhz, Some(4800));
        assert_eq!(modules[0].manufacturer.as_deref(), Some("Samsung"));
        assert_eq!(modules[0].form_factor.as_deref(), Some("DDR5"));
        assert_eq!(super::parse_dmidecode_slot_count(arr_sample), Some(2));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ignores_malformed_dmidecode_memory_text() {
        assert!(super::parse_dmidecode_memory_text("").is_empty());
        assert!(super::parse_dmidecode_memory_text("Memory Device\n\tSize: not-a-size\n").is_empty()
            || super::parse_dmidecode_memory_text("Memory Device\n\tSize: not-a-size\n")
                .iter()
                .all(|m| m.capacity_bytes.is_none()));
        assert_eq!(super::parse_dmidecode_slot_count("Number Of Devices: nope"), None);
        assert_eq!(super::parse_dmidecode_size("Unknown"), None);
        assert_eq!(super::parse_dmidecode_size("No Module Installed"), None);
        assert_eq!(super::parse_dmidecode_size("8192 MB"), Some(8192 * 1_048_576));
    }
}
