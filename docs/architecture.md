# Arsitektur Sistem & Agent State Machine — AegisPC

> **Status:** Selaras dengan `docs/PRD.md` (v1.0 Locked Baseline).

## 1. Gambaran Umum Arsitektur

```mermaid
flowchart LR
    UI["Frontend (React 19 + TS + Tailwind v4 Glassmorphism)"] <-->|"Tauri IPC Commands & Events (aegisBridge)"| Core["Rust Core Engine (Tauri v2 + DWM Vibrancy/Tray)"]
    Core --> Daemon["Native Daemon (GlobalMemoryStatusEx + sysinfo + EventLog)"]
    Core --> Priv["Privilege Manager (TokenElevation + ShellExecuteW runas)"]
    Core --> Agent["Agent State Machine + Xkiro HTTPS Client"]
    Agent --> Tier1["Tier 1: Read-Only Diagnostic Tools"]
    Agent --> Tier2["Tier 2: Gated Mutating Tools (approval_token)"]
    Tier2 --> Denylist["Protected Windows Process Denylist"]
    Core --> DB[("SQLite Local (%APPDATA%\\AegisPC\\aegis.db)")]
```

## 2. Agent State Machine (10 States)

```mermaid
stateDiagram-v2
    [*] --> MONITORING
    MONITORING --> TRIGGERED: Anomali / User Deep Audit
    TRIGGERED --> DIAGNOSING: Start Investigation
    DIAGNOSING --> PLANNING: Tier-1 Telemetry Collected
    PLANNING --> AWAITING_HUMAN_APPROVAL: Mutating Plan Proposed
    PLANNING --> MONITORING: No Action Needed
    AWAITING_HUMAN_APPROVAL --> SNAPSHOTTING: User Grants approval_token
    AWAITING_HUMAN_APPROVAL --> MONITORING: User Rejects Plan
    SNAPSHOTTING --> EXECUTING: Pre-Mutation Snapshot Saved
    EXECUTING --> VERIFYING: Selected Tier-2 Tools Executed
    VERIFYING --> COMPLETED: Before vs After Verified
    COMPLETED --> MONITORING: Return to Monitoring
    COMPLETED --> ROLLED_BACK: User Triggers Rollback
    VERIFYING --> ROLLED_BACK: Critical Failure Auto-Rollback
    ROLLED_BACK --> MONITORING: Snapshot Restored
```

## 3. Linux Platform Boundary

Windows remains the reference implementation. Linux uses the same React frontend, Tauri
IPC contracts, HITL approval tokens, SQLite audit/rollback store, and agent state
machine. OS-specific work lives behind `src-tauri/src/platform/` and `cfg(target_os)`
modules.

```mermaid
flowchart LR
    UI["Frontend capability-driven UI"] <-->|"Tauri IPC"| Core["Rust Core"]
    Core --> Proc["/proc /sys XDG parsers"]
    Core --> Keyring["Secret Service AES-256-GCM"]
    Core --> HelperClient["Typed helper client"]
    HelperClient -->|"system D-Bus"| Helper["com.aegispc.Helper1"]
    Helper --> Polkit["polkit auth_admin_keep"]
    Helper --> Bins["Fixed absolute binaries"]
```

Linux rules:

- The WebKitGTK GUI always runs as the desktop user. It never relaunches as root.
- Privileged work uses only four typed D-Bus methods: `ReadDmiMemory`,
  `SetPowerProfile`, `ControlService`, and `FlushDns`. There is no generic command RPC.
- The helper re-checks caller UID, rejects UID 0, checks polkit, re-validates
  arguments, and executes fixed absolute binaries with a cleared environment and a
  20 second timeout.
- Blocking `zbus` calls run through `platform::dbus_blocking` on a plain OS thread so
  they never nest inside Tokio runtimes.
- Credentials fail closed when Secret Service is unavailable.
- Missing helper, polkit policy, tray/AppIndicator, or optional sensors degrade
  capabilities instead of aborting read-only monitoring.
- User-level diagnostic binaries resolve from fixed `/usr/bin` and `/bin` paths when
  those files exist.

See `docs/linux-support-plan.md` and `docs/linux-user-runbook.md` for the full Linux
roadmap and operator runbook.
