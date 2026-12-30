//! Cascading 5-layer Windows Thermal & Power Sensor Engine:
//! 1. LibreHardwareMonitor / OpenHardwareMonitor WMI bridge (if running)
//! 2. GPU Hardware Temperature (`nvidia-smi`, works without Admin)
//! 3. Windows Performance ThermalZone counter (`Win32_PerfFormattedData_Counters_ThermalZoneInformation`, often works without Admin)
//! 4. ACPI Thermal Zone (`root\wmi` `MSAcpi_ThermalZoneTemperature`, optimal as Admin) + `sysinfo::Components`
//! 5. Storage NVMe/SSD SMART Temperature & Wear (`Get-StorageReliabilityCounter`, cached 15s)

use crate::privilege::is_current_process_elevated;
use serde::Serialize;
#[cfg(target_os = "windows")]
use sysinfo::Components;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalSensor {
    pub id: String,
    pub label: String,
    pub raw_code: Option<String>,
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
    pub system_temp_c: Option<f32>,
    pub primary_zone_label: Option<String>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_name: Option<String>,
    pub gpu_utilization_percent: Option<f32>,
    pub disk_temp_c: Option<f32>,
    pub insight_message: Option<String>,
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
    #[cfg(not(target_os = "windows"))]
    {
        let sysfs = snapshot
            .sensors
            .iter()
            .filter(|sensor| sensor.source.starts_with("sysfs"))
            .count();
        let nvml = snapshot
            .sensors
            .iter()
            .filter(|sensor| sensor.source == "NVML")
            .count();
        return vec![
            SensorSourceDiagnostic {
                source: "sysfs hwmon / thermal zones".to_string(),
                status: if sysfs > 0 { "OK" } else { "N/A" }.to_string(),
                sensors_found: sysfs,
                detail: if sysfs > 0 {
                    format!("{sysfs} native Linux sensor(s) read without elevation.")
                } else {
                    "No readable Linux hwmon or thermal zone was exposed.".to_string()
                },
            },
            SensorSourceDiagnostic {
                source: "NVML (nvidia-smi)".to_string(),
                status: if nvml > 0 { "OK" } else { "N/A" }.to_string(),
                sensors_found: nvml,
                detail: if nvml > 0 {
                    format!("{nvml} NVIDIA sensor(s) read directly.")
                } else {
                    "NVIDIA GPU / nvidia-smi not detected.".to_string()
                },
            },
        ];
    }

    #[cfg(target_os = "windows")]
    {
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
                format!("{lhm} active sensors from WMI bridge.")
            } else {
                "Bridge app is not running in the background.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "NVML (nvidia-smi)".to_string(),
            status: if nvml > 0 { "OK" } else { "N/A" }.to_string(),
            sensors_found: nvml,
            detail: if nvml > 0 {
                format!("{nvml} NVIDIA GPU detected directly.")
            } else {
                "NVIDIA GPU / nvidia-smi not detected.".to_string()
            },
        },
        SensorSourceDiagnostic {
            source: "WMI ThermalZone".to_string(),
            status: if wmi_tz > 0 { "OK" } else { "N/A" }.to_string(),
            sensors_found: wmi_tz,
            detail: if wmi_tz > 0 {
                format!("{wmi_tz} Windows thermal zone(s) active.")
            } else {
                "ThermalZone counter is not exposed by firmware.".to_string()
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
                format!("{acpi} ACPI sensor(s) active.")
            } else if !snapshot.is_admin {
                "Administrator mode is required to read ACPI sensors.".to_string()
            } else {
                "Motherboard does not expose CPU ACPI registers.".to_string()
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
                format!("{smart} drive(s) reporting SMART temperature.")
            } else if !snapshot.is_admin {
                "Administrator mode is required to read SMART data.".to_string()
            } else {
                "Storage controller does not report SMART temperature.".to_string()
            },
        },
    ]
    }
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

    // Layer 2: GPU hardware temperature from its actual backend.
    for (idx, gpu) in gpu_list.iter().enumerate() {
        if let Some(temp) = gpu.temperature_c {
            if (5.0..=125.0).contains(&temp) {
                let source = if gpu.source.starts_with("NVML") {
                    "NVML"
                } else {
                    "sysfs hwmon"
                };
                sensors.push(ThermalSensor {
                    id: format!("gpu-sensor-{idx}"),
                    label: gpu.name.clone(),
                    raw_code: None,
                    category: "GPU".to_string(),
                    value_c: (temp * 10.0).round() / 10.0,
                    max_safe_c: 88.0,
                    status: classify_temp_status(temp, 88.0).to_string(),
                    source: source.to_string(),
                    unit: "°C".to_string(),
                });
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        // Layers 1, 3, 4 combined into one hidden PowerShell CIM probe.
        sensors.extend(query_wmi_thermal_layers(is_admin));

        if let Ok(components) = Components::new_with_refreshed_list() {
            for (idx, comp) in components.iter().enumerate() {
                if let Some(temp) = comp.temperature() {
                    if (5.0..=125.0).contains(&temp) {
                        let label = comp.label().trim().to_string();
                        let lower = label.to_ascii_lowercase();
                        let category = if lower.contains("cpu")
                            || lower.contains("package")
                            || lower.contains("core")
                        {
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
                            let (friendly, raw_code) = humanize_thermal_label(&label);
                            sensors.push(ThermalSensor {
                                id: format!("sysinfo-comp-{idx}"),
                                label: friendly,
                                raw_code,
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
    }

    #[cfg(target_os = "linux")]
    sensors.extend(query_linux_sysfs_sensors(gpu_list));

    // Layer 5: Cached SMART storage sensors
    sensors.extend(cached_smart_sensors);

    // Deduplicate physical thermal zones (e.g. `\_TZ.TZ0` vs `ACPI Thermal Zone (TZ0_)`)
    sensors = deduplicate_thermal_sensors(sensors);

    let cpu_temp_c = sensors
        .iter()
        .find(|s| s.category == "CPU" && s.unit == "°C")
        .map(|s| s.value_c);

    let primary_system_sensor = sensors
        .iter()
        .find(|s| s.category == "SYSTEM" && s.unit == "°C" && s.raw_code.as_deref() == Some("TZ0"))
        .or_else(|| sensors.iter().find(|s| s.category == "SYSTEM" && s.unit == "°C"));

    let system_temp_c = primary_system_sensor.map(|s| s.value_c);
    let primary_zone_label = primary_system_sensor.and_then(|s| s.raw_code.clone());

    let gpu_temp_c = sensors
        .iter()
        .find(|s| s.category == "GPU" && s.unit == "°C")
        .map(|s| s.value_c);
    let primary_gpu = gpu_list.first();
    let gpu_name = primary_gpu.map(|g| g.name.clone());
    let gpu_utilization_percent = primary_gpu.and_then(|g| g.utilization_percent);

    let disk_temp_c = sensors
        .iter()
        .find(|s| s.category == "STORAGE" && s.unit == "°C")
        .map(|s| s.value_c);

    let insight_message = build_thermal_insight(cpu_temp_c.or(system_temp_c), disk_temp_c);

    let admin_recommended_reason = if !is_admin
        && (cpu_temp_c.is_none() && system_temp_c.is_none() || disk_temp_c.is_none())
    {
        if cfg!(target_os = "windows") {
            Some(
                "Windows ACPI and SSD/NVMe SMART temperature sensors require Administrator privileges to read directly."
                    .to_string(),
            )
        } else {
            Some(
                "Some firmware or storage sensors are not readable by this user. Available hwmon data is shown; no GUI elevation is required."
                    .to_string(),
            )
        }
    } else {
        None
    };

    let hardware_bridge_hint = if cfg!(target_os = "windows") && is_admin && cpu_temp_c.is_none() {
        Some(
            "Optional: run LibreHardwareMonitor in the background to read per-core CPU temperatures alongside standard ACPI thermal zones."
                .to_string(),
        )
    } else if cfg!(target_os = "linux") && sensors.is_empty() {
        Some(
            "Sensor availability depends on the kernel driver and device firmware. AegisPC only reports readable, plausible values."
                .to_string(),
        )
    } else {
        None
    };

    let power = read_power_status();

    ThermalSnapshot {
        sensors,
        cpu_temp_c,
        system_temp_c,
        primary_zone_label,
        gpu_temp_c,
        gpu_name,
        gpu_utilization_percent,
        disk_temp_c,
        insight_message,
        is_admin,
        admin_recommended_reason,
        hardware_bridge_hint,
        power,
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone, Copy)]
enum LinuxSensorKind {
    Temperature,
    Fan,
    Power,
}

#[cfg(target_os = "linux")]
fn parse_linux_hwmon_value(raw: &str, kind: LinuxSensorKind) -> Option<f32> {
    let value = raw.trim().parse::<f64>().ok()?;
    let value = match kind {
        LinuxSensorKind::Temperature => value / 1_000.0,
        LinuxSensorKind::Power => value / 1_000_000.0,
        LinuxSensorKind::Fan => value,
    } as f32;
    if !value.is_finite() {
        return None;
    }
    match kind {
        LinuxSensorKind::Temperature if (5.0..=125.0).contains(&value) => Some(value),
        LinuxSensorKind::Fan if (0.0..=30_000.0).contains(&value) => Some(value),
        LinuxSensorKind::Power if (0.0..=2_000_000.0).contains(&value) => Some(value),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn linux_sensor_category(chip: &str, label: &str, unit: &str) -> &'static str {
    if unit == "RPM" {
        return "FAN";
    }
    let text = format!("{chip} {label}").to_ascii_lowercase();
    if text.contains("k10temp")
        || text.contains("coretemp")
        || text.contains("cpu")
        || text.contains("package")
        || text.contains("tctl")
        || text.contains("tdie")
    {
        "CPU"
    } else if text.contains("amdgpu")
        || text.contains("radeon")
        || text.contains("nouveau")
        || text.contains("i915")
        || text.contains("gpu")
        || text.contains("edge")
        || text.contains("junction")
    {
        "GPU"
    } else if text.contains("nvme")
        || text.contains("composite")
        || text.contains("sensor 1")
        || text.contains("sensor 2")
        || text.contains("ssd")
    {
        "STORAGE"
    } else {
        "SYSTEM"
    }
}

#[cfg(target_os = "linux")]
fn query_linux_sysfs_sensors(
    gpu_list: &[super::performance::GpuDeviceInfo],
) -> Vec<ThermalSensor> {
    let mut sensors = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/hwmon") else {
        return sensors;
    };
    let mut hwmon_dirs: Vec<std::path::PathBuf> = entries.flatten().map(|e| e.path()).collect();
    hwmon_dirs.sort();

    for base in hwmon_dirs {
        let chip = std::fs::read_to_string(base.join("name"))
            .map(|v| v.trim().to_string())
            .unwrap_or_else(|_| "hwmon".to_string());
        let chip_lower = chip.to_ascii_lowercase();
        if matches!(chip_lower.as_str(), "ac" | "bat0" | "bat1" | "ucsi_source_psy") {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut inputs: Vec<std::path::PathBuf> = files
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                (name.starts_with("temp") || name.starts_with("fan") || name.starts_with("power"))
                    && name.ends_with("_input")
            })
            .collect();
        inputs.sort();

        for input in inputs {
            let filename = input.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let kind = if filename.starts_with("temp") {
                LinuxSensorKind::Temperature
            } else if filename.starts_with("fan") {
                LinuxSensorKind::Fan
            } else {
                LinuxSensorKind::Power
            };
            let Some(raw) = std::fs::read_to_string(&input).ok() else {
                continue;
            };
            let Some(value) = parse_linux_hwmon_value(&raw, kind) else {
                continue;
            };
            let sensor_label = std::fs::read_to_string(input.with_file_name(filename.replace("_input", "_label")))
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| chip.clone());
            let unit = match kind {
                LinuxSensorKind::Temperature => "°C",
                LinuxSensorKind::Fan => "RPM",
                LinuxSensorKind::Power => "W",
            };
            let category = linux_sensor_category(&chip, &sensor_label, unit);
            if category == "GPU"
                && gpu_list
                    .iter()
                    .any(|gpu| gpu.temperature_c.is_some() && unit == "°C")
            {
                continue;
            }
            let max_safe_c = match category {
                "CPU" => 92.0,
                "GPU" => 88.0,
                "STORAGE" => 70.0,
                _ => 85.0,
            };
            let label = if sensor_label.eq_ignore_ascii_case(&chip) {
                format!("{chip} {filename}")
            } else {
                format!("{chip} {sensor_label}")
            };
            sensors.push(ThermalSensor {
                id: format!("linux-{}-{filename}", base.file_name().and_then(|n| n.to_str()).unwrap_or("hwmon")),
                label,
                raw_code: Some(chip.clone()),
                category: category.to_string(),
                value_c: (value * 10.0).round() / 10.0,
                max_safe_c,
                status: if unit == "°C" {
                    classify_temp_status(value, max_safe_c).to_string()
                } else {
                    "NORMAL".to_string()
                },
                source: "sysfs hwmon".to_string(),
                unit: unit.to_string(),
            });
        }
    }

    if let Ok(zones) = std::fs::read_dir("/sys/class/thermal") {
        for zone in zones.flatten() {
            let base = zone.path();
            let name = base.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.starts_with("thermal_zone") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(base.join("temp")) else {
                continue;
            };
            let Some(value) = parse_linux_hwmon_value(&raw, LinuxSensorKind::Temperature) else {
                continue;
            };
            let kind = std::fs::read_to_string(base.join("type")).unwrap_or_default();
            let kind = kind.trim();
            let category = linux_sensor_category(kind, name, "°C");
            let duplicate = sensors.iter().any(|sensor: &ThermalSensor| {
                sensor.unit == "°C" && (sensor.value_c - value).abs() < 0.6
                    && (sensor.label.contains(kind) || sensor.raw_code.as_deref() == Some(kind))
            });
            if !duplicate {
                sensors.push(ThermalSensor {
                    id: format!("linux-{name}"),
                    label: if kind.is_empty() { name.to_string() } else { kind.to_string() },
                    raw_code: Some(name.to_ascii_uppercase()),
                    category: category.to_string(),
                    value_c: (value * 10.0).round() / 10.0,
                    max_safe_c: 85.0,
                    status: classify_temp_status(value, 85.0).to_string(),
                    source: "sysfs thermal_zone".to_string(),
                    unit: "°C".to_string(),
                });
            }
        }
    }
    sensors
}

#[cfg(target_os = "windows")]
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

            let (friendly_label, raw_code) = humanize_thermal_label(&label);

            Some(ThermalSensor {
                id: format!("wmi-th-{idx}"),
                label: friendly_label,
                raw_code,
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
#[cfg(target_os = "windows")]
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
                raw_code: None,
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

/// Linux storage temperature comes from the same world-readable hwmon data;
/// no root-only SMART command is run during routine monitoring.
#[cfg(not(target_os = "windows"))]
pub fn probe_storage_smart_blocking() -> Vec<ThermalSensor> {
    Vec::new()
}

/// Extracts a normalized thermal zone identifier like `"tz0"` or `"tz1"`
/// from raw WMI/ACPI names (`"\_TZ.TZ0"`, `"ACPI\ThermalZone\TZ0_0"`, `"ACPI Thermal Zone (TZ0_)"`).
pub fn extract_thermal_zone_key(raw: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(idx) = rest.find("tz") {
        let after = &rest[idx + 2..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return Some(format!("tz{digits}"));
        }
        rest = after;
    }
    None
}

/// Translates raw Windows thermal zone identifiers into plain-language labels.
pub fn humanize_thermal_label(raw: &str) -> (String, Option<String>) {
    if let Some(zone_key) = extract_thermal_zone_key(raw) {
        let code = zone_key.to_ascii_uppercase();
        let friendly = if code == "TZ0" {
            "Zona Termal Utama (CPU / Board)".to_string()
        } else {
            format!("Zona Termal Tambahan ({code})")
        };
        return (friendly, Some(code));
    }
    if let Some(stripped) = raw.strip_prefix("ACPI\\ThermalZone\\") {
        let code = stripped.trim_end_matches("_0").trim_end_matches('_').to_string();
        return (format!("Zona Termal ({code})"), Some(code));
    }
    (raw.to_string(), None)
}

fn sensor_precision_score(s: &ThermalSensor) -> (u8, u8) {
    let has_decimal = u8::from((s.value_c - s.value_c.round()).abs() > 0.001);
    let src_rank = match s.source.as_str() {
        "LibreHardwareMonitor" => 4,
        "NVML" => 3,
        "WMI ThermalZone" => 2,
        "SMART" => 2,
        "ACPI" => 1,
        _ => 0,
    };
    (has_decimal, src_rank)
}

/// Deduplicates physical thermal zones (e.g. `\_TZ.TZ0` and `ACPI Thermal Zone (TZ0_)`),
/// keeping the single most precise reading (decimal precision first, then source priority).
pub fn deduplicate_thermal_sensors(sensors: Vec<ThermalSensor>) -> Vec<ThermalSensor> {
    let mut zone_indices: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut out: Vec<ThermalSensor> = Vec::new();

    for sensor in sensors {
        let zone_key = sensor
            .raw_code
            .as_deref()
            .and_then(extract_thermal_zone_key)
            .or_else(|| extract_thermal_zone_key(&sensor.label));

        if let Some(key) = zone_key {
            if let Some(&existing_idx) = zone_indices.get(&key) {
                if sensor_precision_score(&sensor) > sensor_precision_score(&out[existing_idx]) {
                    out[existing_idx] = sensor;
                }
                continue;
            }
            zone_indices.insert(key, out.len());
        }
        out.push(sensor);
    }
    out
}

fn build_thermal_insight(system_or_cpu: Option<f32>, disk: Option<f32>) -> Option<String> {
    let fmt_c = |v: f32| {
        if (v - v.round()).abs() > 0.05 {
            format!("{v:.1}°C")
        } else {
            format!("{v:.0}°C")
        }
    };

    match (system_or_cpu, disk) {
        (Some(sys), Some(ssd)) => {
            if sys >= 85.0 || ssd >= 68.0 {
                Some(format!(
                    "System temperature {} & SSD {} are running hot. Reduce heavy load or ensure vents are unobstructed.",
                    fmt_c(sys),
                    fmt_c(ssd)
                ))
            } else if sys >= 68.0 || ssd >= 55.0 {
                Some(format!(
                    "System temperature {} & SSD {} are warm. Keep laptop airflow clear during heavy workloads.",
                    fmt_c(sys),
                    fmt_c(ssd)
                ))
            } else {
                Some(format!(
                    "System temperature {} & SSD {} are within normal, safe ranges for daily use.",
                    fmt_c(sys),
                    fmt_c(ssd)
                ))
            }
        }
        (Some(sys), None) => {
            if sys >= 85.0 {
                Some(format!(
                    "System temperature {} is running hot. Consider closing heavy apps or checking airflow.",
                    fmt_c(sys)
                ))
            } else if sys >= 68.0 {
                Some(format!(
                    "System temperature {} is warm. Ensure good ventilation as workload increases.",
                    fmt_c(sys)
                ))
            } else {
                Some(format!(
                    "System temperature {} is normal and stable.",
                    fmt_c(sys)
                ))
            }
        }
        (None, Some(ssd)) => {
            if ssd >= 65.0 {
                Some(format!(
                    "SSD temperature {} is warm/hot. Check airflow near the storage drive.",
                    fmt_c(ssd)
                ))
            } else {
                Some(format!(
                    "SSD temperature {} is normal.",
                    fmt_c(ssd)
                ))
            }
        }
        (None, None) => None,
    }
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

#[cfg(target_os = "linux")]
fn read_power_status() -> PowerStatusInfo {
    let root = std::path::Path::new("/sys/class/power_supply");
    let mut has_battery = false;
    let mut battery_percent = None;
    let mut battery_discharging = false;
    let mut mains_online = false;
    let mut saw_mains = false;

    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            let base = entry.path();
            let kind = std::fs::read_to_string(base.join("type")).unwrap_or_default();
            match kind.trim() {
                "Battery" => {
                    has_battery = true;
                    if let Some(capacity) = std::fs::read_to_string(base.join("capacity"))
                        .ok()
                        .and_then(|v| v.trim().parse::<u8>().ok())
                        .filter(|v| *v <= 100)
                    {
                        battery_percent = Some(capacity);
                    }
                    battery_discharging |= std::fs::read_to_string(base.join("status"))
                        .map(|v| v.trim().eq_ignore_ascii_case("Discharging"))
                        .unwrap_or(false);
                }
                "Mains" => {
                    saw_mains = true;
                    mains_online |= std::fs::read_to_string(base.join("online"))
                        .map(|v| v.trim() == "1")
                        .unwrap_or(false);
                }
                _ => {}
            }
        }
    }

    PowerStatusInfo {
        is_on_battery: has_battery && (battery_discharging || (saw_mains && !mains_online)),
        has_battery,
        battery_percent,
        power_plan_name: read_active_power_plan_name(),
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_power_status() -> PowerStatusInfo {
    PowerStatusInfo {
        is_on_battery: false,
        has_battery: false,
        battery_percent: None,
        power_plan_name: "Unavailable".to_string(),
    }
}

#[cfg(target_os = "linux")]
fn read_active_power_plan_name() -> String {
    crate::tools::tier1_readonly::get_power_plans_impl()
        .into_iter()
        .find(|plan| plan.active)
        .map(|plan| plan.friendly_name)
        .unwrap_or_else(|| "Unavailable".to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn read_active_power_plan_name() -> String {
    "Unavailable".to_string()
}

#[cfg(target_os = "windows")]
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
    use super::{
        build_sensor_diagnostics, deduplicate_thermal_sensors, humanize_thermal_label,
        parse_f32_locale_safe, PowerStatusInfo, ThermalSensor, ThermalSnapshot,
    };

    #[test]
    fn parses_dot_and_indonesian_comma_decimals() {
        assert_eq!(parse_f32_locale_safe("48.5"), Some(48.5));
        assert_eq!(parse_f32_locale_safe("48,5"), Some(48.5));
        assert_eq!(parse_f32_locale_safe("   "), None);
    }

    #[test]
    fn deduplicates_tz0_and_prefers_decimal_precision() {
        let (lbl1, code1) = humanize_thermal_label("ACPI\\ThermalZone\\TZ0_0");
        let (lbl2, code2) = humanize_thermal_label("\\_TZ.TZ0");
        assert_eq!(lbl1, "Zona Termal Utama (CPU / Board)");
        assert_eq!(lbl2, "Zona Termal Utama (CPU / Board)");
        assert_eq!(code1.as_deref(), Some("TZ0"));
        assert_eq!(code2.as_deref(), Some("TZ0"));

        let list = vec![
            ThermalSensor {
                id: "acpi-1".to_string(),
                label: lbl1,
                raw_code: code1,
                category: "SYSTEM".to_string(),
                value_c: 73.0,
                max_safe_c: 85.0,
                status: "WARM".to_string(),
                source: "ACPI".to_string(),
                unit: "°C".to_string(),
            },
            ThermalSensor {
                id: "wmi-1".to_string(),
                label: lbl2,
                raw_code: code2,
                category: "SYSTEM".to_string(),
                value_c: 72.9,
                max_safe_c: 85.0,
                status: "WARM".to_string(),
                source: "WMI ThermalZone".to_string(),
                unit: "°C".to_string(),
            },
        ];

        let deduped = deduplicate_thermal_sensors(list);
        assert_eq!(deduped.len(), 1);
        assert!((deduped[0].value_c - 72.9).abs() < 0.01);
        assert_eq!(deduped[0].source, "WMI ThermalZone");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn filters_invalid_sysfs_values_and_scales_native_units() {
        use super::{parse_linux_hwmon_value, LinuxSensorKind};
        assert_eq!(
            parse_linux_hwmon_value("64250\n", LinuxSensorKind::Temperature),
            Some(64.25)
        );
        assert_eq!(parse_linux_hwmon_value("0", LinuxSensorKind::Temperature), None);
        assert_eq!(
            parse_linux_hwmon_value("", LinuxSensorKind::Temperature),
            None
        );
        assert_eq!(
            parse_linux_hwmon_value("11000000", LinuxSensorKind::Power),
            Some(11.0)
        );
        assert_eq!(
            parse_linux_hwmon_value("3533", LinuxSensorKind::Fan),
            Some(3533.0)
        );
        assert_eq!(super::linux_sensor_category("k10temp", "Tctl", "°C"), "CPU");
        assert_eq!(super::linux_sensor_category("nvme", "Composite", "°C"), "STORAGE");
    }

    #[test]
    fn reports_requires_admin_when_not_elevated() {
        let snap = ThermalSnapshot {
            sensors: Vec::new(),
            cpu_temp_c: None,
            system_temp_c: None,
            primary_zone_label: None,
            gpu_temp_c: None,
            gpu_name: None,
            gpu_utilization_percent: None,
            disk_temp_c: None,
            insight_message: None,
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
        #[cfg(target_os = "windows")]
        assert_eq!(diags.len(), 5);
        #[cfg(not(target_os = "windows"))]
        assert_eq!(diags.len(), 2);
        #[cfg(target_os = "windows")]
        {
            assert!(diags.iter().any(|d| d.source.contains("ACPI") && d.status == "REQUIRES_ADMIN"));
            assert!(diags.iter().any(|d| d.source.contains("SMART") && d.status == "REQUIRES_ADMIN"));
        }
        #[cfg(not(target_os = "windows"))]
        assert!(diags.iter().all(|d| d.status != "REQUIRES_ADMIN"));
    }
}
