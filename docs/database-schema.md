# Skema Basis Data SQLite Lokal — AegisPC

> **Lokasi Runtime:** `%APPDATA%\AegisPC\aegis.db` (via `rusqlite` `bundled`, tanpa ketergantungan DLL eksternal).
> **Status:** Placeholder desain awal.

## Ringkasan Tabel Utama

1. **`telemetry`** — Menyimpan sampel metrik sistem berkala (timestamp, CPU%, RAM used/total, disk I/O, ringkasan anomali Event Log).
2. **`plans`** — Menyimpan rencana aksi yang dihasilkan Gemini API (`plan_id`, status state machine, ringkasan diagnosis, `approval_token` hash/expiry).
3. **`snapshots`** — Menyimpan state prasyarat sebelum eksekusi tool Tier-2 untuk mendukung mekanisme rollback.
4. **`audit`** — Log audit *append-only* atas seluruh pemanggilan tool (Tier-1, Tier-2, Mode Simulasi, dan hasil verifikasi).
