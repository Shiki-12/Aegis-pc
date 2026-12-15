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
