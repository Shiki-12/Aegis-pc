# Changelog

All notable AegisPC desktop releases are listed here. Cloud package `1.2.0` is the service version that desktop `1.2.0`, `1.2.1`, and `1.2.2` talk to.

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
