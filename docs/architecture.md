# AegisPC Architecture (v1.5.1)

This document describes the system that is actually implemented in the repository. Desktop packages are version **1.5.1**. The cloud service package remains **1.2.0**, and the cloud minimum client gate remains **AegisPC 1.2.0 or newer**.

## 1. High-Level Ecosystem

```mermaid
flowchart TB
    subgraph Desktop["Desktop App — AegisPC v1.5.1"]
        UI["React 19 + TypeScript + Vite<br/>Dark Smoked / Light Frost glass UI<br/>Inter Variable + JetBrains Mono Variable"]
        Core["Tauri v2 + Rust core"]
        DBLocal[("SQLite WAL<br/>%APPDATA%\\AegisPC\\aegis.db")]
        UI <-->|"Tauri IPC + events"| Core
        Core --> DBLocal
    end

    Mobile["AegisPC Mobile v1.5.1<br/>Flutter Android companion"]

    subgraph Edge["Public edge"]
        CF["Cloudflare DNS / SSL in front of the public API hostname"]
        Caddy["Caddy TLS on AWS EC2"]
        CF --> Caddy
    end

    subgraph Cloud["aegis-cloud — package 1.2.0"]
        API["Axum gateway<br/>https://api.aegispc.web.id"]
        DBCloud[("SQLite WAL<br/>aegis-cloud.db")]
        API --> DBCloud
    end

    Portal["Public portal<br/>https://aegispc.web.id"]
    Admin["Private admin console<br/>separate web app, /v1/admin/*"]

    Core -->|"Signed managed AI, auth, sync, E2EE relay"| CF
    Mobile -->|"Pairing, E2EE WebSocket, chat sync"| CF
    Caddy --> API
    Portal --> API
    Admin -->|"ADMIN_EMAILS fail-closed"| API
    Core -->|"BYOK: user endpoint only"| BYOK["User OpenAI-compatible API"]
```

| Layer | What the code actually does |
| :--- | :--- |
| Desktop | Tauri v2 shell, Rust daemon and tools, React UI. Glass themes are **Dark Smoked** and **Light Frost**. Bundled fonts are **Inter Variable** and **JetBrains Mono Variable**. |
| Edge | The public API hostname is served through Cloudflare, then Caddy on AWS EC2. `aegis-cloud` honors `CF-Connecting-IP` only when the connecting proxy address is in the Cloudflare range list in `aegis-cloud/src/rate_limit.rs`. |
| Cloud | Rust Axum + SQLite WAL. GitHub Actions builds a static `x86_64-unknown-linux-musl` binary and deploys it when `aegis-cloud/**` or `.github/workflows/deploy-aegis-cloud.yml` changes on `main`. |
| Mobile | Flutter Android companion `aegis_mobile` **1.5.1+2**. APKs ship on the same GitHub Release as the desktop installers. |
| Web | Public portal at `https://aegispc.web.id`. The private admin console is a separate app. Admin API calls are rejected unless the signed-in email is listed in `ADMIN_EMAILS`. An empty list is fail-closed. |

## 2. Desktop Core

### 2.1 Root-level chat run store

`src/context/AgentRunContext.tsx` is mounted in `src/App.tsx` as `AgentRunProvider` above tab switching, so it stays alive while the window is open. Run state is keyed by `sessionId` and includes:

- `isRunning`, phase (`thinking`, `executing_tool`, `awaiting_approval`, `error`)
- live execution trace steps
- pending approval card
- last error and retry payload
- unread flag when a reply or approval arrives while Chat is not the active tab

Tauri chat events (`aegis://chat-event`) and `sendMessage` live in that provider. Switching to Overview, System Monitor, or Settings does not cancel the in-flight Rust command. On completion, error, or approval wait, the provider reloads that session from SQLite.

Rust keeps a per-session single-flight lock in `ChatRuntimeState`. The UI can rehydrate with `get_active_agent_runs` and `get_session_run_status`. The assistant row is written to SQLite before the completion event is emitted. A drop guard releases the session lock on success, error, and cancel. Status responses strip `approval_token` before it reaches the UI.

While Chat is not active, the sidebar shows a pulsing dot if a run is in progress, or a badge if a reply or approval is unread.

### 2.2 Ten-state loop and enforceable HITL

The agent lifecycle in `src-tauri/src/agent/mod.rs` is:

`MONITORING → TRIGGERED → DIAGNOSING → PLANNING → AWAITING_HUMAN_APPROVAL → SNAPSHOTTING → EXECUTING → VERIFYING → COMPLETED / ROLLED_BACK`

Tier-1 tools are read-only and may run without approval. The chat catalog in `src-tauri/src/agent/tool_registry.rs` currently exposes:

- `get_system_telemetry`
- `get_hardware_profile`
- `list_top_processes`
- `get_network_hogs`
- `run_readonly_pwsh`
- `get_fleet_summary` when the PC is a Fleet server
- `propose_action_plan` for HITL

Tier-2 mutations never run from the model directly. The model may only propose a plan. After the user approves selected items, Rust issues a single-use UUID `approval_token` bound to `(plan_id, selected_item_ids)`. The token is stored and verified in Rust. Chat status APIs and the plan card sent to the UI set `approval_token` to empty. Token TTL is 300 seconds.

Protected process names in `src-tauri/src/tools/denylist.rs` are `system`, `smss.exe`, `csrss.exe`, `wininit.exe`, `services.exe`, `lsass.exe`, `winlogon.exe`, `svchost.exe`, and `explorer.exe`. Reversible changes are snapshotted in SQLite. High-risk actions can create a Windows Restore Point when the app is elevated. Rollback history is stored in `rollback_sessions`.

### 2.3 Two-layer PowerShell harness

`run_readonly_pwsh` is checked twice:

1. Rust static pre-check for obfuscation, redirection, mutating commands, and secret paths.
2. Native PowerShell `System.Management.Automation.Language.Parser::ParseInput` AST allowlist.

Child processes use `CREATE_NO_WINDOW` (`0x08000000`). Read-only scripts time out after **15 seconds**. Mutating PowerShell is available only as `run_pwsh_command` after HITL approval, times out after **45 seconds**, and still passes a catastrophic denylist.

### 2.4 Multimodal chat

The chat composer accepts images, screenshots pasted with `Ctrl+V`, videos, and documents. Video keyframes are sampled locally without `ffmpeg`. Documents are extracted locally, including PDF, DOCX, Excel, Markdown, logs, and source text. If the active model rejects vision content, the desktop retries once in text mode.

### 2.5 Monitor, Fleet, tour, and language

The desktop includes live telemetry, grouped processes, network usage, startup and services, thermal and power, Focus Boost / safe RAM trim, the Floating Pill HUD, and the About Computer hardware profile. The first-run tour in `src/components/OnboardingTour.tsx` has **six** skippable steps and can be replayed from the title bar:

1. Welcome to AegisPC
2. System Health & Monitor
3. Ask Aegis AI
4. Safe Approval & One-Click Rollback
5. Floating Pill and Top Icons
6. Free Quota & Account

Fleet uses LAN discovery (`TCP 19430` / `UDP 19431`), a **12-digit** join code, and signed requests. Remote control starts **off**. Remote Phone Monitor can use a QR code, a 6-digit PIN, and an optional Cloudflare Quick Tunnel.

UI language is `en-US` or `id-ID`. `node scripts/verify-i18n.mjs` currently checks **907** keys in each language and requires zero leaks.

### 2.6 Cloud Remote, chat sync, and device messages

Signed-in desktops can register as `desktop_windows` devices. Each account may keep at most **3** devices. A fourth registration returns `409 DEVICE_LIMIT_REACHED` and the desktop shows `DeviceLimitModal`. Pairing uses `POST /v1/relay/pair/init` and an 8-character `XXXX-XXXX` code plus QR payload. Pair codes expire after **300 seconds**. After claim, the desktop and phone derive a session key with X25519 + HKDF-SHA256 and seal payloads with AES-256-GCM.

**Cloud Monitoring** (`cloud_remote_enabled`) and **Allow Remote Control** (`allow_remote_control`) default to **off**. Live telemetry is sent only while a viewer is active. Otherwise the desktop stays in Standby Mode. When `viewer_state` becomes active, the desktop pushes the first E2EE telemetry frame immediately from fast metrics and the last `topApps` cache, then continues the **2.5 s** interval. Outbound `seq` is `max(last_seq + 1, unix_ms)` and is persisted to `%APPDATA%\AegisPC\relay_seq.json` so a desktop restart cannot reuse a sequence the phone already accepted.

Widget snapshots are posted to `POST /v1/relay/snapshot` on WebSocket connect and `pair_completed`, without blocking the relay read loop, then every **180 seconds**. Snapshots include optional `batteryPct` / `batteryCharging` from Win32 `GetSystemPowerStatus`. Desktop PCs without a battery report `null`. The desktop skips a snapshot payload larger than **4 KB**. The cloud snapshot cache is in-memory only, TTL **600 seconds**, and rejects payloads larger than **8 KB**.

Remote RPC actions in `src-tauri/src/relay/rpc.rs`:

| Action | When it runs |
| :--- | :--- |
| `ping_sync` | Cloud Monitoring on |
| `remote_scan` | Cloud Monitoring on; scopes `quick`, `processes`, `full` |
| `stage_plan` | Cloud Monitoring on; stages a HITL plan, does not execute |
| `approve_plan` | Requires Allow Remote Control |
| `reject_plan` | Requires Allow Remote Control |
| `control_action` | Requires Allow Remote Control; whitelist `kill_process`, `focus_boost`, `flush_dns`, `lock_screen`, `sleep_pc`, `toggle_pill`, `deep_audit` |
| `send_message` | Allowed when Cloud Monitoring is on and the phone is paired; does not require remote control |
| `resync` | Cloud Monitoring on |

The desktop stores the latest 50 HP ↔ PC messages in `relay_messages`. Incoming titles are capped at 80 characters and bodies at 500.

Signed-in chat sessions sync through `/v1/chat/sessions` with JWT plus desktop attestation. Cloud rows store AES-256-GCM encrypted titles, content, and metadata. Guest chat stays 100% local.

### 2.7 Android companion notifications

The Android companion uses `flutter_local_notifications`. It shows a local notification when a live relay event arrives (`device_message` or `approval_needed`) while the WebSocket session is connected. The companion source does not include Firebase Cloud Messaging, so a killed or disconnected app does not receive a push notification.

### 2.8 Performance presets

Settings exposes **Ultra Light**, **Balanced** (default), **Full Visual**, and **Custom**. Changing any fine-tune control switches the preset to Custom. The button labeled **Reset to Light Default** restores the Balanced defaults and turns the Floating Pill off.

UI polling pauses while `document.visibilityState` is `hidden`. Heavy process, network, thermal, and startup collectors run only while their tab is open. The process list renders the first **40** rows and can load more. AegisPC and its WebView2 children are grouped as this app (`is_self_runtime`) and cannot be ended or restarted from the process list.

Closing the main window hides it to the tray and asks WebView2 for a low-memory sleep target. A left tray click while the window is already focused can destroy the main window; opening it again recreates the window.

## 3. Cloud AI Gateway and BYOK

Managed mode, labeled **Aegis Auto** in the desktop, sends signed requests to `POST /v1/ai/chat/completions`. Provider records live only in cloud SQLite. Supported adapter types are `openai_compatible`, `gemini`, and `anthropic`.

Admin operations can collect models, ping a provider, and probe a model. Routing strategy is `failover` or `weighted`. Repeated upstream failures open a circuit breaker and a cooldown. Default breaker settings are threshold `3` and cooldown `120` seconds.

Transient upstream failures do not consume the user's daily quota (`quota_exempt`). Default quotas are **5 requests/day for guests** and **45 requests/day for signed-in accounts**. Admins can change limits, pause the whole gateway (`AI_GATEWAY_DISABLED`), or disable guest AI (`GUEST_AI_DISABLED`). If no route target is active, the gateway returns `AI_NO_ACTIVE_PROVIDER`. There is no provider API key fallback in `.env`.

BYOK is stored locally in `%APPDATA%\AegisPC\ai_config.json`. In custom mode the desktop calls the user's endpoint with the user's bearer key and does **not** attach Aegis attestation headers or the Aegis JWT.

## 4. Local files outside SQLite

| Path | Role |
| :--- | :--- |
| `%APPDATA%\AegisPC\aegis.db` | Desktop SQLite database |
| `%APPDATA%\AegisPC\preferences.json` | Cross-privilege preferences, including language, device id, and performance preset |
| `%APPDATA%\AegisPC\ai_config.json` | Optional BYOK provider settings |
| `%APPDATA%\AegisPC\account_config.json` | Optional Google desktop OAuth client settings |
| `%APPDATA%\AegisPC\account_session.json` | Signed-in session; tokens wrapped with Win32 DPAPI `v2:dpapi:` |
| `%APPDATA%\AegisPC\relay_keys.json` | Desktop X25519 identity and paired-phone records, DPAPI-wrapped |
| `%APPDATA%\AegisPC\relay_seq.json` | Last outbound E2EE `seq` (`last_seq`) |
