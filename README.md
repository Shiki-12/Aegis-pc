# AegisPC — Autonomous Windows Self-Healing & Performance Agent

> **Target Platform:** Windows 10/11 (64-bit) | **Desktop Runtime:** Tauri v2 (`com.aegispc.app`) | **AI Engine:** Xkiro API (`qwen/qwen3.8-max:free`)

---

## 1. Ringkasan Eksekutif & Latar Belakang Masalah
*(Placeholder — Lengkapi dengan deskripsi permasalahan performa Windows, crash berulang, kebocoran memori, serta keterbatasan utilitas diagnostik tradisional yang pasif.)*

## 2. Solusi & Nilai Tambah (Value Proposition)
*(Placeholder — Jelaskan bagaimana AegisPC menggabungkan telemetri daemon lokal ber-overhead rendah dengan penalaran Xkiro OpenAI-Compatible Tool Calling yang aman dan deterministik.)*

## 3. Arsitektur Sistem & Agent State Machine
- **Native Daemon (Rust):** Pemantauan CPU/RAM/Disk (`sysinfo`), pembacaan Windows Event Log (`windows` Win32 API), dan penyimpanan lokal (`rusqlite` bundled di `%APPDATA%\AegisPC\aegis.db`).
- **Agent State Machine:** `IDLE` -> `DIAGNOSING` -> `PLANNING` -> `AWAITING_APPROVAL` -> `EXECUTING` -> `VERIFYING` -> `ROLLED_BACK`.
- Lihat detail rancangan di [docs/architecture.md](docs/architecture.md).

## 4. Keamanan, Guardrails & Mekanisme Rollback
- **Tiered Tooling:** Pemisahan ketat antara `tier1_readonly` (otomatis, tanpa mutasi) dan `tier2_mutating` (wajib `approval_token` dari pengguna).
- **System Denylist:** Proteksi proses kritis Windows (`csrss.exe`, `lsass.exe`, `wininit.exe`, `services.exe`, dll.) di `src-tauri/src/tools/denylist.rs`.
- **Snapshot & Rollback:** Setiap aksi mutasi mencatat state prasyarat ke SQLite sebelum dieksekusi.

## 5. Tech Stack
| Layer | Teknologi |
| :--- | :--- |
| **Desktop Shell** | Tauri v2 (`tray-icon`, `notification`) |
| **Native Backend** | Rust (`stable-x86_64-pc-windows-msvc`), Tokio, Sysinfo, Windows Win32 API |
| **Local Storage** | SQLite via `rusqlite` (`bundled`) di `%APPDATA%\AegisPC\aegis.db` |
| **Frontend UI** | React 19, TypeScript, Vite, Tailwind CSS v4, Lucide Icons |
| **AI Reasoning** | Xkiro API (`https://api.xkiro.com/v1/chat/completions`, model `qwen/qwen3.8-max:free`) via HTTPS (`reqwest` + `rustls`) |

## 6. Struktur Repositori
```text
aegis-pc/
├── .env.example          # Template environment publik (tanpa secret)
├── docs/                 # Single Source of Truth (PRD, Arsitektur, Skema DB, Proposal)
├── references/           # Aturan kompetisi, spesifikasi API, dan referensi UI/UX
├── src/                  # Frontend React 19 + TypeScript
└── src-tauri/src/        # Rust Core Engine, Native Daemon, Guardrails, & SQLite
```

## 7. Prasyarat & Panduan Instalasi Lokal
1. Pastikan terpasang: Windows 10/11 64-bit, Node.js LTS, Rust (`stable-x86_64-pc-windows-msvc`), VS Build Tools C++, dan WebView2 Runtime.
2. Salin `.env.example` menjadi `.env` dan isi `XKIRO_API_KEY`.
3. Jalankan instalasi & mode pengembangan:
   ```powershell
   npm install
   npm run tauri dev
   ```

## 8. Mode Simulasi / Demo & Pengujian
*(Placeholder — Jelaskan penggunaan `AEGIS_SIMULATION_MODE=true` dan modul `tools/simulation.rs` untuk demonstrasi aman tanpa mengubah konfigurasi sistem produksi.)*

## 9. Roadmap, Tim & Lisensi
*(Placeholder — Tambahkan milestone pengembangan, profil tim, dan lisensi proyek.)*
