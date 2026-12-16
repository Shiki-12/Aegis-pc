//! Full Task Manager Processes snapshot + Plain-Language Process Intelligence + Safe End Task / Open File Location.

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

pub fn open_process_location_impl(pid: u32) -> Result<String, String> {
    let mut sys = System::new().map_err(|e| format!("Gagal inisialisasi sysinfo: {e}"))?;
    let target_pid = Pid::from_u32(pid);
    sys.refresh_processes(ProcessesToUpdate::Some(&[target_pid]), true);

    let proc_info = sys
        .process(target_pid)
        .ok_or_else(|| format!("Proses PID {pid} tidak lagi aktif."))?;
    let exe_path = proc_info
        .exe()
        .ok_or_else(|| "Lokasi executable proses ini tidak dapat diakses (mungkin proses sistem terproteksi).".to_string())?;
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
