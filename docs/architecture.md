# Arsitektur Sistem & Agent State Machine — AegisPC

> **Status:** Placeholder — siap dilengkapi seiring implementasi.

## 1. Gambaran Umum Arsitektur

```mermaid
flowchart LR
    UI["Frontend (React 19 + TS + Tailwind)"] <-->|"Tauri IPC Commands & Events"| Core["Rust Core Engine (Tauri v2)"]
    Core --> Daemon["Native Daemon (sysinfo + Win32 EventLog)"]
    Core --> Agent["Agent State Machine + Gemini HTTPS Client"]
    Agent --> Tier1["Tier 1: Read-Only Tools"]
    Agent --> Tier2["Tier 2: Gated Mutating Tools (approval_token)"]
    Tier2 --> Denylist["System Process Denylist"]
    Core --> DB[("SQLite Local (%APPDATA%\\AegisPC\\aegis.db)")]
```

## 2. Agent State Machine

```mermaid
stateDiagram-v2
    [*] --> IDLE
    IDLE --> DIAGNOSING: Anomaly / User Trigger
    DIAGNOSING --> PLANNING: Tier-1 Telemetry Collected
    PLANNING --> AWAITING_APPROVAL: Mutating Plan Proposed
    PLANNING --> IDLE: Read-Only / No Action Needed
    AWAITING_APPROVAL --> EXECUTING: User Grants approval_token
    AWAITING_APPROVAL --> IDLE: User Rejects
    EXECUTING --> VERIFYING: Snapshot Saved & Tool Executed
    VERIFYING --> IDLE: Health Verified
    VERIFYING --> ROLLED_BACK: Verification Failed
    ROLLED_BACK --> IDLE: Snapshot Restored
```
