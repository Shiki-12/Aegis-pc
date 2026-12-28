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
            }
        })
        .collect();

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
        let key = normalize_app_key(&proc_item.name);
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
            let is_protected = children.iter().any(|c| c.is_protected);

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
                friendly_name: first.friendly_name.clone(),
                process_name: first.name.clone(),
                plain_description: first.plain_description.clone(),
                process_count: children.len(),
                pids,
                total_ram_mb: sum_ram_mb,
                ram_share_percent,
                total_cpu_percent: total_cpu_percent.clamp(0.0, 100.0),
                disk_io_bps,
                network_bps,
                active_connections,
                is_protected,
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
    for app in apps.iter_mut().take(35) {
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
        return format!("Menyedot internet {net_mbps:.1} Mbps");
    }
    if cpu_pct >= 15.0 {
        return format!("CPU tinggi saat ini ({cpu_pct:.0}%)");
    }
    if ram_share >= 8.0 {
        if process_count > 1 {
            return format!("Menyedot {ram_share:.0}% RAM ({process_count} tab/proses)");
        }
        return format!("Menyedot {ram_share:.0}% RAM");
    }
    if process_count > 1 {
        return format!("{process_count} proses aktif");
    }
    "Beban ringan".to_string()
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

    let mut sys = System::new().map_err(|e| format!("Gagal membaca proses Windows: {e}"))?;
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
    Err("Safe RAM Trim hanya didukung pada Windows.".to_string())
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
    let mut sys = System::new().map_err(|e| format!("Gagal inisialisasi sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target_pid]), true);

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Proses PID {pid} tidak lagi aktif."))?;
    let exe_path = proc_info.exe().ok_or_else(|| {
        "Lokasi executable proses ini tidak dapat diakses (mungkin proses sistem terproteksi)."
            .to_string()
    })?;
    let path_str = exe_path.to_string_lossy().into_owned();

    super::hidden_command("explorer.exe")
        .arg(format!("/select,\"{path_str}\""))
        .spawn()
        .map_err(|e| format!("Gagal membuka Windows Explorer: {e}"))?;

    Ok(mask_user_path(&path_str))
}

pub fn terminate_process_safe_impl(pid: u32, name: &str) -> Result<String, String> {
    if pid <= 4 {
        return Err("Ditolak: PID sistem inti Windows (0 / 4) tidak boleh dihentikan.".to_string());
    }
    if pid == std::process::id() {
        return Err("Ditolak: AegisPC tidak dapat menghentikan proses dirinya sendiri.".to_string());
    }
    if is_protected_process(name) {
        return Err(format!(
            "Ditolak oleh Protected Denylist: '{name}' adalah proses vital Windows."
        ));
    }

    let mut sys = System::new().map_err(|e| format!("Gagal inisialisasi sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target_pid]), true);

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Proses '{name}' (PID {pid}) sudah berhenti."))?;
    let actual_name = proc_info.name().to_string_lossy().into_owned();
    if is_protected_process(&actual_name) {
        return Err(format!(
            "Ditolak oleh Protected Denylist: '{actual_name}' adalah proses vital Windows."
        ));
    }

    if proc_info.kill() {
        Ok(format!(
            "Proses '{actual_name}' (PID {pid}) berhasil dihentikan dengan aman."
        ))
    } else {
        Err(format!(
            "Gagal menghentikan '{actual_name}' (PID {pid}). Proses ini mungkin memerlukan hak akses Administrator."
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
        if u <= 4 || u == self_pid {
            continue;
        }
        if let Some(proc_info) = sys.process(target_pid) {
            let actual = proc_info.name().to_string_lossy().into_owned();
            if is_protected_process(&actual) {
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
        std::process::Command::new("explorer.exe")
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
    if pid == std::process::id() || lower == "aegis-pc.exe" {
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
    std::process::Command::new(&exe_path)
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
        "chrome.exe" => Some(("Google Chrome", "Browser web — tiap tab dan ekstensi membuka proses terpisah.")),
        "msedge.exe" => Some(("Microsoft Edge", "Browser bawaan Windows dan komponen WebView aplikasi.")),
        "msedgewebview2.exe" => Some(("Edge WebView2 Runtime", "Mesin antarmuka web ringan yang dipakai aplikasi desktop modern.")),
        "firefox.exe" => Some(("Mozilla Firefox", "Browser web independen berbasis Gecko.")),
        "brave.exe" => Some(("Brave Browser", "Browser web fokus privasi berbasis Chromium.")),
        "code.exe" => Some(("Visual Studio Code", "Editor kode dan workspace pengembangan perangkat lunak.")),
        "figma.exe" | "figma_agent.exe" => Some(("Figma Desktop", "Aplikasi desain UI/UX dan agent font lokal.")),
        "discord.exe" => Some(("Discord", "Aplikasi komunikasi suara, teks, dan kolaborasi komunitas.")),
        "spotify.exe" => Some(("Spotify", "Pemutar musik streaming (sering menyala otomatis saat startup).")),
        "slack.exe" => Some(("Slack", "Aplikasi komunikasi tim kerja.")),
        "zoom.exe" => Some(("Zoom Workplace", "Aplikasi rapat video dan berbagi layar.")),
        "teams.exe" | "ms-teams.exe" => Some(("Microsoft Teams", "Aplikasi rapat dan kolaborasi Microsoft 365.")),
        "obs64.exe" => Some(("OBS Studio", "Perekam layar dan perangkat lunak live streaming.")),
        "photoshop.exe" => Some(("Adobe Photoshop", "Pengolah gambar & desain grafis (konsumsi RAM tinggi).")),
        "blender.exe" => Some(("Blender 3D", "Aplikasi pemodelan, animasi, dan rendering 3D.")),
        "vlc.exe" => Some(("VLC Media Player", "Pemutar video dan audio lokal.")),
        "winword.exe" => Some(("Microsoft Word", "Pengolah dokumen teks.")),
        "excel.exe" => Some(("Microsoft Excel", "Pengolah spreadsheet dan data.")),
        "powerpnt.exe" => Some(("Microsoft PowerPoint", "Pembuat slide presentasi.")),
        "notion.exe" => Some(("Notion", "Workspace catatan dan manajemen proyek.")),
        "onedrive.exe" | "onedriveupdater.exe" => Some(("Microsoft OneDrive", "Sinkronisasi cloud dan pembaru latar belakang.")),
        "steam.exe" | "steamwebhelper.exe" => Some(("Steam Client", "Launcher game dan helper web latar belakang.")),
        "node.exe" => Some(("Node.js Runtime", "Proses JavaScript/TypeScript lokal untuk dev server atau tooling.")),
        "cargo.exe" | "rustc.exe" | "rust-analyzer.exe" => Some(("Rust Toolchain", "Kompilator atau analyzer kode Rust.")),
        "python.exe" | "pythonw.exe" => Some(("Python Interpreter", "Skrip atau layanan lokal berbasis Python.")),
        "wsl.exe" | "vmmem" | "vmmemwsl" => Some(("WSL / Virtual Machine", "Mesin virtual Linux Windows (menahan memori alokasi VM).")),
        "docker.exe" | "com.docker.backend.exe" => Some(("Docker Desktop", "Mesin kontainer aplikasi lokal.")),
        "laragon.exe" => Some(("Laragon Control", "Manajer server web lokal (Apache/Nginx/MySQL).")),
        "httpd.exe" | "nginx.exe" => Some(("Local Web Server", "Layanan server HTTP lokal.")),
        "mysqld.exe" => Some(("MySQL Database Server", "Layanan basis data lokal.")),
        "aegis-pc.exe" => Some(("AegisPC Agent", "Agen pemantauan kesehatan sistem Anda.")),
        "explorer.exe" => Some(("Windows Explorer", "Antarmuka Desktop, Taskbar, dan pengelola berkas Windows (Protected).")),
        "dwm.exe" => Some(("Desktop Window Manager", "Pengelola efek visual, animasi, dan transparansi kaca Windows.")),
        "svchost.exe" => Some(("Service Host (svchost)", "Wadah resmi Windows untuk menjalankan berbagai layanan sistem (Protected).")),
        "system" => Some(("Windows Kernel (System)", "Inti sistem operasi Windows (Protected).")),
        "smss.exe" => Some(("Session Manager", "Inisialisasi sesi pengguna Windows (Protected).")),
        "csrss.exe" => Some(("Client/Server Runtime", "Sub-sistem inti antarmuka konsol dan grafis Windows (Protected).")),
        "wininit.exe" => Some(("Windows Initialization", "Peluncur layanan latar belakang saat booting (Protected).")),
        "services.exe" => Some(("Service Control Manager", "Pengelola seluruh layanan Windows (Protected).")),
        "lsass.exe" => Some(("Local Security Authority", "Pengelola autentikasi login & keamanan Windows (Protected).")),
        "winlogon.exe" => Some(("Windows Logon", "Pengelola layar login dan sesi pengguna (Protected).")),
        "msmpeng.exe" => Some(("Windows Defender", "Antivirus bawaan Windows (wajar memakan CPU saat scan).")),
        "searchindexer.exe" => Some(("Windows Search Indexer", "Pengindeks file agar pencarian Windows lebih cepat.")),
        "tiworker.exe" => Some(("Windows Update Installer", "Pemasang pembaruan Windows Update di latar belakang.")),
        "runtimebroker.exe" => Some(("Runtime Broker", "Pengelola izin aplikasi Windows Store / UWP.")),
        "spoolsv.exe" => Some(("Print Spooler", "Layanan antrean cetak printer Windows.")),
        "audiodg.exe" => Some(("Windows Audio Engine", "Pemroses efek dan output suara Windows.")),
        "taskhostw.exe" => Some(("Host Process for Windows Tasks", "Menjalankan tugas terjadwal bawaan Windows.")),
        "ctfmon.exe" => Some(("CTF Loader", "Pengelola input keyboard, bahasa, dan pengetikan Windows.")),
        "conhost.exe" => Some(("Console Window Host", "Host internal untuk jendela perintah CLI.")),
        "nvidia web helper.exe" | "nvcontainer.exe" => Some(("NVIDIA Container", "Layanan driver grafis dan telemetri GPU NVIDIA.")),
        _ => None,
    };

    if let Some((friendly, desc)) = lookup {
        return (friendly.to_string(), desc.to_string());
    }

    let clean_base = name.trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
    let default_desc = match group_type {
        "WINDOWS" => "Komponen atau proses layanan sistem operasi Windows.",
        "APP" => "Aplikasi aktif yang dijalankan oleh pengguna.",
        _ => "Proses latar belakang dari aplikasi atau driver terpasang.",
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
    }
}
