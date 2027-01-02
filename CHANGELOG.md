# Changelog

All notable AegisPC desktop releases are listed here. Cloud package `1.2.0` is the service version that desktop `1.2.0` through `1.5.1` talk to. `MIN_REQUIRED_CLIENT_VERSION` stays `1.2.0` so older installed clients can still open and auto-update.

## [1.5.1] — 2027-01-02

Hotfix for Cloud Remote telemetry sync. Cloud minimum client version stays `1.2.0`. Cloud service package `aegis-cloud` is unchanged.

- Desktop: outbound E2EE `seq` is monotonic and timestamp-based, persisted to `relay_seq.json`, so a PC restart no longer drops packets that a still-open phone would reject as `seq <= lastSeq`.
- Desktop: when `viewer_state` becomes `true`, the first telemetry frame is pushed immediately from fast metrics (CPU, RAM, disk, battery, health) plus the last `topApps` cache, instead of waiting for the 2.5s timer or a slow process/network scan.
- Desktop: the initial widget snapshot upload on WebSocket connect and `pair_completed` no longer blocks the relay read loop.
- Mobile companion (`1.5.1` Android APK): Overview hydrates from `/v1/relay/status` plus `/v1/relay/snapshot` in under 1.2s on cold start and under 0.5s on resume. HTTP snapshots use an isolated `ReplayGuard` from the live WebSocket stream. `watch_device` re-subscribes after WS open and `peer_status: online`. The phone's own `peer_status` no longer overwrites the desktop badge.

## [1.5.0] — 2027-01-02

Major ecosystem release. Cloud minimum client version stays `1.2.0`.

- Zero-knowledge E2EE Cloud Remote (Anywhere): X25519 + HKDF-SHA256 + AES-256-GCM, `XXXX-XXXX` pairing code plus QR, automatic Standby Mode with no telemetry while nobody is viewing, independent **Cloud Monitoring** and **Allow Remote Control** toggles (both default OFF), and widget snapshot cache including battery fields.
- AegisPC Mobile companion (`1.5.0` Android APK): Apple-Glass 5-item Floating Glass Pill with centered Quick Scan, Sync-Aware Aegis AI Chat with disconnect pause and one-tap resume, in-chat HITL Approve/Reject, bi-directional HP ↔ PC notifications, and circular Home Screen widgets for CPU, RAM, SSD, and battery.
- Unified cloud-synced chat history with AES-256-GCM at rest, plus a max of 3 active devices per account. Guest Mode stays 100% local.
- Performance & Visual Quality presets remain `Ultra Light`, `Balanced` (default), and `Full Visual`, with visibility-aware polling, WebView2 Tray Sleep, and **Reset to Light Default**.
- Desktop chat typography now bundles Inter Variable and JetBrains Mono Variable locally.
- Bi-directional E2EE device messages: phone `send_message` shows a Windows toast and in-app banner; PC `cloud_send_device_message` delivers `device_message` events to the paired phone. History keeps the latest 50 messages.
- Telemetry and widget snapshots now include `batteryPct` and `batteryCharging` from Win32 `GetSystemPowerStatus`. Desktop PCs without a battery report `null`.
- `toggle_pill` honors an explicit `enabled` flag, otherwise inverts the live Floating Pill state, destroys the pill window when turning off, and returns the actual `pillActive` ACK.

## [1.2.2] — 2027-01-01

Desktop performance release. Cloud minimum client version stays `1.2.0`.

- UI telemetry polling pauses while the main window is hidden, minimized, or in the System Tray. Heavy process, network, thermal, and startup collectors run only while their tab is open. Background AI chat keeps running.
- Closing to the tray now hides the main window and asks WebView2 for a low memory target when the runtime supports it. Showing the window restores the normal target.
- Settings adds **Performance & Visual Quality** with `Ultra Light`, `Balanced` (default), `Full Visual`, and `Custom`, plus **Reset to Light Default**.
- Process Disk I/O uses `B/s`, `KB/s`, and `MB/s`. AegisPC and its WebView2 children are grouped as this app and cannot be ended or restarted from the process list.

## [1.2.1] — 2027-01-01

Desktop hotfix. Cloud minimum client version stays `1.2.0`.

- Chat run state, Tauri event listeners, retry, stop, and approval handlers now live in a root `AgentRunProvider` keyed by session id. Switching tabs no longer hides an in-flight thinking state, live trace, or finished reply.
- The backend stores the assistant message before emitting completion, releases the per-session lock on every exit path, and exposes `get_active_agent_runs` and `get_session_run_status`.
- The sidebar shows a pulsing Chat indicator while AI works in the background, and a badge when a reply or approval is waiting.

## [1.2.0] — 2027-01-01

- Strict desktop client attestation and a minimum version gate of `1.2.0`. Older clients receive `426`.
- Managed AI provider keys moved entirely to the admin console and encrypted SQLite. Desktop and cloud runtime no longer depend on an AI API key in `.env`.
- Guided five-step onboarding tour, skippable and replayable.
- Release desktop builds ignore `.env`. The compile-time client secret is read from `.env.build.local`.

## [1.0.1] — 2027-01-01

- Hotfix for upstream `409` retry handling and quota safety.
- i18n leak cleanup, real rollback state, and Google sign-in icon fix.

## [1.0.0] — 2026-12-30

- First public signed desktop release: NSIS and MSI installers, local agent loop, HITL approval, rollback, and the managed cloud gateway baseline.

Earlier tags `v0.2.0` through `v0.9.3` built the monitor, Fleet, remote monitor, updater, and pre-AI desktop shell. They are not the current submission release.
