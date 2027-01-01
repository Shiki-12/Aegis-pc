//! Full Task Manager Processes snapshot, Smart App Grouping, Plain-Language Intelligence,
//! Safe End Task / Open File Location, and One-Click Safe RAM Trim (`EmptyWorkingSet`).

use crate::monitor::network::normalize_app_key;
use crate::tools::denylist::is_protected_process;
use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;
use sysinfo::{Pid, ProcessesToUpdate, System};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailedProcessInfo {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub friendly_name: String,
    pub plain_description: String,
    pub group_type: String, // "APP" | "BACKGROUND" | "WINDOWS"
    pub status: String,
    pub cpu_percent: f32,
    pub memory_mb: f64,
    pub disk_read_kbps: f64,
    pub disk_write_kbps: f64,
    pub active_connections: usize,
    pub exe_path: Option<String>,
    pub is_protected: bool,
    pub is_self_runtime: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessesSnapshot {
    pub total_count: usize,
    pub app_count: usize,
    pub background_count: usize,
    pub windows_count: usize,
    pub processes: Vec<DetailedProcessInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedAppProcess {
    pub app_key: String,
    pub friendly_name: String,
    pub process_name: String,
    pub plain_description: String,
    pub process_count: usize,
    pub pids: Vec<u32>,
    pub total_ram_mb: f64,
    pub ram_share_percent: f32,
    pub total_cpu_percent: f32,
    pub disk_io_bps: u64,
    pub network_bps: u64,
    pub active_connections: usize,
    pub is_protected: bool,
    pub is_self_runtime: bool,
    pub severity: String, // "HEAVY" | "MODERATE" | "LIGHT"
    pub impact_score: f32,
    pub plain_impact_label: String,
    pub icon_key: Option<String>,
    pub icon_data_url: Option<String>,
    pub children: Vec<DetailedProcessInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupedProcessesSnapshot {
    pub total_apps: usize,
    pub total_processes: usize,
    pub total_ram_gb: f64,
    pub apps: Vec<GroupedAppProcess>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RamTrimResult {
    pub trimmed_processes: usize,
    pub ram_before_gb: f64,
    pub ram_after_gb: f64,
    pub freed_mb: f64,
}

pub fn collect_processes(
    sys: &mut System,
    last_refresh: &mut Instant,
    net_counts: &HashMap<u32, usize>,
) -> ProcessesSnapshot {
    let elapsed = last_refresh.elapsed().as_secs_f64().max(0.25);
    *last_refresh = Instant::now();

    sys.refresh_processes(ProcessesToUpdate::All, true);
    let logical_cores = sys.cpus().len().max(1) as f32;

    let mut app_count = 0usize;
    let mut background_count = 0usize;
    let mut windows_count = 0usize;

    let mut list: Vec<DetailedProcessInfo> = sys
        .processes()
        .iter()
        .map(|(pid, proc_info)| {
            let pid_u32 = pid.as_u32();
            let name = proc_info.name().to_string_lossy().into_owned();
            let exe_path = proc_info.exe().map(|p| mask_user_path(&p.to_string_lossy()));
            let raw_exe_lower = proc_info
                .exe()
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();

            let is_protected = is_protected_process(&name);
            let group_type = classify_process_group(&name, &raw_exe_lower, is_protected);
            match group_type {
                "APP" => app_count += 1,
                "WINDOWS" => windows_count += 1,
                _ => background_count += 1,
            }

            let (friendly_name, plain_description) = describe_process_plainly(&name, group_type);
            let cpu_percent = ((proc_info.cpu_usage() / logical_cores) * 10.0).round() / 10.0;
            let memory_mb = ((proc_info.memory() as f64 / 1_048_576.0) * 10.0).round() / 10.0;
            let du = proc_info.disk_usage();
            let disk_read_kbps = ((du.read_bytes as f64 / elapsed / 1024.0) * 10.0).round() / 10.0;
            let disk_write_kbps =
                ((du.written_bytes as f64 / elapsed / 1024.0) * 10.0).round() / 10.0;

            DetailedProcessInfo {
                pid: pid_u32,
                parent_pid: proc_info.parent().map(|p| p.as_u32()),
                name,
                friendly_name,
                plain_description,
                group_type: group_type.to_string(),
                status: format!("{:?}", proc_info.status()),
                cpu_percent: cpu_percent.clamp(0.0, 100.0),
                memory_mb,
                disk_read_kbps,
                disk_write_kbps,
                active_connections: *net_counts.get(&pid_u32).unwrap_or(&0),
                exe_path,
                is_protected,
                is_self_runtime: false,
            }
        })
        .collect();

    mark_aegis_runtime_processes(&mut list, sys);

    list.sort_by(|a, b| {
        b.memory_mb
            .partial_cmp(&a.memory_mb)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    ProcessesSnapshot {
        total_count: list.len(),
        app_count,
        background_count,
        windows_count,
        processes: list,
    }
}

pub fn group_heavy_processes(
    snapshot: &ProcessesSnapshot,
    total_ram_gb: f64,
    app_network_bps: &HashMap<String, u64>,
) -> GroupedProcessesSnapshot {
    let total_ram_mb = (total_ram_gb * 1024.0).max(1.0);
    let mut grouped: HashMap<String, Vec<DetailedProcessInfo>> = HashMap::new();

    for proc_item in &snapshot.processes {
        let key = if proc_item.is_self_runtime {
            "aegispc-this-app".to_string()
        } else {
            normalize_app_key(&proc_item.name)
        };
        grouped.entry(key).or_default().push(proc_item.clone());
    }

    let mut apps: Vec<GroupedAppProcess> = grouped
        .into_iter()
        .map(|(app_key, mut children)| {
            children.sort_by(|a, b| {
                b.memory_mb
                    .partial_cmp(&a.memory_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let first = &children[0];
            let pids: Vec<u32> = children.iter().map(|c| c.pid).collect();
            let sum_ram_mb: f64 =
                ((children.iter().map(|c| c.memory_mb).sum::<f64>()) * 10.0).round() / 10.0;
            let ram_share_percent =
                (((sum_ram_mb / total_ram_mb) * 1000.0).round() as f32 / 10.0).clamp(0.0, 100.0);
            let total_cpu_percent = ((children.iter().map(|c| c.cpu_percent).sum::<f32>()) * 10.0)
                .round()
                / 10.0;
            let disk_io_kbps: f64 = children
                .iter()
                .map(|c| c.disk_read_kbps + c.disk_write_kbps)
                .sum();
            let disk_io_bps = (disk_io_kbps * 1024.0).round() as u64;
            let active_connections: usize = children.iter().map(|c| c.active_connections).sum();
            let network_bps = *app_network_bps.get(&app_key).unwrap_or(&0);
            let is_self_runtime = children.iter().any(|c| c.is_self_runtime);
            let is_protected = is_self_runtime || children.iter().any(|c| c.is_protected);
            let friendly_name = if is_self_runtime {
                crate::i18n::tr("AegisPC (This App)", "AegisPC (Aplikasi Ini)").to_string()
            } else {
                first.friendly_name.clone()
            };
            let process_name = if is_self_runtime {
                "aegis-pc.exe".to_string()
            } else {
                first.name.clone()
            };
            let plain_description = if is_self_runtime {
                crate::i18n::tr(
                    "AegisPC host process and its WebView2 runtime.",
                    "Proses host AegisPC beserta runtime WebView2 miliknya.",
                )
                .to_string()
            } else {
                first.plain_description.clone()
            };

            let net_mbps = (network_bps as f64 * 8.0) / 1_000_000.0;
            let disk_mb_s = disk_io_bps as f64 / 1_048_576.0;
            let impact_score = (ram_share_percent * 2.1
                + total_cpu_percent * 1.8
                + (net_mbps as f32) * 1.2
                + (disk_mb_s as f32) * 1.5)
                .min(100.0);

            let severity = if ram_share_percent >= 12.0 || total_cpu_percent >= 15.0 || impact_score >= 28.0 {
                "HEAVY"
            } else if ram_share_percent >= 4.0 || total_cpu_percent >= 5.0 || net_mbps >= 2.0 {
                "MODERATE"
            } else {
                "LIGHT"
            }
            .to_string();

            let plain_impact_label = build_plain_impact_label(
                ram_share_percent,
                total_cpu_percent,
                net_mbps,
                children.len(),
            );

            GroupedAppProcess {
                app_key,
                friendly_name,
                process_name,
                plain_description,
                process_count: children.len(),
                pids,
                total_ram_mb: sum_ram_mb,
                ram_share_percent,
                total_cpu_percent: total_cpu_percent.clamp(0.0, 100.0),
                disk_io_bps,
                network_bps,
                active_connections,
                is_protected,
                is_self_runtime,
                severity,
                impact_score: (impact_score * 10.0).round() / 10.0,
                plain_impact_label,
                icon_key: None,
                icon_data_url: None,
                children,
            }
        })
        .collect();

    apps.sort_by(|a, b| {
        b.impact_score
            .partial_cmp(&a.impact_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.total_ram_mb
                    .partial_cmp(&a.total_ram_mb)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    });

    // Register real `.exe` paths for lazy batch icon fetching (keeps routine polling IPC tiny).
    let extract_icons = crate::preferences::load_preferences().extract_exe_icons;
    if extract_icons {
        for app in apps.iter_mut().take(20) {
            if let Some(raw_path) = app
                .children
                .iter()
                .find_map(|c| c.exe_path.as_deref())
            {
                let resolved = resolve_masked_path(raw_path);
                super::app_icons::register_app_exe_path(&app.app_key, &resolved);
                app.icon_key = Some(app.app_key.clone());
            }
        }
    }

    GroupedProcessesSnapshot {
        total_apps: apps.len(),
        total_processes: snapshot.total_count,
        total_ram_gb,
        apps,
    }
}

fn resolve_masked_path(path: &str) -> String {
    if path.contains("<USER>") {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let username = std::path::Path::new(&profile)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !username.is_empty() {
                return path.replace("<USER>", &username);
            }
        }
    }
    path.to_string()
}

fn build_plain_impact_label(
    ram_share: f32,
    cpu_pct: f32,
    net_mbps: f64,
    process_count: usize,
) -> String {
    if net_mbps >= 5.0 {
        return crate::i18n::tr_owned(
            format!("Using {net_mbps:.1} Mbps internet"),
            format!("Menyedot internet {net_mbps:.1} Mbps"),
        );
    }
    if cpu_pct >= 15.0 {
        return crate::i18n::tr_owned(
            format!("High CPU right now ({cpu_pct:.0}%)"),
            format!("CPU tinggi saat ini ({cpu_pct:.0}%)"),
        );
    }
    if ram_share >= 8.0 {
        if process_count > 1 {
            return crate::i18n::tr_owned(
                format!("Using {ram_share:.0}% RAM ({process_count} processes)"),
                format!("Menyedot {ram_share:.0}% RAM ({process_count} proses)"),
            );
        }
        return crate::i18n::tr_owned(
            format!("Using {ram_share:.0}% RAM"),
            format!("Menyedot {ram_share:.0}% RAM"),
        );
    }
    if process_count > 1 {
        return crate::i18n::tr_owned(
            format!("{process_count} active processes"),
            format!("{process_count} proses aktif"),
        );
    }
    crate::i18n::tr("Light load", "Beban ringan").to_string()
}

/// One-click safe non-AI RAM Trim (`EmptyWorkingSet`) for user-space non-protected processes.
/// Never kills any application and skips all `denylist.rs` processes + AegisPC itself.
#[cfg(target_os = "windows")]
pub fn run_safe_ram_trim_impl() -> Result<RamTrimResult, String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    let (before_used, _total) = read_physical_memory_bytes();
    let self_pid = std::process::id();

    let mut sys = System::new().map_err(|e| format!("Failed to read Windows processes: {e}"))?;
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let mut trimmed_processes = 0usize;
    for (pid, proc_info) in sys.processes() {
        let pid_u32 = pid.as_u32();
        if pid_u32 <= 4 || pid_u32 == self_pid {
            continue;
        }
        let name = proc_info.name().to_string_lossy().into_owned();
        if is_protected_process(&name) {
            continue;
        }
        if proc_info.memory() < 32 * 1_048_576 {
            continue;
        }

        unsafe {
            if let Ok(handle) = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA,
                false,
                pid_u32,
            ) {
                if EmptyWorkingSet(handle).is_ok() {
                    trimmed_processes += 1;
                }
                let _ = CloseHandle(handle);
            }
        }
    }

    std::thread::sleep(std::time::Duration::from_millis(120));
    let (after_used, _) = read_physical_memory_bytes();

    const GIB: f64 = 1_073_741_824.0;
    const MIB: f64 = 1_048_576.0;
    let ram_before_gb = ((before_used as f64 / GIB) * 100.0).round() / 100.0;
    let ram_after_gb = ((after_used as f64 / GIB) * 100.0).round() / 100.0;
    let freed_mb = ((before_used.saturating_sub(after_used) as f64 / MIB) * 10.0).round() / 10.0;

    Ok(RamTrimResult {
        trimmed_processes,
        ram_before_gb,
        ram_after_gb,
        freed_mb,
    })
}

#[cfg(not(target_os = "windows"))]
pub fn run_safe_ram_trim_impl() -> Result<RamTrimResult, String> {
    Err("Safe RAM Trim is supported on Windows only.".to_string())
}

#[cfg(target_os = "windows")]
pub fn read_physical_memory_bytes() -> (u64, u64) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        let used = status.ullTotalPhys.saturating_sub(status.ullAvailPhys);
        return (used, status.ullTotalPhys);
    }
    (0, 16 * 1_073_741_824)
}

pub fn open_process_location_impl(pid: u32) -> Result<String, String> {
    let mut sys = System::new().map_err(|e| format!("Failed to initialize sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target_pid]), true);

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Process PID {pid} is no longer active."))?;
    let exe_path = proc_info.exe().ok_or_else(|| {
        "Unable to access the executable path for this process (it may be a protected system process)."
            .to_string()
    })?;
    let path_str = exe_path.to_string_lossy().into_owned();

    super::hidden_command("explorer.exe")
        .arg(format!("/select,\"{path_str}\""))
        .spawn()
        .map_err(|e| format!("Failed to open Windows Explorer: {e}"))?;

    Ok(mask_user_path(&path_str))
}

pub fn process_name_matches(actual: &str, requested: &str) -> bool {
    let actual_n = actual.trim().to_ascii_lowercase();
    let requested_n = requested.trim().to_ascii_lowercase();
    if actual_n.is_empty() || requested_n.is_empty() {
        return false;
    }
    if actual_n == requested_n {
        return true;
    }
    let actual_base = actual_n.trim_end_matches(".exe");
    let requested_base = requested_n.trim_end_matches(".exe");
    actual_base == requested_base
}

pub fn terminate_process_safe_impl(pid: u32, name: &str) -> Result<String, String> {
    if pid <= 4 {
        return Err("Denied: core Windows system PID (0 / 4) cannot be terminated.".to_string());
    }
    if pid == std::process::id() || pid_belongs_to_aegis_runtime(pid) {
        return Err("Denied: AegisPC cannot terminate its own process.".to_string());
    }
    if is_protected_process(name) {
        return Err(format!(
            "Denied by Protected Denylist: '{name}' is a critical Windows process."
        ));
    }

    let mut sys = System::new().map_err(|e| format!("Failed to initialize sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target_pid]), true);

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Process '{name}' (PID {pid}) has already exited."))?;
    let actual_name = proc_info.name().to_string_lossy().into_owned();
    if is_protected_process(&actual_name) {
        return Err(format!(
            "Denied by Protected Denylist: '{actual_name}' is a critical Windows process."
        ));
    }
    if !process_name_matches(&actual_name, name) {
        return Err(format!(
            "PID/name mismatch: PID {pid} is '{actual_name}', not '{name}'."
        ));
    }

    if proc_info.kill() {
        Ok(format!(
            "Process '{actual_name}' (PID {pid}) was safely terminated."
        ))
    } else {
        Err(format!(
            "Failed to terminate '{actual_name}' (PID {pid}). It may require Administrator privileges."
        ))
    }
}

pub fn can_restart_process_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "explorer.exe" {
        return true;
    }
    if lower.is_empty() || lower == "aegis-pc.exe" {
        return false;
    }
    !is_protected_process(&lower)
}

/// Safely terminates all non-protected PIDs belonging to a grouped app.
pub fn terminate_app_group_impl(process_name: &str, pids: Vec<u32>) -> Result<String, String> {
    if is_protected_process(process_name) {
        return Err(crate::i18n::tr_owned(
            format!("Blocked by Protected Denylist: '{process_name}' is a critical Windows process."),
            format!("Ditolak oleh Protected Denylist: '{process_name}' adalah Process vital Windows."),
        ));
    }
    let self_pid = std::process::id();
    let mut sys = System::new().map_err(|e| format!("sysinfo init error: {e}"))?;
    sys.refresh_processes(ProcessesToUpdate::All, true);

    let targets: Vec<Pid> = if !pids.is_empty() {
        pids.into_iter().map(Pid::from_u32).collect()
    } else {
        let lower = process_name.to_ascii_lowercase();
        sys.processes()
            .iter()
            .filter(|(_, p)| p.name().to_string_lossy().to_ascii_lowercase() == lower)
            .map(|(p, _)| *p)
            .collect()
    };

    let mut closed = 0usize;
    for target_pid in targets {
        let u = target_pid.as_u32();
        if u <= 4 || u == self_pid || pid_belongs_to_aegis_runtime_with_sys(u, &sys) {
            continue;
        }
        if let Some(proc_info) = sys.process(target_pid) {
            let actual = proc_info.name().to_string_lossy().into_owned();
            if is_protected_process(&actual) {
                continue;
            }
            if !process_name_matches(&actual, process_name) {
                continue;
            }
            if proc_info.kill() {
                closed += 1;
            }
        }
    }

    if closed > 0 {
        Ok(crate::i18n::tr_owned(
            format!("Closed {closed} process(es) for '{process_name}'."),
            format!("{closed} Process '{process_name}' berhasil dihentikan."),
        ))
    } else {
        Err(crate::i18n::tr_owned(
            format!("Could not stop '{process_name}'. Administrator privileges may be required."),
            format!("Tidak dapat menghentikan '{process_name}'. Mungkin memerlukan hak Administrator."),
        ))
    }
}

/// Safely restarts either Windows Explorer (`explorer.exe`) or any regular user application
/// by capturing its executable path, closing its active PIDs, and relaunching it cleanly.
pub fn restart_process_safe_impl(pid: u32, name: &str) -> Result<String, String> {
    let lower = name.trim().to_ascii_lowercase();

    // Special safe path: Windows Explorer shell restart
    if lower == "explorer.exe" {
        let _ = crate::monitor::hidden_command("taskkill")
            .args(["/F", "/IM", "explorer.exe"])
            .output();
        std::thread::sleep(std::time::Duration::from_millis(450));
        crate::monitor::hidden_command("explorer.exe")
            .spawn()
            .map_err(|e| format!("Failed to relaunch Windows Explorer: {e}"))?;
        return Ok(crate::i18n::tr(
            "Windows Explorer restarted cleanly.",
            "Windows Explorer berhasil di-restart.",
        )
        .to_string());
    }

    if pid <= 4 {
        return Err(crate::i18n::tr(
            "Core Windows system PID cannot be restarted.",
            "PID inti Windows tidak dapat di-restart.",
        )
        .to_string());
    }
    if pid == std::process::id() || lower == "aegis-pc.exe" || pid_belongs_to_aegis_runtime(pid) {
        return Err(crate::i18n::tr(
            "Use AegisPC Settings or Tray menu to restart AegisPC.",
            "Gunakan Settings atau menu System Tray untuk me-restart AegisPC.",
        )
        .to_string());
    }
    if is_protected_process(&lower) {
        return Err(crate::i18n::tr_owned(
            format!("'{name}' is protected and cannot be restarted safely."),
            format!("'{name}' dilindungi dan tidak dapat di-restart dengan aman."),
        ));
    }

    let mut sys = System::new().map_err(|e| format!("sysinfo init error: {e}"))?;
    sys.refresh_processes(ProcessesToUpdate::All, true);
    let target_pid = Pid::from_u32(pid);
    let Some(proc_info) = sys.process(target_pid) else {
        return Err(crate::i18n::tr_owned(
            format!("Process '{name}' is no longer running."),
            format!("Process '{name}' sudah tidak berjalan."),
        ));
    };

    let actual_name = proc_info.name().to_string_lossy().into_owned();
    if !process_name_matches(&actual_name, name) {
        return Err(crate::i18n::tr_owned(
            format!("PID/name mismatch: PID {pid} is '{actual_name}', not '{name}'."),
            format!("PID/nama tidak cocok: PID {pid} adalah '{actual_name}', bukan '{name}'."),
        ));
    }
    if !can_restart_process_name(&actual_name) {
        return Err(crate::i18n::tr_owned(
            format!("'{actual_name}' cannot be restarted safely."),
            format!("'{actual_name}' tidak dapat di-restart dengan aman."),
        ));
    }

    let Some(exe_path) = proc_info.exe().map(|p| p.to_path_buf()) else {
        return Err(crate::i18n::tr_owned(
            format!("Executable path for '{actual_name}' is unavailable."),
            format!("Lokasi executable untuk '{actual_name}' tidak tersedia."),
        ));
    };

    let self_pid = std::process::id();
    let lower_actual = actual_name.to_ascii_lowercase();
    let sibling_pids: Vec<Pid> = sys
        .processes()
        .iter()
        .filter(|(p, info)| {
            let u = p.as_u32();
            u > 4
                && u != self_pid
                && info.name().to_string_lossy().to_ascii_lowercase() == lower_actual
        })
        .map(|(p, _)| *p)
        .collect();

    for sp in sibling_pids {
        if let Some(p) = sys.process(sp) {
            let _ = p.kill();
        }
    }

    std::thread::sleep(std::time::Duration::from_millis(400));
    crate::monitor::hidden_command(&exe_path.to_string_lossy())
        .spawn()
        .map_err(|e| format!("Failed to relaunch '{actual_name}': {e}"))?;

    Ok(crate::i18n::tr_owned(
        format!("Restarted '{actual_name}' cleanly."),
        format!("'{actual_name}' berhasil di-restart."),
    ))
}

fn mask_user_path(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if let Some(idx) = lower.find("\\users\\") {
        let after = &raw[idx + 7..];
        if let Some(slash) = after.find('\\') {
            return format!("{}\\Users\\<USER>{}", &raw[..idx], &after[slash..]);
        }
    }
    raw.to_string()
}

fn aegis_webview_cmd_matches(cmd_lower: &str) -> bool {
    cmd_lower.contains("com.aegispc.app")
        || cmd_lower.contains("aegispc")
        || cmd_lower.contains("aegis-pc")
}

pub fn pid_tree_belongs_to_aegis(
    pid: u32,
    self_pid: u32,
    parents: &HashMap<u32, Option<u32>>,
    names: &HashMap<u32, String>,
    cmds: &HashMap<u32, String>,
) -> bool {
    if pid == self_pid {
        return true;
    }
    if names
        .get(&pid)
        .map(|name| name.eq_ignore_ascii_case("aegis-pc.exe"))
        .unwrap_or(false)
    {
        return true;
    }

    let mut current = pid;
    for _ in 0..12 {
        if current == self_pid {
            return true;
        }
        if names
            .get(&current)
            .map(|name| name.eq_ignore_ascii_case("aegis-pc.exe"))
            .unwrap_or(false)
        {
            return true;
        }
        match parents.get(&current).copied().flatten() {
            Some(parent) if parent != current => current = parent,
            _ => break,
        }
    }

    let name_is_webview = names
        .get(&pid)
        .map(|name| name.eq_ignore_ascii_case("msedgewebview2.exe"))
        .unwrap_or(false);
    if name_is_webview {
        if let Some(cmd) = cmds.get(&pid) {
            if aegis_webview_cmd_matches(&cmd.to_ascii_lowercase()) {
                return true;
            }
        }
    }
    false
}

fn mark_aegis_runtime_processes(list: &mut [DetailedProcessInfo], sys: &System) {
    let self_pid = std::process::id();
    let mut parents = HashMap::new();
    let mut names = HashMap::new();
    let mut cmds = HashMap::new();
    for proc_item in list.iter() {
        parents.insert(proc_item.pid, proc_item.parent_pid);
        names.insert(proc_item.pid, proc_item.name.clone());
        if let Some(proc_info) = sys.process(Pid::from_u32(proc_item.pid)) {
            let cmd = proc_info
                .cmd()
                .iter()
                .map(|part| part.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ");
            cmds.insert(proc_item.pid, cmd);
        }
    }

    for proc_item in list.iter_mut() {
        if pid_tree_belongs_to_aegis(proc_item.pid, self_pid, &parents, &names, &cmds) {
            proc_item.is_self_runtime = true;
            proc_item.is_protected = true;
        }
    }
}

fn pid_belongs_to_aegis_runtime(pid: u32) -> bool {
    let mut sys = match System::new() {
        Ok(sys) => sys,
        Err(_) => return pid == std::process::id(),
    };
    sys.refresh_processes(ProcessesToUpdate::All, true);
    pid_belongs_to_aegis_runtime_with_sys(pid, &sys)
}

fn pid_belongs_to_aegis_runtime_with_sys(pid: u32, sys: &System) -> bool {
    let self_pid = std::process::id();
    if pid == self_pid {
        return true;
    }
    let mut parents = HashMap::new();
    let mut names = HashMap::new();
    let mut cmds = HashMap::new();
    for (item_pid, proc_info) in sys.processes() {
        let pid_u32 = item_pid.as_u32();
        parents.insert(pid_u32, proc_info.parent().map(|p| p.as_u32()));
        names.insert(pid_u32, proc_info.name().to_string_lossy().into_owned());
        let cmd = proc_info
            .cmd()
            .iter()
            .map(|part| part.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        cmds.insert(pid_u32, cmd);
    }
    pid_tree_belongs_to_aegis(pid, self_pid, &parents, &names, &cmds)
}

fn classify_process_group(name: &str, exe_lower: &str, is_protected: bool) -> &'static str {
    let lower = name.to_ascii_lowercase();
    if is_protected
        || lower == "system idle process"
        || lower == "registry"
        || lower == "memory compression"
        || lower == "dwm.exe"
        || lower == "audiodg.exe"
        || lower == "conhost.exe"
        || lower == "spoolsv.exe"
        || lower == "searchindexer.exe"
        || lower == "taskhostw.exe"
        || lower == "ctfmon.exe"
        || lower == "runtimebroker.exe"
        || lower == "tiworker.exe"
        || lower == "msmpeng.exe"
        || lower == "sihost.exe"
        || lower == "fontdrvhost.exe"
        || exe_lower.starts_with("c:\\windows\\system32")
    {
        return "WINDOWS";
    }

    const FOREGROUND_HINTS: &[&str] = &[
        "chrome.exe",
        "msedge.exe",
        "firefox.exe",
        "brave.exe",
        "opera.exe",
        "code.exe",
        "cursor.exe",
        "figma.exe",
        "discord.exe",
        "spotify.exe",
        "slack.exe",
        "zoom.exe",
        "teams.exe",
        "ms-teams.exe",
        "obs64.exe",
        "photoshop.exe",
        "illustrator.exe",
        "premiere",
        "afterfx.exe",
        "blender.exe",
        "vlc.exe",
        "winword.exe",
        "excel.exe",
        "powerpnt.exe",
        "notion.exe",
        "steam.exe",
        "aegis-pc.exe",
        "windowsterminal.exe",
        "notepad.exe",
    ];
    if FOREGROUND_HINTS.iter().any(|h| lower.contains(h)) {
        return "APP";
    }

    "BACKGROUND"
}

fn describe_process_plainly(name: &str, group_type: &str) -> (String, String) {
    let lower = name.trim().to_ascii_lowercase();
    let lookup: Option<(&str, &str)> = match lower.as_str() {
        "chrome.exe" => Some(("Google Chrome", "Web browser — each tab and extension runs in its own process.")),
        "msedge.exe" => Some(("Microsoft Edge", "Built-in Windows browser and application WebView host.")),
        "msedgewebview2.exe" => Some(("Edge WebView2 Runtime", "Lightweight web UI engine used by modern desktop apps.")),
        "firefox.exe" => Some(("Mozilla Firefox", "Independent web browser powered by Gecko.")),
        "brave.exe" => Some(("Brave Browser", "Privacy-focused web browser built on Chromium.")),
        "code.exe" => Some(("Visual Studio Code", "Code editor and software development workspace.")),
        "figma.exe" | "figma_agent.exe" => Some(("Figma Desktop", "UI/UX design app and local font helper.")),
        "discord.exe" => Some(("Discord", "Voice, text, and community collaboration app.")),
        "spotify.exe" => Some(("Spotify", "Music streaming player (often starts automatically with Windows).")),
        "slack.exe" => Some(("Slack", "Team messaging and collaboration app.")),
        "zoom.exe" => Some(("Zoom Workplace", "Video conferencing and screen-sharing app.")),
        "teams.exe" | "ms-teams.exe" => Some(("Microsoft Teams", "Microsoft 365 meetings and team collaboration app.")),
        "obs64.exe" => Some(("OBS Studio", "Screen recording and live streaming software.")),
        "photoshop.exe" => Some(("Adobe Photoshop", "Image editing and graphic design app (high RAM usage).")),
        "blender.exe" => Some(("Blender 3D", "3D modeling, animation, and rendering software.")),
        "vlc.exe" => Some(("VLC Media Player", "Local video and audio media player.")),
        "winword.exe" => Some(("Microsoft Word", "Document editor and word processor.")),
        "excel.exe" => Some(("Microsoft Excel", "Spreadsheet and data analysis app.")),
        "powerpnt.exe" => Some(("Microsoft PowerPoint", "Presentation slide editor.")),
        "notion.exe" => Some(("Notion", "Notes and project workspace app.")),
        "onedrive.exe" | "onedriveupdater.exe" => Some(("Microsoft OneDrive", "Cloud file sync and background updater.")),
        "steam.exe" | "steamwebhelper.exe" => Some(("Steam Client", "Game launcher and background web helper.")),
        "node.exe" => Some(("Node.js Runtime", "Local JavaScript/TypeScript process for dev servers or tooling.")),
        "cargo.exe" | "rustc.exe" | "rust-analyzer.exe" => Some(("Rust Toolchain", "Rust compiler or language analyzer.")),
        "python.exe" | "pythonw.exe" => Some(("Python Interpreter", "Local Python script or background service.")),
        "wsl.exe" | "vmmem" | "vmmemwsl" => Some(("WSL / Virtual Machine", "Windows Subsystem for Linux VM (holds allocated VM memory).")),
        "docker.exe" | "com.docker.backend.exe" => Some(("Docker Desktop", "Local application container engine.")),
        "laragon.exe" => Some(("Laragon Control", "Local web server manager (Apache/Nginx/MySQL).")),
        "httpd.exe" | "nginx.exe" => Some(("Local Web Server", "Local HTTP server service.")),
        "mysqld.exe" => Some(("MySQL Database Server", "Local database server service.")),
        "aegis-pc.exe" => Some(("AegisPC Agent", "Your autonomous system health monitoring agent.")),
        "explorer.exe" => Some(("Windows Explorer", "Windows Desktop, Taskbar, and File Explorer shell (Protected).")),
        "dwm.exe" => Some(("Desktop Window Manager", "Windows visual effects, animations, and glass transparency compositor.")),
        "svchost.exe" => Some(("Service Host (svchost)", "Official Windows host container for system services (Protected).")),
        "system" => Some(("Windows Kernel (System)", "Core Windows operating system kernel (Protected).")),
        "smss.exe" => Some(("Session Manager", "Windows user session initializer (Protected).")),
        "csrss.exe" => Some(("Client/Server Runtime", "Core Windows console and graphics subsystem (Protected).")),
        "wininit.exe" => Some(("Windows Initialization", "Background service launcher during boot (Protected).")),
        "services.exe" => Some(("Service Control Manager", "Manager for all Windows services (Protected).")),
        "lsass.exe" => Some(("Local Security Authority", "Windows login authentication and security service (Protected).")),
        "winlogon.exe" => Some(("Windows Logon", "Login screen and user session manager (Protected).")),
        "msmpeng.exe" => Some(("Windows Defender", "Built-in Windows antivirus (high CPU during scans is normal).")),
        "searchindexer.exe" => Some(("Windows Search Indexer", "Indexes files to make Windows Search faster.")),
        "tiworker.exe" => Some(("Windows Update Installer", "Installs Windows Updates in the background.")),
        "runtimebroker.exe" => Some(("Runtime Broker", "Permission manager for Microsoft Store / UWP apps.")),
        "spoolsv.exe" => Some(("Print Spooler", "Windows print job queue service.")),
        "audiodg.exe" => Some(("Windows Audio Engine", "Processes Windows audio effects and output.")),
        "taskhostw.exe" => Some(("Host Process for Windows Tasks", "Runs built-in Windows scheduled tasks.")),
        "ctfmon.exe" => Some(("CTF Loader", "Manages keyboard input, languages, and typing in Windows.")),
        "conhost.exe" => Some(("Console Window Host", "Internal host for command-line windows.")),
        "nvidia web helper.exe" | "nvcontainer.exe" => Some(("NVIDIA Container", "NVIDIA graphics driver service and telemetry.")),
        _ => None,
    };

    if let Some((friendly, desc)) = lookup {
        return (friendly.to_string(), desc.to_string());
    }

    let clean_base = name.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    let default_desc = match group_type {
        "WINDOWS" => "Windows operating system component or service process.",
        "APP" => "Active application launched by the user.",
        _ => "Background process from an installed app or driver.",
    };
    (clean_base, default_desc.to_string())
}

#[cfg(test)]
mod tests {
    use super::{group_heavy_processes, DetailedProcessInfo, ProcessesSnapshot};
    use std::collections::HashMap;

    #[test]
    fn groups_and_sorts_heavy_app_processes() {
        let make = |pid: u32, name: &str, friendly: &str, ram: f64, cpu: f32| DetailedProcessInfo {
            pid,
            parent_pid: Some(1),
            name: name.to_string(),
            friendly_name: friendly.to_string(),
            plain_description: "desc".to_string(),
            group_type: "APP".to_string(),
            status: "Run".to_string(),
            cpu_percent: cpu,
            memory_mb: ram,
            disk_read_kbps: 0.0,
            disk_write_kbps: 0.0,
            active_connections: 1,
            exe_path: None,
            is_protected: false,
            is_self_runtime: false,
        };

        let snap = ProcessesSnapshot {
            total_count: 3,
            app_count: 3,
            background_count: 0,
            windows_count: 0,
            processes: vec![
                make(10, "chrome.exe", "Google Chrome", 1200.0, 5.0),
                make(11, "chrome.exe", "Google Chrome", 900.0, 4.0),
                make(20, "notepad.exe", "Notepad", 60.0, 0.2),
            ],
        };

        let mut net_map = HashMap::new();
        net_map.insert("chrome".to_string(), 2_000_000);

        let grouped = group_heavy_processes(&snap, 16.0, &net_map);
        assert_eq!(grouped.total_apps, 2);
        assert_eq!(grouped.apps[0].app_key, "chrome");
        assert_eq!(grouped.apps[0].process_count, 2);
        assert_eq!(grouped.apps[0].total_ram_mb, 2100.0);
        assert_eq!(grouped.apps[0].severity, "HEAVY");
        assert_eq!(grouped.apps[0].children.len(), 2);
        assert_eq!(grouped.apps[1].app_key, "notepad");
        assert_eq!(grouped.apps[1].severity, "LIGHT");

        assert!(super::can_restart_process_name("explorer.exe"));
        assert!(super::can_restart_process_name("chrome.exe"));
        assert!(!super::can_restart_process_name("csrss.exe"));
        assert!(!super::can_restart_process_name("aegis-pc.exe"));
        assert!(super::process_name_matches("chrome.exe", "Chrome.exe"));
        assert!(super::process_name_matches("notepad.exe", "notepad"));
        assert!(!super::process_name_matches("lsass.exe", "notepad.exe"));
        assert!(!super::process_name_matches("chrome.exe", ""));
    }

    #[test]
    fn plain_impact_label_respects_english_without_indonesian_leaks() {
        use crate::i18n::{set_active_lang, Lang};
        set_active_lang(Lang::En);
        assert_eq!(
            super::build_plain_impact_label(15.0, 1.0, 0.0, 22),
            "Using 15% RAM (22 processes)"
        );
        assert_eq!(
            super::build_plain_impact_label(3.0, 1.0, 0.0, 5),
            "5 active processes"
        );
        assert_eq!(
            super::build_plain_impact_label(2.0, 25.0, 0.0, 1),
            "High CPU right now (25%)"
        );
        assert_eq!(
            super::build_plain_impact_label(2.0, 1.0, 12.4, 1),
            "Using 12.4 Mbps internet"
        );
        assert_eq!(super::build_plain_impact_label(1.0, 0.5, 0.0, 1), "Light load");
    }

    #[test]
    fn detects_aegis_runtime_pid_tree_and_webview_command_line() {
        let self_pid = 4242;
        let mut parents = HashMap::new();
        let mut names = HashMap::new();
        let mut cmds = HashMap::new();

        parents.insert(4242, Some(100));
        names.insert(4242, "aegis-pc.exe".to_string());
        cmds.insert(4242, "aegis-pc.exe".to_string());

        parents.insert(4300, Some(4242));
        names.insert(4300, "msedgewebview2.exe".to_string());
        cmds.insert(4300, "msedgewebview2.exe --user-data-dir=C:\\Users\\x\\AppData\\Local\\com.aegispc.app".to_string());

        parents.insert(4400, Some(4300));
        names.insert(4400, "msedgewebview2.exe".to_string());
        cmds.insert(4400, "msedgewebview2.exe --type=renderer".to_string());

        parents.insert(5500, Some(200));
        names.insert(5500, "msedgewebview2.exe".to_string());
        cmds.insert(5500, "msedgewebview2.exe --user-data-dir=C:\\Users\\x\\AppData\\Local\\SomeOtherApp".to_string());

        assert!(super::pid_tree_belongs_to_aegis(
            4242, self_pid, &parents, &names, &cmds
        ));
        assert!(super::pid_tree_belongs_to_aegis(
            4300, self_pid, &parents, &names, &cmds
        ));
        assert!(super::pid_tree_belongs_to_aegis(
            4400, self_pid, &parents, &names, &cmds
        ));
        assert!(!super::pid_tree_belongs_to_aegis(
            5500, self_pid, &parents, &names, &cmds
        ));
    }

    #[test]
    fn groups_aegis_runtime_separately_from_other_webview() {
        let make = |pid: u32, name: &str, ram: f64, self_runtime: bool| DetailedProcessInfo {
            pid,
            parent_pid: Some(1),
            name: name.to_string(),
            friendly_name: name.to_string(),
            plain_description: "desc".to_string(),
            group_type: "APP".to_string(),
            status: "Run".to_string(),
            cpu_percent: 1.0,
            memory_mb: ram,
            disk_read_kbps: 0.0,
            disk_write_kbps: 0.0,
            active_connections: 0,
            exe_path: None,
            is_protected: self_runtime,
            is_self_runtime: self_runtime,
        };

        let snap = ProcessesSnapshot {
            total_count: 3,
            app_count: 3,
            background_count: 0,
            windows_count: 0,
            processes: vec![
                make(10, "aegis-pc.exe", 80.0, true),
                make(11, "msedgewebview2.exe", 220.0, true),
                make(12, "msedgewebview2.exe", 90.0, false),
            ],
        };
        let grouped = group_heavy_processes(&snap, 16.0, &HashMap::new());
        let aegis = grouped
            .apps
            .iter()
            .find(|app| app.app_key == "aegispc-this-app")
            .expect("AegisPC runtime group");
        assert!(aegis.is_self_runtime);
        assert!(aegis.is_protected);
        assert_eq!(aegis.process_count, 2);
        assert_eq!(aegis.total_ram_mb, 300.0);
        let other = grouped
            .apps
            .iter()
            .find(|app| app.app_key == "msedgewebview2")
            .expect("other WebView2 group");
        assert!(!other.is_self_runtime);
        assert_eq!(other.process_count, 1);
    }
}
