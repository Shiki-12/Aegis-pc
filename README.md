<div align="center">

  <img src="./src/assets/aegis-logo.png" alt="AegisPC Logo" width="120" height="120" />

  <h1>AegisPC</h1>

  <p>
    <strong>Autonomous Windows Diagnostic, Fleet &amp; Support Agent</strong><br />
    Native Rust Performance · Apple-Glass UI · Enforceable Human-in-the-Loop
  </p>

  <p>
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest">
      <img src="https://img.shields.io/badge/release-v1.2.0-111827?style=flat-square&logo=github" alt="Release v1.2.0" />
    </a>
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest">
      <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64)-0f172a?style=flat-square&logo=windows" alt="Windows 10 / 11 x64" />
    </a>
    <a href="./docs/linux-user-runbook.md">
      <img src="https://img.shields.io/badge/platform-Linux%20x86__64%20(preview)-0f172a?style=flat-square&logo=linux" alt="Linux x86_64 preview" />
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
    <a href="https://github.com/Shiki-12/Aegis-pc/releases/latest"><strong>Download v1.2.0</strong></a> ·
    <a href="https://aegispc.web.id"><strong>Official Website</strong></a> ·
    <a href="#security--privacy-guarantees"><strong>Security Architecture</strong></a> ·
    <a href="https://github.com/Shiki-12/Aegis-pc/releases"><strong>Changelog</strong></a> ·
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
- **Tiny idle footprint (`< 25 MB` RAM in tray).** Closing the window destroys the WebView2 surface completely while the native Rust daemon stays quietly resident in the System Tray.

---

## Core Capabilities

| Capability | What It Does |
| :--- | :--- |
| **Aegis Multimodal AI Chat** | Multi-turn diagnostic chat with persistent SQLite history, **image compression + `Ctrl+V` screenshot paste**, local **video keyframe sampling** (no `ffmpeg` required), and pure-Rust **document extraction** (`.pdf`, `.docx`, `.xlsx`, `.xls`, `.ods`, `.csv`, `.md`, `.log`, and source code). Includes Drag & Drop, Lightbox preview, and graceful vision fallback. |
| **Safe PowerShell AST Harness** | Streamlined **`6+1` tool catalog** combining 4 fast native tools with **`run_readonly_pwsh`** (guarded by a Rust static validator + native PowerShell `Parser::ParseInput` AST allowlist) for deep forensics (process path, Parent PID, Authenticode signature, ports, services, crash logs, scheduled tasks, `winget`). Custom mutations run strictly via **`run_pwsh_command`** behind HITL approval and a hard catastrophic denylist. |
| **Enforceable HITL & Auto-Rollback** | Strict **10-State Machine** where zero Tier-2 mutations can execute without a single-use UUID **`approval_token`** bound to `(plan_id, selected_item_ids)`. Protected OS processes (`svchost.exe`, `lsass.exe`, `csrss.exe`, `explorer.exe`, etc.) are blocked in code. Includes permanent SQLite rollback history and Windows Restore Point creation. |
| **Apple-Glass System Monitor** | Real-time **Performance**, grouped **Processes** (safe End Task & Restart), **Network** (Win32 TCP EStats per-app Mbps + port hints), **Startup & Services**, **Thermal & Power** (5-layer honest sensor engine), **Floating Pill Dynamic HUD**, and a Fastfetch-style **About Computer** spec view with 3-layer Unicode-safe Win32 detection. |
| **Maintenance Suite (Offline-Ready)** | Safe **Junk & Cache Cleaner** (never touches cookies/passwords), **Crash & Error Timeline** (48h Event Viewer translator), **Universal Driver Health** (official WHQL + vendor links only), **App Updater & Repair** (`winget`), and **Power Plan Switcher** with rollback GUIDs. |
| **Fleet Hub & Remote Monitor** | Monitor and manage **12+ PCs on one LAN** from a single `.exe` (`TCP 19430` / `UDP 19431` discovery, client-push, Join Code approval gate, watchlist flags, 12-PC preview) — plus an opt-in **Remote Phone Monitor** (QR code, 6-digit PIN, HttpOnly cookie, optional Cloudflare Tunnel). |
| **Optional Account Sync & Tiered AI** | Sign in optionally via **Google OAuth (PKCE)** or **Email + Password (Argon2id) + 6-Digit Email OTP** (with Forgot Password & self-service Delete Account). Unlocks **`45 req/day`** managed AI (vs. **`5 req/day`** Guest), cross-PC preference sync, and connected device management — or bring your own OpenAI-compatible key (**BYOK**). |

---

## Security & Privacy Guarantees

- **Enforceable Human-in-the-Loop:** Tier-2 tools and `run_pwsh_command` execute only after explicit approval via a single-use `approval_token` verified in Rust. Exact PowerShell scripts are always displayed visibly before approval.
- **Dual-Layer AST Sandbox:** `run_readonly_pwsh` blocks obfuscation (backticks, `-EncodedCommand`), file redirection, dynamic calls, mutating subcommands, and secret files (`.env`, `.ssh`, cookies, credentials, `account_session.json`, `ai_config.json`) before running inside a `15s` timeout sandbox with `CREATE_NO_WINDOW`.
- **Credential & Path Protection:** Cloud JWTs are encrypted at rest with **Win32 DPAPI (`v2:dpapi:`)**. Output and logs pass through `sanitize_user_path()` (`C:\Users\<USER>\...`) and `redact_sensitive_tokens()` (`<REDACTED>`).
- **Cloud Hardening (`aegis-cloud`):** Proxy-aware per-IP rate limiting, per-email hourly OTP cap (`5/hr`), 5-attempt OTP lockout, Argon2id password hashing, SHA-256 hashed OTP storage, automatic 24h OTP pruning, and strict loopback-only upstream binding behind Caddy TLS.
- **Signed Auto-Updates:** In-app updates are verified cryptographically with **`minisign` (Ed25519)** from GitHub Releases (`latest.json`).

---

## Installation

Download the latest release from **[GitHub Releases `v1.2.0`](https://github.com/Shiki-12/Aegis-pc/releases/latest)**:

| Installer | Best For | Features |
| :--- | :--- | :--- |
| **`AegisPC_1.2.0_x64-setup.exe`** *(Recommended)* | Personal PCs & everyday users | Signed in-app auto-updates, Dark Aurora setup wizard, seamless upgrade preservation, and custom interactive uninstaller. |
| **`AegisPC_1.2.0_x64_en-US.msi`** | Labs, studios & IT deployment | Standard Windows Installer package for scripted or managed rollouts. |

### System Requirements
- **OS:** Windows 10 (64-bit, 1903+) or Windows 11 (64-bit)
- **Runtime:** Microsoft Edge WebView2 Runtime (pre-installed on Windows 11 & modern Windows 10)
- **Privileges:** Runs in Standard Mode by default (`asInvoker`); Administrator Mode is optional and enables full thermal sensors, exact TCP EStats Mbps, Windows Restore Points, and silent Task Scheduler auto-start.

> **Windows SmartScreen Note:** Because AegisPC is independently published, Windows SmartScreen may show *"Windows protected your PC"* on first launch. Verify the installer hash against **`SHA256SUMS.txt`** on the release page, then click **More info → Run anyway**.

### Linux (preview, `linux-support`)

Linux packages are produced from the `linux-support` branch. The desktop GUI never runs as root. Privileged actions use the optional polkit-gated helper. See **[`docs/linux-user-runbook.md`](./docs/linux-user-runbook.md)** for RPM/DEB/AppImage install steps, Windows differences, supported desktops, and troubleshooting.

| Package | Best For | Notes |
| :--- | :--- | :--- |
| **`AegisPC-1.2.0-1.x86_64.rpm`** | Fedora | Installs the helper, polkit policy, and desktop files. Verified on Fedora 45 KDE Wayland. |
| **`AegisPC_1.2.0_amd64.deb`** | Ubuntu / Debian | Same payload layout as the RPM. CI installs the package on Ubuntu; full desktop smoke tests are still pending. |
| **`AegisPC_1.2.0_amd64.AppImage`** | Portable use | `chmod +x` and run. Install the helper separately if you need polkit-backed actions. Planned signed auto-update channel. |

Linux system requirements: x86_64 systemd desktop, WebKitGTK 4.1, GTK 3, and Ayatana AppIndicator. Account sign-in needs a Secret Service keyring. Do not launch AegisPC with `sudo`.

---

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
│   └── verify-i18n.mjs               # Strict EN/ID parity & zero-leak verifier
├── src/                              # React 19 + TypeScript + Tailwind v4 frontend
│   ├── components/                   # Dashboard, System Monitor, Chat, Fleet, Account, Settings
│   ├── i18n/                         # Type-safe American English (default) & Indonesian
│   ├── pill/                         # Multi-window Floating Pill Dynamic HUD
│   ├── services/                     # IPC bridges (aegisBridge.ts, agentBridge.ts)
│   └── utils/                        # Multimodal image/video/document attachment helpers
├── src-tauri/                        # Native Windows Rust backend & NSIS hooks
│   ├── nsis/                         # Dark Aurora BMPs & smart upgrade/uninstaller hooks
│   └── src/                          # account, agent, autostart, daemon, db, fleet, monitor, remote, tools
└── aegis-cloud/                      # Standalone lightweight cloud gateway (AWS t3.micro)
    └── src/                          # main, config, db, auth, account, ai_gateway, mailer, rate_limit
```

---

## Local Development

### Prerequisites
- Windows 10/11 (64-bit)
- Node.js LTS & npm
- Rust (`stable-x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools
- Microsoft Edge WebView2 Runtime

Linux development also needs the WebKitGTK 4.1 stack listed in `docs/linux-support-plan.md` and `packaging/linux/README.md`. Use `src-tauri/tauri.linux.conf.json` for Linux bundles.

### Quick Start
```powershell
git clone https://github.com/Shiki-12/Aegis-pc.git
cd Aegis-pc
Copy-Item .env.example .env
npm install
npm run tauri dev
```

> **Compile-time attestation secret (v1.1.0+, strict v1.2.0 contract):** Aegis Cloud AI requires
> signed client attestation. v1.2.0 binds the app version into the registration `proof` and every
> canonical request signature, so rebuild desktop artifacts after version bumps. Before compiling or
> running Cargo/Tauri commands, set `AEGIS_CLIENT_APP_SECRET` to the shared production client
> secret, or create the gitignored repository-root `.env.build.local` containing
> `CLIENT_APP_SECRET=<secret>`. Never commit that file. For compile/test checks only, an explicit
> non-production placeholder may be used; such binaries cannot use production Aegis Cloud AI until
> rebuilt with the matching secret. Release builds also ignore runtime `.env` files; desktop AI
> provider keys are configured through Aegis Cloud or in-app Settings (never `XKIRO_*` env
> fallbacks).

### Verification Suite
```powershell
node scripts/verify-i18n.mjs
npx tsc --noEmit
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --manifest-path aegis-cloud/Cargo.toml
```

### Building Signed Releases (`NSIS` + `MSI`)
```powershell
$env:TAURI_SIGNING_PRIVATE_KEY = Get-Content "$HOME\.tauri\aegis-pc.key" -Raw
$env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
npm run tauri build -- --bundles nsis,msi
node scripts/build-release-manifest.mjs "AegisPC v1.2.0 release."
```

---

## Links & License

- **Official Website:** [https://aegispc.web.id](https://aegispc.web.id)
- **Privacy Policy:** [https://aegispc.web.id/privacy](https://aegispc.web.id/privacy)
- **Security:** [https://aegispc.web.id/security](https://aegispc.web.id/security)
- **Support:** [https://aegispc.web.id/support](https://aegispc.web.id/support)
- **License:** Distributed under the terms in [`src-tauri/LICENSE-TOS.txt`](./src-tauri/LICENSE-TOS.txt).
