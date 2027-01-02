# Product Requirements Document (PRD)
**Nama Kerja Produk:** AegisPC *(Working Title — dapat diubah saat finalisasi branding)*  
**Tagline:** *Autonomous Windows Self-Healing & Performance Agent for Independent Digital Workers*  
**Kompetisi:** Software Development — GDG on Campus IPB University  
**Tema:** *Agentic Era: Human-AI Collaboration in the Digital Economy*  
**Versi Dokumen:** 1.0 (Locked Baseline)  
**Tanggal Penyusunan:** 15 Desember 2026  
**Target Tenggat Preliminary:** 6 Januari 2027 pukul 23.59 WIB  

---

## 1. Ringkasan Eksekutif & Tujuan Dokumen

Dokumen ini merupakan **acuan tunggal (single source of truth)** yang mengikat seluruh desain arsitektur, alur kerja agen AI (*how it works*), kontrak *tool calling*, batas keamanan, serta ruang lingkup fitur MVP untuk **AegisPC**. Seluruh pengembangan kode, desain antarmuka, proposal teknis, dan video demonstrasi wajib merujuk pada spesifikasi dalam dokumen ini.

**AegisPC** adalah aplikasi desktop Windows berbasis *native background daemon* yang ringan (dibangun dengan arsitektur **Rust + Tauri**) dan terintegrasi dengan **Agen AI Otonom**. AegisPC bertindak sebagai **"Personal IT Support Agent"** bagi pekerja ekonomi digital mandiri yang tidak memiliki tim IT perusahaan. Aplikasi ini secara proaktif memantau kesehatan sistem, mendeteksi penyebab laptop melambat atau aplikasi *crash*, menganalisis *log* sistem yang rumit melalui *tool calling* nyata, menerjemahkan akar masalah ke bahasa awam, serta menyusun rencana perbaikan aman yang eksekusinya dikunci oleh persetujuan manusia (*Human-in-the-Loop*) beserta mekanisme *Auto-Snapshot & Rollback*.

---

## 2. Pernyataan Masalah & Pelanggan Utama (Locked Scope)

Sesuai ketentuan kompetisi yang mewajibkan fokus tajam pada **satu masalah utama** dan **satu pelanggan utama**:

### 2.1 Satu Pelanggan Utama (*Primary Customer Persona*)
* **Persona:** Pekerja Digital Mandiri (*freelancer*, kreator konten independen, dan admin operasional UMKM digital) yang bekerja menggunakan laptop Windows kelas menengah tanpa dukungan divisi *IT Support* kantor.
* **Karakteristik:** Mengandalkan laptop harian untuk mencari penghasilan (desain, *editing*, *coding*, rapat klien, operasional toko *online*), namun tidak memiliki latar belakang administrasi sistem Windows untuk membaca *Event Viewer*, mendiagnosis konflik *driver*, atau mengoptimasi *service* secara aman.

### 2.2 Satu Masalah Utama (*Core Problem Statement*)
Ketika laptop Windows tiba-tiba melambat ekstrem (*bottleneck*) atau aplikasi kerja mengalami *crash/error* di tengah pengerjaan proyek, pekerja digital mandiri mengalami **downtime produktivitas dan kerugian ekonomi langsung** (keterlambatan *deadline* klien, rapat terputus, hingga biaya servis perangkat yang mahal), karena alat bawaan sistem terlalu teknis bagi orang awam sementara solusi optimasi konvensional bersifat pasif dan berisiko merusak sistem.

### 2.3 Diferensiasi Utama (Mengapa Bukan Sekadar Chatbot / Claude Desktop + MCP)
1. **Proaktif & *Event-Driven*:** Berjalan sebagai *daemon* *native* berdaya rendah di *background*. Agen aktif secara otomatis saat terjadi anomali sistem atau *application crash*, bukan pasif menunggu pengguna mengetik *prompt*.
2. **Konsol Eksekusi Khusus, Bukan Jendela *Chat*:** Antarmuka *Human-in-the-Loop* berbentuk **Action Plan & Impact Console** terstruktur (menampilkan terjemahan bahasa awam, *risk badge*, estimasi dampak sumber daya, serta tombol centang per langkah), bukan sekadar dialog teks.
3. **Eksekusi Terjaga (*Whitelisted Tools*) & *One-Click Rollback*:** LLM tidak pernah diberi akses *shell* bebas. Setiap mutasi sistem dijalankan melalui fungsi Rust terverifikasi yang didahului oleh pembuatan *snapshot/checkpoint* otomatis untuk pemulihan instan.

---

## 3. Batasan Ruang Lingkup (*Scope Lock*)

Untuk menjaga fokus produk sesuai regulasi lomba dan menjamin penyelesaian tepat waktu dalam 3 minggu, ruang lingkup berikut **dikunci**:

### 3.1 Masuk Ruang Lingkup (*In-Scope* — MVP)
* Aplikasi Desktop Windows (Windows 10/11, 64-bit) dikemas sebagai installer `.exe` / `.msi` melalui GitHub Releases.
* *Background Daemon* ringan berbasis Rust untuk pemantauan telemetri (*CPU, RAM, Disk I/O, Startup Impact*) dan pembacaan *Windows Event Viewer*.
* Agen AI dengan siklus *Reasoning & Task Decomposition* menggunakan *structured tool calling* nyata.
* Diagnostik & optimasi mencakup: proses penguras sumber daya, aplikasi *startup*, pembersihan *cache/temp* aman, audit status *driver/device error*, *troubleshooting crash log* aplikasi, serta perbaikan/pembaruan paket aplikasi lewat `winget`.
* Gerbang *Human-in-the-Loop* (HITL) wajib sebelum semua aksi mutasi sistem.
* Mekanisme *Pre-Execution Snapshot* (cadangan konfigurasi lokal & *Windows Restore Point* jika hak akses admin aktif) serta fitur *Rollback*.
* Panel **Live Agent Execution Trace** untuk transparansi pemanggilan *tool* secara *real-time*.
* **Demo / Simulation Mode** bawaan (menginjeksi skenario anomali Windows terukur tanpa merusak PC penguji) untuk menjamin keandalan *smoke test* juri.

### 3.2 Di Luar Ruang Lingkup (*Out-of-Scope* — Dilarang Ditambahkan)
* **TIDAK ADA** fitur pembuat dokumen umum (PDF, Word, Markdown *writer*, atau *general productivity chatbot*).
* **TIDAK ADA** eksekusi otomatis tanpa izin pengguna (*silent auto-fix*) untuk aksi yang memodifikasi sistem, menghapus berkas, mematikan proses, atau mengubah aplikasi.
* **TIDAK ADA** fitur antivirus/antimalware atau modifikasi *kernel/BIOS*.
* **TIDAK ADA** dukungan *native* macOS atau Linux untuk versi kompetisi ini.

---

## 4. Cara Kerja Aplikasi (*How It Works* — Immutable Core Workflow)

Seluruh logika aplikasi wajib mengikuti **6 Tahap Siklus Kerja Agen** dan **State Machine** di bawah ini tanpa pengecualian.

### 4.1 Siklus Kerja 6 Tahap (*End-to-End Flow*)

```text
[1. SENSE]          Rust Background Daemon memantau telemetri & Windows Event Log
      |
      v
[2. TRIGGER]        Terjadi anomali otomatis (Crash / RAM > 85% / Disk kritis)
                    ATAU pengguna menekan "Audit Sistem" / memilih gejala masalah
      |
      v
[3. INVESTIGATE]    Agen AI memecah masalah menjadi sub-tasks & memanggil
                    Tier-1 Read-Only Tools secara otonom (Log, Process, Driver, Winget)
      |
      v
[4. SYNTHESIZE]     Agen mengorelasikan hasil tool -> menerjemahkan ke Bahasa Awam
                    -> menyusun Action Plan terstruktur + Risk Level + Estimasi Dampak
      |
      v
[5. HITL GATE]  === BERHENTI TOTAL: STATUS `AWAITING_HUMAN_APPROVAL` ===
                    Manusia meninjau ringkasan, melihat detail perintah, memilih
                    langkah yang disetujui/ditolak, lalu klik "Approve & Execute"
      |
      v
[6. SAFE ACT &      Sistem membuat Snapshot/Backup -> mengeksekusi hanya Tier-2 Tools
    VERIFY]         yang disetujui -> menjalankan verifikasi Before vs After
                    -> menyimpan log audit & menyediakan tombol "Rollback"
```

### 4.2 Agent State Machine (Wajib Tercermin di Backend & UI)

| State | Deskripsi Perilaku Sistem | Aktor Pengendali |
| :--- | :--- | :--- |
| `MONITORING` | *Daemon* Rust berjalan senyap di *system tray*, mengambil sampel metrik tiap 5 detik dan memantau *Event Log* baru. | Sistem (Rust Daemon) |
| `TRIGGERED` | Anomali melewati ambang batas (*threshold*) atau pengguna memicu pemindaian manual. Notifikasi *toast* Windows muncul jika proaktif. | Sistem / Pengguna |
| `DIAGNOSING` | Agen AI melakukan *task decomposition* dan memanggil serangkaian **Tier-1 Read-Only Tools** secara berurutan/adaptif. Semua panggilan tampil di *Execution Trace*. | Agen AI (Otonom) |
| `PLANNING` | Agen menggabungkan data diagnostik, menerjemahkan kode *error* ke bahasa awam, dan menyusun objek JSON **Remediation Plan**. | Agen AI (Otonom) |
| `AWAITING_HUMAN_APPROVAL` | **Titik Kunci HITL.** Eksekusi agen terkunci. Tidak ada perubahan sistem apa pun yang boleh berjalan pada *state* ini. | Manusia (Validator) |
| `SNAPSHOTTING` | Setelah manusia menekan **Approve**, *engine* Rust menyimpan kondisi awal (*config backup* / *restore point*) sebelum mutasi pertama berjalan. | Sistem (Rust Core) |
| `EXECUTING` | *Engine* Rust menjalankan daftar **Tier-2 Mutating Tools** yang dicentang pengguna satu per satu secara deterministik dan mencatat *exit code*. | Agen AI + Rust Core |
| `VERIFYING` | Agen memanggil ulang *tool* pembacaan untuk membandingkan kondisi **Sebelum vs Sesudah** (misal: penghematan RAM/Disk atau status aplikasi). | Agen AI (Otonom) |
| `COMPLETED` | Ringkasan hasil akhir ditampilkan bersama metrik dampak nyata dan tombol **Rollback** jika pengguna ingin membatalkan perubahan. | Sistem / Pengguna |
| `ROLLED_BACK` | Sistem mengembalikan konfigurasi ke kondisi *snapshot* sebelum eksekusi atas permintaan pengguna atau otomatis jika terjadi kegagalan kritis saat eksekusi. | Manusia / Sistem |

---

## 5. Spesifikasi Fungsional Inti (MVP)

### F1. Low-Overhead Native Background Daemon & Health Monitor
* **Deskripsi:** Layanan latar belakang berbasis Rust yang berjalan di *Windows System Tray*.
* **Metrik yang Dipantau:** Penggunaan CPU ($\%$), RAM terpakai vs tersedia ($\text{GB}$ dan $\%$), ruang kosong *drive* sistem (`C:`), proses dengan konsumsi tertinggi, serta *event* baru pada *Windows Event Viewer* (Level: `Error` & `Critical`).
* **Aturan Pemicu Proaktif (*Default Thresholds*):**
  * Pemakaian RAM bertahan $\ge 85\%$ selama $\ge 30\text{ detik}$.
  * Ruang penyimpanan sistem (`C:`) tersisa $< 10\%$ atau $< 10\text{ GB}$.
  * Terdeteksi *Application Crash* baru (`Event ID 1000` / `1001` / `1002`) pada *Event Log*.
* **Perilaku:** Memunculkan notifikasi Windows non-intrusif: *"AegisPC mendeteksi [Nama Aplikasi] baru saja crash / RAM hampir penuh. Rencana analisis siap ditinjau."*

### F2. Autonomous Troubleshooting & Plain-Language Translator
* **Deskripsi:** Saat terjadi *error/crash* atau keluhan pengguna (contoh: *"Laptop lemot saat buka Figma dan Chrome"* atau *"Aplikasi X gagal terbuka"*), agen melakukan investigasi berlapis.
* **Keluaran Wajib ke Pengguna (Format Bahasa Awam):**
  1. **Apa yang Terjadi:** Ringkasan 1–2 kalimat bebas jargon teknis.
  2. **Akar Masalah:** Korelasi bukti nyata dari *tool* (contoh: *"Layanan latar belakang X memakan $3,2\text{ GB}$ RAM dan driver grafis versi lama memicu error `0xc0000005`"*).
  3. **Rencana Aksi (*Action Plan*):** Daftar langkah konkret yang bisa dicentang/dibatalkan satu per satu.

### F3. Autonomous Performance & System Hygiene Auditor
* **Deskripsi:** Modul audit menyeluruh satu klik (*Deep System Audit*) untuk mencari penyebab komputer lambat secara sistematis.
* **Cakupan Audit:**
  1. **Startup Bloat:** Aplikasi yang otomatis menyala saat Windows *booting* beserta estimasi dampaknya.
  2. **Heavy Background Processes:** Proses non-esensial yang memakan RAM/CPU besar (dengan daftar pengecualian proses vital Windows seperti `System`, `csrss.exe`, `wininit.exe`).
  3. **Junk & Cache Storage:** Folder *temporary* aman (`%TEMP%`, *browser/app cache* tertentu yang aman dihapus).
  4. **Driver & Device Health:** Pengecekan perangkat bermasalah (`ConfigManagerErrorCode != 0`) atau *driver* usang melalui WMI/PowerShell *read-only*.
  5. **App Health & Updates (`winget`):** Pengecekan aplikasi yang memiliki pembaruan stabilitas atau butuh instalasi ulang/perbaikan melalui Windows Package Manager (`winget`).

### F4. Human-in-the-Loop (HITL) Approval Console
* **Deskripsi:** Layar persetujuan utama sebelum eksekusi.
* **Elemen Wajib pada Setiap Item Rencana Aksi:**
  * Judul aksi dalam bahasa awam (contoh: *"Matikan Auto-Start untuk Spotify & Discord"*).
  * Penjelasan singkat **"Mengapa ini disarankan"**.
  * **Risk Badge:** `LOW` (Hijau — misal hapus file *temp*), `MEDIUM` (Kuning — misal matikan *startup* / hentikan proses non-sistem), `HIGH` (Merah — misal ubah/update paket lewat `winget` atau restart *service*).
  * **Estimasi Dampak:** Contoh `Estimasi bebas RAM: +1,4 GB` atau `Estimasi ruang kosong: +2,8 GB`.
  * **Reversibility Indicator:** `Dapat di-Rollback` atau `Permanen (Hapus Temp)`.
  * **Inspect Technical Command:** Panel lipat (*collapsible*) yang memperlihatkan nama *tool* dan parameter eksak yang akan dieksekusi demi transparansi penuh.
  * **Kontrol Granular:** *Checkbox* aktif/nonaktif per langkah, tombol **Reject Plan**, dan tombol **Approve Selected Actions**.

### F5. Auto-Snapshot & One-Click Rollback Engine
* **Deskripsi:** Jaring pengaman agar pengguna awam tidak takut menekan tombol persetujuan.
* **Mekanisme:**
  * Untuk perubahan konfigurasi (*Startup Registry/Task*, *Power Plan*, *Service State*): Rust menyimpan *state* lama ke dalam tabel `snapshots` pada basis data SQLite lokal sebelum diubah. Tombol **Rollback** langsung mengembalikan nilai *registry/state* ke kondisi semula.
  * Untuk aksi berisiko tinggi (`HIGH`) saat aplikasi berjalan dengan hak Administrator: AegisPC menawarkan pembuatan *Windows System Restore Point* sebelum eksekusi.

### F6. Live Agent Execution Trace & Judge Simulation Mode
* **Live Execution Trace:** Panel samping (*drawer/tab*) yang menampilkan log kronologis *real-time*: `[Timestamp] -> [Agent Thought / Sub-Task] -> [Tool Called + Arguments] -> [Tool Output Summary] -> [State Transition]`.
* **Judge Simulation Mode (Toggle Khusus Pengujian):** Menyediakan 3 skenario simulasi realistis berbasis data *log* Windows asli (1. *App Crash `0xc0000005`*, 2. *RAM Bottleneck & Startup Bloat*, 3. *Outdated App/Driver Anomaly*). Mode ini memungkinkan juri menguji penuh seluruh alur *event-driven* $\rightarrow$ *tool calling* $\rightarrow$ HITL $\rightarrow$ *snapshot/rollback* secara aman di komputer mana pun tanpa harus merusak laptop juri.

---

## 6. Kontrak *Tool Calling* Agen AI (Whitelist Security Model)

**Aturan Keamanan Mutlak:** Agen AI **DILARANG** menghasilkan dan mengeksekusi perintah *shell* mentah secara bebas (*arbitrary shell execution*). Agen hanya boleh memanggil daftar *tool* yang sudah didaftarkan secara eksplisit (*strictly typed & whitelisted*) di *backend* Rust.

### 6.1 Tier 1 — Read-Only Diagnostic Tools (Eksekusi Otonom Tanpa Izin)

| Nama Tool | Parameter | Fungsi & Sumber Data OS |
| :--- | :--- | :--- |
| `get_system_telemetry()` | `none` | Membaca CPU ($\%$), RAM ($\text{MB/GB}$), Disk (`C:`), *uptime*, dan status baterai/power plan. |
| `list_top_processes(limit)` | `limit: int` | Mengambil daftar proses dengan penggunaan RAM/CPU terbesar beserta PID dan status sistem/pengguna. |
| `read_windows_event_logs(hours, level)` | `hours: int`, `level: "Error"\|"Critical"` | Membaca *Windows Event Viewer* (`Application` & `System`) untuk menangkap *crash log* & *error code* terbaru. |
| `audit_startup_items()` | `none` | Membaca daftar aplikasi *auto-start* dari `HKCU\...\Run` dan folder *Startup* pengguna. |
| `scan_reclaimable_cache()` | `none` | Menghitung ukuran direktori *temporary* yang aman dibersihkan (tanpa menghapus berkas apa pun). |
| `check_driver_health()` | `none` | Mengecek status perangkat & *driver* bermasalah via WMI (`Win32_PnPEntity`) dan versi *driver* utama. |
| `check_winget_packages(query)` | `query?: string` | Menjalankan `winget list` / `winget upgrade` (*read-only*) untuk melihat versi aplikasi terpasang dan pembaruan tersedia. |

### 6.2 Tier 2 — Mutating Remediation Tools (WAJIB Melewati Gerbang HITL)

| Nama Tool | Parameter | Risk Level | Mekanisme Rollback |
| :--- | :--- | :--- | :--- |
| `clean_temp_cache(targets)` | `targets: string[]` | `LOW` | Tidak perlu (*file temp* aman) |
| `terminate_user_process(pid, name)` | `pid: int`, `name: string` | `MEDIUM` | Catat jalur *executable* agar bisa dibuka ulang |
| `disable_startup_item(item_id)` | `item_id: string` | `MEDIUM` | Simpan entri *registry/shortcut* di SQLite $\rightarrow$ `restore_startup_item()` |
| `set_power_profile(mode)` | `mode: "Balanced"\|"HighPerf"` | `LOW` | Simpan GUID *power plan* sebelumnya di SQLite |
| `winget_install_or_upgrade(package_id)` | `package_id: string` | `HIGH` | Simpan versi sebelumnya & buat *Restore Point* (jika Admin) |
| `winget_repair_package(package_id)` | `package_id: string` | `HIGH` | Catat status paket & buat *Restore Point* (jika Admin) |
| `flush_network_and_dns()` | `none` | `LOW` | Otomatis pulih oleh layanan jaringan Windows |

*Catatan Validasi Rust Core:* Sebelum menjalankan `terminate_user_process` atau `disable_startup_item`, kode Rust wajib memvalidasi parameter terhadap **Protected System Process Denylist** (seperti `svchost.exe`, `lsass.exe`, `explorer.exe`, `winlogon.exe`) sehingga sistem tidak mungkin mematikan proses inti Windows bahkan jika LLM berhalusinasi.

---

## 7. Arsitektur Sistem & Tech Stack Terkunci

### 7.1 Diagram Arsitektur Ringkas

```text
+-----------------------------------------------------------------------+
|                        AegisPC Desktop App (Tauri v2)                 |
|                                                                       |
|  +-------------------------------+   +-----------------------------+  |
|  |   Frontend UI (React + TS)    |   |   Local Persistence Layer   |  |
|  | - Health Dashboard            |   |   (SQLite via rusqlite)     |  |
|  | - HITL Action Plan Console    |   | - Telemetry History         |  |
|  | - Live Execution Trace Panel  |   | - Action Plans & Audit Logs |  |
|  | - Rollback & History View     |   | - Rollback Snapshots        |  |
|  +---------------+---------------+   +--------------+--------------+  |
|                  | Tauri IPC (Invoke / Events)      ^                 |
|                  v                                  |                 |
|  +--------------------------------------------------+--------------+  |
|  |              Rust Core Engine & Native Daemon                   |  |
|  | - Background Telemetry Loop (sysinfo crate)                     |  |
|  | - Windows Event Log & WMI Reader (windows-rs / PowerShell RO)   |  |
|  | - Tool Dispatcher + Denylist Validator + Snapshot/Rollback Mgr  |  |
|  | - State Machine Enforcer (Blocks Tier-2 without Approval Token) |  |
|  +-------------------------------+---------------------------------+  |
+----------------------------------|------------------------------------+
                                   | HTTPS (Structured Function Calling)
                                   v
                   +-------------------------------+
                   |    LLM API Provider (Cloud)   |
                   |   (Xkiro API - qwen/qwen3.8-max:free)   |
                   +-------------------------------+
```

### 7.2 Tech Stack Terkunci
* **Desktop Framework:** Tauri v2 (memanfaatkan WebView2 bawaan Windows sehingga ukuran *installer* dan konsumsi RAM jauh lebih kecil dibanding Electron).
* **Core Backend & System Daemon:** Rust (`sysinfo`, `tokio`, `serde`, `rusqlite`, `windows` crate / perintah Windows tervalidasi).
* **Frontend UI:** React 19 + TypeScript + Vite + Tailwind CSS + Lucide Icons.
* **AI Orchestration:** Xkiro API (`https://api.xkiro.com/v1/chat/completions`, model `qwen/qwen3.8-max:free`) menggunakan protokol OpenAI-compatible *Function / Tool Calling* untuk kepatuhan skema JSON *Action Plan*.
* **Local Database:** SQLite (tersimpan lokal di `%APPDATA%\AegisPC\aegis.db` — menjaga privasi data pengguna tanpa perlu server database eksternal).

---

## 8. Kebutuhan Non-Fungsional (NFR) & Keamanan

1. **Efisiensi Sumber Daya (*Low Overhead*):**
   * Konsumsi RAM *background daemon* saat mode *tray/idle*: target $< 40\text{ MB}$ (ideal $< 25\text{ MB}$ saat jendela UI ditutup ke *tray*).
   * Penggunaan CPU saat *idle monitoring*: rata-rata $< 1,5\%$.
2. **Enforceable HITL Security:**
   * Penguncian HITL tidak hanya terjadi di *prompt* LLM, melainkan **ditegakkan di level kode Rust**. Setiap pemanggilan *Tier-2 Tool* wajib membawa `approval_token` unik yang hanya diterbitkan ketika pengguna secara eksplisit menekan tombol **Approve** di antarmuka.
3. **Privasi & Minimasi Data (*Privacy by Design*):**
   * Tidak ada berkas pribadi pengguna (dokumen, foto, riwayat *browser*) yang dibaca atau dikirim ke LLM.
   * Hanya metadata teknis tersanitasi (*error code*, nama proses, metrik RAM/CPU, status *driver*) yang dikirim ke API AI. *Username* lokal Windows di-masking (`C:\Users\<USER>\...`) sebelum dikirim keluar.
4. **Stabilitas & *Graceful Degradation*:**
   * Jika koneksi internet terputus, *daemon* pemantauan telemetri dan *rollback* lokal tetap berjalan normal dengan indikator status *"Offline — AI Analysis Paused"*.
   * Setiap kegagalan eksekusi *tool* ditangkap dengan baik tanpa membuat aplikasi *crash* dan langsung ditampilkan di *Execution Trace*.

---

## 9. Struktur Antarmuka Pengguna (UI/UX Blueprint)

Aplikasi memiliki **4 Tampilan Utama** yang bersih dan langsung menonjolkan sifat *agentic* (bukan tampilan *chat*):

1. **System Health Overview (Beranda):**
   * Skor Kesehatan PC ($0\text{--}100$), grafik *real-time* CPU/RAM/Disk, status *Background Daemon* (*Active/Idle*), daftar peringatan anomali terbaru, tombol utama **"Run Deep Audit"**, serta *shortcut* gejala cepat (*"Laptop Terasa Lambat"*, *"Aplikasi Baru Saja Crash"*, *"Cek Driver & Update"*).
2. **Action Plan & HITL Approval Console (Layar Inti):**
   * Bagian Atas: **Diagnosis Bahasa Awam** (*Apa yang terjadi* + *Akar masalah* + *Estimasi penghematan total*).
   * Bagian Tengah: Daftar kartu rencana aksi dengan *checkbox*, *Risk Badge* (`LOW`/`MEDIUM`/`HIGH`), *Reversibility Badge*, dan *accordion* **"Lihat Detail Teknis"**.
   * Bagian Bawah (*Sticky Action Bar*): Indikator *Auto-Snapshot Ready*, tombol **Tolak**, dan tombol utama **Setujui & Jalankan Aksi Terpilih**.
3. **Live Agent Execution Trace (Panel Transparansi):**
   * Panel kanan atau tab khusus yang menampilkan urutan *reasoning* agen, daftar *tool* yang dipanggil beserta durasi (ms), status `AWAITING_HUMAN_APPROVAL`, dan hasil verifikasi *Before vs After*.
4. **History & One-Click Rollback:**
   * Daftar riwayat sesi perbaikan yang pernah dijalankan lengkap dengan stempel waktu, hasil penghematan sumber daya nyata, dan tombol **Rollback Perubahan** untuk aksi yang mendukung pemulihan.

---

## 10. Strategi *Deployment* & Jadwal Kunci (15 Des 2026 – 6 Jan 2027)

### 10.1 Bukti *Deployment* & Aksesibilitas Juri
Mengacu pada ketentuan aplikasi desktop GDG on Campus IPB:
* **Utama:** Tautan **GitHub Releases** publik berisi berkas installer Windows (`.exe` / `.msi`) siap pakai + panduan instalasi lengkap di `README.md` (9 bagian wajib) + `API Key` demo atau mode konfigurasi mudah agar juri dapat langsung melakukan *smoke test* tanpa hambatan otorisasi.
* **Jaminan *Smoke Test*:** Tersedia tombol **Simulation Mode** di dalam aplikasi agar juri dapat memicu skenario *crash* & *bottleneck* dalam 1 klik dan melihat alur *tool calling* $\rightarrow$ HITL $\rightarrow$ *rollback* berjalan nyata tanpa risiko pada perangkat juri.
* **Masa Aktif:** Repositori dan *release* dijaga aktif penuh minimal hingga **19 Januari 2027** (dan disiapkan tetap aktif hingga **30 Januari 2027** untuk *Awarding*).

### 10.2 Roadmap Eksekusi 3 Minggu (Locked Milestones)

| Minggu | Rentang Tanggal | Target Deliverable Terkunci |
| :--- | :--- | :--- |
| **Minggu 1** | 15 – 21 Des 2026 | Inisialisasi proyek Tauri v2 (Rust + React), *background daemon* telemetri (`sysinfo`), implementasi seluruh **Tier-1 Read-Only Tools** + *Windows Event Log reader*, skema SQLite lokal. |
| **Minggu 2** | 22 – 28 Des 2026 | Integrasi Xkiro API Tool Calling (`qwen/qwen3.8-max:free`) & State Machine, implementasi **Tier-2 Mutating Tools** + *Protected Denylist*, *HITL Approval Token Gate*, *Auto-Snapshot & Rollback Engine*, serta UI utama (*Dashboard, HITL Console, Live Trace*). |
| **Minggu 3** | 29 Des 2026 – 4 Jan 2027 | Implementasi **Simulation Mode**, *end-to-end testing* di laptop Windows spek menengah, *build & packaging* `.exe` ke GitHub Releases, produksi **Video Demo**, **Poster**, **Proposal Teknis (PDF)**, dan **Surat Orisinalitas**. |
| **Buffer & Submit** | 5 – 6 Jan 2027 | *Final smoke test* pada mesin bersih, pemeriksaan format proposal (Times New Roman 12/14, margin 4-3-3-3, maks 10 halaman isi), dan unggah seluruh berkas ke Dashboard Peserta sebelum 6 Jan 2027 pukul 23.59 WIB. |

---

## Implementation Status & Post-PRD Enhancements (v1.5.1)

Bagian ini tidak mengubah baseline PRD v1.0 di atas. Baseline itu tetap menjadi spesifikasi awal yang dikunci. Status implementasi saat ini adalah **AegisPC v1.5.1**.

Seluruh ruang lingkup inti PRD sudah tercapai di kode:

- Daemon telemetri, pemicu anomali, dan Simulation Mode dengan tiga skenario juri.
- Siklus 6 tahap dan 10-state machine, termasuk gerbang `AWAITING_HUMAN_APPROVAL`.
- Tool calling nyata, Action Plan, Before vs After, snapshot, dan rollback.
- Live Execution Trace, denylist proses Windows, dan SQLite lokal di `%APPDATA%\AegisPC\aegis.db`.

Perluasan setelah baseline, tanpa mengubah aturan HITL:

- **Cloud Gateway:** managed AI bernama Aegis Auto, kuota tamu 5/hari dan akun masuk 45/hari, serta BYOK lokal yang tidak mengirim header attestation Aegis.
- **Zero-Trust Attestation:** challenge PoW, registrasi perangkat, HMAC per request, dan gerbang versi minimum `1.2.0`.
- **Multimodal chat:** gambar, tempel `Ctrl+V`, keyframe video lokal, dan ekstraksi dokumen lokal.
- **Guided Tour:** enam langkah, bisa dilewati dan diputar ulang.
- **Admin Console:** pengelolaan provider, routing, kuota, perangkat klien, dan audit log melalui API `/v1/admin/*`.
- **v1.2.1:** status chat, trace, retry, dan approval tetap hidup saat pengguna berpindah tab.
- **v1.2.2:** polling UI berhenti saat jendela tersembunyi, preset performa 3 tingkat tersedia di Settings, Disk I/O memakai satuan byte, dan runtime AegisPC dilindungi dari End/Restart.
- **v1.5.0:** Cloud Remote E2EE, companion Android, sinkronisasi chat cloud, slot 3 perangkat, notifikasi HP ↔ PC, telemetri baterai, dan perbaikan ACK `toggle_pill`. Gerbang cloud tetap `1.2.0`.
- **v1.5.1:** hotfix sinkronisasi telemetri Cloud Remote. `seq` E2EE monoton berbasis timestamp dan dipersist ke `relay_seq.json`, frame telemetri pertama dikirim segera saat viewer aktif, snapshot awal tidak memblokir WebSocket, dan companion Android `v1.5.1` menghidrasi Overview dari snapshot relay.
- **Verifikasi pohon saat ini:** i18n **907** kunci EN dan **907** kunci ID dengan `0` leak; tes Rust desktop **104** lulus; tes Rust cloud **51** lulus. Paket `aegis-cloud` tetap `1.2.0` dan `MIN_REQUIRED_CLIENT_VERSION` tetap `1.2.0`.

Rujukan implementasi: [architecture.md](./architecture.md), [security.md](./security.md), [database-schema.md](./database-schema.md), [api-reference.md](./api-reference.md), dan [submission-notes.md](./submission-notes.md).