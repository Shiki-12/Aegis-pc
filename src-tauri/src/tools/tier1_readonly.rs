//! Tier-1 Read-Only Diagnostic Tools (whitelisted, zero system mutation).
//! Directly powers both the Non-AI Maintenance UI and upcoming AI Agent Tool Calling.

use crate::db::DbState;
use crate::i18n::{tr, tr_owned};
use crate::monitor::hidden_command;
use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::sanitize_user_path;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub fn list_tier1_tools() -> Vec<&'static str> {
    vec![
        "get_system_metrics",
        "list_top_processes",
        "scan_reclaimable_cache",
        "inspect_safe_folders",
        "get_thermal_and_power",
        "read_windows_event_logs",
        "check_driver_health",
        "check_windows_driver_updates",
        "check_winget_packages",
        "get_power_plans",
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeFolderEntry {
    pub name: String,
    pub path_sanitized: String,
    pub size_mb: f64,
    pub file_count: u64,
    pub modified: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeFolderReport {
    pub scope: String,
    pub total_size_mb: f64,
    pub entries: Vec<SafeFolderEntry>,
    pub note: String,
}

/// Strictly whitelisted safe folder metadata inspector for Aegis AI Agent.
/// Allowed scopes ONLY: `"crash_dumps"`, `"temp_breakdown"`, `"app_caches"`.
/// NEVER reads personal document contents; ALL paths are sanitized with `<USER>`.
pub fn inspect_safe_folders_impl(scope: &str) -> Result<SafeFolderReport, String> {
    let normalized = scope.trim().to_ascii_lowercase();
    let local_app_data = dirs::cache_dir().or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from));
    let mut entries: Vec<SafeFolderEntry> = Vec::new();

    match normalized.as_str() {
        "crash_dumps" => {
            let mut dirs_to_check = vec![PathBuf::from(r"C:\Windows\Minidump")];
            if let Some(ref lad) = local_app_data {
                dirs_to_check.push(lad.join("CrashDumps"));
            }
            for d in dirs_to_check {
                if !d.exists() {
                    continue;
                }
                if let Ok(rd) = std::fs::read_dir(&d) {
                    for entry in rd.flatten().take(25) {
                        let p = entry.path();
                        if let Ok(meta) = entry.metadata() {
                            if meta.is_file() {
                                let modified = meta.modified().ok().map(|t| {
                                    chrono::DateTime::<chrono::Local>::from(t)
                                        .format("%Y-%m-%d %H:%M")
                                        .to_string()
                                });
                                entries.push(SafeFolderEntry {
                                    name: entry.file_name().to_string_lossy().into_owned(),
                                    path_sanitized: sanitize_user_path(&p.to_string_lossy()),
                                    size_mb: ((meta.len() as f64 / 1_048_576.0) * 100.0).round() / 100.0,
                                    file_count: 1,
                                    modified,
                                });
                            }
                        }
                    }
                }
            }
            entries.sort_by(|a, b| b.size_mb.partial_cmp(&a.size_mb).unwrap_or(std::cmp::Ordering::Equal));
            entries.truncate(15);
            let total_size_mb = ((entries.iter().map(|e| e.size_mb).sum::<f64>()) * 10.0).round() / 10.0;
            Ok(SafeFolderReport {
                scope: normalized,
                total_size_mb,
                entries,
                note: "Metadata only (CrashDumps & Minidump). No personal files accessed.".to_string(),
            })
        }
        "temp_breakdown" => {
            let roots = vec![std::env::temp_dir(), PathBuf::from(r"C:\Windows\Temp")];
            for root in roots {
                if !root.exists() {
                    continue;
                }
                if let Ok(rd) = std::fs::read_dir(&root) {
                    for entry in rd.flatten().take(60) {
                        let p = entry.path();
                        if let Ok(meta) = entry.metadata() {
                            let (bytes, files) = if meta.is_dir() {
                                let (b, f, _) = scan_dir_stats(&p, 2, 1_500);
                                (b, f)
                            } else {
                                (meta.len(), 1)
                            };
                            if bytes < 1_048_576 {
                                continue;
                            }
                            let modified = meta.modified().ok().map(|t| {
                                chrono::DateTime::<chrono::Local>::from(t)
                                    .format("%Y-%m-%d %H:%M")
                                    .to_string()
                            });
                            entries.push(SafeFolderEntry {
                                name: entry.file_name().to_string_lossy().into_owned(),
                                path_sanitized: sanitize_user_path(&p.to_string_lossy()),
                                size_mb: ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0,
                                file_count: files,
                                modified,
                            });
                        }
                    }
                }
            }
            entries.sort_by(|a, b| b.size_mb.partial_cmp(&a.size_mb).unwrap_or(std::cmp::Ordering::Equal));
            entries.truncate(12);
            let total_size_mb = ((entries.iter().map(|e| e.size_mb).sum::<f64>()) * 10.0).round() / 10.0;
            Ok(SafeFolderReport {
                scope: normalized,
                total_size_mb,
                entries,
                note: "Largest entries in %TEMP% and Windows\\Temp (>= 1 MB).".to_string(),
            })
        }
        "app_caches" => {
            let mut targets = Vec::new();
            if let Some(ref lad) = local_app_data {
                targets.push(("Chrome Cache", lad.join(r"Google\Chrome\User Data\Default\Cache\Cache_Data")));
                targets.push(("Edge Cache", lad.join(r"Microsoft\Edge\User Data\Default\Cache\Cache_Data")));
                targets.push(("Discord Cache", lad.join(r"Discord\Cache\Cache_Data")));
                targets.push(("DirectX Shader Cache", lad.join("D3DSCache")));
                targets.push(("NVIDIA DXCache", lad.join(r"NVIDIA\DXCache")));
            }
            for (label, p) in targets {
                if !p.exists() {
                    continue;
                }
                let (bytes, files, _) = scan_dir_stats(&p, 3, 5_000);
                entries.push(SafeFolderEntry {
                    name: label.to_string(),
                    path_sanitized: sanitize_user_path(&p.to_string_lossy()),
                    size_mb: ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0,
                    file_count: files,
                    modified: None,
                });
            }
            entries.sort_by(|a, b| b.size_mb.partial_cmp(&a.size_mb).unwrap_or(std::cmp::Ordering::Equal));
            let total_size_mb = ((entries.iter().map(|e| e.size_mb).sum::<f64>()) * 10.0).round() / 10.0;
            Ok(SafeFolderReport {
                scope: normalized,
                total_size_mb,
                entries,
                note: "Whitelisted browser/Discord/GPU caches only. Cookies & logins never touched.".to_string(),
            })
        }
        other => Err(format!(
            "SECURITY BLOCK: Scope '{other}' is not allowed. Permitted scopes: crash_dumps, temp_breakdown, app_caches."
        )),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThermalAndPowerSummary {
    pub sensors: Vec<crate::monitor::thermal::ThermalSensor>,
    pub power: crate::monitor::thermal::PowerStatusInfo,
    pub active_power_plan: Option<String>,
    pub note: String,
}

pub fn get_thermal_and_power_impl() -> ThermalAndPowerSummary {
    let snap = crate::monitor::thermal::probe_thermal_blocking(&[], Vec::new());
    let plans = get_power_plans_impl();
    let active_plan = plans.into_iter().find(|p| p.active).map(|p| p.friendly_name);
    let note = if snap.sensors.is_empty() {
        "No thermal sensors exposed (may require Administrator mode or supported hardware).".to_string()
    } else {
        format!("{} thermal sensor(s) read.", snap.sensors.len())
    };
    ThermalAndPowerSummary {
        sensors: snap.sensors,
        power: snap.power,
        active_power_plan: active_plan,
        note,
    }
}

// ---------------------------------------------------------------------------
// 1. Safe Storage & Junk Cleaner (Read-Only Scanner)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheTargetItem {
    pub id: String,
    pub label: String,
    pub plain_description: String,
    pub path_sanitized: String,
    pub size_mb: f64,
    pub file_count: u64,
    pub risk_level: String,
    pub selected_by_default: bool,
    pub requires_admin: bool,
    pub accessible: bool,
}

#[derive(Debug, Clone)]
pub struct CacheTargetDef {
    pub id: &'static str,
    pub label: &'static str,
    pub plain_description: &'static str,
    pub paths: Vec<PathBuf>,
    pub selected_by_default: bool,
    pub requires_admin: bool,
    pub is_recycle_bin: bool,
}

pub fn build_whitelisted_cache_targets() -> Vec<CacheTargetDef> {
    let mut targets = Vec::new();
    let local_app_data = dirs::cache_dir().or_else(|| {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    });

    // 1. User Temp
    targets.push(CacheTargetDef {
        id: "user_temp",
        label: tr("User Temporary Files (%TEMP%)", "File Sementara Pengguna (%TEMP%)"),
        plain_description: tr(
            "Temporary installer and app files that are no longer needed. Safe to remove.",
            "File sementara sisa instalasi dan aplikasi yang sudah tidak dipakai. Aman dihapus.",
        ),
        paths: vec![std::env::temp_dir()],
        selected_by_default: true,
        requires_admin: false,
        is_recycle_bin: false,
    });

    // 2. Windows Temp
    targets.push(CacheTargetDef {
        id: "windows_temp",
        label: tr("Windows System Temp", "Windows Temp System"),
        plain_description: tr(
            "System-level temporary files in C:\\Windows\\Temp (uses Administrator Mode).",
            "File sementara tingkat sistem di C:\\Windows\\Temp (memanfaatkan Mode Administrator).",
        ),
        paths: vec![PathBuf::from(r"C:\Windows\Temp")],
        selected_by_default: true,
        requires_admin: true,
        is_recycle_bin: false,
    });

    // 3. Windows Update Download Cache
    targets.push(CacheTargetDef {
        id: "prefetch_cache",
        label: tr("Windows Update Download Cache", "Cache Download Windows Update"),
        plain_description: tr(
            "Leftover Windows Update packages in SoftwareDistribution\\Download not currently in use.",
            "Sisa paket Update Windows di SoftwareDistribution\\Download yang tidak sedang dipakai.",
        ),
        paths: vec![PathBuf::from(r"C:\Windows\SoftwareDistribution\Download")],
        selected_by_default: false,
        requires_admin: true,
        is_recycle_bin: false,
    });

    // 4. Browser & App Cache (ONLY Cache_Data / Code Cache — never Cookies/Logins/Bookmarks/History!)
    let mut browser_paths = Vec::new();
    if let Some(ref lad) = local_app_data {
        browser_paths.push(lad.join(r"Google\Chrome\User Data\Default\Cache\Cache_Data"));
        browser_paths.push(lad.join(r"Google\Chrome\User Data\Default\Code Cache"));
        browser_paths.push(lad.join(r"Microsoft\Edge\User Data\Default\Cache\Cache_Data"));
        browser_paths.push(lad.join(r"Microsoft\Edge\User Data\Default\Code Cache"));
        browser_paths.push(lad.join(r"Discord\Cache\Cache_Data"));
    }
    targets.push(CacheTargetDef {
        id: "browser_cache",
        label: tr("Browser & Discord Cache", "Cache Browser & Discord"),
        plain_description: tr(
            "Only temporary image/script caches (Cache_Data & Code Cache). Cookies, logins, history, and bookmarks are never touched.",
            "Hanya folder Cache gambar/skrip sementara (Cache_Data & Code Cache). Cookie, login, riwayat, dan bookmark tidak disentuh.",
        ),
        paths: browser_paths,
        selected_by_default: true,
        requires_admin: false,
        is_recycle_bin: false,
    });

    // 5. GPU Shader Cache
    let mut shader_paths = Vec::new();
    if let Some(ref lad) = local_app_data {
        shader_paths.push(lad.join("D3DSCache"));
        shader_paths.push(lad.join(r"NVIDIA\DXCache"));
    }
    targets.push(CacheTargetDef {
        id: "shader_cache",
        label: tr("GPU Shader Cache (DirectX / NVIDIA)", "Shader Cache GPU (DirectX / NVIDIA)"),
        plain_description: tr(
            "Compiled graphics cache. Clearing it often helps resolve Figma, editor, or game crashes.",
            "Cache kompilasi grafis. Membersihkannya sering membantu mengatasi Crash Figma, editor, atau game.",
        ),
        paths: shader_paths,
        selected_by_default: true,
        requires_admin: false,
        is_recycle_bin: false,
    });

    // 6. Recycle Bin
    targets.push(CacheTargetDef {
        id: "recycle_bin",
        label: "Recycle Bin",
        plain_description: tr(
            "Files you already deleted to the Recycle Bin. Unchecked by default for safety.",
            "File yang sudah Anda buang ke Recycle Bin. Tidak dicentang otomatis agar aman.",
        ),
        paths: Vec::new(),
        selected_by_default: false,
        requires_admin: false,
        is_recycle_bin: true,
    });

    targets
}

fn scan_dir_stats(dir: &Path, max_depth: usize, max_entries: usize) -> (u64, u64, bool) {
    if !dir.exists() {
        return (0, 0, true);
    }
    let Ok(first_read) = std::fs::read_dir(dir) else {
        return (0, 0, false);
    };
    drop(first_read);

    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![(dir.to_path_buf(), 0usize)];

    while let Some((current, depth)) = stack.pop() {
        if visited >= max_entries {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            if visited >= max_entries {
                break;
            }
            visited += 1;
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    total_bytes = total_bytes.saturating_add(meta.len());
                    file_count = file_count.saturating_add(1);
                } else if meta.is_dir() && depth < max_depth {
                    stack.push((entry.path(), depth + 1));
                }
            }
        }
    }

    (total_bytes, file_count, true)
}

#[cfg(target_os = "windows")]
fn query_recycle_bin() -> (u64, u64, bool) {
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    let hr = unsafe { SHQueryRecycleBinW(None, &mut info) };
    if hr.is_ok() {
        (
            info.i64Size.max(0) as u64,
            info.i64NumItems.max(0) as u64,
            true,
        )
    } else {
        (0, 0, false)
    }
}

#[cfg(not(target_os = "windows"))]
fn query_recycle_bin() -> (u64, u64, bool) {
    (0, 0, false)
}

pub fn scan_reclaimable_cache_impl() -> Vec<CacheTargetItem> {
    let is_admin = is_current_process_elevated();
    let defs = build_whitelisted_cache_targets();
    let mut items = Vec::with_capacity(defs.len());

    for def in defs {
        let (bytes, files, accessible, path_label) = if def.is_recycle_bin {
            let (b, c, ok) = query_recycle_bin();
            (b, c, ok, "Windows Recycle Bin".to_string())
        } else {
            let mut sum_bytes = 0u64;
            let mut sum_files = 0u64;
            let mut any_ok = false;
            let mut shown_paths = Vec::new();

            for p in &def.paths {
                let (b, c, ok) = scan_dir_stats(p, 4, 8_000);
                if ok {
                    any_ok = true;
                }
                sum_bytes = sum_bytes.saturating_add(b);
                sum_files = sum_files.saturating_add(c);
                if p.exists() {
                    shown_paths.push(sanitize_user_path(&p.to_string_lossy()));
                }
            }

            let label_path = if shown_paths.is_empty() {
                def.paths
                    .first()
                    .map(|p| sanitize_user_path(&p.to_string_lossy()))
                    .unwrap_or_default()
            } else if shown_paths.len() == 1 {
                shown_paths[0].clone()
            } else {
                format!("{} (+{} folder aman lainnya)", shown_paths[0], shown_paths.len() - 1)
            };

            let ok_flag = if def.requires_admin && !is_admin && sum_files == 0 {
                any_ok
            } else {
                any_ok
            };

            (sum_bytes, sum_files, ok_flag, label_path)
        };

        let size_mb = ((bytes as f64 / 1_048_576.0) * 10.0).round() / 10.0;
        items.push(CacheTargetItem {
            id: def.id.to_string(),
            label: def.label.to_string(),
            plain_description: def.plain_description.to_string(),
            path_sanitized: path_label,
            size_mb,
            file_count: files,
            risk_level: "LOW".to_string(),
            selected_by_default: def.selected_by_default && size_mb >= 0.1,
            requires_admin: def.requires_admin,
            accessible,
        });
    }

    items
}

// ---------------------------------------------------------------------------
// 2. Crash & Error Timeline (Windows Event Viewer)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashLogEntry {
    pub record_id: u64,
    pub timestamp: String,
    pub channel: String,
    pub event_id: u32,
    pub level: String,
    pub provider_name: String,
    pub app_name: Option<String>,
    pub faulting_module: Option<String>,
    pub error_code: Option<String>,
    pub plain_explanation: String,
    pub suggested_action: String,
    pub raw_message_sanitized: String,
}

pub fn translate_crash_code(event_id: u32, error_code: Option<&str>, message: &str) -> (String, String) {
    let code_lower = error_code.unwrap_or("").trim().to_ascii_lowercase();
    let msg_lower = message.to_ascii_lowercase();

    if code_lower == "0xc0000005" || msg_lower.contains("0xc0000005") {
        return (
            tr(
                "Illegal memory access (often triggered by corrupted cache or graphics driver conflicts).",
                "Akses memori ilegal (sering dipicu Cache korup atau konflik Driver grafis).",
            )
            .to_string(),
            tr(
                "Try clearing Shader Cache and checking for app updates.",
                "Coba bersihkan Shader Cache dan cek Update aplikasi terkait.",
            )
            .to_string(),
        );
    }
    if code_lower == "0xc0000409" || msg_lower.contains("0xc0000409") {
        return (
            tr(
                "Stack buffer overflow inside the application or a plugin module.",
                "Stack buffer overflow pada aplikasi (kegagalan internal modul atau plugin).",
            )
            .to_string(),
            tr(
                "Check for app updates via Winget or run Repair.",
                "Cek Update aplikasi lewat Winget atau jalankan Repair.",
            )
            .to_string(),
        );
    }
    if code_lower == "0xe0434352" || msg_lower.contains("0xe0434352") {
        return (
            tr(
                ".NET runtime exception in a Windows application.",
                "Error runtime .NET pada aplikasi Windows.",
            )
            .to_string(),
            tr(
                "Update the app and .NET runtime, or run Repair.",
                "Perbarui aplikasi dan runtime .NET atau jalankan Repair.",
            )
            .to_string(),
        );
    }
    if code_lower == "0xc0000374" || msg_lower.contains("0xc0000374") {
        return (
            tr(
                "Heap corruption / damaged application memory structure.",
                "Heap corruption / struktur memori aplikasi rusak sementara.",
            )
            .to_string(),
            tr(
                "Restart the app, clear temporary cache, and check for updates.",
                "Restart aplikasi, bersihkan Cache sementara, lalu cek Update.",
            )
            .to_string(),
        );
    }

    match event_id {
        4101 => (
            tr(
                "The graphics driver stopped responding and was recovered by Windows.",
                "Driver grafis sempat berhenti merespons lalu dipulihkan otomatis oleh Windows.",
            )
            .to_string(),
            tr(
                "Clear Shader Cache and check for official GPU driver updates.",
                "Bersihkan Shader Cache dan periksa Update Driver GPU resmi.",
            )
            .to_string(),
        ),
        1002 => (
            tr(
                "Application stopped responding (Not Responding / Freeze).",
                "Aplikasi berhenti merespons (Not Responding / Freeze).",
            )
            .to_string(),
            tr(
                "Close the stuck process, review RAM/CPU load, and update the app.",
                "Tutup Process macet, cek beban RAM/CPU, dan perbarui aplikasi.",
            )
            .to_string(),
        ),
        41 => (
            tr(
                "Windows rebooted unexpectedly without a clean shutdown (Kernel-Power).",
                "Windows mati mendadak tanpa shutdown normal (Kernel-Power).",
            )
            .to_string(),
            tr(
                "Inspect temperatures, battery/charger stability, and drivers.",
                "Periksa suhu laptop, kestabilan baterai/charger, dan Driver.",
            )
            .to_string(),
        ),
        7031 | 7034 => (
            tr(
                "A Windows background service terminated unexpectedly.",
                "Service latar belakang Windows berhenti tak terduga.",
            )
            .to_string(),
            tr(
                "Monitor if it repeats; run Analyze with Aegis AI if disruptive.",
                "Pantau apakah berulang; gunakan Analisis Aegis AI bila mengganggu.",
            )
            .to_string(),
        ),
        1001 => (
            tr(
                "Windows Error Reporting logged an application crash or fault report.",
                "Windows Error Reporting mencatat laporan Crash atau masalah aplikasi.",
            )
            .to_string(),
            tr(
                "Review the app details and make sure it is updated.",
                "Tinjau detail aplikasi dan pastikan versinya terbaru.",
            )
            .to_string(),
        ),
        _ => (
            tr(
                "A system or application error was recorded in Event Viewer.",
                "Error sistem atau aplikasi tercatat di Event Viewer.",
            )
            .to_string(),
            tr(
                "Use Analyze with Aegis AI for a deeper diagnostic.",
                "Gunakan tombol Analisis dengan Aegis AI untuk pemeriksaan lebih lanjut.",
            )
            .to_string(),
        ),
    }
}

fn extract_field_value(message: &str, labels: &[&str]) -> Option<String> {
    for line in message.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        for label in labels {
            if lower.starts_with(label) {
                if let Some((_, val)) = trimmed.split_once(':') {
                    let clean = val.trim().split(',').next().unwrap_or("").trim();
                    if !clean.is_empty() {
                        return Some(sanitize_user_path(clean));
                    }
                }
            }
        }
    }
    None
}

#[derive(Deserialize)]
struct RawWinEvent {
    #[serde(rename = "RecordId")]
    record_id: Option<u64>,
    #[serde(rename = "Time")]
    time: Option<String>,
    #[serde(rename = "Channel")]
    channel: Option<String>,
    #[serde(rename = "Id")]
    id: Option<u32>,
    #[serde(rename = "Level")]
    level: Option<String>,
    #[serde(rename = "Provider")]
    provider: Option<String>,
    #[serde(rename = "Message")]
    message: Option<String>,
}

fn parse_ps_json_array<T: for<'de> Deserialize<'de>>(stdout: &str) -> Vec<T> {
    let trimmed = stdout.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Vec::new();
    }
    if trimmed.starts_with('[') {
        serde_json::from_str::<Vec<T>>(trimmed).unwrap_or_default()
    } else if trimmed.starts_with('{') {
        serde_json::from_str::<T>(trimmed).into_iter().collect()
    } else {
        Vec::new()
    }
}

pub fn read_windows_event_logs_impl(hours: u32, max_entries: usize) -> Vec<CrashLogEntry> {
    let h = hours.clamp(1, 168);
    let cap = max_entries.clamp(5, 60);
    let script = format!(
        r#"
$ErrorActionPreference = 'SilentlyContinue'
$since = (Get-Date).AddHours(-{h})
$events = @()
$app = Get-WinEvent -FilterHashtable @{{LogName='Application'; Id=1000,1001,1002; StartTime=$since}} -MaxEvents {cap}
if ($app) {{ $events += $app }}
$sys = Get-WinEvent -FilterHashtable @{{LogName='System'; Level=1,2; StartTime=$since}} -MaxEvents {cap}
if ($sys) {{ $events += $sys }}
$events | Sort-Object TimeCreated -Descending | Select-Object -First {cap} | ForEach-Object {{
    [PSCustomObject]@{{
        RecordId = [uint64]$_.RecordId
        Time     = $_.TimeCreated.ToString('yyyy-MM-dd HH:mm:ss', [System.Globalization.CultureInfo]::InvariantCulture)
        Channel  = $_.LogName
        Id       = [uint32]$_.Id
        Level    = $_.LevelDisplayName
        Provider = $_.ProviderName
        Message  = if ($_.Message) {{ $_.Message.Substring(0, [Math]::Min(1200, $_.Message.Length)) }} else {{ '' }}
    }}
}} | ConvertTo-Json -Compress -Depth 3
"#
    );

    let output = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output();

    let Ok(out) = output else {
        return Vec::new();
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let raw_events: Vec<RawWinEvent> = parse_ps_json_array(&stdout);

    raw_events
        .into_iter()
        .map(|ev| {
            let event_id = ev.id.unwrap_or(0);
            let raw_msg = sanitize_user_path(ev.message.as_deref().unwrap_or(""));
            let app_name = extract_field_value(
                &raw_msg,
                &["faulting application name", "nama aplikasi yang salah", "problem signature"],
            );
            let faulting_module = extract_field_value(
                &raw_msg,
                &["faulting module name", "nama modul yang salah"],
            );
            let error_code = extract_field_value(
                &raw_msg,
                &["exception code", "kode pengecualian"],
            );
            let (plain_explanation, suggested_action) =
                translate_crash_code(event_id, error_code.as_deref(), &raw_msg);

            CrashLogEntry {
                record_id: ev.record_id.unwrap_or(0),
                timestamp: ev.time.unwrap_or_default(),
                channel: ev.channel.unwrap_or_else(|| "Application".to_string()),
                event_id,
                level: ev.level.unwrap_or_else(|| "Error".to_string()),
                provider_name: ev.provider.unwrap_or_else(|| "Windows".to_string()),
                app_name,
                faulting_module,
                error_code,
                plain_explanation,
                suggested_action,
                raw_message_sanitized: raw_msg,
            }
        })
        .collect()
}

/// Ultra-lightweight check for daemon proactive watcher (every 30s).
/// Returns `(record_id, event_id, app_label)` if a recent crash event (ID 1000/1002) exists.
pub fn detect_latest_crash_event_lightweight() -> Option<(u64, u32, String)> {
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$since = (Get-Date).AddMinutes(-5)
$ev = Get-WinEvent -FilterHashtable @{LogName='Application'; Id=1000,1002; StartTime=$since} -MaxEvents 1
if ($ev) {
    [PSCustomObject]@{
        RecordId = [uint64]$ev.RecordId
        Id = [uint32]$ev.Id
        Provider = $ev.ProviderName
        Message = if ($ev.Message) { $ev.Message.Substring(0, [Math]::Min(320, $ev.Message.Length)) } else { '' }
    } | ConvertTo-Json -Compress
}
"#;
    let out = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let trimmed = stdout.trim();
    if trimmed.is_empty() || !trimmed.starts_with('{') {
        return None;
    }
    let val: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    let record_id = val.get("RecordId")?.as_u64()?;
    let event_id = val.get("Id")?.as_u64().unwrap_or(1000) as u32;
    let msg = sanitize_user_path(val.get("Message").and_then(|v| v.as_str()).unwrap_or(""));
    let app = extract_field_value(&msg, &["faulting application name", "nama aplikasi yang salah"])
        .unwrap_or_else(|| tr("Windows Application", "Aplikasi Windows").to_string());
    Some((record_id, event_id, app))
}

// ---------------------------------------------------------------------------
// 3. Universal Driver Health Center (All Laptop Brands)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProblemDeviceInfo {
    pub name: String,
    pub instance_id: String,
    pub device_class: String,
    pub error_code: u32,
    pub plain_explanation: String,
    pub can_restart_safely: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyDriverInfo {
    pub category: String,
    pub device_name: String,
    pub provider: String,
    pub version: String,
    pub driver_date: String,
    pub age_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfficialVendorLink {
    pub vendor: String,
    pub label: String,
    pub url: String,
    pub winget_hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverHealthReport {
    pub manufacturer: String,
    pub model: String,
    pub total_devices: usize,
    pub healthy_devices: usize,
    pub problem_devices: Vec<ProblemDeviceInfo>,
    pub key_drivers: Vec<KeyDriverInfo>,
    pub official_links: Vec<OfficialVendorLink>,
    pub is_admin: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsDriverUpdateItem {
    pub title: String,
    pub driver_class: String,
    pub driver_provider: String,
    pub driver_version_date: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowsDriverUpdateReport {
    pub checked_at: String,
    pub updates: Vec<WindowsDriverUpdateItem>,
    pub status_message: String,
    pub timed_out: bool,
}

pub fn translate_pnp_error_code(code: u32) -> &'static str {
    match code {
        10 => tr(
            "Code 10: This device cannot start (often resolved with Restart Device or a driver update).",
            "Code 10: Perangkat tidak bisa dimulai oleh Windows (sering pulih lewat Restart atau Update Driver).",
        ),
        12 => tr(
            "Code 12: Hardware resource conflict. Disable duplicate devices or restart your PC.",
            "Code 12: Konflik sumber daya hardware. Nonaktifkan perangkat duplikat atau restart PC.",
        ),
        22 => tr(
            "Code 22: This device is manually disabled in Device Manager.",
            "Code 22: Perangkat sedang dinonaktifkan manual di Device Manager.",
        ),
        28 => tr(
            "Code 28: Drivers for this device are not installed yet. Check Windows Update.",
            "Code 28: Driver untuk perangkat ini belum terpasang. Cek Windows Update.",
        ),
        31 => tr(
            "Code 31: Windows cannot load the driver required for this device.",
            "Code 31: Windows tidak dapat memuat Driver perangkat ini dengan benar.",
        ),
        43 => tr(
            "Code 43: Windows stopped this device because it reported problems (driver stall or cable/USB issue).",
            "Code 43: Perangkat melaporkan masalah ke Windows (bisa akibat Driver macet atau kabel/USB).",
        ),
        45 => tr(
            "Code 45: Currently, this hardware device is not connected to the computer.",
            "Code 45: Perangkat saat ini tidak terhubung ke komputer.",
        ),
        52 => tr(
            "Code 52: Windows cannot verify the digital signature for the drivers required for this device.",
            "Code 52: Tanda tangan digital Driver tidak dapat diverifikasi oleh Windows.",
        ),
        _ => tr(
            "Device reported a PnP error code. Try checking official Windows Update drivers.",
            "Perangkat melaporkan kode error PnP. Coba cek Update resmi Windows.",
        ),
    }
}

pub fn is_critical_device_class(class: &str, instance_id: &str) -> bool {
    let c = class.to_ascii_lowercase();
    let id = instance_id.to_ascii_uppercase();
    c.contains("diskdrive")
        || c.contains("hdc")
        || c.contains("scsiadapter")
        || c.contains("system")
        || c.contains("processor")
        || id.starts_with("ROOT\\")
        || id.starts_with("ACPI\\")
}

fn build_official_vendor_links(manufacturer: &str, gpu_providers: &[String]) -> Vec<OfficialVendorLink> {
    let mut links = Vec::new();
    let mfg = manufacturer.to_ascii_lowercase();

    if mfg.contains("asus") {
        links.push(OfficialVendorLink {
            vendor: "ASUS".to_string(),
            label: "ASUS Official Support & Driver".to_string(),
            url: "https://www.asus.com/support/download-center/".to_string(),
            winget_hint: Some("9N9XX9J8G942".to_string()),
        });
    } else if mfg.contains("lenovo") {
        links.push(OfficialVendorLink {
            vendor: "Lenovo".to_string(),
            label: "Lenovo Official Support & Vantage".to_string(),
            url: "https://pcsupport.lenovo.com/".to_string(),
            winget_hint: Some("9WZDNCRFJ4MV".to_string()),
        });
    } else if mfg.contains("acer") {
        links.push(OfficialVendorLink {
            vendor: "Acer".to_string(),
            label: "Acer Official Drivers & Manuals".to_string(),
            url: "https://www.acer.com/support/drivers-and-manuals".to_string(),
            winget_hint: None,
        });
    } else if mfg.contains("hp") || mfg.contains("hewlett") {
        links.push(OfficialVendorLink {
            vendor: "HP".to_string(),
            label: "HP Official Software & Driver Downloads".to_string(),
            url: "https://support.hp.com/drivers".to_string(),
            winget_hint: Some("HP.SupportAssistant".to_string()),
        });
    } else if mfg.contains("dell") {
        links.push(OfficialVendorLink {
            vendor: "Dell".to_string(),
            label: "Dell Official Support & Drivers".to_string(),
            url: "https://www.dell.com/support/home/drivers".to_string(),
            winget_hint: Some("Dell.CommandUpdate".to_string()),
        });
    } else if mfg.contains("msi") || mfg.contains("micro-star") {
        links.push(OfficialVendorLink {
            vendor: "MSI".to_string(),
            label: "MSI Official Support Center".to_string(),
            url: "https://www.msi.com/support/download".to_string(),
            winget_hint: None,
        });
    }

    let joined_gpu = gpu_providers.join(" ").to_ascii_lowercase();
    if joined_gpu.contains("nvidia") {
        links.push(OfficialVendorLink {
            vendor: "NVIDIA".to_string(),
            label: "NVIDIA Official Drivers".to_string(),
            url: "https://www.nvidia.com/Download/index.aspx".to_string(),
            winget_hint: Some("Nvidia.GeForceExperience".to_string()),
        });
    }
    if joined_gpu.contains("amd") || joined_gpu.contains("radeon") {
        links.push(OfficialVendorLink {
            vendor: "AMD".to_string(),
            label: "AMD Official Drivers & Support".to_string(),
            url: "https://www.amd.com/en/support".to_string(),
            winget_hint: None,
        });
    }
    if joined_gpu.contains("intel") {
        links.push(OfficialVendorLink {
            vendor: "Intel".to_string(),
            label: "Intel Official Driver & Support Assistant".to_string(),
            url: "https://www.intel.com/content/www/us/en/support/detect.html".to_string(),
            winget_hint: Some("Intel.IntelDriverAndSupportAssistant".to_string()),
        });
    }

    links
}

#[derive(Deserialize)]
struct RawDriverProbe {
    manufacturer: Option<String>,
    model: Option<String>,
    total_devices: Option<usize>,
    problems: Option<Vec<RawProblemDevice>>,
    drivers: Option<Vec<RawKeyDriver>>,
}

#[derive(Deserialize)]
struct RawProblemDevice {
    name: Option<String>,
    instance_id: Option<String>,
    device_class: Option<String>,
    error_code: Option<u32>,
}

#[derive(Deserialize)]
struct RawKeyDriver {
    device_class: Option<String>,
    device_name: Option<String>,
    provider: Option<String>,
    version: Option<String>,
    driver_date: Option<String>,
    age_days: Option<i64>,
}

pub fn check_driver_health_impl() -> DriverHealthReport {
    let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$cs = Get-CimInstance Win32_ComputerSystem | Select-Object -First 1
$all = @(Get-CimInstance Win32_PnPEntity)
$problems = @($all | Where-Object { $_.ConfigManagerErrorCode -ne 0 } | ForEach-Object {
    [PSCustomObject]@{
        name = if ($_.Name) { $_.Name } else { 'Unknown Device' }
        instance_id = $_.DeviceID
        device_class = if ($_.PNPClass) { $_.PNPClass } else { 'Unknown' }
        error_code = [uint32]$_.ConfigManagerErrorCode
    }
})
$classes = @('Display','Net','MEDIA','Bluetooth')
$drivers = @(Get-CimInstance Win32_PnPSignedDriver | Where-Object {
    $_.DeviceClass -in $classes -and $_.DeviceName
} | Sort-Object DeviceClass, DeviceName -Unique | Select-Object -First 16 | ForEach-Object {
    $dt = $_.DriverDate
    $dateStr = if ($dt) { $dt.ToString('yyyy-MM-dd', [System.Globalization.CultureInfo]::InvariantCulture) } else { '-' }
    $age = if ($dt) { [int]((Get-Date) - $dt).TotalDays } else { -1 }
    [PSCustomObject]@{
        device_class = $_.DeviceClass
        device_name = $_.DeviceName
        provider = if ($_.DriverProviderName) { $_.DriverProviderName } else { 'Microsoft' }
        version = if ($_.DriverVersion) { $_.DriverVersion } else { '-' }
        driver_date = $dateStr
        age_days = $age
    }
})
[PSCustomObject]@{
    manufacturer = if ($cs.Manufacturer) { $cs.Manufacturer } else { 'Generic PC' }
    model = if ($cs.Model) { $cs.Model } else { 'Windows PC' }
    total_devices = $all.Count
    problems = $problems
    drivers = $drivers
} | ConvertTo-Json -Compress -Depth 4
"#;

    let out = hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output();

    let is_admin = is_current_process_elevated();
    let Ok(out) = out else {
        return DriverHealthReport {
            manufacturer: "Unavailable".to_string(),
            model: "Windows PC".to_string(),
            total_devices: 0,
            healthy_devices: 0,
            problem_devices: Vec::new(),
            key_drivers: Vec::new(),
            official_links: Vec::new(),
            is_admin,
        };
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let parsed: Option<RawDriverProbe> = serde_json::from_str(stdout.trim()).ok();
    let Some(probe) = parsed else {
        return DriverHealthReport {
            manufacturer: "Windows PC".to_string(),
            model: "-".to_string(),
            total_devices: 0,
            healthy_devices: 0,
            problem_devices: Vec::new(),
            key_drivers: Vec::new(),
            official_links: Vec::new(),
            is_admin,
        };
    };

    let manufacturer = probe.manufacturer.unwrap_or_else(|| "Generic PC".to_string());
    let model = probe.model.unwrap_or_else(|| "Windows PC".to_string());
    let total_devices = probe.total_devices.unwrap_or(0);

    let problem_devices: Vec<ProblemDeviceInfo> = probe
        .problems
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            let class = p.device_class.unwrap_or_else(|| "Unknown".to_string());
            let instance_id = p.instance_id.unwrap_or_default();
            let code = p.error_code.unwrap_or(0);
            ProblemDeviceInfo {
                name: p.name.unwrap_or_else(|| "Problem Device".to_string()),
                can_restart_safely: !is_critical_device_class(&class, &instance_id) && !instance_id.is_empty(),
                instance_id,
                device_class: class,
                error_code: code,
                plain_explanation: translate_pnp_error_code(code).to_string(),
            }
        })
        .collect();

    let mut gpu_providers = Vec::new();
    let key_drivers: Vec<KeyDriverInfo> = probe
        .drivers
        .unwrap_or_default()
        .into_iter()
        .map(|d| {
            let raw_class = d.device_class.unwrap_or_else(|| "Other".to_string());
            let category = match raw_class.to_ascii_uppercase().as_str() {
                "DISPLAY" => "GPU / Display",
                "NET" => "Wi-Fi / LAN",
                "MEDIA" => "Audio",
                "BLUETOOTH" => "Bluetooth",
                _ => "Device",
            }
            .to_string();
            let name = d.device_name.unwrap_or_default();
            let provider = d.provider.unwrap_or_else(|| "Microsoft".to_string());
            if category == "GPU / Display" {
                gpu_providers.push(format!("{name} {provider}"));
            }
            let age_hint = match d.age_days {
                Some(days) if days >= 730 => Some(tr("Driver > 2 years old", "Driver > 2 tahun").to_string()),
                Some(days) if days >= 365 => Some(tr("Driver > 1 year old", "Driver > 1 tahun").to_string()),
                _ => None,
            };
            KeyDriverInfo {
                category,
                device_name: name,
                provider,
                version: d.version.unwrap_or_else(|| "-".to_string()),
                driver_date: d.driver_date.unwrap_or_else(|| "-".to_string()),
                age_hint,
            }
        })
        .collect();

    let healthy_devices = total_devices.saturating_sub(problem_devices.len());
    let official_links = build_official_vendor_links(&manufacturer, &gpu_providers);

    DriverHealthReport {
        manufacturer,
        model,
        total_devices,
        healthy_devices,
        problem_devices,
        key_drivers,
        official_links,
        is_admin,
    }
}

pub fn check_windows_driver_updates_impl() -> WindowsDriverUpdateReport {
    use std::process::Stdio;
    let script = r#"
$ErrorActionPreference = 'Stop'
$session = New-Object -ComObject Microsoft.Update.Session
$searcher = $session.CreateUpdateSearcher()
$res = $searcher.Search("IsInstalled=0 and Type='Driver'")
$items = @()
foreach ($u in $res.Updates) {
    $items += [PSCustomObject]@{
        title = $u.Title
        driver_class = if ($u.DriverClass) { $u.DriverClass } else { 'Driver' }
        driver_provider = if ($u.DriverManufacturer) { $u.DriverManufacturer } else { 'Microsoft / OEM' }
        driver_version_date = if ($u.DriverVerDate) { $u.DriverVerDate.ToString('yyyy-MM-dd', [System.Globalization.CultureInfo]::InvariantCulture) } else { '-' }
    }
}
$items | ConvertTo-Json -Compress -Depth 3
"#;

    let mut child = match hidden_command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return WindowsDriverUpdateReport {
                checked_at: chrono::Local::now().format("%H:%M:%S").to_string(),
                updates: Vec::new(),
                status_message: format!("Unable to start Windows Update check: {e}"),
                timed_out: false,
            };
        }
    };

    let deadline = Instant::now() + Duration::from_secs(25);
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(_) => break,
        }
    }

    if timed_out {
        return WindowsDriverUpdateReport {
            checked_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            updates: Vec::new(),
            status_message: tr(
                "Windows Update check timed out after 25 seconds. You can still open it directly with Open Windows Update.",
                "Pemeriksaan Windows Update melewati 25 detik. Anda tetap bisa membukanya langsung lewat tombol Buka Windows Update.",
            )
            .to_string(),
            timed_out: true,
        };
    }

    let Ok(out) = child.wait_with_output() else {
        return WindowsDriverUpdateReport {
            checked_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            updates: Vec::new(),
            status_message: tr(
                "Failed to read Windows Update results.",
                "Gagal membaca hasil Windows Update.",
            )
            .to_string(),
            timed_out: false,
        };
    };

    if !out.status.success() {
        return WindowsDriverUpdateReport {
            checked_at: chrono::Local::now().format("%H:%M:%S").to_string(),
            updates: Vec::new(),
            status_message: tr(
                "Windows Update service is busy or requires an internet connection.",
                "Service Windows Update sedang sibuk atau memerlukan koneksi internet.",
            )
            .to_string(),
            timed_out: false,
        };
    }

    #[derive(Deserialize)]
    struct RawWinUpd {
        title: Option<String>,
        driver_class: Option<String>,
        driver_provider: Option<String>,
        driver_version_date: Option<String>,
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let raw: Vec<RawWinUpd> = parse_ps_json_array(&stdout);
    let updates: Vec<WindowsDriverUpdateItem> = raw
        .into_iter()
        .map(|u| WindowsDriverUpdateItem {
            title: u.title.unwrap_or_else(|| "Windows Driver Update".to_string()),
            driver_class: u.driver_class.unwrap_or_else(|| "Driver".to_string()),
            driver_provider: u.driver_provider.unwrap_or_else(|| "OEM / Microsoft".to_string()),
            driver_version_date: u.driver_version_date.unwrap_or_else(|| "-".to_string()),
        })
        .collect();

    let status_message = if updates.is_empty() {
        tr(
            "No pending official driver updates found in Windows Update.",
            "Tidak ada Update Driver resmi tertunda di Windows Update saat ini.",
        )
        .to_string()
    } else {
        tr_owned(
            format!("Found {} official WHQL driver update(s) from Microsoft/OEM.", updates.len()),
            format!("Ditemukan {} Update Driver resmi WHQL dari Microsoft/OEM.", updates.len()),
        )
    };

    WindowsDriverUpdateReport {
        checked_at: chrono::Local::now().format("%H:%M:%S").to_string(),
        updates,
        status_message,
        timed_out: false,
    }
}

// ---------------------------------------------------------------------------
// 4. Winget App Updater Scanner
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetUpgradeItem {
    pub name: String,
    pub package_id: String,
    pub installed_version: String,
    pub available_version: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WingetCheckReport {
    pub winget_available: bool,
    pub items: Vec<WingetUpgradeItem>,
    pub status_message: String,
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse_winget_upgrade_table(raw: &str) -> Vec<WingetUpgradeItem> {
    let cleaned = strip_ansi(raw);
    let mut lines: Vec<&str> = Vec::new();
    for line in cleaned.lines() {
        // Winget writes spinner/progress lines separated by `\r`; keep only last segment
        let segment = line.rsplit('\r').next().unwrap_or(line).trim_end();
        if !segment.trim().is_empty() {
            lines.push(segment);
        }
    }

    // Locate dashed separator line `-----` right below header
    let Some(sep_idx) = lines
        .iter()
        .position(|l| l.len() >= 20 && l.trim().chars().all(|c| c == '-'))
    else {
        return Vec::new();
    };
    if sep_idx == 0 {
        return Vec::new();
    }

    let header = lines[sep_idx - 1];
    let col_id = header.find("Id").unwrap_or(0);
    let col_ver = header.find("Version").unwrap_or(0);
    let col_avail = header.find("Available").unwrap_or(0);
    let col_src = header.find("Source").unwrap_or(header.len());
    if col_id == 0 || col_ver <= col_id || col_avail <= col_ver {
        return Vec::new();
    }

    let slice_col = |s: &str, start: usize, end: usize| -> String {
        let chars: Vec<char> = s.chars().collect();
        if start >= chars.len() {
            return String::new();
        }
        let e = end.min(chars.len());
        chars[start..e].iter().collect::<String>().trim().to_string()
    };

    let mut items = Vec::new();
    for line in lines.iter().skip(sep_idx + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.contains("upgrades available")
            || trimmed.contains("package(s) have version numbers")
            || trimmed.contains("pembaruan tersedia")
        {
            break;
        }
        let name = slice_col(line, 0, col_id);
        let package_id = slice_col(line, col_id, col_ver);
        let installed_version = slice_col(line, col_ver, col_avail);
        let available_version = slice_col(line, col_avail, col_src);
        let source = if col_src < line.chars().count() {
            slice_col(line, col_src, line.chars().count())
        } else {
            "winget".to_string()
        };

        if !package_id.is_empty() && !available_version.is_empty() {
            items.push(WingetUpgradeItem {
                name: if name.is_empty() { package_id.clone() } else { name },
                package_id,
                installed_version,
                available_version,
                source,
            });
        }
    }
    items
}

pub fn check_winget_packages_impl() -> WingetCheckReport {
    let probe = hidden_command("winget")
        .args(["upgrade", "--include-unknown", "--accept-source-agreements"])
        .output();

    let Ok(out) = probe else {
        return WingetCheckReport {
            winget_available: false,
            items: Vec::new(),
            status_message: tr(
                "Windows Package Manager (Winget) is not available on this PC.",
                "Windows Package Manager (Winget) belum tersedia di mesin ini.",
            )
            .to_string(),
        };
    };

    let stdout = String::from_utf8_lossy(&out.stdout);
    let items = parse_winget_upgrade_table(&stdout);
    let status_message = if items.is_empty() {
        tr(
            "All apps tracked by Winget are already up to date.",
            "Semua aplikasi yang terdeteksi Winget sudah dalam versi terbaru.",
        )
        .to_string()
    } else {
        tr_owned(
            format!("{} app(s) have official updates available.", items.len()),
            format!("{} aplikasi memiliki Update resmi tersedia.", items.len()),
        )
    };

    WingetCheckReport {
        winget_available: true,
        items,
        status_message,
    }
}

// ---------------------------------------------------------------------------
// 5. Power Plan Reader (`powercfg /list`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PowerPlanInfo {
    pub guid: String,
    pub raw_name: String,
    pub friendly_name: String,
    pub mode_key: String, // "saver" | "balanced" | "performance" | "custom"
    pub active: bool,
}

pub fn parse_powercfg_list(output: &str) -> Vec<PowerPlanInfo> {
    let mut plans = Vec::new();
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        let guid_start = line.find(':').map(|i| i + 1).unwrap_or(0);
        let rest = line[guid_start..].trim();
        let mut parts = rest.splitn(2, ' ');
        let guid_candidate = parts.next().unwrap_or("").trim();
        if guid_candidate.len() != 36 || guid_candidate.chars().filter(|&c| c == '-').count() != 4 {
            continue;
        }
        let remainder = parts.next().unwrap_or("").trim();
        let active = remainder.ends_with('*');
        let raw_name = if let (Some(l), Some(r)) = (remainder.find('('), remainder.rfind(')')) {
            if r > l {
                remainder[l + 1..r].trim().to_string()
            } else {
                remainder.trim_end_matches('*').trim().to_string()
            }
        } else {
            remainder.trim_end_matches('*').trim().to_string()
        };

        let name_lower = raw_name.to_ascii_lowercase();
        let (mode_key, friendly_name) = if name_lower.contains("saver") || name_lower.contains("hemat") {
            ("saver", tr("Power Saver", "Hemat Baterai"))
        } else if name_lower.contains("high") || name_lower.contains("ultimate") || name_lower.contains("tinggi") || name_lower.contains("maksimal") {
            ("performance", tr("High Performance", "Performa Tinggi"))
        } else if name_lower.contains("balanced") || name_lower.contains("seimbang") {
            ("balanced", tr("Balanced", "Seimbang"))
        } else if lower.contains("381b4222") {
            ("balanced", tr("Balanced", "Seimbang"))
        } else if lower.contains("a1841308") {
            ("saver", tr("Power Saver", "Hemat Baterai"))
        } else if lower.contains("8c5e7fda") {
            ("performance", tr("High Performance", "Performa Tinggi"))
        } else {
            ("custom", raw_name.as_str())
        };

        plans.push(PowerPlanInfo {
            guid: guid_candidate.to_ascii_lowercase(),
            raw_name: raw_name.clone(),
            friendly_name: friendly_name.to_string(),
            mode_key: mode_key.to_string(),
            active,
        });
    }
    plans
}

pub fn get_power_plans_impl() -> Vec<PowerPlanInfo> {
    let Ok(out) = hidden_command("powercfg").args(["/list"]).output() else {
        return Vec::new();
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    parse_powercfg_list(&stdout)
}

// ---------------------------------------------------------------------------
// Tauri Commands (Tier-1 Read-Only)
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn scan_reclaimable_cache(
    db: tauri::State<'_, DbState>,
) -> Result<Vec<CacheTargetItem>, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let items = scan_reclaimable_cache_impl();
        let total_mb: f64 = items.iter().map(|i| i.size_mb).sum();
        let _ = db_cloned.insert_audit_log(
            "USER",
            "scan_reclaimable_cache",
            "TIER_1",
            "targets=whitelisted",
            &format!("{} target dipindai ({:.1} MB ditemukan)", items.len(), total_mb),
            true,
            start.elapsed().as_millis() as i64,
        );
        items
    })
    .await
    .map_err(|e| format!("Cache scan task error: {e}"))
}

#[tauri::command]
pub async fn read_windows_event_logs(
    db: tauri::State<'_, DbState>,
    hours: Option<u32>,
    max_entries: Option<usize>,
) -> Result<Vec<CrashLogEntry>, String> {
    let db_cloned = db.inner().clone();
    let h = hours.unwrap_or(48);
    let cap = max_entries.unwrap_or(40);
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let logs = read_windows_event_logs_impl(h, cap);
        let _ = db_cloned.insert_audit_log(
            "USER",
            "read_windows_event_logs",
            "TIER_1",
            &format!("hours={h}, max={cap}"),
            &format!("{} entri event ditemukan", logs.len()),
            true,
            start.elapsed().as_millis() as i64,
        );
        logs
    })
    .await
    .map_err(|e| format!("Event log task error: {e}"))
}

#[tauri::command]
pub async fn check_driver_health(
    db: tauri::State<'_, DbState>,
) -> Result<DriverHealthReport, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let report = check_driver_health_impl();
        let _ = db_cloned.insert_audit_log(
            "USER",
            "check_driver_health",
            "TIER_1",
            "scope=Win32_PnPEntity+Win32_PnPSignedDriver",
            &format!(
                "{} {} — {} sehat, {} bermasalah",
                report.manufacturer,
                report.model,
                report.healthy_devices,
                report.problem_devices.len()
            ),
            true,
            start.elapsed().as_millis() as i64,
        );
        report
    })
    .await
    .map_err(|e| format!("Driver health task error: {e}"))
}

#[tauri::command]
pub async fn check_windows_driver_updates(
    db: tauri::State<'_, DbState>,
) -> Result<WindowsDriverUpdateReport, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let report = check_windows_driver_updates_impl();
        let _ = db_cloned.insert_audit_log(
            "USER",
            "check_windows_driver_updates",
            "TIER_1",
            "source=WindowsUpdateCOM",
            &report.status_message,
            !report.timed_out,
            start.elapsed().as_millis() as i64,
        );
        report
    })
    .await
    .map_err(|e| format!("Windows Update driver check error: {e}"))
}

#[tauri::command]
pub async fn check_winget_packages(
    db: tauri::State<'_, DbState>,
) -> Result<WingetCheckReport, String> {
    let db_cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        let report = check_winget_packages_impl();
        let _ = db_cloned.insert_audit_log(
            "USER",
            "check_winget_packages",
            "TIER_1",
            "cmd=winget upgrade",
            &report.status_message,
            report.winget_available,
            start.elapsed().as_millis() as i64,
        );
        report
    })
    .await
    .map_err(|e| format!("Winget check task error: {e}"))
}

#[tauri::command]
pub async fn get_power_plans() -> Result<Vec<PowerPlanInfo>, String> {
    tokio::task::spawn_blocking(get_power_plans_impl)
        .await
        .map_err(|e| format!("Power plan query error: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{parse_powercfg_list, translate_crash_code, translate_pnp_error_code};

    #[test]
    fn translates_common_crash_and_hang_codes() {
        crate::i18n::set_active_lang(crate::i18n::Lang::En);
        let (en1, _) = translate_crash_code(1000, Some("0xc0000005"), "");
        assert!(en1.to_ascii_lowercase().contains("memory"));
        let (en2, _) = translate_crash_code(1002, None, "");
        assert!(en2.to_ascii_lowercase().contains("responding"));
        let (en3, _) = translate_crash_code(4101, None, "");
        assert!(en3.to_ascii_lowercase().contains("graphics"));

        crate::i18n::set_active_lang(crate::i18n::Lang::Id);
        let (id1, _) = translate_crash_code(1000, Some("0xc0000005"), "");
        assert!(id1.to_ascii_lowercase().contains("memori"));
        let (id2, _) = translate_crash_code(1002, None, "");
        assert!(id2.to_ascii_lowercase().contains("merespons"));
        let (id3, _) = translate_crash_code(4101, None, "");
        assert!(id3.to_ascii_lowercase().contains("grafis"));
        crate::i18n::set_active_lang(crate::i18n::Lang::En);
    }

    #[test]
    fn translates_pnp_driver_error_codes() {
        assert!(translate_pnp_error_code(43).contains("Code 43"));
        assert!(translate_pnp_error_code(28).contains("Code 28"));
        assert!(translate_pnp_error_code(10).contains("Code 10"));
    }

    #[test]
    fn parses_powercfg_list_accurately() {
        let sample = "\
Existing Power Schemes (* Active)
-----------------------------------
Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *
Power Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)
Power Scheme GUID: a1841308-3541-4fab-bc81-f71556f20b4a  (Power saver)
";
        let plans = parse_powercfg_list(sample);
        assert_eq!(plans.len(), 3);
        assert!(plans[0].active);
        assert_eq!(plans[0].mode_key, "balanced");
        assert_eq!(plans[1].mode_key, "performance");
        assert_eq!(plans[2].mode_key, "saver");
    }
}
