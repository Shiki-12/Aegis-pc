# AegisPC — Autonomous Windows Self-Healing & Performance Agent

> **Versi:** `v0.9.3` (Final Non-AI Milestone — Production-Grade Signed Release) | **Platform:** Windows 10/11 (64-bit) | **Runtime:** Tauri v2 (`com.aegispc.app`) | **AI Engine:** Xkiro API (`qwen/qwen3.8-max:free`)  
> **Kompetisi:** Software Development — GDG on Campus IPB University (*Agentic Era: Human-AI Collaboration in the Digital Economy*)

![AegisPC Desktop Glassmorphism UI](public/demo_view.png)

---

## 1. Ringkasan Eksekutif & Latar Belakang Masalah

**AegisPC** adalah aplikasi desktop Windows berbasis *native background daemon* yang ringan (dibangun dengan **Rust + Tauri v2 + React 19**) dan berperan sebagai **"Personal IT Support Agent"** bagi **pekerja digital mandiri** (*freelancer*, kreator konten independen, dan admin operasional UMKM digital) yang bekerja tanpa tim IT perusahaan.

Ketika laptop Windows tiba-tiba melambat ekstrem (*RAM/CPU bottleneck*), ruang penyimpanan menipis, driver bermasalah, atau aplikasi kerja mengalami *crash* di tengah pengerjaan proyek, pengguna awam mengalami *downtime* produktivitas langsung. Utilitas bawaan Windows seperti *Event Viewer*, *Task Manager*, dan *Device Manager* terlalu teknis untuk dibaca, sementara aplikasi optimasi konvensional bersifat pasif dan berisiko merusak sistem tanpa mekanisme pemulihan.

---

## 2. Nilai Tambah Utama (*Value Proposition*)

1. **Proaktif & Ultra-Ringan (Destroy-on-Close-to-Tray):** Pemantauan telemetri Windows nyata (*1:1 Task Manager* via Win32 `GlobalMemoryStatusEx` & `sysinfo`) berjalan senyap di Rust. Saat jendela ditutup ke *System Tray*, WebView2 dihancurkan (`window.destroy()`) untuk melepaskan RAM sementara daemon Rust tetap aktif.
2. **Konsol Eksekusi Terstruktur (Bukan Sekadar Chatbot):** Masalah diterjemahkan ke bahasa awam (*Apa yang Terjadi*, *Akar Masalah*, *Estimasi Dampak*) lengkap dengan langkah granular ber-checkbox di **Action Plan Console**.
3. **Human-in-the-Loop (HITL) & One-Click Rollback:** Agen tidak pernah diberi akses *shell* bebas. Mutasi sistem hanya dijalankan lewat *whitelisted tools* setelah persetujuan manusia (`AWAITING_HUMAN_APPROVAL` + `approval_token`) dengan persistensi snapshot permanen di **SQLite (`aegis.db`)**.
4. **Tetap Berguna Offline (Tanpa AI):** Dilengkapi **System Monitor (Task Manager Cerdas)**, **5 Fitur Maintenance Non-AI**, **Power Plan Switcher**, **Focus Boost**, **Floating Pill HUD**, dan **Remote Phone Monitor** yang seluruhnya berjalan lokal tanpa internet.
5. **Apple-Grade Frosted Glass UI:** Desain *Monochrome Glassmorphism* dengan **Light Frost** & **Dark Smoked Glass**, *slider* **Glass Opacity (15%–95%)**, **Surface Contrast**, serta adaptasi material native **Acrylic / Mica (Win11) / Soft Blur (Win10) / Solid**.

---

## 3. Daftar Fitur Lengkap (v0.9.3)

### A. Pemantauan & Pengganti Task Manager Cerdas
- **Overview Dashboard (`HealthDashboard.tsx`):** Skor Kesehatan PC (`0–100`), metrik `CPU` / `RAM` (klik untuk **Process Inspector**) / `Disk C:`, kurva *Live Telemetry*, cincin *System Hygiene*, widget dual-tab **Paling Berat | Sedot Internet** + tombol **`Focus Boost`** (`EmptyWorkingSet`), 3 pemicu gejala cepat, dan *Recent Sessions*.
- **Details — System Monitor (`DetailsView.tsx`):** 5 sub-tab lengkap berdata Windows asli dengan bahasa awam:
  - **Performance:** CPU per-core & frekuensi, RAM & commit charge, daftar drive & live Disk Read/Write MB/s, serta GPU multi-vendor (NVIDIA via `nvidia-smi`, AMD/Intel via WMI/PDH).
  - **Processes:** Pengelompokan cerdas **Grouped by App** dengan ikon `.exe` asli (batch cache permanen), heat-bar dampak, penanda proses `Protected`, *Open File Location*, **`Restart`** (mendukung **`explorer.exe`** & aplikasi pengguna biasa), dan **`End Task`** aman (per-PID maupun per-grup).
  - **Network:** Kecepatan **Per-App (Mbps)** via Win32 TCP EStats (Mode Admin) dengan fallback otomatis `EXACT_ESTATS` / `ESTIMATED_STANDARD`, tabel koneksi TCP/UDP aktif, dan penerjemah port ke bahasa awam (`443` → HTTPS, `53` → DNS, dll.).
  - **Startup & Services:** Daftar *Startup Apps* (`HKCU`/`HKLM`/folder Startup) dengan toggle aman, serta daftar *Windows Services* via Win32 SCM.
  - **Thermal & Power:** Engine sensor suhu **5-lapis jujur** (LibreHardwareMonitor/OpenHardwareMonitor WMI bridge, NVML, WMI ThermalZone dengan deduplikasi `TZ0`, STORAGE SMART, baterai & Power Plan) + *Aegis Thermal Insight*.
- **Floating Pill HUD (`src/pill/`):** Kapsul *Dynamic Island* multi-window (`index.html?window=pill`) always-on-top dengan slot kustom (`Waktu`, `CPU`, `RAM`, `Network`, `Suhu`), ikon `.exe` asli, *Power Plan Switcher* cepat, auto-collapse saat klik luar, **auto-hide saat aplikasi lain fullscreen**, dan *destroy-on-off* hemat RAM.

### B. Maintenance Suite Non-AI (`MaintenanceView.tsx` — Tier-1 & Tier-2 Tools)
- **Safe Storage & Junk Cleaner:** Pindai & bersihkan `%TEMP%`, `C:\Windows\Temp`, `SoftwareDistribution\Download`, cache aset browser & Discord (hanya `Cache_Data` / `Code Cache` — **Cookies, Login, Bookmark, History tidak disentuh**), Shader Cache GPU (`D3DSCache` & `NVIDIA\DXCache`), serta Recycle Bin (`SHQueryRecycleBinW` / `SHEmptyRecycleBinW`).
- **Crash & Error Timeline:** Membaca *Windows Event Viewer* 48 jam terakhir (`Application` ID `1000`/`1001`/`1002` & `System` Critical/Error seperti ID `41`, `4101`, `7031`/`7034`), menyamarkan path pengguna (`<USER>`), menerjemahkan kode error (`0xc0000005`, `0xc0000409`, `0xe0434352`, `0xc0000374`, `4101`, `1002`, dll.) ke bahasa awam, serta tombol **Analisis dengan Aegis AI**.
- **Universal Driver Health Center:** Bekerja di **semua merek laptop** tanpa situs driver pihak ketiga:
  - Audit WMI (`Win32_ComputerSystem`, `Win32_PnPEntity`, `Win32_PnPSignedDriver`) dengan terjemahan kode error PnP (`Code 10/12/22/28/31/43/45/52`) dan ringkasan driver kunci (GPU, Wi-Fi/LAN, Audio, Bluetooth + penanda usia).
  - Cek pembaruan driver **resmi WHQL** via COM `Microsoft.Update.Session` + tombol **Buka Windows Update**.
  - Perbaikan aman `pnputil /restart-device` & `/scan-devices` (Admin, menolak perangkat vital Storage/PCI/Root/ACPI) + **Tautan Resmi Pabrikan** otomatis (ASUS, Lenovo, Acer, HP, Dell, MSI, NVIDIA, AMD, Intel).
- **App Updater & Repair (`winget`):** Pemindai `winget upgrade --include-unknown` kebal ANSI/spinner, dengan tombol 1-klik **Perbarui** / **Repair** dan validasi ketat `package_id` (anti shell injection).
- **Power Plan Switcher & Restore Point:** Profil daya 3-mode (**Hemat** / **Seimbang** / **Performa**) di halaman *Perawatan*, *Floating Pill*, dan *Remote Web Dashboard* dengan penyimpanan GUID sebelumnya di SQLite untuk rollback 1-klik, plus tombol **+ Buat Restore Point** asli (`Checkpoint-Computer`) di **Rollback History**.

### C. Persistensi Lokal SQLite (`%APPDATA%\AegisPC\aegis.db`)
Dibangun dengan `rusqlite` (`bundled`, tanpa DLL eksternal), mode **WAL**, dan `foreign_keys = ON`:
- `telemetry_samples` — Riwayat metrik CPU/RAM/Disk/Health Score (auto-prune maksimal **2.000 baris terbaru**).
- `rollback_sessions` — Riwayat permanen pembersihan, update `winget`, perubahan Power Plan (beserta snapshot GUID), dan Restore Point.
- `audit_logs` — Log *append-only* seluruh eksekusi tool Tier-1/Tier-2 dengan path pengguna tersanitasi.
- `action_plans` & `plan_items` — Skema terstruktur siap pakai untuk alur eksekusi AI Core.
- `fleet_nodes` & `fleet_command_logs` — Registrasi PC LAN Fleet Monitor serta riwayat perintah Admin.

### D. Fleet Monitor — Multi-PC LAN Monitoring & Admin Control (`FleetView.tsx`)
- **Exclusive Role Lock (`Standalone` | `Server` | `Client`):** 1 binary `.exe` yang sama dapat menjadi Hub Server atau Client (ditegakkan di Rust & UI; 0 overhead jaringan saat `Standalone`).
- **Client-Push + UDP LAN Discovery:** Hanya **1 PC Server** membuka TCP `19430` (auto-fallback `19430–19439`) dan mengirim UDP Beacon `19431` tanpa menyiarkan **Join Code 6-digit**. PC Client cukup melakukan koneksi keluar (tanpa perlu buka firewall masuk).
- **Hardware Specs Profiler (`hardware.rs`):** Membaca & meng-cache profil hardware lengkap per PC (model/vendor, OS/build, CPU, RAM type/speed, GPU, storage drives, IPv4 LAN, status Admin).
- **Watchlist, Flagging & Safe Remote Control:** Penandaan otomatis `GAME`, `SUSPICIOUS`, custom keyword, `BANDWIDTH_HOG`, dan `HIGH_LOAD`, plus tindakan Admin (*End App* ber-denylist, *Focus Boost*, *Flush DNS*, *Clean Temp*, *Power Plan*, *Lock PC*, & *Send Notice*) dengan **notifikasi ganda** di Client (Windows Toast + in-app glass toast).
- **12-PC Preview Mode:** Simulasi langsung `PC-STUDIO-01` s.d. `PC-STUDIO-12` untuk uji tampilan & demo tanpa butuh 12 perangkat fisik.

### E. Remote Phone Monitoring & Safe Remote Control (`RemoteMonitorView.tsx`)
- Server HTTP + SSE `axum` lokal (**OFF secara default**, 0 overhead saat mati) dengan UI web responsif 12-kolom (`mobile_ui.html`) untuk HP, Tablet, dan Laptop.
- Pairing via **QR Code SVG offline** dan **6-digit PIN** + sesi **HttpOnly cookie** (query `?token=` otomatis dibersihkan dari address bar lewat redirect `302`).
- Dukungan **Cloudflare Quick Tunnel** (`cloudflared`) opsional untuk akses jarak jauh.
- Toggle izin opt-in **Remote Control** (*Matikan App* ber-denylist, *Focus Boost*, *Flush DNS*, *Power Plan*, *Kunci Layar PC*, dan *Deep Audit*) dengan log audit real-time.

### F. Dwibahasa (`EN` / `ID`), Kontrol Sistem & Installer v0.9.3
- **Full Bilingual i18n (`EN` American English Default & `ID` Natural Tech Indonesian):**
  - Arsitektur i18n *type-safe* di `src/i18n/` (`502` key terverifikasi `node scripts/verify-i18n.mjs`) + backend runtime `src-tauri/src/i18n.rs`.
  - Switch bahasa langsung (**Settings → Language / Bahasa**, modal First-Run `EN | ID`, dan tombol `EN | ID` di Remote Web Dashboard) yang menyinkronkan **Main Window**, **Floating Pill HUD**, **System Tray menu & tooltip**, **Proactive Toast Notifications**, serta **translator Maintenance**.
  - Installer NSIS, Custom Interactive Uninstaller, *Terms of Service*, dan *Privacy Policy* (`src-tauri/LICENSE-TOS.txt` & `src-tauri/nsis/hooks.nsh`) seluruhnya **100% American English (`en-US`)**.
- **First-Run TOS & Privacy Gate + Default Always-Admin Fallback:** Modal persetujuan 1 kali (`preferences.json` lintas sesi Standard/Admin) dengan opsi auto-elevasi Administrator dan fallback aman ke Standard Mode bila UAC ditolak.
- **Dual-Registration Auto-Start:** Muncul resmi di tab **Startup** Windows Task Manager (`HKCU\...\Run` + `StartupApproved\Run`) sekaligus berjalan otomatis sebagai **Administrator tanpa pop-up UAC** via Task Scheduler `AegisPC_AutoStart` (`--minimized`). Menghormati jika dinonaktifkan dari Task Manager.
- **Proactive Daemon Alerts:** Toast Windows otomatis (cooldown **15 menit** per jenis alert) saat RAM ≥ `85%` selama ≥ 30 detik, Disk `C:` < `10 GB` / `< 10%`, atau terdeteksi crash aplikasi baru (ID `1000`/`1002`).
- **Rich System Tray Menu & Global Hotkeys:** Header status live (`CPU/RAM`), tooltip dinamis, menu lengkap (*Buka AegisPC*, *Focus Boost*, *Run Deep Audit*, *Floating Pill*, *Remote*, *Details*, *Settings & TOS*, *Restart as Admin*, *Keluar*), serta 3 shortcut global Win32 `RegisterHotKey`:
  - `Ctrl+Shift+A` — Tampilkan / sembunyikan jendela utama
  - `Ctrl+Shift+P` — Toggle Floating Pill HUD
  - `Ctrl+Shift+B` — Jalankan Focus Boost + notifikasi Windows
- **Performance Diagnostics & Command Palette:** Panel **Diagnostik Performa AegisPC** di *Settings* (memantau `avgMs`/`lastMs` kolektor & total RSS Rust + WebView2) serta `Ctrl+K` Command Palette.
- **Dark Obsidian + Gemini Aurora Installer (NSIS & MSI):**
  - Artwork 24-bit uncompressed BMP (`sidebar.bmp` `164×314` & `header.bmp` `150×57`) + halaman **License / TOS** (`LICENSE-TOS.txt`).
  - **Smart Update Detection** (`hooks.nsh`): Deteksi otomatis versi sebelumnya (mode **Update** vs **Instal Ulang**), menutup proses aktif sebelum overwrite, dan mempertahankan `preferences.json` serta `aegis.db`.
  - **Custom Interactive Uninstaller:** Dialog konfirmasi *"Are you sure?"*, pembersihan otomatis proses, `AegisPC_AutoStart` Task Scheduler & entri Registry Startup, serta pilihan eksplisit menghapus atau menyimpan `%APPDATA%\AegisPC`.
  - **In-App Update Checker:** Kartu **Tentang & Pembaruan AegisPC** di *Settings* untuk memeriksa rilis terbaru GitHub Releases (on-demand) dan tombol **Uninstall AegisPC**.

---

## 4. Arsitektur, State Machine & Keamanan

### Agent State Machine (10 States — `docs/PRD.md`)
`MONITORING` → `TRIGGERED` → `DIAGNOSING` → `PLANNING` → `AWAITING_HUMAN_APPROVAL` → `SNAPSHOTTING` → `EXECUTING` → `VERIFYING` → `COMPLETED` / `ROLLED_BACK`

### Guardrails Keamanan
- **Tiered Whitelist Tools:** Tier-1 baca-saja (`tier1_readonly.rs`) dan Tier-2 mutasi terjaga (`tier2_mutating.rs`) dengan validasi input ketat (termasuk `validate_winget_package_id()` & validasi `instance_id` perangkat).
- **Protected Process & Device Denylist (`denylist.rs`):** Melindungi proses vital Windows (`system`, `smss.exe`, `csrss.exe`, `wininit.exe`, `services.exe`, `lsass.exe`, `winlogon.exe`, `svchost.exe`, `explorer.exe`) serta kelas perangkat vital (Storage/PCI/Root/ACPI).
- **Privacy Sanitizer:** `sanitize_user_path()` menyamarkan username Windows (`C:\Users\<username>\...` → `C:\Users\<USER>\...`) pada log crash, path cache, dan audit log.
- **Zero Flashing Consoles:** Seluruh proses eksternal (`powershell`, `winget`, `powercfg`, `pnputil`, `schtasks`, `nvidia-smi`, `cloudflared`) memakai `CREATE_NO_WINDOW` (`0x08000000`).

---

## 5. Tech Stack

| Layer | Teknologi & Implementasi |
| :--- | :--- |
| **Desktop Shell** | Tauri v2 (`tray-icon`, `notification`, `opener`), `window-vibrancy` (`Acrylic` / `Mica` / `Blur`), Win32 DWM |
| **Native Backend** | Rust (`stable-x86_64-pc-windows-msvc`), Tokio, `sysinfo`, `axum` + SSE, `windows` Win32 API, `png` & `base64` |
| **Local Storage** | SQLite (`rusqlite` `bundled`, WAL mode) di `%APPDATA%\AegisPC\aegis.db` & preferensi lintas privilege di `preferences.json` |
| **Frontend UI** | React 19, TypeScript, Vite 8, Tailwind CSS v4, Lucide Icons, QR Code SVG, Custom Responsive SVG Charts |
| **AI Reasoning** | Xkiro API (`https://api.xkiro.com/v1/chat/completions`, model `qwen/qwen3.8-max:free`) via HTTPS (`reqwest` + `rustls`) |
| **Packaging** | NSIS (`AegisPC_0.9.3_x64-setup.exe` + `.sig` + `latest.json`) & WiX MSI (`AegisPC_0.9.3_x64_en-US.msi`) |

---

## 6. Struktur Repositori

```text
aegis-pc/
├── .env.example                       # Template environment publik (tanpa secret)
├── .gitignore                         # Isolasi .env, node_modules, target, *.exe, *.msi, & *.db*
├── public/
│   └── demo_view.png                  # Tangkapan layar UI Glassmorphism AegisPC
├── scripts/
│   ├── generate-nsis-art.mjs          # Generator artwork 24-bit BMP Dark Obsidian + Aurora
│   └── verify-i18n.mjs                # Audit otomatis parity key, leak ID/UK, & istilah teknis
├── docs/                              # Single Source of Truth (PRD, Arsitektur, Skema DB, Proposal)
├── references/                        # Aturan kompetisi, spesifikasi API, & referensi UI/UX
├── src/
│   ├── App.tsx & App.css              # Shell utama, CSS variables Light/Dark Glass & @container
│   ├── i18n/                          # Type-safe bilingual i18n (en.ts, id.ts, types.ts, I18nContext.tsx)
│   ├── types/agent.ts                 # Kontrak TypeScript State Machine, Monitor, Maintenance, & Pill
│   ├── services/
│   │   ├── aegisBridge.ts             # Adaptor Tauri IPC, icon batch cache, & Judge Simulation Engine
│   │   └── monitorFallbacks.ts        # Fallback mode preview browser
│   ├── pill/                          # UI Multi-Window Floating Pill (Dynamic Island HUD)
│   │   ├── FloatingPillApp.tsx
│   │   ├── PillCollapsedBar.tsx
│   │   ├── PillExpandedPanel.tsx
│   │   ├── PillCustomizePopover.tsx
│   │   └── PillAppIcon.tsx
│   └── components/
│       ├── TitleBar.tsx               # Frameless window controls, Ctrl+K trigger, Theme & Pill toggle
│       ├── Sidebar.tsx                # Responsive macOS-style sidebar (collapse rail < 1080px)
│       ├── HealthDashboard.tsx        # Bento Overview, Hotspots dual-tab, Focus Boost, & Modal Simulasi
│       ├── DetailsView.tsx            # System Monitor (5 sub-tab: details/*)
│       ├── MaintenanceView.tsx        # Cleaner, Crash & Log, Driver Health, Winget, & Power Plan
│       ├── ActionPlanConsole.tsx      # Gerbang HITL, checkbox granular, & Before-vs-After
│       ├── ExecutionTrace.tsx         # Timeline & side drawer transparansi eksekusi agen
│       ├── RollbackHistory.tsx        # Riwayat SQLite, rollback 1-klik, & Restore Point manual
│       ├── RemoteMonitorView.tsx      # Server LAN/Tunnel, QR Code, PIN, & kontrol izin Remote
│       ├── SettingsView.tsx           # Kaca, Admin/Startup, Hotkeys, Perf Diagnostics, TOS, & Updater
│       ├── OnboardingConsentModal.tsx # First-Run TOS & Privacy Gate + Always-Admin default
│       ├── ProcessInspectorPopover.tsx
│       ├── CommandPalette.tsx
│       ├── AgentActivityPill.tsx
│       ├── charts/                    # TelemetrySplineChart, HygieneRingsChart, MiniProgressRing
│       ├── details/                   # Performance, Processes, Network, StartupServices, Thermal
│       └── ui/StateBadge.tsx
└── src-tauri/
    ├── LICENSE-TOS.txt                # Lisensi MIT, TOS, & Kebijakan Privasi (untuk installer)
    ├── nsis/
    │   ├── hooks.nsh                  # Smart Update Detection & Custom Interactive Uninstaller
    │   ├── sidebar.bmp                # 164×314 24-bit BI_RGB Dark Obsidian + Gemini Aurora
    │   └── header.bmp                 # 150×57 24-bit BI_RGB Dark Obsidian + Gemini Aurora
    └── src/
        ├── main.rs & lib.rs           # Entry point, single-instance handover, & IPC registry
        ├── window_shell.rs            # DWM Acrylic/Mica/Blur, tray menu live status, & low-RAM lifecycle
        ├── pill_window.rs             # Multi-window Floating Pill + fullscreen auto-hide watcher
        ├── privilege.rs               # Win32 TokenElevation & ShellExecuteW runas
        ├── autostart.rs               # Dual-registration Task Manager + Task Scheduler Admin
        ├── hotkeys.rs                 # Win32 RegisterHotKey (Ctrl+Shift+A/P/B)
        ├── i18n.rs                    # Runtime bilingual EN/ID untuk tray, toast, & translator
        ├── preferences.rs             # Preferensi lintas privilege (%APPDATA%\AegisPC\preferences.json)
        ├── updater.rs                 # GitHub Releases semver checker & uninstaller launcher
        ├── daemon/mod.rs              # Telemetry loop, SQLite recorder, & Proactive Alerts
        ├── db/mod.rs                  # SQLite WAL engine (5 tabel + auto-prune)
        ├── agent/mod.rs               # Konfigurasi Xkiro API & State Machine
        ├── monitor/                   # performance, processes, network, thermal, startup_services, app_icons, perf
        ├── remote/                    # Axum HTTP/SSE server, cookie auth, tunnel, & mobile_ui.html
        └── tools/                     # denylist (+ sanitizer), tier1_readonly, tier2_mutating, simulation
```

---

## 7. Instalasi & Pengembangan Lokal

### Untuk Pengguna Akhir (Releases)
Unduh installer terbaru dari halaman **GitHub Releases** (`v0.9.3`):
- **`AegisPC_0.9.3_x64-setup.exe`** (*Direkomendasikan* — Signed In-App Auto-Update Modal, UAC Relaunch, tema Dark Aurora, Seamless Next-Next Setup, & Custom Interactive Uninstaller `en-US`)
- **`AegisPC_0.9.3_x64_en-US.msi`** (Windows Installer standar untuk deployment / organisasi)

### Untuk Pengembang
1. **Prasyarat:** Windows 10/11 (64-bit), Node.js LTS, Rust (`stable-x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, dan Microsoft Edge WebView2 Runtime.
2. **Konfigurasi Environment:**
   ```powershell
   Copy-Item .env.example .env
   ```
   Lalu isi `XKIRO_API_KEY` di `.env` (file `.env` otomatis di-ignore Git).
3. **Menjalankan Mode Development:**
   ```powershell
   npm install
   npm run tauri dev
   ```
4. **Verifikasi Build, Pengujian & Pembuatan Installer:**
   ```powershell
   npx tsc --noEmit
   npm run build
   cargo check --manifest-path src-tauri/Cargo.toml
   cargo test --manifest-path src-tauri/Cargo.toml
   npm run tauri build -- --bundles nsis
   npm run tauri build -- --bundles msi
   ```

---

## 8. Mode Simulasi / Demo & Pengujian

- **Data Nyata vs Simulasi Juri:** Secara default, aplikasi membaca metrik Windows nyata. Buka **Settings → Demo & Testing** (atau tekan `Ctrl+K`) untuk menjalankan 3 skenario aman tanpa memodifikasi PC penguji:
  1. `app_crash_0xc0000005` — Simulasi crash aplikasi (`Event ID 1000`), cache shader korup, dan pembaruan `winget`.
  2. `ram_bottleneck_bloat` — Simulasi RAM `89%`, *startup bloat*, dan pembersihan berkas sementara.
  3. `outdated_driver_winget` — Simulasi *DNS timeout* dan perbaikan paket runtime.
- **Uji Graceful Degradation:** Aktifkan **Simulate Offline Mode** di Settings untuk memastikan seluruh fitur lokal (*Monitor*, *Maintenance*, *Rollback*, *Focus Boost*) tetap beroperasi normal saat analisis AI dijeda.
- **Uji Low-RAM Close-to-Tray:** Klik tombol **X** pada Title Bar untuk menghancurkan WebView2 sementara daemon Rust & hotkey global tetap hidup di *System Tray*.

---

## 9. Roadmap, Dokumentasi & Lisensi

- **Minggu 1 (15 – 21 Des 2026):** Fondasi Tauri v2 Glassmorphism Shell, *real telemetry daemon*, System Tray lifecycle, & UI inti. *(Selesai)*
- **Minggu 2 (22 – 28 Des 2026):** *System Monitor* (termasuk *Restart* & *End Task* grup di tab Processes), *Floating Pill HUD (Fleet-aware)*, *Remote Monitor/Control*, **Fleet Monitor (3-Layer LAN + Admin Approval Gate + HMAC-SHA256 + Blocklist)**, **Signed In-App Auto-Updater Modal + UAC Relaunch**, **SQLite (`aegis.db`) + Audit Log Export CSV/JSON**, **Route Code-Splitting (`448 kB`)**, **Full Bilingual i18n (`EN`/`ID`)**, dan **Installer v0.9.3 (Final Non-AI Milestone)**. *(Selesai & Locked)*
- **Minggu 3 & Submit (29 Des 2026 – 6 Jan 2027):** Integrasi akhir **Xkiro AI Tool Calling (`qwen/qwen3.8-max:free`)**, bugfix & *end-to-end testing* di perangkat bersih, Video Demo, Poster, dan Proposal Teknis.
- **Dokumentasi:** [docs/PRD.md](docs/PRD.md) | [docs/architecture.md](docs/architecture.md) | [docs/database-schema.md](docs/database-schema.md)
- **Lisensi:** MIT License — rincian TOS & Kebijakan Privasi tersedia di [src-tauri/LICENSE-TOS.txt](src-tauri/LICENSE-TOS.txt). Disiapkan untuk kompetisi Software Development GDG on Campus IPB University.
