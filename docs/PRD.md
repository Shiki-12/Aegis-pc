# Product Requirements Document (PRD) — AegisPC

> **Status:** Placeholder (Single Source of Truth — siap diisi).

## 1. Visi Produk
AegisPC adalah agen desktop otonom berbasis Windows 10/11 (64-bit) untuk pemantauan kesehatan sistem, diagnosis akar masalah, serta pemulihan (*self-healing*) yang aman dan dapat diaudit.

## 2. Target Pengguna & Persona
*(Tambahkan persona pengguna dan skenario penggunaan utama.)*

## 3. Kebutuhan Fungsional Utama
- **Health Dashboard:** Pemantauan telemetri real-time (CPU, RAM, Disk, Windows Event Log).
- **Action Plan Console:** Rencana perbaikan terstruktur dari Gemini API dengan persetujuan eksplisit pengguna (`approval_token`).
- **Execution Trace:** Jejak langkah eksekusi tool Tier-1 (read-only) dan Tier-2 (mutating).
- **Rollback History:** Riwayat snapshot dan pemulihan state sebelum mutasi.

## 4. Kebutuhan Non-Fungsional & Guardrails
*(Tambahkan target latensi, batas penggunaan memori daemon, keamanan API key, dan aturan denylist proses Windows.)*
