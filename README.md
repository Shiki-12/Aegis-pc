<div align="center">

  <img src="./src/assets/aegis-logo.png" alt="AegisPC Logo" width="120" height="120" />

  <h1>AegisPC</h1>

  <p>
    <strong>Autonomous Windows Diagnostic, Fleet &amp; Support Agent</strong><br />
    Native Rust Performance · Apple-Glass UI · Enforceable Human-in-the-Loop
  </p>

  <p>
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest">
      <img src="https://img.shields.io/badge/release-v1.5.1-111827?style=flat-square&logo=github" alt="Release v1.5.1" />
    </a>
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest">
      <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-0f172a?style=flat-square&logo=windows" alt="Windows 10 / 11 x64" />
    </a>
    <a href="https://v2.tauri.app/">
      <img src="https://img.shields.io/badge/built%20with-Tauri%20v2%20%2B%20Rust-1e293b?style=flat-square&logo=rust" alt="Built with Tauri v2 and Rust" />
    </a>
    <a href="https://aegispc.web.id">
      <img src="https://img.shields.io/badge/website-aegispc.web.id-0ea5e9?style=flat-square" alt="Website aegispc.web.id" />
    </a>
    <a href="./src-tauri/LICENSE-TOS.txt">
      <img src="https://img.shields.io/badge/license-MIT-10b981?style=flat-square" alt="MIT License" />
    </a>
  </p>

  <p>
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest"><strong>Download v1.5.1</strong></a> ·
    <a href="https://aegispc.web.id"><strong>Official Website</strong></a> ·
    <a href="./docs/architecture.md"><strong>Architecture</strong></a> ·
    <a href="./docs/security.md"><strong>Security</strong></a> ·
    <a href="./CHANGELOG.md"><strong>Changelog</strong></a> ·
    <a href="https://aegispc.web.id/support"><strong>Support &amp; FAQ</strong></a>
  </p>

  <br />

  <img src="./public/demo_view.png" alt="AegisPC Desktop Glassmorphism UI" width="90%" />

</div>

---

## Why AegisPC?

Most Windows utilities fall into two extremes: intimidating raw consoles (*Event Viewer*, *Task Manager*, *Device Manager*) or opaque "PC boosters" that mutate your system without transparency. **AegisPC** bridges that gap as a calm, native desktop IT companion built in **Rust + Tauri v2**.

- **Not just a chatbot.** Diagnoses produce structured, plain-language **Action Plans** with checkboxes, risk levels, reversibility labels, and live *Before vs. After* telemetry verification.
- **Not just Task Manager.** Groups multi-process apps with native `.exe` icons, translates ports and crash codes into plain English, and lets you safely inspect process origins and digital signatures.
- **Zero login wall.** Every local monitoring, diagnostic, maintenance, Fleet LAN, and Remote Monitor feature works offline without creating an account.
- **Guided Feature Tour.** First launch walks through Overview, System Monitor, Aegis AI, approval and rollback, Floating Pill controls, and optional sign-in. Replay it anytime from the title-bar help button.
- **Background chat runs.** An in-flight AI reply keeps its thinking state and Live Execution Trace if you switch tabs, and the finished answer is reloaded from local SQLite when you return.
- **Tray sleep.** Closing the window hides it to the System Tray and asks WebView2 for a low-memory sleep target while the native Rust daemon stays resident.
- **v1.5.1 telemetry hotfix.** Desktop Cloud Remote now pushes the first E2EE telemetry frame immediately, keeps sequence numbers monotonic across restarts, and the Android companion hydrates Overview from the cached snapshot in under a second. Older `v1.2.x` installs can still open and use signed Auto-Update because the cloud minimum client version stays `1.2.0`.

---

## Core Capabilities

| Capability | What It Does |
| :--- | :--- |
| **Aegis Multimodal AI Chat** | Multi-turn diagnostic chat with persistent SQLite history, **image compression + `Ctrl+V` screenshot paste**, local **video keyframe sampling** (no `ffmpeg` required), and pure-Rust **document extraction** (`.pdf`, `.docx`, `.xlsx`, `.xls`, `.ods`, `.csv`, `.md`, `.log`, and source code). Includes Drag & Drop, Lightbox preview, and graceful vision fallback. |
| **Safe PowerShell AST Harness** | Streamlined **`6+1` tool catalog** combining 4 fast native tools with **`run_readonly_pwsh`** (guarded by a Rust static validator + native PowerShell `Parser::ParseInput` AST allowlist) for deep forensics (process path, Parent PID, Authenticode signature, ports, services, crash logs, scheduled tasks, `winget`). Custom mutations run strictly via **`run_pwsh_command`** behind HITL approval and a hard catastrophic denylist. |
| **Enforceable HITL & Auto-Rollback** | Strict **10-State Machine** where zero Tier-2 mutations can execute without a single-use UUID **`approval_token`** bound to `(plan_id, selected_item_ids)`. Protected OS processes (`svchost.exe`, `lsass.exe`, `csrss.exe`, `explorer.exe`, etc.) are blocked in code. Includes permanent SQLite rollback history and Windows Restore Point creation. |
| **Apple-Glass System Monitor** | Real-time **Performance**, grouped **Processes** (safe End Task & Restart), **Network** (Win32 TCP EStats per-app Mbps + port hints), **Startup & Services**, **Thermal & Power** (5-layer honest sensor engine), **Floating Pill Dynamic HUD**, and a Fastfetch-style **About Computer** spec view with 3-layer Unicode-safe Win32 detection. |
| **Maintenance Suite (Offline-Ready)** | Safe **Junk & Cache Cleaner** (never touches cookies/passwords), **Crash & Error Timeline** (48h Event Viewer translator), **Universal Driver Health** (official WHQL + vendor links only), **App Updater & Repair** (`winget`), and **Power Plan Switcher** with rollback GUIDs. |
| **Fleet Hub & Remote Monitor** | Monitor and manage **12+ PCs on one LAN** from a single `.exe` (`TCP 19430` / `UDP 19431` discovery, client-push, **12-digit Join Code**, signed Fleet requests, watchlist flags, 12-PC preview). Remote control stays **off by default**. Optional **Remote Phone Monitor** uses a QR code, 6-digit PIN, HttpOnly cookie, and an optional Cloudflare Tunnel. |
| **Optional Account Sync & Tiered AI** | Sign in optionally via **Google OAuth (PKCE)** or **Email + Password (Argon2id) + 6-Digit Email OTP** (with Forgot Password & self-service Delete Account). Signed-in accounts get the higher managed-AI daily quota; guests get the lower guest quota. Both limits are enforced by Aegis Cloud and can be changed by an admin. Also unlocks cross-PC preference sync and connected device management — or bring your own OpenAI-compatible key (**BYOK**). Managed cloud AI requires **AegisPC v1.2.0 or newer**. |
| **Zero-Knowledge E2EE Cloud Remote** | Pair an Android phone with an `XXXX-XXXX` code or QR. Relay traffic uses **X25519 + HKDF-SHA256 + AES-256-GCM**. The cloud never opens telemetry, RPC, or message payloads. **Cloud Monitoring** and **Allow Remote Control** are independent and default **OFF**. When no phone is viewing, the desktop stays in **Standby Mode** and does not stream live telemetry. Widget snapshots include CPU, RAM, disk, and optional battery fields. |
| **AegisPC Mobile Companion** | Android APK `v1.5.1` with Apple-Glass UI, a 5-item Floating Glass Bottom Pill and centered Quick Scan, Sync-Aware Aegis AI Chat (pause on disconnect, one-tap resume, in-chat HITL Approve/Reject), bi-directional HP ↔ PC notifications, circular Home Screen widgets, and instant Overview hydration from the relay snapshot. |
| **Unified Cloud Chat & Max-3 Devices** | Signed-in chat history syncs SQLite ↔ `aegis-cloud` with **AES-256-GCM at rest**. Each account may keep up to **3** active devices (PC, laptop, or Android). Guest Mode stays 100% local. |
| **3-Tier Performance Presets** | Settings offers `Ultra Light`, `Balanced` (default), and `Full Visual`, plus granular overrides and **Reset to Light Default**. Polling is visibility-aware and tab-scoped. Closing to tray uses WebView2 Tray Sleep. |

---

## Security & Privacy Guarantees

- **Enforceable Human-in-the-Loop:** Tier-2 tools and `run_pwsh_command` execute only after explicit approval via a single-use `approval_token` verified in Rust. Exact PowerShell scripts are always displayed visibly before approval.
- **Dual-Layer AST Sandbox:** `run_readonly_pwsh` blocks obfuscation (backticks, `-EncodedCommand`), file redirection, dynamic calls, mutating subcommands, and secret files (`.env`, `.ssh`, cookies, credentials, `account_session.json`, `ai_config.json`) before running inside a `15s` timeout sandbox with `CREATE_NO_WINDOW`.
- **Credential & Path Protection:** Cloud JWTs are encrypted at rest with **Win32 DPAPI (`v2:dpapi:`)**. Output and logs pass through `sanitize_user_path()` (`C:\Users\<USER>\...`) and `redact_sensitive_tokens()` (`<REDACTED>`).
- **Cloud Hardening (`aegis-cloud`):** Proxy-aware per-IP rate limiting, per-email hourly OTP cap (`5/hr`), 5-attempt OTP lockout, Argon2id password hashing, SHA-256 hashed OTP storage, automatic 24h OTP pruning, and strict loopback-only upstream binding behind Caddy TLS.
- **Signed Client Gate:** `/v1/ai/*`, device registration, and desktop sync require HMAC attestation from AegisPC **v1.2.0+**. Older clients receive `426`. Provider API keys live only in the admin console, encrypted in SQLite. They are not loaded from `.env`.
- **Release Builds Ignore `.env`:** The installed desktop app does not read a local `.env`. Debug builds may load `.env` for local overrides such as simulation mode, log level, cloud URL, and optional Google desktop credentials.
- **Signed Auto-Updates:** In-app updates are verified cryptographically with **`minisign` (Ed25519)** from GitHub Releases (`latest.json`).
- **Zero-Knowledge Cloud Remote:** Pairing keys stay on the desktop and phone. Relay frames are X25519 session keys with AES-256-GCM. Cloud Monitoring and Allow Remote Control stay off until the user turns them on.

---

## Installation

Download the latest release from **[GitHub Releases `v1.5.1`](https://github.com/Shiki-12/Aegis-pc/releases/latest)**:

| Installer | Best For | Features |
| :--- | :--- | :--- |
| **`AegisPC_1.5.1_x64-setup.exe`** *(Recommended)* | Personal PCs & everyday users | Per-machine install under Program Files, signed in-app auto-updates, Dark Aurora setup wizard, seamless upgrade preservation, and custom interactive uninstaller. |
| **`AegisPC_1.5.1_x64_en-US.msi`** | Labs, studios & IT deployment | Standard Windows Installer package for scripted or managed rollouts. |
| **`AegisPC_Mobile_1.5.1_arm64-v8a.apk`** *(Recommended Android)* | Modern Android phones | AegisPC Mobile companion for E2EE Cloud Remote, chat, notifications, and home-screen widgets. |
| **`AegisPC_Mobile_1.5.1_universal.apk`** | Mixed Android ABIs | Fat APK that includes `arm64-v8a`, `armeabi-v7a`, and `x86_64`. |

Users already on `v1.5.0` or `v1.2.x` can open **Settings → Check for Updates** and install the signed `v1.5.1` OTA package.

### System Requirements
- **OS:** Windows 10 (64-bit, 1903+) or Windows 11 (64-bit)
- **Runtime:** Microsoft Edge WebView2 Runtime (pre-installed on Windows 11 & modern Windows 10)
- **Privileges:** Runs in Standard Mode by default (`asInvoker`); Administrator Mode is optional and enables full thermal sensors, exact TCP EStats Mbps, Windows Restore Points, and silent Task Scheduler auto-start.

> **Windows SmartScreen Note:** Because AegisPC is independently published, Windows SmartScreen may show *"Windows protected your PC"* on first launch. Verify the installer hash against **`SHA256SUMS.txt`** on the release page, then click **More info → Run anyway**.

---

## Documentation

| Document | Contents |
| :--- | :--- |
| [docs/README.md](./docs/README.md) | Documentation index |
| [docs/architecture.md](./docs/architecture.md) | Ecosystem, desktop core, HITL loop, E2EE Cloud Remote, and AI gateway |
| [docs/database-schema.md](./docs/database-schema.md) | Desktop and cloud SQLite schemas |
| [docs/security.md](./docs/security.md) | Attestation, version gate, E2EE, and hardening |
| [docs/api-reference.md](./docs/api-reference.md) | Aegis Cloud REST, WebSocket, and RPC contract |
| [docs/PRD.md](./docs/PRD.md) | Original product baseline and v1.5.1 status |
| [docs/submission-notes.md](./docs/submission-notes.md) | Judge smoke test and originality notes |
| [CHANGELOG.md](./CHANGELOG.md) | Release history |

## Tech Stack & Project Structure

| Layer | Technology |
| :--- | :--- |
| **Desktop Shell** | Tauri v2 (`tray-icon`, `notification`, `opener`, `updater`, `process`, `single-instance`), `window-vibrancy`, Win32 DWM |
| **Native Backend** | Rust (`stable-x86_64-pc-windows-msvc`), Tokio, `sysinfo`, `windows`, `axum`, `zip`, `calamine`, `pdf-extract`, `ring` |
| **Local Database** | SQLite (`rusqlite` bundled, WAL mode) at `%APPDATA%\AegisPC\aegis.db` |
| **Frontend UI** | React 19, TypeScript, Vite 8, Tailwind CSS v4, Lucide Icons, bilingual `en-US` / `id-ID` |
| **Cloud Backend (`aegis-cloud/`)** | Rust, Axum, Tokio, SQLite (WAL), `argon2`, `jsonwebtoken`, Resend REST API, Caddy TLS |

```text
aegis-pc/
├── logo.png                          # Official master logo asset
├── public/                           # Favicons, Apple touch icon, & demo screenshot
├── scripts/
│   ├── build-release-manifest.mjs    # Generates signed Tauri updater latest.json
│   ├── generate-nsis-art.mjs         # Generates 24-bit BMP Dark Aurora installer artwork
│   ├── verify-agent-run.mjs          # Checks chat-run state across tab switches
│   └── verify-i18n.mjs               # Strict EN/ID parity & zero-leak verifier
├── src/                              # React 19 + TypeScript + Tailwind v4 frontend
│   ├── components/                   # Dashboard, System Monitor, Chat, Fleet, Account, Settings, Feature Tour
│   ├── context/                      # Root AgentRunProvider for in-flight chat sessions
│   ├── i18n/                         # Type-safe American English (default) & Indonesian
│   ├── pill/                         # Multi-window Floating Pill Dynamic HUD
│   ├── services/                     # IPC bridges (aegisBridge.ts, agentBridge.ts)
│   └── utils/                        # Attachment helpers, join-code checks, safe external URLs
├── src-tauri/                        # Native Windows Rust backend & NSIS hooks
│   ├── nsis/                         # Dark Aurora BMPs & smart upgrade/uninstaller hooks
│   └── src/                          # account, agent, autostart, daemon, db, fleet, monitor, relay, remote, tools
└── aegis-cloud/                      # Standalone lightweight cloud gateway (AWS t3.micro)
    └── src/                          # main, config, db, auth, account, ai_gateway, attestation, admin, relay, chat_sync
```

The Android companion (`aegis_mobile` 1.5.1) is a separate Flutter tree. Its `v1.5.1` APKs are published on the same [GitHub Release](https://github.com/Shiki-12/Aegis-pc/releases/tag/v1.5.1).

---

## Local Development

### Prerequisites
- Windows 10/11 (64-bit)
- Node.js LTS & npm
- Rust (`stable-x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools
- Microsoft Edge WebView2 Runtime

### Quick Start
```powershell
git clone https://github.com/Shiki-12/Aegis-pc.git
cd Aegis-pc
Copy-Item .env.example .env
# Create gitignored .env.build.local with CLIENT_APP_SECRET before compiling.
# Debug builds may also read .env for local overrides.
npm install
npm run tauri dev
```

### Configuration

Copy [`.env.example`](./.env.example) to `.env` only for local debug overrides such as simulation mode, log level, cloud URL, and optional Google desktop credentials. Release builds ignore `.env`.

Compile-time `CLIENT_APP_SECRET` belongs in gitignored `.env.build.local`, not in committed files. Cloud secrets belong in the server environment described by [`aegis-cloud/.env.example`](./aegis-cloud/.env.example). Provider API keys are added later in the private admin console and are not placed in `.env`.

### Judge Smoke Test

1. Install the v1.5.1 NSIS setup from GitHub Releases. No personal AI key is required for guest managed chat.
2. Skip or complete the six-step tour.
3. In **Settings**, enable Simulation Mode and trigger one of the three judge scenarios.
4. Review the Action Plan, approve or reject it, then open Rollback.
5. Send a chat message, switch to Overview, and return to Chat. The thinking state or the finished reply should still be visible.
6. Optional Cloud Remote: sign in, enable **Cloud Monitoring**, pair the `v1.5.1` Android APK with the `XXXX-XXXX` code, and confirm Overview hydrates from the relay snapshot. Leave **Allow Remote Control** off unless you intend to approve a mutating phone action.

Guests receive 5 managed AI requests per day. Google sign-in raises the default allowance to 45 per day. The longer checklist is in [docs/submission-notes.md](./docs/submission-notes.md).

### Verification Suite
```powershell
node scripts/verify-i18n.mjs
npx tsc --noEmit
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path aegis-cloud/Cargo.toml
```

Current tree: i18n checks 907 keys in each language with 0 leaks; desktop Rust tests 104; cloud Rust tests 51.

### Building Signed Releases (`NSIS` + `MSI`)
```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$HOME\.tauri\aegis-pc.key" -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
npm run tauri build -- --bundles nsis,msi
node scripts/build-release-manifest.mjs "AegisPC v1.5.1 release."
```

Release builds do not load `.env`. Keep `CLIENT_APP_SECRET` in the gitignored `.env.build.local`, matching the cloud server, before compiling.

---

## Live Deployment & Release

- **Desktop and Android release:** [AegisPC v1.5.1](https://github.com/Shiki-12/Aegis-pc/releases/tag/v1.5.1)
- **Latest download alias:** [releases/latest](https://github.com/Shiki-12/Aegis-pc/releases/latest)
- **Download page:** [https://aegispc.web.id/download](https://aegispc.web.id/download)
- **Cloud API health:** [https://api.aegispc.web.id/health](https://api.aegispc.web.id/health)
- **Official Website:** [https://aegispc.web.id](https://aegispc.web.id)
- **Privacy Policy:** [https://aegispc.web.id/privacy](https://aegispc.web.id/privacy)
- **Security:** [https://aegispc.web.id/security](https://aegispc.web.id/security)
- **Support:** [https://aegispc.web.id/support](https://aegispc.web.id/support)

## License & Team

- **License:** Distributed under the terms in [`src-tauri/LICENSE-TOS.txt`](./src-tauri/LICENSE-TOS.txt).
- **Team:** DPR, GDG on Campus IPB University.
