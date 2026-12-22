# AegisPC — Autonomous Windows Self-Healing & Performance Agent

> **Target Platform:** Windows 10/11 (64-bit) | **Desktop Runtime:** Tauri v2 (`com.aegispc.app`) | **AI Engine:** Xkiro API (`qwen/qwen3.8-max:free`)  
> **Kompetisi:** Software Development — GDG on Campus IPB University (*Agentic Era: Human-AI Collaboration in the Digital Economy*)

![AegisPC Desktop Glassmorphism UI](public/demo_view.png)

---

## 1. Ringkasan Eksekutif & Latar Belakang Masalah

**AegisPC** adalah aplikasi desktop Windows berbasis *native background daemon* yang ringan (dibangun dengan **Rust + Tauri v2**) dan berperan sebagai **"Personal IT Support Agent"** bagi **pekerja digital mandiri** (*freelancer*, kreator konten independen, dan admin operasional UMKM digital) yang bekerja tanpa tim IT perusahaan.

Ketika laptop Windows melambat ekstrem (*RAM/CPU bottleneck*) atau aplikasi kerja mengalami *crash* di tengah pengerjaan proyek, pengguna awam mengalami *downtime* produktivitas langsung. Utilitas bawaan Windows seperti *Event Viewer* dan *Task Manager* terlalu teknis untuk mendiagnosis akar masalah, sedangkan utilitas pembersih konvensional bersifat pasif dan berisiko merusak sistem tanpa mekanisme pemulihan.

---

## 2. Solusi & Nilai Tambah (*Value Proposition*)

1. **Proaktif & Low-Overhead Daemon (Destroy-on-Close-to-Tray):** Pemantauan telemetri Windows nyata (*1:1 Task Manager* via Win32 `GlobalMemoryStatusEx` & `sysinfo`) berjalan senyap di Rust. Saat jendela ditutup ke *System Tray*, WebView2 dihancurkan (`window.destroy()`) untuk melepaskan RAM sementara daemon Rust tetap aktif.
2. **Konsol Eksekusi Terstruktur (Bukan Sekadar Chatbot):** Masalah diterjemahkan ke bahasa awam (*Apa yang Terjadi*, *Akar Masalah*, *Estimasi Penghematan*) lengkap dengan kartu langkah granular yang dapat dicentang di **Action Plan Console**.
3. **Human-in-the-Loop (HITL) & One-Click Rollback:** Agen tidak pernah memiliki akses *shell* bebas. Mutasi sistem hanya dijalankan lewat *whitelisted tools* setelah manusia menyetujui rencana (`AWAITING_HUMAN_APPROVAL` + `approval_token`) dan menyimpan *snapshot* prasyarat.
4. **Apple-Grade Frosted Glass UI:** Antarmuka *Monochrome Glassmorphism* mendukung **Light Frost** & **Dark Smoked Glass**, *live slider* **Glass Opacity (15%–95%)**, **Surface Contrast**, serta adaptasi material **Acrylic / Mica (Win11) / Soft Blur (Win10) / Solid**.

---

## 3. Arsitektur Sistem & Agent State Machine

- **Native Window Shell (`window_shell.rs`):** Frameless transparent DWM backdrop (`Acrylic`, `Mica` Win11 / `apply_blur` Win10, `Solid`), Windows 11 rounded corners (`DwmSetWindowAttribute`), dan *System Tray* (`Open AegisPC`, `Run Deep Audit`, `Quit AegisPC`).
- **Real Telemetry Daemon (`daemon/mod.rs`):** Pembacaan RAM 1:1 Task Manager (`GlobalMemoryStatusEx`), sampling CPU persisten dengan *warm-up*, kapasitas Drive `C:`, daftar proses teratas (`get_top_processes`), hitungan *Startup* (`HKCU\...\Run` + folder *Startup*), dan estimasi ukuran `%TEMP%`.
- **Privilege Management (`privilege.rs`):** Deteksi `TokenElevation` (*Standard Mode* vs *Administrator Mode*) dan fitur **Restart as Administrator** via `ShellExecuteW` (`"runas"`).
- **Agent State Machine (10 States — `docs/PRD.md`):**
  `MONITORING` → `TRIGGERED` → `DIAGNOSING` → `PLANNING` → `AWAITING_HUMAN_APPROVAL` → `SNAPSHOTTING` → `EXECUTING` → `VERIFYING` → `COMPLETED` / `ROLLED_BACK`.

Lihat spesifikasi lengkap di [docs/PRD.md](docs/PRD.md) dan [docs/architecture.md](docs/architecture.md).

---

## 4. Keamanan, Guardrails & Mekanisme Rollback

- **Tiered Whitelist Security Model:**
  - **Tier 1 (`tier1_readonly.rs`):** Diagnostik baca-saja (*telemetry, process list, event logs, startup audit, cache scan, driver & winget check*).
  - **Tier 2 (`tier2_mutating.rs`):** Aksi mutasi sistem wajib terkunci oleh gerbang **HITL** (`AWAITING_HUMAN_APPROVAL`) dan `approval_token` unik.
- **Protected Windows Process Denylist (`denylist.rs`):** Melindungi proses vital Windows (`system`, `smss.exe`, `csrss.exe`, `wininit.exe`, `services.exe`, `lsass.exe`, `winlogon.exe`, `svchost.exe`, `explorer.exe`) — ditandai langsung dengan lencana `Protected` di **Process Inspector**.
- **Privacy by Design:** Username dan jalur lokal pengguna disanitasi (`C:\Users\<USER>\...`) sebelum analisis keluar; tidak ada berkas pribadi pengguna yang dibaca.
- **Auto-Snapshot & Rollback:** Setiap sesi pemulihan mencatat *snapshot* prasyarat ke SQLite lokal (`%APPDATA%\AegisPC\aegis.db`) dengan konfirmasi pemulihan satu klik di **Rollback History**.

---

## 5. Tech Stack & Fitur Antarmuka

| Layer | Teknologi & Implementasi |
| :--- | :--- |
| **Desktop Shell** | Tauri v2 (`tray-icon`, `notification`), `window-vibrancy` (`Acrylic` / `Mica` / `Blur`), Win32 DWM |
| **Native Backend** | Rust (`stable-x86_64-pc-windows-msvc`), Tokio, `sysinfo`, `windows` Win32 API (`GlobalMemoryStatusEx`, `TokenElevation`, `ShellExecuteW`, Registry) |
| **Local Storage** | SQLite via `rusqlite` (`bundled`, tanpa DLL eksternal) di `%APPDATA%\AegisPC\aegis.db` |
| **Frontend UI** | React 19, TypeScript, Vite 8, Tailwind CSS v4, Lucide Icons, Custom Responsive SVG Charts |
| **AI Reasoning** | Xkiro API (`https://api.xkiro.com/v1/chat/completions`, model `qwen/qwen3.8-max:free`) via HTTPS (`reqwest` + `rustls`) |

### Tampilan & Fitur UI Utama
- **Overview (`HealthDashboard.tsx`):** Skor Kesehatan PC (`0–100`), kartu metrik `CPU` / `RAM` (klik untuk **Process Inspector**) / `Disk C:` dengan micro progress bar, kurva *Live Telemetry* (hover crosshair), cincin *System Hygiene*, kartu dual-tab **Paling Berat | Sedot Internet** + tombol **`Focus Boost`** (`EmptyWorkingSet`), 3 pemicu gejala cepat, dan *Recent Sessions*.
- **Details — System Monitor (`DetailsView.tsx`):** Pengganti Task Manager cerdas berbahasa awam dengan 5 sub-tab: **Performance** (CPU/RAM/Disk/GPU), **Processes** (*Grouped by App* + ikon `.exe` asli + heat-bar + `End Task` aman), **Network** (Per-App Mbps via TCP EStats + QUIC/UDP fallback + tabel koneksi TCP/UDP), **Startup & Services** (`HKCU`/`HKLM` + Win32 SCM), serta **Thermal & Power** (sensor 5-lapis jujur).
- **Action Plan Console (`ActionPlanConsole.tsx`):** Ringkasan diagnosis bahasa awam, daftar langkah Tier-2 dengan *Risk Badge* (`LOW`/`MEDIUM`/`HIGH`), *Reversibility Indicator*, akordeon JSON teknis, *Sticky Approval Bar*, dan perbandingan *Before vs After*.
- **Live Execution Trace (`ExecutionTrace.tsx`):** Timeline halaman penuh maupun *side drawer* kanan untuk memantau pemikiran agen, pemanggilan tool, durasi (`ms`), dan titik henti `AWAITING_HUMAN_APPROVAL`.
- **Rollback History (`RollbackHistory.tsx`):** Riwayat sesi perbaikan lengkap dengan ID *snapshot* dan tombol *Rollback Perubahan*.
- **Remote Monitor & Control (`RemoteMonitorView.tsx`):** Server `axum` + SSE lokal (OFF secara default) dengan QR Code SVG offline, autentikasi 6-digit PIN + `HttpOnly` cookie (URL bersih), Cloudflare Quick Tunnel (`cloudflared`), web console responsif 12-kolom (HP/Tablet/Laptop), izin opt-in **Remote Control** (*Matikan App*, *Focus Boost*, *Flush DNS*, *Kunci Layar*, *Deep Audit*), dan log audit real-time.
- **Floating Pill HUD (`src/pill/`):** Kapsul *Dynamic Island* multi-window (`index.html?window=pill`) always-on-top dengan slot kustom (`Waktu`, `CPU`, `RAM`, `Network`, `Suhu`), ikon `.exe` asli, auto-collapse saat klik luar, **auto-hide saat fullscreen**, dan *destroy-on-off* hemat RAM.
- **Settings (`SettingsView.tsx`):** Kustomisasi *Light Frost / Dark Smoked Glass*, material kaca, *Glass Opacity* (`15%–95%`), *Surface Contrast*, *Reduce Motion*, status & elevasi **Administrator** (plus modal onboarding 1 kali), **Auto-Start Admin via Task Scheduler** (`--minimized`, tanpa pop-up UAC), diagnostik sumber sensor 5-lapis, serta kontrol **Judge Simulation Mode** / **Offline Mode**.
- **Navigasi Cepat (`Ctrl+K`):** *Spotlight-style Command Palette* (`CommandPalette.tsx`) dan *Dynamic Agent Activity Pill* (`AgentActivityPill.tsx`).

---

## 6. Struktur Repositori

```text
aegis-pc/
├── .env.example                       # Template environment publik (tanpa secret)
├── .gitignore                         # Isolasi .env, node_modules, target, & SQLite (*.db*)
├── public/
│   └── demo_view.png                  # Tangkapan layar UI Glassmorphism AegisPC
├── docs/                              # Single Source of Truth (PRD, Arsitektur, Skema DB, Proposal)
├── references/                        # Aturan kompetisi, spesifikasi API, & referensi UI/UX
├── src/
│   ├── App.tsx & App.css              # App shell, CSS variables Light/Dark Glass & @container
│   ├── types/agent.ts                 # Kontrak TypeScript State Machine, Telemetri, & Appearance
│   ├── services/aegisBridge.ts        # Adaptor Tauri IPC & Interactive Judge Simulation Engine
│   └── components/
│       ├── TitleBar.tsx               # Frameless window controls, Ctrl+K trigger, Quick Theme toggle
│       ├── Sidebar.tsx                # Responsive macOS-style sidebar (collapse rail < 1080px)
│       ├── HealthDashboard.tsx        # Bento Overview + Process Inspector & Simulation Modal
│       ├── ActionPlanConsole.tsx      # Gerbang HITL, checkbox granular, & Before-vs-After
│       ├── ExecutionTrace.tsx         # Timeline & drawer transparansi eksekusi agen
│       ├── RollbackHistory.tsx        # Daftar snapshot & one-click rollback
│       ├── SettingsView.tsx           # Kustomisasi kaca, UAC Admin, daemon, & demo controls
│       ├── ProcessInspectorPopover.tsx
│       ├── CommandPalette.tsx
│       ├── AgentActivityPill.tsx
│       └── charts/                    # TelemetrySplineChart, HygieneRingsChart, MiniProgressRing
└── src-tauri/src/
    ├── main.rs & lib.rs               # Entry point & Tauri IPC command registry
    ├── window_shell.rs                # DWM Acrylic/Mica/Blur, dynamic opacity, & low-RAM tray
    ├── privilege.rs                   # Win32 TokenElevation check & ShellExecuteW runas
    ├── daemon/mod.rs                  # Real Windows telemetry (GlobalMemoryStatusEx, sysinfo, Registry)
    ├── agent/mod.rs                   # Xkiro API client config & State Machine definitions
    ├── db/mod.rs                      # SQLite path resolver & runtime version
    └── tools/                         # tier1_readonly, tier2_mutating, denylist, simulation
```

---

## 7. Prasyarat & Panduan Instalasi Lokal

1. **Prasyarat Sistem:** Windows 10/11 (64-bit), Node.js LTS, Rust (`stable-x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, dan Microsoft Edge WebView2 Runtime.
2. **Konfigurasi Environment:** Salin `.env.example` menjadi `.env` lalu isi `XKIRO_API_KEY`:
   ```powershell
   Copy-Item .env.example .env
   ```
3. **Instalasi & Menjalankan Aplikasi Desktop:**
   ```powershell
   npm install
   npm run tauri dev
   ```
4. **Verifikasi Build, Pengujian & Installer Produksi (`.exe` / `.msi`):**
   ```powershell
   npx tsc --noEmit
   npm run build
   cargo check --manifest-path src-tauri/Cargo.toml
   cargo test --manifest-path src-tauri/Cargo.toml
   npm run tauri build
   ```

---

## 8. Mode Simulasi / Demo & Pengujian

- **Data Nyata vs Simulasi Juri:** Secara *default*, **Health Dashboard** menampilkan metrik Windows nyata (*Windows Live*) yang sinkron dengan Task Manager. Buka **Settings → Demo & Testing** (atau klik *Simulasi Juri* di Overview / tekan `Ctrl+K`) untuk menguji 3 skenario aman tanpa memodifikasi sistem penguji:
  1. `app_crash_0xc0000005` — Simulasi crash aplikasi (`Event ID 1000`), cache shader korup, dan pembaruan `winget`.
  2. `ram_bottleneck_bloat` — Simulasi RAM `89%`, *startup bloat*, dan pembersihan berkas sementara.
  3. `outdated_driver_winget` — Simulasi *DNS timeout* (`Event ID 1014`) dan perbaikan komponen *runtime*.
- **Uji Graceful Degradation:** Aktifkan **Simulate Offline Mode** di Settings untuk memverifikasi bahwa pemantauan lokal dan *rollback* tetap berjalan saat analisis AI dijeda.
- **Uji Low-RAM Close-to-Tray:** Klik tombol **X** pada Title Bar untuk menutup jendela WebView ke *System Tray* dan pantau pelepasan memori WebView2 di Task Manager.

---

## 9. Roadmap, Tim & Lisensi

- **Minggu 1 (15 – 21 Des 2026):** Fondasi Tauri v2 Glassmorphism Shell, *real telemetry daemon*, *System Tray lifecycle*, dan antarmuka inti 4+1 tampilan.
- **Minggu 2 (22 – 28 Des 2026):** Integrasi Xkiro API Tool Calling (`qwen/qwen3.8-max:free`), Tier-1/Tier-2 tools lengkap, SQLite persistence (`aegis.db`), serta *Auto-Snapshot & Rollback Engine*.
- **Minggu 3 & Submit (29 Des 2026 – 6 Jan 2027):** *End-to-end testing* pada perangkat bersih, pemaketan installer `.exe` / `.msi` di GitHub Releases, Video Demo, Poster, dan Proposal Teknis.
- **Lisensi:** Disiapkan untuk kebutuhan kompetisi Software Development GDG on Campus IPB University.
- **HI AKU ARA**