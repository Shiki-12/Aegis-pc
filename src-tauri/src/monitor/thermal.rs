//! Cascading 5-layer Windows Thermal & Power Sensor Engine:
//! 1. LibreHardwareMonitor / OpenHardwareMonitor WMI bridge (if running)
//! 2. GPU Hardware Temperature (`nvidia-smi`, works without Admin)
//! 3. Windows Performance ThermalZone counter (`Win32_PerfFormattedData_Counters_ThermalZoneInformation`, often works without Admin)
//! 4. ACPI Thermal Zone (`root\wmi` `MSAcpi_ThermalZoneTemperature`, optimal as Admin) + `sysinfo::Components`
//! 5. Storage NVMe/SSD SMART Temperature & Wear (`Get-StorageReliabilityCounter`, cached 15s)

use crate::privilege::is_current_process_elevated;
use serde::Serialize;
use sysinfo::Components;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSensor {
    pub id: String,
    pub label: String,
    pub category: String, // "CPU" | "GPU" | "STORAGE" | "SYSTEM" | "FAN"
    pub value_c: f32,
    pub max_safe_c: f32,
    pub status: String, // "COOL" | "NORMAL" | "WARM" | "HOT"
    pub source: String, // "NVML" | "ACPI" | "WMI ThermalZone" | "SMART" | "LibreHardwareMonitor"
    pub unit: String,   // "°C" | "RPM" | "W"
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PowerStatusInfo {
    pub is_on_battery: bool,
    pub has_battery: bool,
    pub battery_percent: Option<u8>,
    pub power_plan_name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SensorSourceDiagnostic {
    pub source: String,
    pub status: String, // "OK" | "REQUIRES_ADMIN" | "N/A"
    pub sensors_found: usize,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSnapshot {
    pub sensors: Vec<ThermalSensor>,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub disk_temp_c: Option<f32>,
    pub is_admin: bool,
    pub admin_recommended_reason: Option<String>,
    pub hardware_bridge_hint: Option<String>,
    pub power: PowerStatusInfo,
}

/// Parses floating-point values safely across dot (`.`) and Indonesian comma (`,`) locales.
pub fn parse_f32_locale_safe(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    trimmed
        .replace(',', ".")
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

pub fn build_sensor_diagnostics(snapshot: &ThermalSnapshot) -> Vec<SensorSourceDiagnostic> {
    let count_src = |needle: &str| {
        snapshot
            .sensors
            .iter()
            .filter(|s| s.source.eq_ignore_ascii_case(needle))
            .count()
    };

    let lhm = count_src("LibreHardwareMonitor");
    let nvml = count_src("NVML");
    let wmi_tz = count_src("WMI ThermalZone");
    let acpi = count_src("ACPI");
    let smart = count_src("SMART");

    vec![
        SensorSourceDiagnostic {
            source: "LibreHardwareMonitor / OpenHardwareMonitor".to_string(),
            status: if lhm > 0 { "OK" } else { "N/A" }.to_string(),
            sensors_found: lhm,
            detail: if lhm > 0 {
                format!("{lhm} sensor aktif dari WMI bridge.")
            } else {
                "Aplikasi bridge belum berjalan di latar belakang.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "NVML (nvidia-smi)".to_string(),
            status: if nvml > 0 { "OK" } else { "N/A" }.to_string(),
            sensors_found: nvml,
            detail: if nvml > 0 {
                format!("{nvml} GPU NVIDIA terbaca langsung.")
            } else {
                "GPU NVIDIA / nvidia-smi tidak terdeteksi.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "WMI ThermalZone".to_string(),
            status: if wmi_tz > 0 { "OK" } else { "N/A" }.to_string(),
            sensors_found: wmi_tz,
            detail: if wmi_tz > 0 {
                format!("{wmi_tz} zona termal Windows aktif.")
            } else {
                "Counter ThermalZone tidak diekspos firmware.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "ACPI ThermalZone (root\\wmi)".to_string(),
            status: if acpi > 0 {
                "OK"
            } else if !snapshot.is_admin {
                "REQUIRES_ADMIN"
            } else {
                "N/A"
            }
            .to_string(),
            sensors_found: acpi,
            detail: if acpi > 0 {
                format!("{acpi} sensor ACPI aktif.")
            } else if !snapshot.is_admin {
                "Memerlukan mode Administrator untuk membaca ACPI.".to_string()
            } else {
                "Motherboard tidak mengekspos register ACPI CPU.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "NVMe / SSD SMART".to_string(),
            status: if smart > 0 {
                "OK"
            } else if !snapshot.is_admin {
                "REQUIRES_ADMIN"
            } else {
                "N/A"
            }
            .to_string(),
            sensors_found: smart,
            detail: if smart > 0 {
                format!("{smart} penyimpanan melaporkan suhu SMART.")
            } else if !snapshot.is_admin {
                "Memerlukan mode Administrator untuk membaca SMART.".to_string()
            } else {
                "Controller penyimpanan tidak melaporkan suhu SMART.".to_string()
            },
        },
    ]
}

fn classify_temp_status(temp_c: f32, max_safe_c: f32) -> &'static str {
    if temp_c < 45.0 {
        "COOL"
    } else if temp_c < max_safe_c - 15.0 {
        "NORMAL"
    } else if temp_c < max_safe_c {
        "WARM"
    } else {
        "HOT"
    }
}

pub fn probe_thermal_blocking(
    gpu_list: &[super::performance::GpuDeviceInfo],
    cached_smart_sensors: Vec<ThermalSensor>,
) -> ThermalSnapshot {
    let is_admin = is_current_process_elevated();
    let mut sensors = Vec::new();

    // Layer 2: GPU hardware temperature from NVML (`nvidia-smi`)
    for (idx, gpu) in gpu_list.iter().enumerate() {
        if let Some(temp) = gpu.temperature_c {
            if (5.0..=120.0).contains(&temp) {
                sensors.push(ThermalSensor {
                    id: format!("gpu-nvml-{idx}"),
                    label: gpu.name.clone(),
                    category: "GPU".to_string(),
                    value_c: (temp * 10.0).round() / 10.0,
                    max_safe_c: 88.0,
                    status: classify_temp_status(temp, 88.0).to_string(),
                    source: "NVML".to_string(),
                    unit: "°C".to_string(),
                });
            }
        }
    }

    // Layers 1, 3, 4 combined into one hidden PowerShell CIM probe (zero console flash)
    let wmi_sensors = query_wmi_thermal_layers(is_admin);
    sensors.extend(wmi_sensors);

    // Also probe sysinfo::Components as lightweight native supplement
    if let Ok(components) = Components::new_with_refreshed_list() {
        for (idx, comp) in components.iter().enumerate() {
            if let Some(temp) = comp.temperature() {
                if (5.0..=125.0).contains(&temp) {
                    let label = comp.label().trim().to_string();
                    let lower = label.to_ascii_lowercase();
                    let category = if lower.contains("cpu") || lower.contains("package") || lower.contains("core") {
                        "CPU"
                    } else if lower.contains("gpu") {
                        "GPU"
                    } else {
                        "SYSTEM"
                    };
                    let duplicate = sensors
                        .iter()
                        .any(|s| s.label.eq_ignore_ascii_case(&label));
                    if !duplicate {
                        sensors.push(ThermalSensor {
                            id: format!("sysinfo-comp-{idx}"),
                            label,
                            category: category.to_string(),
                            value_c: (temp * 10.0).round() / 10.0,
                            max_safe_c: 90.0,
                            status: classify_temp_status(temp, 90.0).to_string(),
                            source: "ACPI".to_string(),
                            unit: "°C".to_string(),
                        });
                    }
                }
            }
        }
    }

    // Layer 5: Cached SMART storage sensors
    sensors.extend(cached_smart_sensors);

    let cpu_temp_c = sensors
        .iter()
        .find(|s| s.category == "CPU" && s.unit == "°C")
        .map(|s| s.value_c);
    let gpu_temp_c = sensors
        .iter()
        .find(|s| s.category == "GPU" && s.unit == "°C")
        .map(|s| s.value_c);
    let disk_temp_c = sensors
        .iter()
        .find(|s| s.category == "STORAGE" && s.unit == "°C")
        .map(|s| s.value_c);

    let admin_recommended_reason = if !is_admin && (cpu_temp_c.is_none() || disk_temp_c.is_none()) {
        Some(
            "Sensor ACPI CPU dan suhu SMART SSD/NVMe Windows memerlukan hak akses Administrator untuk dibaca secara langsung."
                .to_string(),
        )
    } else {
        None
    };

    let hardware_bridge_hint = if is_admin && cpu_temp_c.is_none() {
        Some(
            "Motherboard perangkat ini tidak mengekspos register suhu CPU ke Windows ACPI standar. Jalankan LibreHardwareMonitor di latar belakang untuk pembacaan sensor CPU per-core."
                .to_string(),
        )
    } else {
        None
    };

    let power = read_power_status();

    ThermalSnapshot {
        sensors,
        cpu_temp_c,
        gpu_temp_c,
        disk_temp_c,
        is_admin,
        admin_recommended_reason,
        hardware_bridge_hint,
        power,
    }
}

fn query_wmi_thermal_layers(is_admin: bool) -> Vec<ThermalSensor> {
    let acpi_block = if is_admin {
        concat!(
            "try { ",
            "Get-CimInstance -Namespace root/wmi -ClassName MSAcpi_ThermalZoneTemperature -ErrorAction Stop | ",
            "ForEach-Object { ",
            "$c = [math]::Round((($_.CurrentTemperature - 2732) / 10.0), 1); ",
            "if ($c -ge 5 -and $c -le 125) { ",
            "$out += [PSCustomObject]@{ Label = $_.InstanceName; Cat = 'SYSTEM'; Val = $c; Src = 'ACPI'; Unit = 'C' } ",
            "} } ",
            "} catch {}; "
        )
    } else {
        ""
    };

    let script = format!(
        concat!(
            "[System.Threading.Thread]::CurrentThread.CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture; ",
            "$out = @(); ",
            "foreach ($ns in @('root/LibreHardwareMonitor', 'root/OpenHardwareMonitor')) {{ ",
            "try {{ ",
            "$items = Get-CimInstance -Namespace $ns -ClassName Sensor -ErrorAction Stop | ",
            "Where-Object {{ $_.SensorType -eq 'Temperature' -or $_.SensorType -eq 'Fan' -or $_.SensorType -eq 'Power' }}; ",
            "foreach ($s in $items) {{ ",
            "$cat = if ($s.SensorType -eq 'Fan') {{ 'FAN' }} elseif ($s.Parent -match 'gpu' -or $s.Name -match 'GPU') {{ 'GPU' }} elseif ($s.Parent -match 'cpu' -or $s.Name -match 'CPU|Package|Core') {{ 'CPU' }} elseif ($s.Parent -match 'nvme|hdd|ssd') {{ 'STORAGE' }} else {{ 'SYSTEM' }}; ",
            "$unit = if ($s.SensorType -eq 'Fan') {{ 'RPM' }} elseif ($s.SensorType -eq 'Power') {{ 'W' }} else {{ 'C' }}; ",
            "$out += [PSCustomObject]@{{ Label = $s.Name; Cat = $cat; Val = [math]::Round([double]$s.Value, 1); Src = 'LibreHardwareMonitor'; Unit = $unit }} ",
            "}} ",
            "if ($out.Count -gt 0) {{ break }} ",
            "}} catch {{}} ",
            "}}; ",
            "try {{ ",
            "Get-CimInstance Win32_PerfFormattedData_Counters_ThermalZoneInformation -ErrorAction Stop | ",
            "ForEach-Object {{ ",
            "$c = [math]::Round(([double]$_.Temperature - 273.15), 1); ",
            "if ($c -ge 5 -and $c -le 125) {{ ",
            "$out += [PSCustomObject]@{{ Label = $_.Name; Cat = 'SYSTEM'; Val = $c; Src = 'WMI ThermalZone'; Unit = 'C' }} ",
            "}} }} ",
            "}} catch {{}}; ",
            "{acpi}",
            "$out | ConvertTo-Json -Compress"
        ),
        acpi = acpi_block
    );

    let Ok(output) = super::hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
    else {
        return Vec::new();
    };

    if !output.status.success() {
        return Vec::new();
    }

    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if raw.is_empty() || raw == "null" {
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
        .enumerate()
        .filter_map(|(idx, item)| {
            let label = item.get("Label")?.as_str()?.trim().to_string();
            let val = item
                .get("Val")
                .and_then(|v| v.as_f64().map(|f| f as f32).or_else(|| v.as_str().and_then(parse_f32_locale_safe)))?;
            let cat = item.get("Cat").and_then(|v| v.as_str()).unwrap_or("SYSTEM");
            let src = item
                .get("Src")
                .and_then(|v| v.as_str())
                .unwrap_or("WMI ThermalZone");
            let unit_raw = item.get("Unit").and_then(|v| v.as_str()).unwrap_or("C");
            let unit = if unit_raw == "C" { "°C" } else { unit_raw };

            let max_safe_c = match cat {
                "CPU" => 92.0,
                "GPU" => 88.0,
                "STORAGE" => 70.0,
                _ => 85.0,
            };

            let status = if unit == "°C" {
                classify_temp_status(val, max_safe_c)
            } else {
                "NORMAL"
            };

            Some(ThermalSensor {
                id: format!("wmi-th-{idx}"),
                label: clean_sensor_label(&label),
                category: cat.to_string(),
                value_c: val,
                max_safe_c,
                status: status.to_string(),
                source: src.to_string(),
                unit: unit.to_string(),
            })
        })
        .collect()
}

/// Layer 5: Storage SMART Temperature & Wear via PowerShell (cached 15s, CREATE_NO_WINDOW).
pub fn probe_storage_smart_blocking() -> Vec<ThermalSensor> {
    let script = concat!(
        "[System.Threading.Thread]::CurrentThread.CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture; ",
        "try { ",
        "Get-PhysicalDisk -ErrorAction Stop | ForEach-Object { ",
        "$disk = $_; ",
        "$rel = $disk | Get-StorageReliabilityCounter -ErrorAction SilentlyContinue; ",
        "if ($rel -and $rel.Temperature -gt 0) { ",
        "[PSCustomObject]@{ Label = $disk.FriendlyName; Temp = [double]$rel.Temperature; Wear = $rel.Wear } ",
        "} ",
        "} | ConvertTo-Json -Compress ",
        "} catch {}"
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
    if raw.is_empty() || raw == "null" {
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
        .enumerate()
        .filter_map(|(idx, item)| {
            let label = item.get("Label")?.as_str()?.trim().to_string();
            let temp = item
                .get("Temp")
                .and_then(|v| v.as_f64().map(|f| f as f32).or_else(|| v.as_str().and_then(parse_f32_locale_safe)))?;
            if !(5.0..=110.0).contains(&temp) {
                return None;
            }
            let wear = item.get("Wear").and_then(|v| v.as_u64());
            let full_label = match wear {
                Some(w) if w > 0 => format!("{label} (Wear {w}%)"),
                _ => label,
            };

            Some(ThermalSensor {
                id: format!("smart-disk-{idx}"),
                label: full_label,
                category: "STORAGE".to_string(),
                value_c: temp,
                max_safe_c: 70.0,
                status: classify_temp_status(temp, 70.0).to_string(),
                source: "SMART".to_string(),
                unit: "°C".to_string(),
            })
        })
        .collect()
}

fn clean_sensor_label(raw: &str) -> String {
    if let Some(stripped) = raw.strip_prefix("ACPI\\ThermalZone\\") {
        return format!("ACPI Thermal Zone ({})", stripped.trim_end_matches("_0"));
    }
    raw.to_string()
}

#[cfg(target_os = "windows")]
fn read_power_status() -> PowerStatusInfo {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    let mut status = SYSTEM_POWER_STATUS::default();
    let ok = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();

    let (is_on_battery, has_battery, battery_percent) = if ok {
        let on_batt = status.ACLineStatus == 0;
        let no_batt = (status.BatteryFlag & 128) != 0;
        let pct = if !no_batt && status.BatteryLifePercent <= 100 {
            Some(status.BatteryLifePercent)
        } else {
            None
        };
        (on_batt, !no_batt, pct)
    } else {
        (false, false, None)
    };

    let power_plan_name = read_active_power_plan_name();

    PowerStatusInfo {
        is_on_battery,
        has_battery,
        battery_percent,
        power_plan_name,
    }
}

#[cfg(not(target_os = "windows"))]
fn read_power_status() -> PowerStatusInfo {
    PowerStatusInfo {
        is_on_battery: false,
        has_battery: false,
        battery_percent: None,
        power_plan_name: "Balanced".to_string(),
    }
}

fn read_active_power_plan_name() -> String {
    let Ok(output) = super::hidden_command("powercfg")
        .arg("/getactivescheme")
        .output()
    else {
        return "Balanced".to_string();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    if let (Some(start), Some(end)) = (text.rfind('('), text.rfind(')')) {
        if end > start + 1 {
            return text[start + 1..end].trim().to_string();
        }
    }
    "Balanced".to_string()
}

#[cfg(test)]
mod tests {
    use super::{build_sensor_diagnostics, parse_f32_locale_safe, PowerStatusInfo, ThermalSnapshot};

    #[test]
    fn parses_dot_and_indonesian_comma_decimals() {
        assert_eq!(parse_f32_locale_safe("48.5"), Some(48.5));
        assert_eq!(parse_f32_locale_safe("48,5"), Some(48.5));
        assert_eq!(parse_f32_locale_safe("   "), None);
    }

    #[test]
    fn reports_requires_admin_when_not_elevated() {
        let snap = ThermalSnapshot {
            sensors: Vec::new(),
            cpu_temp_c: None,
            gpu_temp_c: None,
            disk_temp_c: None,
            is_admin: false,
            admin_recommended_reason: None,
            hardware_bridge_hint: None,
            power: PowerStatusInfo {
                is_on_battery: false,
                has_battery: false,
                battery_percent: None,
                power_plan_name: "Balanced".to_string(),
            },
        };
        let diags = build_sensor_diagnostics(&snap);
        assert_eq!(diags.len(), 5);
        assert!(diags.iter().any(|d| d.source.contains("ACPI") && d.status == "REQUIRES_ADMIN"));
        assert!(diags.iter().any(|d| d.source.contains("SMART") && d.status == "REQUIRES_ADMIN"));
    }
}
