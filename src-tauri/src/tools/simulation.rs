//! Demo / Simulation Mode (`src-tauri/src/tools/simulation.rs`).
//! Provides 3 realistic PRD scenarios executed safely through the REAL Rust State Machine
//! and HITL Approval Token gate without mutating the tester's PC.

use crate::agent::tool_registry::PlanItemDto;
use crate::i18n::tr;
use serde_json::json;

pub fn is_simulation_enabled() -> bool {
    std::env::var("AEGIS_SIMULATION_MODE")
        .map(|val| val.eq_ignore_ascii_case("true"))
        .unwrap_or(true)
}

#[derive(Debug, Clone)]
pub struct SimulationStep {
    pub tool_name: &'static str,
    pub args_summary: &'static str,
    pub output_summary: String,
    pub thought: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone)]
pub struct SimulationScenarioBundle {
    pub scenario_id: &'static str,
    pub trigger_title: String,
    pub plain_summary: String,
    pub root_cause: String,
    pub total_estimated_savings: String,
    pub steps: Vec<SimulationStep>,
    pub items: Vec<PlanItemDto>,
    pub simulated_ram_delta_pct: i32,
    pub simulated_disk_delta_gb: f64,
}

pub fn build_scenario_bundle(hint: Option<&str>) -> SimulationScenarioBundle {
    let key = hint.unwrap_or("ram_bottleneck_bloat").to_ascii_lowercase();
    if key.contains("crash") || key.contains("0xc0000005") {
        build_crash_scenario()
    } else if key.contains("driver") || key.contains("winget") || key.contains("network") {
        build_driver_winget_scenario()
    } else {
        build_ram_bloat_scenario()
    }
}

fn build_crash_scenario() -> SimulationScenarioBundle {
    SimulationScenarioBundle {
        scenario_id: "app_crash_0xc0000005",
        trigger_title: tr(
            "[Simulation] App Crash Detected (0xc0000005)",
            "[Simulasi] Crash Aplikasi Terdeteksi (0xc0000005)",
        )
        .to_string(),
        plain_summary: tr(
            "Figma closed unexpectedly due to a graphics memory access error (0xc0000005). Your personal project files are untouched.",
            "Figma tertutup tiba-tiba karena error akses memori grafis (0xc0000005). File proyek pribadi Anda tidak tersentuh.",
        )
        .to_string(),
        root_cause: tr(
            "Corrupted GPU shader cache (1.8 GB) combined with an outdated desktop runtime build triggered the access violation.",
            "Shader Cache GPU korup (1.8 GB) disertai versi runtime aplikasi yang usang memicu pelanggaran akses memori.",
        )
        .to_string(),
        total_estimated_savings: tr(
            "+1.8 GB disk freed • Crash stability restored",
            "+1.8 GB Disk lega • Stabilitas Crash dipulihkan",
        )
        .to_string(),
        steps: vec![
            SimulationStep {
                tool_name: "read_windows_event_logs",
                args_summary: r#"{"hours":48}"#,
                output_summary: tr(
                    "Found Event ID 1000: Figma.exe fault code 0xc0000005 in C:\\Users\\<USER>\\AppData\\Local\\Figma.",
                    "Ditemukan Event ID 1000: Figma.exe kode 0xc0000005 di C:\\Users\\<USER>\\AppData\\Local\\Figma.",
                )
                .to_string(),
                thought: tr(
                    "Checking recent Windows crash logs to locate the faulting module.",
                    "Membaca log Crash Windows terbaru untuk menemukan modul pemicu error.",
                )
                .to_string(),
                duration_ms: 142,
            },
            SimulationStep {
                tool_name: "scan_reclaimable_cache",
                args_summary: "{}",
                output_summary: tr(
                    "GPU Shader Cache: 1,840 MB (DirectX / NVIDIA DXCache).",
                    "Shader Cache GPU: 1,840 MB (DirectX / NVIDIA DXCache).",
                )
                .to_string(),
                thought: tr(
                    "Inspecting graphics shader cache size for safe cleanup.",
                    "Memeriksa ukuran Shader Cache grafis untuk pembersihan aman.",
                )
                .to_string(),
                duration_ms: 96,
            },
            SimulationStep {
                tool_name: "check_winget_packages",
                args_summary: "{}",
                output_summary: tr(
                    "Figma.Desktop update available (124.2 -> 124.8 stability fix).",
                    "Update Figma.Desktop tersedia (124.2 -> 124.8 perbaikan stabilitas).",
                )
                .to_string(),
                thought: tr(
                    "Checking whether a stability update exists via Winget.",
                    "Memeriksa ketersediaan pembaruan stabilitas melalui Winget.",
                )
                .to_string(),
                duration_ms: 215,
            },
        ],
        items: vec![
            PlanItemDto {
                id: "sim_crash_1".to_string(),
                title: tr(
                    "Clear corrupted GPU Shader Cache",
                    "Bersihkan Shader Cache GPU yang korup",
                )
                .to_string(),
                why_recommended: tr(
                    "Removes stale compiled shaders tied to the 0xc0000005 graphics crash.",
                    "Menghapus cache shader usang yang berkaitan dengan Crash grafis 0xc0000005.",
                )
                .to_string(),
                risk_level: "LOW".to_string(),
                estimated_impact: tr("Free +1.8 GB Disk", "Bebaskan +1.8 GB Disk").to_string(),
                reversible: false,
                reversibility_label: tr("Permanent (Temp Files)", "Permanen (File Temp)").to_string(),
                tool_name: "clean_temp_cache".to_string(),
                tool_args: json!({ "targets": ["shader_cache", "user_temp"] }),
                command_preview: r#"clean_temp_cache {"targets":["shader_cache","user_temp"]}"#.to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
            PlanItemDto {
                id: "sim_crash_2".to_string(),
                title: tr(
                    "Upgrade Figma Desktop stability patch",
                    "Update patch stabilitas Figma Desktop",
                )
                .to_string(),
                why_recommended: tr(
                    "Installs the latest stable release via Windows Package Manager (Winget).",
                    "Memasang rilis stabil terbaru via Windows Package Manager (Winget).",
                )
                .to_string(),
                risk_level: "HIGH".to_string(),
                estimated_impact: tr("Fixes known renderer crash", "Memperbaiki Crash renderer").to_string(),
                reversible: true,
                reversibility_label: tr("Restore Point Recommended", "Disarankan Restore Point").to_string(),
                tool_name: "winget_install_or_upgrade".to_string(),
                tool_args: json!({ "packageId": "Figma.Figma" }),
                command_preview: r#"winget upgrade --id Figma.Figma --exact"#.to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
        ],
        simulated_ram_delta_pct: -6,
        simulated_disk_delta_gb: 1.8,
    }
}

fn build_ram_bloat_scenario() -> SimulationScenarioBundle {
    SimulationScenarioBundle {
        scenario_id: "ram_bottleneck_bloat",
        trigger_title: tr(
            "[Simulation] RAM Bottleneck (89%) & Startup Bloat",
            "[Simulasi] RAM Hampir Penuh (89%) & Startup Bloat",
        )
        .to_string(),
        plain_summary: tr(
            "Your laptop feels sluggish because background apps and startup bloat consume nearly 89% of available RAM.",
            "Laptop terasa lambat karena aplikasi latar belakang dan Startup Bloat menguras hampir 89% RAM.",
        )
        .to_string(),
        root_cause: tr(
            "Heavy background processes plus 3.4 GB of leftover temporary files are starving active work apps.",
            "Proses latar belakang berat ditambah 3.4 GB file sementara membuat aplikasi kerja kekurangan memori.",
        )
        .to_string(),
        total_estimated_savings: tr(
            "+1.4 GB RAM • +3.4 GB Disk freed",
            "+1.4 GB RAM • +3.4 GB Disk lega",
        )
        .to_string(),
        steps: vec![
            SimulationStep {
                tool_name: "get_system_telemetry",
                args_summary: "{}",
                output_summary: tr(
                    "RAM 89% (12.4/13.9 GB) | CPU 64% | Disk C: 14.2 GB free.",
                    "RAM 89% (12.4/13.9 GB) | CPU 64% | Disk C: 14.2 GB bebas.",
                )
                .to_string(),
                thought: tr(
                    "Capturing baseline CPU, RAM, and disk pressure.",
                    "Mengambil metrik dasar CPU, RAM, dan ruang Disk.",
                )
                .to_string(),
                duration_ms: 48,
            },
            SimulationStep {
                tool_name: "list_top_processes",
                args_summary: r#"{"limit":8}"#,
                output_summary: tr(
                    "Spotify.exe (820 MB), Discord.exe (640 MB), Chrome (2.8 GB).",
                    "Spotify.exe (820 MB), Discord.exe (640 MB), Chrome (2.8 GB).",
                )
                .to_string(),
                thought: tr(
                    "Grouping heavy background applications and verifying protected denylist.",
                    "Mengelompokkan aplikasi berat serta memastikan proses vital Windows terlindungi.",
                )
                .to_string(),
                duration_ms: 112,
            },
            SimulationStep {
                tool_name: "scan_reclaimable_cache",
                args_summary: "{}",
                output_summary: tr(
                    "User Temp: 2.1 GB • Browser Cache: 1.3 GB (safe).",
                    "User Temp: 2.1 GB • Browser Cache: 1.3 GB (aman).",
                )
                .to_string(),
                thought: tr(
                    "Measuring safe temporary directories without deleting files.",
                    "Menghitung folder sementara aman tanpa menghapus berkas.",
                )
                .to_string(),
                duration_ms: 84,
            },
        ],
        items: vec![
            PlanItemDto {
                id: "sim_ram_1".to_string(),
                title: tr(
                    "Run safe Focus Boost (RAM working-set trim)",
                    "Jalankan Focus Boost aman (trim RAM)",
                )
                .to_string(),
                why_recommended: tr(
                    "Reclaims idle standby memory safely without closing your open tabs.",
                    "Membebaskan memori siaga dengan aman tanpa menutup tab yang sedang dibuka.",
                )
                .to_string(),
                risk_level: "LOW".to_string(),
                estimated_impact: tr("Est. +1.4 GB RAM", "Est. +1.4 GB RAM").to_string(),
                reversible: true,
                reversibility_label: tr("Auto-Recover Safe", "Pulih Otomatis Aman").to_string(),
                tool_name: "run_safe_ram_trim".to_string(),
                tool_args: json!({}),
                command_preview: "run_safe_ram_trim {}".to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
            PlanItemDto {
                id: "sim_ram_2".to_string(),
                title: tr(
                    "Clean temporary & browser cache files",
                    "Bersihkan file temp & Cache Browser aman",
                )
                .to_string(),
                why_recommended: tr(
                    "Removes 3.4 GB of leftover installer and script cache; cookies/logins untouched.",
                    "Menghapus 3.4 GB sisa instalasi dan Cache skrip; cookie/login tidak disentuh.",
                )
                .to_string(),
                risk_level: "LOW".to_string(),
                estimated_impact: tr("Free +3.4 GB Disk", "Bebaskan +3.4 GB Disk").to_string(),
                reversible: false,
                reversibility_label: tr("Permanent (Temp Files)", "Permanen (File Temp)").to_string(),
                tool_name: "clean_temp_cache".to_string(),
                tool_args: json!({ "targets": ["user_temp", "browser_cache"] }),
                command_preview: r#"clean_temp_cache {"targets":["user_temp","browser_cache"]}"#.to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
            PlanItemDto {
                id: "sim_ram_3".to_string(),
                title: tr(
                    "Switch Power Plan to Balanced",
                    "Ubah Power Plan ke Balanced",
                )
                .to_string(),
                why_recommended: tr(
                    "Reduces unnecessary thermal throttling while preserving snappy burst speeds.",
                    "Mengurangi panas berlebih namun tetap menjaga responsivitas saat beban tinggi.",
                )
                .to_string(),
                risk_level: "LOW".to_string(),
                estimated_impact: tr("Cooler & quieter operation", "Lebih adem & stabil").to_string(),
                reversible: true,
                reversibility_label: tr("Rollback Supported", "Dapat di-Rollback").to_string(),
                tool_name: "set_power_profile".to_string(),
                tool_args: json!({ "mode": "Balanced" }),
                command_preview: r#"set_power_profile {"mode":"Balanced"}"#.to_string(),
                selected: false,
                status: "PENDING".to_string(),
            },
        ],
        simulated_ram_delta_pct: -18,
        simulated_disk_delta_gb: 3.4,
    }
}

fn build_driver_winget_scenario() -> SimulationScenarioBundle {
    SimulationScenarioBundle {
        scenario_id: "outdated_driver_winget",
        trigger_title: tr(
            "[Simulation] Network DNS Timeout & Outdated Runtime",
            "[Simulasi] Timeout DNS & Runtime Aplikasi Usang",
        )
        .to_string(),
        plain_summary: tr(
            "Repeated DNS timeouts and an outdated runtime package are causing slow connections and app warnings.",
            "Timeout DNS berulang dan paket runtime usang menyebabkan koneksi lambat serta peringatan aplikasi.",
        )
        .to_string(),
        root_cause: tr(
            "Stale Windows DNS resolver cache combined with an outdated Visual C++ redistributable.",
            "Cache resolver DNS Windows usang disertai Visual C++ redistributable versi lama.",
        )
        .to_string(),
        total_estimated_savings: tr(
            "Faster DNS lookups • Updated runtime",
            "Resolusi DNS lebih cepat • Runtime diperbarui",
        )
        .to_string(),
        steps: vec![
            SimulationStep {
                tool_name: "check_driver_health",
                args_summary: "{}",
                output_summary: tr(
                    "Checked PnP devices; 1 wireless adapter showing minor Code 10 retry log.",
                    "Memeriksa perangkat PnP; 1 adapter Wi-Fi mencatat retry Code 10 ringan.",
                )
                .to_string(),
                thought: tr(
                    "Checking device manager health codes and driver signatures.",
                    "Memeriksa kode status perangkat dan tanda tangan Driver.",
                )
                .to_string(),
                duration_ms: 132,
            },
            SimulationStep {
                tool_name: "get_network_hogs",
                args_summary: r#"{"limit":5}"#,
                output_summary: tr(
                    "Download 4.2 Mbps, Upload 0.6 Mbps across 28 active connections.",
                    "Download 4.2 Mbps, Upload 0.6 Mbps di 28 koneksi aktif.",
                )
                .to_string(),
                thought: tr(
                    "Inspecting active network traffic for bandwidth bottlenecks.",
                    "Memeriksa trafik jaringan aktif untuk melihat hambatan Bandwidth.",
                )
                .to_string(),
                duration_ms: 91,
            },
            SimulationStep {
                tool_name: "check_winget_packages",
                args_summary: "{}",
                output_summary: tr(
                    "Microsoft.VCRedist.2015+.x64 update available.",
                    "Pembaruan Microsoft.VCRedist.2015+.x64 tersedia.",
                )
                .to_string(),
                thought: tr(
                    "Checking Winget for outdated runtime dependencies.",
                    "Memeriksa Winget untuk dependensi runtime yang usang.",
                )
                .to_string(),
                duration_ms: 198,
            },
        ],
        items: vec![
            PlanItemDto {
                id: "sim_net_1".to_string(),
                title: tr(
                    "Flush Windows DNS resolver cache",
                    "Segarkan Cache DNS Windows",
                )
                .to_string(),
                why_recommended: tr(
                    "Clears stale domain entries causing intermittent request timeouts.",
                    "Membersihkan catatan domain usang penyebab timeout koneksi sesekali.",
                )
                .to_string(),
                risk_level: "LOW".to_string(),
                estimated_impact: tr("Fixes stale DNS routing", "Perbaiki routing DNS").to_string(),
                reversible: true,
                reversibility_label: tr("Auto-Recover Safe", "Pulih Otomatis Aman").to_string(),
                tool_name: "flush_network_and_dns".to_string(),
                tool_args: json!({}),
                command_preview: "ipconfig /flushdns".to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
            PlanItemDto {
                id: "sim_net_2".to_string(),
                title: tr(
                    "Update Visual C++ x64 Runtime via Winget",
                    "Update Runtime Visual C++ x64 via Winget",
                )
                .to_string(),
                why_recommended: tr(
                    "Keeps shared runtime libraries up to date for desktop apps.",
                    "Menjaga pustaka runtime bersama tetap mutakhir untuk aplikasi desktop.",
                )
                .to_string(),
                risk_level: "HIGH".to_string(),
                estimated_impact: tr("Improves app compatibility", "Meningkatkan kompatibilitas").to_string(),
                reversible: true,
                reversibility_label: tr("Restore Point Recommended", "Disarankan Restore Point").to_string(),
                tool_name: "winget_install_or_upgrade".to_string(),
                tool_args: json!({ "packageId": "Microsoft.VCRedist.2015+.x64" }),
                command_preview: r#"winget upgrade --id Microsoft.VCRedist.2015+.x64 --exact"#.to_string(),
                selected: true,
                status: "PENDING".to_string(),
            },
        ],
        simulated_ram_delta_pct: -2,
        simulated_disk_delta_gb: 0.0,
    }
}
