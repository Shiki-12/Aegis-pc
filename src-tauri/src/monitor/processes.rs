//! Full Task Manager Processes snapshot, Smart App Grouping, Plain-Language Intelligence,
//! Safe End Task / Open File Location, and One-Click Safe RAM Trim (`EmptyWorkingSet`).

use crate::monitor::network::normalize_app_key;
use crate::tools::denylist::{is_core_system_pid, is_protected_process, sanitize_user_path};
use serde::Serialize;
use std::collections::HashMap;
use std::time::Instant;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Returns the `sysinfo` refresh kind excluding OS thread/task enumeration.
/// On Linux, `ProcessRefreshKind::everything()` walks `/proc/<pid>/task/*`, which
/// causes every userland thread (`ThreadPoolForeg`, `libuv-worker`, `plasma:traceq0`,
/// etc.) to appear as a separate process duplicating its parent's full RSS and I/O.
pub fn process_refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::everything().without_tasks()
}

/// Returns `true` for real OS processes (excluding Linux kernel and userland threads).
#[inline]
pub fn is_real_process(proc_info: &sysinfo::Process) -> bool {
    proc_info.thread_kind().is_none()
}

/// Resolves a readable process name.
/// On Linux, `/proc/<pid>/comm` is truncated to 15 bytes (e.g. `WebKitWebProces`,
/// `systemd-journal`, `plasma-systemmo`) and Node 26 names its main thread
/// `node-MainThread`. When the executable basename extends the truncated `comm`
/// (or matches `node-*`), prefer the executable basename so both display names
/// and protected-process matching stay accurate.
pub fn resolve_process_name(proc_info: &sysinfo::Process) -> String {
    let comm = proc_info.name().to_string_lossy().into_owned();
    #[cfg(target_os = "linux")]
    {
        if let Some(exe_name) = proc_info
            .exe()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
        {
            let clean_exe = exe_name
                .strip_suffix(" (deleted)")
                .unwrap_or(&exe_name);
            let comm_lower = comm.to_ascii_lowercase();
            let exe_lower = clean_exe.to_ascii_lowercase();
            if !clean_exe.is_empty()
                && ((exe_lower.starts_with(&comm_lower) && clean_exe.len() > comm.len())
                    || (comm_lower.starts_with("node-") && exe_lower == "node"))
            {
                return clean_exe.to_string();
            }
        }
    }
    comm
}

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

    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
    let logical_cores = sys.cpus().len().max(1) as f32;
    let self_pid = std::process::id();

    let mut app_count = 0usize;
    let mut background_count = 0usize;
    let mut windows_count = 0usize;

    let mut list: Vec<DetailedProcessInfo> = sys
        .processes()
        .iter()
        .filter(|(_, proc_info)| is_real_process(proc_info))
        .map(|(pid, proc_info)| {
            let pid_u32 = pid.as_u32();
            let name = resolve_process_name(proc_info);
            let exe_path = proc_info.exe().map(|p| mask_user_path(&p.to_string_lossy()));
            let raw_exe_lower = proc_info
                .exe()
                .map(|p| p.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();

            let is_self_webkit_helper = cfg!(target_os = "linux")
                && proc_info.parent().map(|p| p.as_u32()) == Some(self_pid)
                && name.to_ascii_lowercase().starts_with("webkit");
            let is_protected =
                is_core_system_pid(pid_u32) || is_protected_process(&name) || is_self_webkit_helper;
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

fn is_firefox_helper_comm(lower: &str) -> bool {
    matches!(
        lower,
        "isolated web co"
            | "webextensions"
            | "privileged cont"
            | "rdd process"
            | "socket process"
            | "utility process"
            | "web content"
            | "crashhelper"
            | "forkserver"
    )
}

fn resolve_group_app_key(
    proc_item: &DetailedProcessInfo,
    by_pid: &HashMap<u32, &DetailedProcessInfo>,
) -> String {
    let lower = proc_item.name.trim().to_ascii_lowercase();

    // Direct WebKitGTK helper processes (e.g. Tauri's WebKitWebProcess) belong to their host app.
    if matches!(
        lower.as_str(),
        "webkitwebprocess" | "webkitnetworkprocess" | "webkitgpuprocess"
    ) {
        let mut cursor = proc_item.parent_pid;
        for _ in 0..3 {
            let Some(ppid) = cursor else {
                break;
            };
            let Some(parent) = by_pid.get(&ppid) else {
                break;
            };
            let parent_lower = parent.name.trim().to_ascii_lowercase();
            if matches!(
                parent_lower.as_str(),
                "webkitwebprocess" | "webkitnetworkprocess" | "webkitgpuprocess"
            ) {
                cursor = parent.parent_pid;
                continue;
            }
            return normalize_app_key(&parent.name);
        }
    }

    // Chromium/Electron crashpad handlers belong to their browser/editor parent.
    if lower == "chrome_crashpad_handler" || lower == "chrome_crashpad" {
        let mut cursor = proc_item.parent_pid;
        for _ in 0..3 {
            let Some(ppid) = cursor else {
                break;
            };
            let Some(parent) = by_pid.get(&ppid) else {
                break;
            };
            let parent_key = normalize_app_key(&parent.name);
            if matches!(
                parent_key.as_str(),
                "chrome"
                    | "google-chrome"
                    | "chromium"
                    | "brave"
                    | "brave-browser"
                    | "code"
                    | "cursor"
            ) {
                return parent_key;
            }
            cursor = parent.parent_pid;
        }
    }

    // Firefox Linux content/sandbox processes belong to their parent Firefox process.
    if is_firefox_helper_comm(&lower) {
        let mut cursor = proc_item.parent_pid;
        for _ in 0..4 {
            let Some(ppid) = cursor else {
                break;
            };
            let Some(parent) = by_pid.get(&ppid) else {
                break;
            };
            let parent_key = normalize_app_key(&parent.name);
            if matches!(parent_key.as_str(), "firefox" | "firefox-bin" | "librewolf" | "zen") {
                return parent_key;
            }
            cursor = parent.parent_pid;
        }
    }

    normalize_app_key(&proc_item.name)
}

pub fn group_heavy_processes(
    snapshot: &ProcessesSnapshot,
    total_ram_gb: f64,
    app_network_bps: &HashMap<String, u64>,
) -> GroupedProcessesSnapshot {
    let total_ram_mb = (total_ram_gb * 1024.0).max(1.0);
    let by_pid: HashMap<u32, &DetailedProcessInfo> = snapshot
        .processes
        .iter()
        .map(|p| (p.pid, p))
        .collect();
    let mut grouped: HashMap<String, Vec<DetailedProcessInfo>> = HashMap::new();

    for proc_item in &snapshot.processes {
        let key = resolve_group_app_key(proc_item, &by_pid);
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

            // Prefer the main process matching the group's own app_key so a heavier
            // helper child (e.g. WebKitWebProcess) doesn't hijack the group title.
            let first = children
                .iter()
                .find(|c| normalize_app_key(&c.name) == app_key)
                .unwrap_or(&children[0]);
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
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .ok()
            .or_else(|| dirs::home_dir().map(|p| p.to_string_lossy().into_owned()));
        if let Some(home) = home {
            let username = std::path::Path::new(&home)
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

/// Returns the current process and all its ancestors, which must never be terminated/restarted.
fn self_and_ancestor_pids(sys: &System) -> std::collections::HashSet<u32> {
    let mut result = std::collections::HashSet::new();
    let self_pid = std::process::id();
    result.insert(self_pid);
    let mut cursor = Some(Pid::from_u32(self_pid));
    for _ in 0..64 {
        let Some(pid) = cursor else {
            break;
        };
        let Some(info) = sys.process(pid) else {
            break;
        };
        let Some(parent) = info.parent() else {
            break;
        };
        let parent_u32 = parent.as_u32();
        if parent_u32 == 0 || !result.insert(parent_u32) {
            break;
        }
        cursor = Some(parent);
    }
    result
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
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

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
    Err(crate::i18n::tr(
        "Safe RAM Trim is not available on Linux yet; no safe unprivileged equivalent exists without kernel reclaim support.",
        "Safe RAM Trim belum tersedia di Linux; belum ada padanan aman tanpa dukungan reclaim kernel.",
    )
    .to_string())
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

#[cfg(not(target_os = "windows"))]
pub fn read_physical_memory_bytes() -> (u64, u64) {
    match System::new() {
        Ok(mut sys) => {
            sys.refresh_memory();
            (sys.used_memory(), sys.total_memory())
        }
        Err(_) => (0, 0),
    }
}

pub fn open_process_location_impl(pid: u32) -> Result<String, String> {
    let mut sys = System::new().map_err(|e| format!("Failed to initialize sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[target_pid]), true, process_refresh_kind());

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Process PID {pid} is no longer active."))?;
    let exe_path = proc_info.exe().ok_or_else(|| {
        "Unable to access the executable path for this process (it may be a protected system process)."
            .to_string()
    })?;
    let path_str = exe_path.to_string_lossy().into_owned();

    #[cfg(target_os = "windows")]
    {
        super::hidden_command("explorer.exe")
            .arg(format!("/select,\"{path_str}\""))
            .spawn()
            .map_err(|e| format!("Failed to open Windows Explorer: {e}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    {
        let parent_dir = std::path::Path::new(&path_str)
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from(&path_str));
        crate::monitor::hidden_command("xdg-open")
            .arg(&parent_dir)
            .spawn()
            .map_err(|e| format!("Failed to open file manager with xdg-open: {e}"))?;
    }

    Ok(sanitize_user_path(&path_str))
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
    if is_core_system_pid(pid) {
        return Err(if cfg!(target_os = "windows") {
            "Denied: core Windows system PID (0 / 4) cannot be terminated.".to_string()
        } else {
            "Denied: core system PID cannot be terminated.".to_string()
        });
    }
    if pid == std::process::id() {
        return Err("Denied: AegisPC cannot terminate its own process.".to_string());
    }
    if is_protected_process(name) {
        return Err(format!(
            "Denied by Protected Denylist: '{name}' is a critical {} process.",
            protected_os_label()
        ));
    }

    let mut sys = System::new().map_err(|e| format!("Failed to initialize sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[target_pid]), true, process_refresh_kind());
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());

    if self_and_ancestor_pids(&sys).contains(&pid) {
        return Err("Denied: AegisPC cannot terminate its own process tree or parent shell.".to_string());
    }

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Process '{name}' (PID {pid}) has already exited."))?;
    let actual_name = resolve_process_name(proc_info);
    if is_protected_process(&actual_name) {
        return Err(format!(
            "Denied by Protected Denylist: '{actual_name}' is a critical {} process.",
            protected_os_label()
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
            "Failed to terminate '{actual_name}' (PID {pid}). It may require elevated privileges."
        ))
    }
}

fn protected_os_label() -> &'static str {
    if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "system"
    }
}

pub fn can_restart_process_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower == "explorer.exe" {
        return true;
    }
    if lower.is_empty() || lower == "aegis-pc.exe" || lower == "aegis-pc" {
        return false;
    }
    !is_protected_process(&lower)
}

/// Safely terminates all non-protected PIDs belonging to a grouped app.
pub fn terminate_app_group_impl(process_name: &str, pids: Vec<u32>) -> Result<String, String> {
    if is_protected_process(process_name) {
        return Err(crate::i18n::tr_owned(
            format!(
                "Blocked by Protected Denylist: '{process_name}' is a critical {} process.",
                protected_os_label()
            ),
            format!(
                "Ditolak oleh Protected Denylist: '{process_name}' adalah proses vital {}.",
                if cfg!(target_os = "windows") { "Windows" } else { "sistem" }
            ),
        ));
    }
    let mut sys = System::new().map_err(|e| format!("sysinfo init error: {e}"))?;
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
    let protected_pids = self_and_ancestor_pids(&sys);

    let targets: Vec<Pid> = if !pids.is_empty() {
        pids.into_iter().map(Pid::from_u32).collect()
    } else {
        let lower = process_name.to_ascii_lowercase();
        sys.processes()
            .iter()
            .filter(|(_, p)| is_real_process(p))
            .filter(|(_, p)| resolve_process_name(p).to_ascii_lowercase() == lower)
            .map(|(p, _)| *p)
            .collect()
    };

    let mut closed = 0usize;
    for target_pid in targets {
        let u = target_pid.as_u32();
        if is_core_system_pid(u) || protected_pids.contains(&u) {
            continue;
        }
        if let Some(proc_info) = sys.process(target_pid) {
            let actual = resolve_process_name(proc_info);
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
    #[cfg(target_os = "windows")]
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

    if is_core_system_pid(pid) {
        return Err(if cfg!(target_os = "windows") {
            crate::i18n::tr(
                "Core Windows system PID cannot be restarted.",
                "PID inti Windows tidak dapat di-restart.",
            )
            .to_string()
        } else {
            crate::i18n::tr(
                "Core system PID cannot be restarted.",
                "PID inti sistem tidak dapat di-restart.",
            )
            .to_string()
        });
    }
    if pid == std::process::id()
        || lower == "aegis-pc.exe"
        || lower == "aegis-pc"
        || lower == "aegis-pc-agent"
    {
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
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, process_refresh_kind());
    let protected_pids = self_and_ancestor_pids(&sys);
    if protected_pids.contains(&pid) {
        return Err(crate::i18n::tr(
            "AegisPC cannot restart its own process tree or parent shell.",
            "AegisPC tidak dapat me-restart pohon prosesnya sendiri atau shell induknya.",
        )
        .to_string());
    }
    let target_pid = Pid::from_u32(pid);
    let Some(proc_info) = sys.process(target_pid) else {
        return Err(crate::i18n::tr_owned(
            format!("Process '{name}' is no longer running."),
            format!("Process '{name}' sudah tidak berjalan."),
        ));
    };

    let actual_name = resolve_process_name(proc_info);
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

    let lower_actual = actual_name.to_ascii_lowercase();
    let sibling_pids: Vec<Pid> = sys
        .processes()
        .iter()
        .filter(|(p, info)| {
            let u = p.as_u32();
            !is_core_system_pid(u)
                && !protected_pids.contains(&u)
                && is_real_process(info)
                && resolve_process_name(info).to_ascii_lowercase() == lower_actual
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
    sanitize_user_path(raw)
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
        || exe_lower.starts_with("/usr/lib/systemd/")
        || exe_lower.starts_with("/lib/systemd/")
        || exe_lower.starts_with("/usr/libexec/")
        || lower.starts_with("systemd-")
        || lower.starts_with("kworker")
        || lower.starts_with("ksoftirqd")
        || lower.starts_with("migration/")
        || lower.starts_with("rcu_")
        || matches!(
            lower.as_str(),
            "xorg" | "xwayland" | "dbus-daemon" | "dbus-broker" | "polkitd"
        )
    {
        return "WINDOWS";
    }

    const FOREGROUND_HINTS: &[&str] = &[
        // Linux app/executable names (bare names without .exe)
        "google-chrome",
        "chrome",
        "chromium",
        "firefox",
        "brave-browser",
        "brave",
        "plasma-systemmonitor",
        "spectacle",
        "code",
        "cursor",
        "discord",
        "spotify",
        "slack",
        "zoom",
        "obs",
        "blender",
        "vlc",
        "steam",
        "gnome-terminal",
        "konsole",
        "alacritty",
        "kitty",
        "nautilus",
        "dolphin",
        "thunderbird",
        "libreoffice",
        "aegis-pc",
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
        "aegis-pc.exe" | "aegis-pc" => Some(("AegisPC Agent", "Your autonomous system health monitoring agent.")),
        "systemd" => Some(("systemd", "Linux init and service manager (Protected).")),
        "gnome-shell" => Some(("GNOME Shell", "GNOME desktop shell, window manager, and top bar (Protected).")),
        "plasmashell" => Some(("KDE Plasma Shell", "KDE Plasma desktop shell and panels (Protected).")),
        "kwin_wayland" | "kwin_x11" => Some(("KWin Compositor", "KDE window manager and compositor (Protected).")),
        "xorg" | "xwayland" => Some(("X11 Display Server", "X11 display server/compatibility layer (Protected).")),
        "dbus-daemon" | "dbus-broker" => Some(("D-Bus", "Desktop and system message bus (Protected).")),
        "polkitd" => Some(("Polkit", "Desktop authorization policy service (Protected).")),
        "pipewire" | "pipewire-pulse" | "pulseaudio" => Some(("Audio Server", "Linux audio and screen-capture media server (Protected).")),
        "networkmanager" => Some(("NetworkManager", "Linux network connection manager (Protected).")),
        "gnome-terminal" => Some(("GNOME Terminal", "GNOME desktop terminal emulator.")),
        "konsole" => Some(("Konsole", "KDE terminal emulator.")),
        "nautilus" => Some(("Files", "GNOME file manager.")),
        "dolphin" => Some(("Dolphin", "KDE file manager.")),
        "google-chrome" | "chrome" => Some(("Google Chrome", "Web browser — each tab and extension runs in its own process.")),
        "chromium" => Some(("Chromium Browser", "Web browser — each tab and extension can run in its own process.")),
        "brave" | "brave-browser" => Some(("Brave Browser", "Privacy-focused web browser built on Chromium.")),
        "plasma-systemmonitor" => Some(("System Monitor", "KDE system resource and process monitor.")),
        "spectacle" => Some(("Spectacle", "KDE screenshot capture utility.")),
        "webkitwebprocess" | "webkitnetworkprocess" | "webkitgpuprocess" => Some(("WebKit Web Engine", "Lightweight web UI engine process used by desktop apps.")),
        "chrome_crashpad_handler" | "chrome_crashpad" => Some(("Crashpad Handler", "Crash reporting helper for Chromium/Electron apps.")),
        "node" => Some(("Node.js Runtime", "Local JavaScript/TypeScript process for dev servers or tooling.")),
        "rust-analyzer" | "rust-analyzer-proc-macro-srv" => Some(("Rust Analyzer", "Rust language server and macro analyzer.")),
        "xwaylandvideobridge" => Some(("Xwayland Video Bridge", "KDE screen-sharing compatibility bridge for X11 apps.")),
        "systemd-journald" => Some(("systemd Journal", "System logging daemon (Protected).")),
        "firefox" => Some(("Mozilla Firefox", "Independent web browser powered by Gecko.")),
        "code" => Some(("Visual Studio Code", "Code editor and software development workspace.")),
        "discord" => Some(("Discord", "Voice, text, and community collaboration app.")),
        "spotify" => Some(("Spotify", "Music streaming player.")),
        "steam" => Some(("Steam Client", "Game launcher and background helper.")),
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
        "WINDOWS" if cfg!(target_os = "windows") => {
            "Windows operating system component or service process."
        }
        "WINDOWS" => "Operating system component or service process.",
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
        assert!(!super::can_restart_process_name("aegis-pc"));
        assert!(!super::can_restart_process_name("gnome-shell"));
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
    fn groups_browser_and_webkit_helpers_without_swallowing_unrelated_children() {
        let make = |pid: u32,
                    parent_pid: Option<u32>,
                    name: &str,
                    friendly: &str,
                    ram: f64,
                    is_protected: bool| DetailedProcessInfo {
            pid,
            parent_pid,
            name: name.to_string(),
            friendly_name: friendly.to_string(),
            plain_description: "desc".to_string(),
            group_type: "APP".to_string(),
            status: "Run".to_string(),
            cpu_percent: 0.5,
            memory_mb: ram,
            disk_read_kbps: 0.0,
            disk_write_kbps: 0.0,
            active_connections: 0,
            exe_path: None,
            is_protected,
        };

        let snap = ProcessesSnapshot {
            total_count: 8,
            app_count: 8,
            background_count: 0,
            windows_count: 0,
            processes: vec![
                make(100, Some(1), "aegis-pc", "AegisPC Agent", 129.0, true),
                make(101, Some(100), "WebKitWebProcess", "WebKit Web Engine", 278.0, true),
                make(200, Some(1), "chrome", "Google Chrome", 300.0, false),
                make(201, Some(200), "chrome_crashpad_handler", "Crashpad Handler", 5.0, false),
                make(300, Some(1), "firefox", "Mozilla Firefox", 400.0, false),
                make(301, Some(300), "Isolated Web Co", "Isolated Web Co", 250.0, false),
                make(400, Some(1), "code", "Visual Studio Code", 450.0, false),
                make(401, Some(400), "rust-analyzer", "Rust Analyzer", 980.0, false),
            ],
        };

        let grouped = group_heavy_processes(&snap, 16.0, &HashMap::new());
        assert_eq!(grouped.total_apps, 5);

        let aegis = grouped.apps.iter().find(|a| a.app_key == "aegis-pc").unwrap();
        assert_eq!(aegis.friendly_name, "AegisPC Agent");
        assert_eq!(aegis.process_count, 2);
        assert_eq!(aegis.total_ram_mb, 407.0);
        assert!(aegis.is_protected);

        let chrome = grouped.apps.iter().find(|a| a.app_key == "chrome").unwrap();
        assert_eq!(chrome.process_count, 2);
        assert_eq!(chrome.total_ram_mb, 305.0);

        let firefox = grouped.apps.iter().find(|a| a.app_key == "firefox").unwrap();
        assert_eq!(firefox.process_count, 2);
        assert_eq!(firefox.total_ram_mb, 650.0);

        let code = grouped.apps.iter().find(|a| a.app_key == "code").unwrap();
        assert_eq!(code.process_count, 1);
        let ra = grouped
            .apps
            .iter()
            .find(|a| a.app_key == "rust-analyzer")
            .unwrap();
        assert_eq!(ra.process_count, 1);
    }

    #[test]
    fn recognizes_bare_linux_chrome_name_and_group() {
        assert_eq!(super::classify_process_group("chrome", "/opt/google/chrome/chrome", false), "APP");
        let (friendly, _) = super::describe_process_plainly("chrome", "APP");
        assert_eq!(friendly, "Google Chrome");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn process_refresh_excludes_userland_and_kernel_threads() {
        use std::time::{Duration, Instant};
        use sysinfo::System;

        let mut sys = System::new().unwrap();
        let mut last = Instant::now() - Duration::from_secs(1);
        let snap = super::collect_processes(&mut sys, &mut last, &HashMap::new());
        assert!(snap.total_count > 0);
        assert!(
            !snap
                .processes
                .iter()
                .any(|p| p.name == "ThreadPoolForeg"
                    || p.name == "libuv-worker"
                    || p.name.starts_with("kworker/")
                    || p.name.starts_with("ksoftirqd/")),
            "threads must not appear in process snapshot"
        );
    }
}
