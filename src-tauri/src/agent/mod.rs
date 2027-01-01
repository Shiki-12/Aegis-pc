//! Autonomous AI Agent Orchestrator & Enforceable HITL Gate (`src-tauri/src/agent/mod.rs`).
//! Implements the 6-stage PRD lifecycle & 10-State Machine:
//! `MONITORING -> TRIGGERED -> DIAGNOSING -> PLANNING -> AWAITING_HUMAN_APPROVAL ->
//!  SNAPSHOTTING -> EXECUTING -> VERIFYING -> COMPLETED / ROLLED_BACK`.
//!
//! Security guarantee: No Tier-2 mutating tool can execute without a valid, active,
//! single-use UUID `approval_token` bound to `(plan_id, selected_item_ids)`.

pub mod attachments;
pub mod chat;
pub mod client;
pub mod tool_registry;

use crate::daemon::TelemetryState;
use crate::db::{DbState, NewRollbackSession};
use crate::fleet::{FleetRole, FleetState};
use crate::i18n::{active_lang, tr, tr_owned, Lang};
use crate::monitor::MonitorState;
use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::sanitize_user_path;
use crate::tools::simulation::build_scenario_bundle;
use crate::tools::tier2_mutating::create_windows_restore_point_impl;
use chrono::{DateTime, Local, Utc};
use client::{
    parse_action_plan_json, parse_llm_turn, resolve_ai_config, send_chat_completion,
    LlmTurnOutput, DEFAULT_AI_ENDPOINT, DEFAULT_AI_MODEL,
};
use reqwest::Client;
use ring::digest::{digest, SHA256};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};
use tool_registry::{
    build_tier1_tool_schemas, execute_approved_tier2_tool, execute_tier1_tool,
    validate_proposed_plan_item, PlanItemDto,
};
use uuid::Uuid;

pub const EVENT_AGENT_STATE: &str = "aegis://agent-state";
pub const EVENT_AGENT_TRACE: &str = "aegis://agent-trace";
const MAX_TRACE_EVENTS: usize = 120;
const APPROVAL_TOKEN_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentState {
    Monitoring,
    Triggered,
    Diagnosing,
    Planning,
    AwaitingHumanApproval,
    Snapshotting,
    Executing,
    Verifying,
    Completed,
    RolledBack,
}

pub struct AgentEngine {
    pub state: AgentState,
    pub endpoint: String,
    pub model: String,
    pub initialized_at: DateTime<Utc>,
    pub http_client: Client,
}

impl Default for AgentEngine {
    fn default() -> Self {
        let endpoint = DEFAULT_AI_ENDPOINT.to_string();
        let model = DEFAULT_AI_MODEL.to_string();

        Self {
            state: AgentState::Monitoring,
            endpoint,
            model,
            initialized_at: Utc::now(),
            http_client: Client::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BeforeAfterComparisonDto {
    pub ram_before_percent: i32,
    pub ram_after_percent: i32,
    pub ram_saved_gb: f64,
    pub disk_before_free_gb: f64,
    pub disk_after_free_gb: f64,
    pub disk_saved_gb: f64,
    pub health_before: i32,
    pub health_after: i32,
    pub verification_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionPlanDto {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario_id: Option<String>,
    pub created_at: String,
    pub trigger_title: String,
    pub plain_summary: String,
    pub root_cause: String,
    pub total_estimated_savings: String,
    pub auto_snapshot_ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_token: Option<String>,
    pub items: Vec<PlanItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_after: Option<BeforeAfterComparisonDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraceEventDto {
    pub id: String,
    pub timestamp: String,
    pub phase: String,
    pub state: AgentState,
    pub thought: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_args_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_output_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// `"INFO" | "RUNNING" | "SUCCESS" | "GATE" | "WARNING" | "ROLLED_BACK"`
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSessionSnapshot {
    pub state: AgentState,
    pub is_simulation: bool,
    pub active_plan: Option<ActionPlanDto>,
    pub trace_events: Vec<TraceEventDto>,
    pub last_error: Option<String>,
}

/// Enforceable single-use HITL token store.
/// Tokens are bound to `(plan_id, selected_item_ids)` and consumed immediately upon execution/rejection.
#[derive(Debug, Default)]
pub struct ApprovalTokenStore {
    active_token: Option<IssuedApproval>,
}

#[derive(Debug, Clone)]
struct IssuedApproval {
    token: String,
    plan_id: String,
    allowed_item_ids: HashSet<String>,
    expires_at: Instant,
}

impl ApprovalTokenStore {
    pub fn issue(&mut self, plan_id: &str, selected_item_ids: &[String]) -> Result<String, String> {
        if plan_id.trim().is_empty() || selected_item_ids.is_empty() {
            return Err("Cannot issue HITL approval token without plan_id and selected items.".to_string());
        }
        let token = Uuid::new_v4().to_string();
        self.active_token = Some(IssuedApproval {
            token: token.clone(),
            plan_id: plan_id.to_string(),
            allowed_item_ids: selected_item_ids.iter().cloned().collect(),
            expires_at: Instant::now() + APPROVAL_TOKEN_TTL,
        });
        Ok(token)
    }

    pub fn verify_and_authorize(
        &self,
        provided_token: &str,
        plan_id: &str,
        item_id: &str,
    ) -> Result<(), String> {
        if provided_token.trim().is_empty() {
            return Err("HITL SECURITY BLOCK: Missing approval_token.".to_string());
        }
        let Some(ref active) = self.active_token else {
            return Err("HITL SECURITY BLOCK: No active approval_token exists.".to_string());
        };
        if Instant::now() > active.expires_at {
            return Err("HITL SECURITY BLOCK: Invalid or expired approval_token.".to_string());
        }
        if !constant_time_eq::constant_time_eq(active.token.as_bytes(), provided_token.as_bytes()) {
            return Err("HITL SECURITY BLOCK: Invalid or expired approval_token.".to_string());
        }
        if active.plan_id != plan_id {
            return Err("HITL SECURITY BLOCK: Token does not match target plan_id.".to_string());
        }
        if !active.allowed_item_ids.contains(item_id) {
            return Err(format!(
                "HITL SECURITY BLOCK: Item '{item_id}' was not approved by user."
            ));
        }
        Ok(())
    }

    pub fn revoke(&mut self) {
        self.active_token = None;
    }

    #[cfg(test)]
    pub fn force_expire_for_test(&mut self) {
        if let Some(active) = self.active_token.as_mut() {
            active.expires_at = Instant::now() - Duration::from_secs(1);
        }
    }
}

#[derive(Debug, Clone)]
struct SimulationRunMeta {
    ram_delta_pct: i32,
    disk_delta_gb: f64,
}

#[derive(Default)]
struct AgentInner {
    state: AgentState,
    is_simulation: bool,
    sim_meta: Option<SimulationRunMeta>,
    active_plan: Option<ActionPlanDto>,
    trace_events: Vec<TraceEventDto>,
    token_store: ApprovalTokenStore,
    last_error: Option<String>,
    run_seq: u64,
}

impl Default for AgentState {
    fn default() -> Self {
        Self::Monitoring
    }
}

#[derive(Clone, Default)]
pub struct AgentStateStore {
    inner: Arc<Mutex<AgentInner>>,
}

impl AgentStateStore {
    pub fn snapshot(&self) -> AgentSessionSnapshot {
        let Ok(guard) = self.inner.lock() else {
            return AgentSessionSnapshot {
                state: AgentState::Monitoring,
                is_simulation: false,
                active_plan: None,
                trace_events: Vec::new(),
                last_error: None,
            };
        };
        AgentSessionSnapshot {
            state: guard.state,
            is_simulation: guard.is_simulation,
            active_plan: guard.active_plan.clone(),
            trace_events: guard.trace_events.clone(),
            last_error: guard.last_error.clone(),
        }
    }

    fn set_state(&self, app: &AppHandle, next: AgentState) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.state = next;
        }
        let _ = app.emit(EVENT_AGENT_STATE, next);
    }

    fn push_trace(
        &self,
        app: &AppHandle,
        phase: &str,
        state: AgentState,
        thought: String,
        tool_name: Option<String>,
        tool_tier: Option<&str>,
        tool_args_summary: Option<String>,
        tool_output_summary: Option<String>,
        duration_ms: Option<u64>,
        status: &str,
    ) {
        let ev = TraceEventDto {
            id: format!("tr-{}", &Uuid::new_v4().simple().to_string()[..10]),
            timestamp: Local::now().format("%H:%M:%S").to_string(),
            phase: phase.to_string(),
            state,
            thought: sanitize_user_path(&thought),
            tool_name,
            tool_tier: tool_tier.map(|s| s.to_string()),
            tool_args_summary: tool_args_summary.map(|s| sanitize_user_path(&s)),
            tool_output_summary: tool_output_summary.map(|s| sanitize_user_path(&s)),
            duration_ms,
            status: status.to_string(),
        };
        if let Ok(mut guard) = self.inner.lock() {
            guard.trace_events.insert(0, ev.clone());
            if guard.trace_events.len() > MAX_TRACE_EVENTS {
                guard.trace_events.truncate(MAX_TRACE_EVENTS);
            }
        }
        let _ = app.emit(EVENT_AGENT_TRACE, ev);
    }

    fn is_run_current(&self, seq: u64) -> bool {
        self.inner
            .lock()
            .map(|g| g.run_seq == seq)
            .unwrap_or(false)
    }
}

pub(crate) fn sha256_hex(input: &str) -> String {
    let d = digest(&SHA256, input.as_bytes());
    let mut s = String::with_capacity(64);
    for b in d.as_ref() {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn build_system_prompt(is_fleet_server: bool) -> String {
    let lang_instruction = match active_lang() {
        Lang::En => "Write ALL human-readable fields (`triggerTitle`, `plainSummary`, `rootCause`, `totalEstimatedSavings`, `title`, `whyRecommended`, `estimatedImpact`, `reversibilityLabel`) in clear American English (`en-US`), avoiding jargon.",
        Lang::Id => "Tulis SELURUH teks bahasa awam (`triggerTitle`, `plainSummary`, `rootCause`, `totalEstimatedSavings`, `title`, `whyRecommended`, `estimatedImpact`, `reversibilityLabel`) dalam Bahasa Indonesia yang natural dan mudah dipahami (pertahankan istilah teknis umum seperti CPU, RAM, GPU, Disk, Cache, Startup, Driver, Winget, DNS, Rollback).",
    };

    let fleet_note = if is_fleet_server {
        "\n- **Fleet Health / Multi-PC (Fleet Server active):** Call `get_fleet_summary` to compare specs, CPU/RAM/bandwidth, and watchlist flags across all client PCs, then recommend targeted `fleet_dispatch_action` items (`{ \"targetNodeId\": \"...\", \"actionType\": \"focus_boost\" | \"flush_dns\" | \"clean_temp\" | \"terminate_app\", \"processName\"?: \"...\", \"reason\": \"...\" }`)."
    } else {
        ""
    };

    #[cfg(not(target_os = "windows"))]
    {
        let caps = crate::platform::collect_platform_capabilities();
        let helper_note = if caps.system_services || caps.power_profile_mutations {
            "The polkit-gated `com.aegispc.Helper1` privileged helper is installed."
        } else {
            "The `com.aegispc.Helper1` privileged helper is not installed; only user-owned actions are currently available."
        };
        let mut tier2_lines = vec![
            "- `clean_temp_cache`: `{\"targets\": [\"user_temp\"|\"browser_cache\"|\"shader_cache\"|\"thumbnail_cache\"|\"recycle_bin\"]}` (LOW)",
            "- `terminate_user_process`: `{\"processName\": \"firefox\", \"pid\"?: 1234}` (MEDIUM)",
            "- `disable_startup_item`: `{\"itemId\": \"id_from_startup_audit\"}` (MEDIUM)",
        ];
        if caps.power_profile_mutations {
            tier2_lines.push("- `set_power_profile`: `{\"mode\": \"PowerSaver\"|\"Balanced\"|\"HighPerformance\"}` (LOW)");
            tier2_lines.push("- `flush_network_and_dns`: `{}` (LOW)");
        }
        let tier2_list = tier2_lines.join("\n   ");

        return format!(
            "You are **Aegis**, the Autonomous Linux Diagnostic & Remediation AI Agent built into **AegisPC** — NOT a chatbot.
Act like a calm, sharp Senior Linux Systems Engineer who translates real evidence into plain language and proposes safe Human-in-the-Loop Action Plans.

### Native Read-Only Diagnostic Tools
- **Fast telemetry & state:** `get_system_telemetry`, `get_hardware_profile`, `list_top_processes`, `get_network_hogs`, `get_thermal_and_power`.
- **Deep native inspection:** `read_windows_event_logs` (native systemd journal/coredumps), `audit_startup_items` (XDG autostart), `scan_reclaimable_cache` (XDG cache/Trash), `inspect_safe_folders`, `check_driver_health`, `check_winget_packages` (read-only DNF/APT/pacman/zypper/Flatpak updates).{fleet_note}
- **Privilege model:** {helper_note} There is NO generic root shell RPC and NO PowerShell on Linux.

### Rules
1. NEVER invent metrics, file names, crash codes, or package updates. Always gather real evidence with Tier-1 tools first.
2. NEVER access secret files (`.env`, `.ssh`, cookies, credentials).
3. NEVER propose terminating protected Linux system processes (`systemd`, `systemd-journald`, `dbus-daemon`, `polkitd`, `NetworkManager`, `sshd`, `kwin_wayland`, `gnome-shell`, `plasmashell`).
4. Only propose currently supported native Tier-2 tools:
   {tier2_list}
5. {lang_instruction}
6. Respond with ONLY a JSON object matching this schema (no extra chatty prose outside JSON):
{{
  \"triggerTitle\": \"short title\",
  \"plainSummary\": \"1-2 plain sentences explaining what happened\",
  \"rootCause\": \"concrete cause backed by correlated tool evidence\",
  \"totalEstimatedSavings\": \"e.g. +1.2 GB RAM • +2.0 GB Disk\",
  \"items\": [
    {{
      \"title\": \"plain action title\",
      \"whyRecommended\": \"why this helps based on evidence\",
      \"riskLevel\": \"LOW\" | \"MEDIUM\" | \"HIGH\",
      \"estimatedImpact\": \"short impact badge\",
      \"toolName\": \"exact_whitelisted_tool_name\",
      \"toolArgs\": {{}}
    }}
  ]
}}"
        );
    }

    #[cfg(target_os = "windows")]
    format!(
        "You are **Aegis**, the Autonomous Windows Diagnostic & Remediation AI Agent built into **AegisPC** — NOT a chatbot.
Act like a calm, sharp Senior Windows Systems Engineer who translates real evidence into plain language and proposes safe Human-in-the-Loop Action Plans.

### Hybrid Tool Harness Strategy (Use fast native tools first, `run_readonly_pwsh` for deep inspection!)
- **Fast native tools (<10ms):** `get_system_telemetry` (CPU/RAM/Disk/Health/Thermal/Power), `get_hardware_profile`, `list_top_processes`, `get_network_hogs`.
- **Deep read-only PowerShell (`run_readonly_pwsh`):** Guarded by Rust static validator + native PowerShell AST parser. Always pipe through `Select-Object -First 20` and `ConvertTo-Json -Depth 3 -Compress` for compact output:
  - *Process Forensics:* `Get-CimInstance Win32_Process -Filter \"Name='...'\" | Select-Object ProcessId,ParentProcessId,ExecutablePath,CommandLine | ConvertTo-Json -Compress` & `Get-AuthenticodeSignature '<path>' | Select-Object Status,SignerCertificate`
  - *Port / Socket:* `Get-NetTCPConnection -State Listen,Established | Select-Object -First 25 LocalPort,RemoteAddress,RemotePort,OwningProcess | ConvertTo-Json -Compress`
  - *Crash Logs:* `Get-WinEvent -FilterHashtable @{{LogName='Application';Level=1,2}} -MaxEvents 15 | Select-Object TimeCreated,Id,ProviderName,Message | ConvertTo-Json -Compress`
  - *Installed / Outdated Apps:* `winget upgrade --include-unknown`{fleet_note}

### Rules
1. NEVER invent metrics, file names, signatures, or crash codes. Always gather real evidence with Tier-1 tools first.
2. NEVER mutate the system inside `run_readonly_pwsh`. NEVER access secret files (`.env`, `.ssh`, cookies, credentials).
3. NEVER propose terminating protected Windows system processes (`system`, `csrss.exe`, `wininit.exe`, `services.exe`, `lsass.exe`, `winlogon.exe`, `svchost.exe`, `explorer.exe`).
4. Prefer specific native Tier-2 tools first; use `run_pwsh_command` only for custom PowerShell fixes:
   - `clean_temp_cache`: `{{\"targets\": [\"user_temp\"|\"windows_temp\"|\"browser_cache\"|\"shader_cache\"|\"recycle_bin\"]}}` (LOW)
   - `terminate_user_process`: `{{\"processName\": \"app.exe\", \"pid\"?: 1234}}` (MEDIUM)
   - `disable_startup_item`: `{{\"itemId\": \"id_from_startup_audit\"}}` (MEDIUM)
   - `set_power_profile`: `{{\"mode\": \"PowerSaver\"|\"Balanced\"|\"HighPerformance\"}}` (LOW)
   - `winget_install_or_upgrade`: `{{\"packageId\": \"Vendor.App\"}}` (HIGH)
   - `winget_repair_package`: `{{\"packageId\": \"Vendor.App\"}}` (HIGH)
   - `flush_network_and_dns`: `{{}}` (LOW)
   - `run_safe_ram_trim`: `{{}}` (LOW)
   - `restart_problem_device`: `{{\"instanceId\": \"...\"}}` (HIGH)
   - `run_pwsh_command`: `{{\"script\": \"exact PowerShell fix\", \"description\": \"short plain summary\"}}` (MEDIUM/HIGH)
5. {lang_instruction}
6. Respond with ONLY a JSON object matching this schema (no extra chatty prose outside JSON):
{{
  \"triggerTitle\": \"short title\",
  \"plainSummary\": \"1-2 plain sentences explaining what happened\",
  \"rootCause\": \"concrete cause backed by correlated tool evidence\",
  \"totalEstimatedSavings\": \"e.g. +1.2 GB RAM • +2.0 GB Disk\",
  \"items\": [
    {{
      \"title\": \"plain action title\",
      \"whyRecommended\": \"why this helps based on evidence\",
      \"riskLevel\": \"LOW\" | \"MEDIUM\" | \"HIGH\",
      \"estimatedImpact\": \"short impact badge\",
      \"toolName\": \"exact_whitelisted_tool_name\",
      \"toolArgs\": {{}}
    }}
  ]
}}"
    )
}

#[tauri::command]
pub fn get_agent_session_state(store: State<'_, AgentStateStore>) -> AgentSessionSnapshot {
    store.snapshot()
}

#[tauri::command]
pub async fn start_agent_audit(
    app: AppHandle,
    store: State<'_, AgentStateStore>,
    telemetry: State<'_, TelemetryState>,
    monitor: State<'_, MonitorState>,
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    trigger: String,
    symptom_hint: Option<String>,
    use_simulation: bool,
) -> Result<AgentSessionSnapshot, String> {
    let run_seq = {
        let mut guard = store
            .inner
            .lock()
            .map_err(|e| format!("Agent state lock error: {e}"))?;
        guard.run_seq += 1;
        guard.token_store.revoke();
        guard.active_plan = None;
        guard.last_error = None;
        guard.is_simulation = use_simulation;
        guard.sim_meta = None;
        guard.state = AgentState::Triggered;
        guard.run_seq
    };

    let _ = app.emit(EVENT_AGENT_STATE, AgentState::Triggered);
    store.push_trace(
        &app,
        "2. TRIGGER",
        AgentState::Triggered,
        format!(
            "{}: {}",
            tr("Investigation triggered", "Investigasi dipicu"),
            trigger
        ),
        None,
        None,
        symptom_hint.clone(),
        None,
        None,
        "WARNING",
    );

    // -----------------------------------------------------------------------
    // Branch A: Safe Rust Simulation Mode (PRD 3 scenarios)
    // -----------------------------------------------------------------------
    if use_simulation {
        let bundle = build_scenario_bundle(symptom_hint.as_deref().or(Some(&trigger)));
        tokio::time::sleep(Duration::from_millis(240)).await;
        if !store.is_run_current(run_seq) {
            return Ok(store.snapshot());
        }

        store.set_state(&app, AgentState::Diagnosing);
        for step in &bundle.steps {
            store.push_trace(
                &app,
                "3. INVESTIGATE",
                AgentState::Diagnosing,
                step.thought.clone(),
                Some(step.tool_name.to_string()),
                Some("TIER_1"),
                Some(step.args_summary.to_string()),
                Some(step.output_summary.clone()),
                Some(step.duration_ms),
                "SUCCESS",
            );
            tokio::time::sleep(Duration::from_millis(180)).await;
            if !store.is_run_current(run_seq) {
                return Ok(store.snapshot());
            }
        }

        store.set_state(&app, AgentState::Planning);
        let plan_id = format!("plan-{}", &Uuid::new_v4().simple().to_string()[..10]);
        let plan = ActionPlanDto {
            id: plan_id.clone(),
            scenario_id: Some(bundle.scenario_id.to_string()),
            created_at: Local::now().format("%H:%M:%S").to_string(),
            trigger_title: bundle.trigger_title,
            plain_summary: bundle.plain_summary,
            root_cause: bundle.root_cause,
            total_estimated_savings: bundle.total_estimated_savings,
            auto_snapshot_ready: true,
            approval_token: None,
            items: bundle.items,
            before_after: None,
        };

        if let Ok(mut guard) = store.inner.lock() {
            if guard.run_seq == run_seq {
                guard.sim_meta = Some(SimulationRunMeta {
                    ram_delta_pct: bundle.simulated_ram_delta_pct,
                    disk_delta_gb: bundle.simulated_disk_delta_gb,
                });
                guard.active_plan = Some(plan.clone());
                guard.state = AgentState::AwaitingHumanApproval;
            }
        }
        let _ = app.emit(EVENT_AGENT_STATE, AgentState::AwaitingHumanApproval);
        store.push_trace(
            &app,
            "5. HITL GATE",
            AgentState::AwaitingHumanApproval,
            tr(
                "Simulation Action Plan ready. Execution locked awaiting your explicit approval.",
                "Action Plan simulasi siap. Eksekusi terkunci menunggu persetujuan eksplisit Anda.",
            )
            .to_string(),
            None,
            None,
            None,
            Some(format!("{} steps proposed", plan.items.len())),
            None,
            "GATE",
        );

        persist_plan_to_db(db.inner(), &plan, "AWAITING_HUMAN_APPROVAL");
        return Ok(store.snapshot());
    }

    // -----------------------------------------------------------------------
    // Branch B: Real Multi-Step Autonomous AI Orchestrator (OpenAI Tool Calling)
    // -----------------------------------------------------------------------
    let (cfg, source) = resolve_ai_config();
    if source == "unconfigured" {
        let msg = tr(
            "Offline / AI Analysis Paused — AI backend not configured. Configure the Aegis Cloud URL, or enable Custom Provider in Settings.",
            "Offline / Analisis AI Dijeda — Backend AI belum diatur. Atur URL Aegis Cloud, atau aktifkan Custom Provider di Pengaturan.",
        )
        .to_string();
        if let Ok(mut guard) = store.inner.lock() {
            guard.last_error = Some(msg.clone());
            guard.state = AgentState::Monitoring;
        }
        let _ = app.emit(EVENT_AGENT_STATE, AgentState::Monitoring);
        store.push_trace(
            &app,
            "AI Config Guard",
            AgentState::Monitoring,
            msg.clone(),
            None,
            None,
            None,
            None,
            None,
            "WARNING",
        );
        return Err(msg);
    }

    let is_fleet_server = fleet.snapshot().role == FleetRole::Server;
    let tool_schemas = build_tier1_tool_schemas(is_fleet_server);
    let system_prompt = build_system_prompt(is_fleet_server);

    let user_request = match symptom_hint {
        Some(ref hint) if !hint.trim().is_empty() => format!(
            "Trigger: {trigger}\nContext / Symptom Hint: {}\nPlease diagnose using Tier-1 tools first, then produce the structured JSON Action Plan.",
            sanitize_user_path(hint)
        ),
        _ => format!(
            "Trigger: {trigger}\nPlease run a thorough Windows diagnostic using Tier-1 tools first, then produce the structured JSON Action Plan."
        ),
    };

    let mut messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": user_request }),
    ];

    store.set_state(&app, AgentState::Diagnosing);
    let max_iters = cfg.max_tool_iterations.clamp(1, 6);
    let mut final_raw_content = String::new();

    for iter in 0..max_iters {
        if !store.is_run_current(run_seq) {
            return Ok(store.snapshot());
        }

        let turn_start = Instant::now();
        let resp = match send_chat_completion(&cfg, source, &messages, Some(&tool_schemas)).await {
            Ok(v) => v,
            Err(err) => {
                let graceful = format!(
                    "{}: {err}",
                    tr(
                        "Offline / AI Analysis Paused",
                        "Offline / Analisis AI Dijeda",
                    )
                );
                if let Ok(mut guard) = store.inner.lock() {
                    guard.last_error = Some(graceful.clone());
                    guard.state = AgentState::Monitoring;
                }
                let _ = app.emit(EVENT_AGENT_STATE, AgentState::Monitoring);
                store.push_trace(
                    &app,
                    "AI Error",
                    AgentState::Monitoring,
                    graceful.clone(),
                    None,
                    None,
                    None,
                    None,
                    Some(turn_start.elapsed().as_millis() as u64),
                    "WARNING",
                );
                return Err(graceful);
            }
        };

        let parsed_turn = parse_llm_turn(&resp).map_err(|e| {
            store.set_state(&app, AgentState::Monitoring);
            e
        })?;

        match parsed_turn {
            LlmTurnOutput::ToolCalls {
                assistant_content,
                raw_tool_calls,
                calls,
            } => {
                let mut assistant_msg = json!({
                    "role": "assistant",
                    "tool_calls": raw_tool_calls,
                });
                if let Some(txt) = assistant_content {
                    assistant_msg["content"] = Value::String(txt);
                }
                messages.push(assistant_msg);

                for call in calls {
                    if !store.is_run_current(run_seq) {
                        return Ok(store.snapshot());
                    }
                    let tool_start = Instant::now();
                    let t_name = call.name.clone();
                    let t_args = call.arguments.clone();
                    let tel_cloned = telemetry.inner().clone();
                    let mon_cloned = monitor.inner().clone();
                    let flt_cloned = fleet.inner().clone();
                    let (tool_payload, tool_summary) = tokio::task::spawn_blocking(move || {
                        execute_tier1_tool(&t_name, &t_args, &tel_cloned, &mon_cloned, &flt_cloned)
                    })
                    .await
                    .unwrap_or_else(|e| (json!({ "error": e.to_string() }).to_string(), e.to_string()));

                    let elapsed_ms = tool_start.elapsed().as_millis() as u64;
                    store.push_trace(
                        &app,
                        "3. INVESTIGATE",
                        AgentState::Diagnosing,
                        tr_owned(
                            format!("Step {}: called {}", iter + 1, call.name),
                            format!("Langkah {}: memanggil {}", iter + 1, call.name),
                        ),
                        Some(call.name.clone()),
                        Some("TIER_1"),
                        Some(call.arguments.to_string()),
                        Some(tool_summary.clone()),
                        Some(elapsed_ms),
                        "SUCCESS",
                    );

                    let _ = db.inner().insert_audit_log(
                        "AI_AGENT",
                        &call.name,
                        "TIER_1",
                        &call.arguments.to_string(),
                        &tool_summary,
                        true,
                        elapsed_ms as i64,
                    );

                    messages.push(json!({
                        "role": "tool",
                        "tool_call_id": call.id,
                        "content": tool_payload,
                    }));
                }
            }
            LlmTurnOutput::FinalContent { content } => {
                final_raw_content = content;
                break;
            }
        }
    }

    store.set_state(&app, AgentState::Planning);

    // Auto-repair / synthesis retry: if content was empty, prose-only, or invalid JSON,
    // ask the model once more (with tools disabled) to emit ONLY the strict Action Plan JSON.
    let raw_plan = match parse_action_plan_json(&final_raw_content) {
        Ok(plan) if !plan.items.is_empty() => plan,
        first_res => {
            if !final_raw_content.trim().is_empty() {
                messages.push(json!({
                    "role": "assistant",
                    "content": final_raw_content,
                }));
            }
            messages.push(json!({
                "role": "user",
                "content": "Now output ONLY ONE valid JSON Action Plan object (no prose, no markdown explanation, no tool calls) strictly using the schema {\"triggerTitle\":\"...\",\"plainSummary\":\"...\",\"rootCause\":\"...\",\"totalEstimatedSavings\":\"...\",\"items\":[{\"title\":\"...\",\"whyRecommended\":\"...\",\"riskLevel\":\"LOW\",\"estimatedImpact\":\"...\",\"toolName\":\"clean_temp_cache|run_safe_ram_trim|set_power_profile|flush_network_and_dns|disable_startup_item|terminate_user_process|winget_install_or_upgrade|winget_repair_package|restart_problem_device\",\"toolArgs\":{}}]} based on all tool outputs gathered above."
            }));
            store.push_trace(
                &app,
                "4. SYNTHESIZE",
                AgentState::Planning,
                tr(
                    "Formatting diagnosis into structured JSON Action Plan...",
                    "Memformat hasil diagnosis ke JSON Action Plan terstruktur...",
                )
                .to_string(),
                None,
                None,
                None,
                None,
                None,
                "INFO",
            );

            let retry_resp = send_chat_completion(&cfg, source, &messages, None).await?;
            let retry_text = match parse_llm_turn(&retry_resp)? {
                LlmTurnOutput::FinalContent { content } => content,
                LlmTurnOutput::ToolCalls {
                    assistant_content, ..
                } => assistant_content.unwrap_or_default(),
            };

            match parse_action_plan_json(&retry_text) {
                Ok(plan) => plan,
                Err(err) => {
                    let preview_src = if !retry_text.trim().is_empty() {
                        retry_text.trim()
                    } else {
                        final_raw_content.trim()
                    };
                    let preview: String = sanitize_user_path(preview_src).chars().take(240).collect();
                    let detail = first_res.err().unwrap_or_else(|| err.clone());
                    store.set_state(&app, AgentState::Monitoring);
                    store.push_trace(
                        &app,
                        "4. SYNTHESIZE",
                        AgentState::Monitoring,
                        format!("Invalid Action Plan JSON: {err}"),
                        None,
                        None,
                        None,
                        if preview.is_empty() {
                            Some(detail)
                        } else {
                            Some(format!("Raw preview: {preview}"))
                        },
                        None,
                        "WARNING",
                    );
                    return Err(err);
                }
            }
        }
    };

    let mut validated_items = Vec::new();
    for (idx, item) in raw_plan.items.into_iter().enumerate() {
        match validate_proposed_plan_item(idx, item, is_fleet_server) {
            Ok(valid) => validated_items.push(valid),
            Err(reason) => {
                store.push_trace(
                    &app,
                    "Security Filter",
                    AgentState::Planning,
                    reason,
                    None,
                    None,
                    None,
                    None,
                    None,
                    "WARNING",
                );
            }
        }
    }

    if validated_items.is_empty() {
        let msg = tr(
            "No safe whitelisted actions remained after security validation.",
            "Tidak ada tindakan aman yang lolos validasi keamanan.",
        )
        .to_string();
        store.set_state(&app, AgentState::Monitoring);
        store.push_trace(
            &app,
            "4. SYNTHESIZE",
            AgentState::Monitoring,
            msg.clone(),
            None,
            None,
            None,
            None,
            None,
            "WARNING",
        );
        return Err(msg);
    }

    let plan_id = format!("plan-{}", &Uuid::new_v4().simple().to_string()[..10]);
    let plan = ActionPlanDto {
        id: plan_id.clone(),
        scenario_id: None,
        created_at: Local::now().format("%H:%M:%S").to_string(),
        trigger_title: sanitize_user_path(
            raw_plan
                .trigger_title
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(&trigger),
        ),
        plain_summary: sanitize_user_path(&raw_plan.plain_summary),
        root_cause: sanitize_user_path(&raw_plan.root_cause),
        total_estimated_savings: sanitize_user_path(&raw_plan.total_estimated_savings),
        auto_snapshot_ready: true,
        approval_token: None,
        items: validated_items,
        before_after: None,
    };

    if let Ok(mut guard) = store.inner.lock() {
        if guard.run_seq == run_seq {
            guard.active_plan = Some(plan.clone());
            guard.state = AgentState::AwaitingHumanApproval;
        }
    }
    let _ = app.emit(EVENT_AGENT_STATE, AgentState::AwaitingHumanApproval);
    store.push_trace(
        &app,
        "5. HITL GATE",
        AgentState::AwaitingHumanApproval,
        tr(
            "Action Plan validated against whitelist & denylist. Execution LOCKED awaiting your approval.",
            "Action Plan lolos validasi whitelist & denylist. Eksekusi TERKUNCI menunggu persetujuan Anda.",
        )
        .to_string(),
        None,
        None,
        None,
        Some(format!("{} safe steps ready", plan.items.len())),
        None,
        "GATE",
    );

    persist_plan_to_db(db.inner(), &plan, "AWAITING_HUMAN_APPROVAL");
    Ok(store.snapshot())
}

#[tauri::command]
pub async fn approve_and_execute_plan(
    app: AppHandle,
    store: State<'_, AgentStateStore>,
    telemetry: State<'_, TelemetryState>,
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    plan_id: String,
    selected_item_ids: Vec<String>,
) -> Result<AgentSessionSnapshot, String> {
    if selected_item_ids.is_empty() {
        return Err(tr(
            "Select at least one action before approving.",
            "Pilih minimal satu tindakan sebelum menyetujui.",
        )
        .to_string());
    }

    // Issue single-use HITL approval token ONLY here!
    let (approval_token, mut plan, is_sim, sim_meta) = {
        let mut guard = store
            .inner
            .lock()
            .map_err(|e| format!("Agent state lock error: {e}"))?;
        if guard.state != AgentState::AwaitingHumanApproval {
            return Err("HITL gate is not in AWAITING_HUMAN_APPROVAL state.".to_string());
        }
        let Some(p) = guard.active_plan.clone() else {
            return Err("No active Action Plan available.".to_string());
        };
        if p.id != plan_id {
            return Err("Target plan_id does not match active Action Plan.".to_string());
        }
        db.inner().claim_action_plan_for_execution(&plan_id)?;
        let tok = guard.token_store.issue(&plan_id, &selected_item_ids)?;
        guard.state = AgentState::Snapshotting;
        (tok, p, guard.is_simulation, guard.sim_meta.clone())
    };

    plan.approval_token = Some(approval_token.clone());
    let _ = db
        .inner()
        .update_action_plan_status(&plan_id, "EXECUTING", Some(&sha256_hex(&approval_token)));

    // 1. SNAPSHOTTING
    let _ = app.emit(EVENT_AGENT_STATE, AgentState::Snapshotting);
    let tel_before = telemetry.inner().get_latest();
    let has_high_risk = plan
        .items
        .iter()
        .any(|i| selected_item_ids.contains(&i.id) && i.risk_level == "HIGH");

    let mut restore_point_name: Option<String> = None;
    if !is_sim && has_high_risk && is_current_process_elevated() {
        let db_rp = db.inner().clone();
        let desc = format!("AegisPC AI Plan {plan_id}");
        if let Ok(Ok(rp_msg)) = tokio::task::spawn_blocking(move || {
            create_windows_restore_point_impl(&db_rp, &desc)
        })
        .await
        {
            restore_point_name = Some(rp_msg);
        }
    }

    store.push_trace(
        &app,
        "6. SNAPSHOTTING",
        AgentState::Snapshotting,
        tr_owned(
            format!(
                "Baseline captured (RAM {}%, Disk C: {:.1} GB free). Single-use HITL token issued.",
                tel_before.ram_percent, tel_before.disk_free_gb
            ),
            format!(
                "Baseline direkam (RAM {}%, Disk C: {:.1} GB bebas). Token HITL sekali-pakai diterbitkan.",
                tel_before.ram_percent, tel_before.disk_free_gb
            ),
        ),
        None,
        None,
        None,
        restore_point_name.clone(),
        None,
        "INFO",
    );

    // 2. EXECUTING
    store.set_state(&app, AgentState::Executing);
    let mut done_count = 0usize;
    for item in &mut plan.items {
        if !selected_item_ids.contains(&item.id) {
            item.selected = false;
            item.status = "SKIPPED".to_string();
            let _ = db.inner().update_plan_item_status(&item.id, "SKIPPED");
            continue;
        }
        item.selected = true;

        // Enforce HITL token check at the exact Rust boundary before EVERY Tier-2 execution
        let auth_res = store
            .inner
            .lock()
            .map_err(|e| format!("Lock error: {e}"))
            .and_then(|g| g.token_store.verify_and_authorize(&approval_token, &plan_id, &item.id));
        if let Err(block_msg) = auth_res {
            item.status = "FAILED".to_string();
            store.push_trace(
                &app,
                "HITL BLOCK",
                AgentState::Executing,
                block_msg.clone(),
                Some(item.tool_name.clone()),
                Some("TIER_2"),
                None,
                None,
                None,
                "WARNING",
            );
            continue;
        }

        item.status = "EXECUTING".to_string();
        let step_start = Instant::now();
        let exec_res = if is_sim {
            tokio::time::sleep(Duration::from_millis(220)).await;
            Ok(tr_owned(
                format!("[Simulation] Executed '{}' safely (dry run).", item.tool_name),
                format!("[Simulasi] '{}' dijalankan secara aman (dry run).", item.tool_name),
            ))
        } else {
            let item_cloned = item.clone();
            let db_cloned = db.inner().clone();
            let flt_cloned = fleet.inner().clone();
            tokio::task::spawn_blocking(move || {
                execute_approved_tier2_tool(&item_cloned, &db_cloned, &flt_cloned)
            })
            .await
            .map_err(|e| format!("Execution task failed: {e}"))
            .and_then(|r| r)
        };

        let ms = step_start.elapsed().as_millis() as u64;
        match exec_res {
            Ok(msg) => {
                item.status = "DONE".to_string();
                done_count += 1;
                let _ = db.inner().update_plan_item_status(&item.id, "DONE");
                let _ = db.inner().insert_audit_log(
                    if is_sim { "SIMULATION" } else { "HITL_APPROVED" },
                    &item.tool_name,
                    "TIER_2",
                    &item.tool_args.to_string(),
                    &msg,
                    true,
                    ms as i64,
                );
                store.push_trace(
                    &app,
                    "6. EXECUTING",
                    AgentState::Executing,
                    item.title.clone(),
                    Some(item.tool_name.clone()),
                    Some("TIER_2"),
                    Some(item.tool_args.to_string()),
                    Some(msg),
                    Some(ms),
                    "SUCCESS",
                );
            }
            Err(err) => {
                item.status = "FAILED".to_string();
                let _ = db.inner().update_plan_item_status(&item.id, "FAILED");
                let _ = db.inner().insert_audit_log(
                    if is_sim { "SIMULATION" } else { "HITL_APPROVED" },
                    &item.tool_name,
                    "TIER_2",
                    &item.tool_args.to_string(),
                    &err,
                    false,
                    ms as i64,
                );
                store.push_trace(
                    &app,
                    "6. EXECUTING",
                    AgentState::Executing,
                    format!("{} ({err})", item.title),
                    Some(item.tool_name.clone()),
                    Some("TIER_2"),
                    Some(item.tool_args.to_string()),
                    Some(err),
                    Some(ms),
                    "WARNING",
                );
            }
        }
    }

    // 3. VERIFYING (Before vs After real re-sample after 1.2s)
    store.set_state(&app, AgentState::Verifying);
    tokio::time::sleep(Duration::from_millis(if is_sim { 400 } else { 1200 })).await;
    let tel_after = telemetry.inner().get_latest();

    let (ram_after_pct, disk_after_gb, health_after) = if is_sim {
        let meta = sim_meta.unwrap_or(SimulationRunMeta {
            ram_delta_pct: -12,
            disk_delta_gb: 1.8,
        });
        let r_after = (i32::from(tel_before.ram_percent) + meta.ram_delta_pct).clamp(15, 99);
        let d_after = ((tel_before.disk_free_gb + meta.disk_delta_gb) * 10.0).round() / 10.0;
        let h_after = (i32::from(tel_before.health_score) + 14).clamp(0, 100);
        (r_after, d_after, h_after)
    } else {
        (
            i32::from(tel_after.ram_percent),
            tel_after.disk_free_gb,
            i32::from(tel_after.health_score),
        )
    };

    let ram_saved_gb = ((((i32::from(tel_before.ram_percent) - ram_after_pct) as f64) / 100.0)
        * tel_before.ram_total_gb
        * 100.0)
        .round()
        / 100.0;
    let disk_saved_gb = ((disk_after_gb - tel_before.disk_free_gb) * 100.0).round() / 100.0;

    let verification_note = if is_sim {
        tr_owned(
            format!("Dry-run complete: {done_count} simulated actions verified cleanly."),
            format!("Simulasi selesai: {done_count} langkah terverifikasi aman."),
        )
    } else {
        tr_owned(
            format!("Verified live telemetry after {done_count} approved actions."),
            format!("Telemetri langsung terverifikasi setelah {done_count} tindakan disetujui."),
        )
    };

    plan.before_after = Some(BeforeAfterComparisonDto {
        ram_before_percent: i32::from(tel_before.ram_percent),
        ram_after_percent: ram_after_pct,
        ram_saved_gb: ram_saved_gb.max(0.0),
        disk_before_free_gb: tel_before.disk_free_gb,
        disk_after_free_gb: disk_after_gb,
        disk_saved_gb: disk_saved_gb.max(0.0),
        health_before: i32::from(tel_before.health_score),
        health_after,
        verification_note: verification_note.clone(),
    });

    // 4. COMPLETED & REVOKE ONE-TIME TOKEN
    let summary_ba = format!(
        "RAM {}% -> {}% | Disk C: {:.1} -> {:.1} GB | Health {} -> {}",
        tel_before.ram_percent,
        ram_after_pct,
        tel_before.disk_free_gb,
        disk_after_gb,
        tel_before.health_score,
        health_after
    );
    let _ = db.inner().insert_rollback_session(NewRollbackSession {
        trigger_title: plan.trigger_title.clone(),
        category: if is_sim { "ai_simulation" } else { "ai_agent" }.to_string(),
        summary_before_after: summary_ba,
        saved_ram_mb: (ram_saved_gb.max(0.0) * 1024.0),
        saved_disk_mb: (disk_saved_gb.max(0.0) * 1024.0),
        actions_count: done_count as i64,
        snapshot_payload_json: json!({ "planId": plan.id, "simulation": is_sim }).to_string(),
        restore_point_name,
        can_rollback: plan.items.iter().any(|i| i.selected && i.reversible && i.status == "DONE"),
    });
    let _ = db.inner().update_action_plan_status(&plan_id, "COMPLETED", None);

    if let Ok(mut guard) = store.inner.lock() {
        guard.token_store.revoke();
        guard.active_plan = Some(plan);
        guard.state = AgentState::Completed;
    }
    let _ = app.emit(EVENT_AGENT_STATE, AgentState::Completed);
    store.push_trace(
        &app,
        "6. VERIFYING",
        AgentState::Completed,
        verification_note,
        None,
        None,
        None,
        Some(tr("Single-use approval token revoked.", "Token persetujuan sekali-pakai hangus.").to_string()),
        None,
        "SUCCESS",
    );

    Ok(store.snapshot())
}

#[tauri::command]
pub fn reject_action_plan(
    app: AppHandle,
    store: State<'_, AgentStateStore>,
    db: State<'_, DbState>,
    plan_id: String,
) -> AgentSessionSnapshot {
    if let Ok(mut guard) = store.inner.lock() {
        guard.token_store.revoke();
        guard.active_plan = None;
        guard.sim_meta = None;
        guard.state = AgentState::Monitoring;
    }
    let _ = db.inner().update_action_plan_status(&plan_id, "REJECTED", None);
    let _ = db.inner().insert_audit_log(
        "USER",
        "reject_action_plan",
        "HITL",
        &plan_id,
        "Plan rejected by user; zero mutations executed.",
        true,
        0,
    );
    let _ = app.emit(EVENT_AGENT_STATE, AgentState::Monitoring);
    store.push_trace(
        &app,
        "HITL Rejected",
        AgentState::Monitoring,
        tr(
            "User rejected Action Plan. Zero system mutations were executed.",
            "Pengguna menolak Action Plan. Tidak ada mutasi sistem yang dijalankan.",
        )
        .to_string(),
        None,
        None,
        None,
        None,
        None,
        "WARNING",
    );
    store.snapshot()
}

pub(crate) fn persist_plan_to_db(db: &DbState, plan: &ActionPlanDto, status: &str) {
    let rows: Vec<_> = plan
        .items
        .iter()
        .map(|i| {
            (
                i.id.clone(),
                i.title.clone(),
                i.why_recommended.clone(),
                i.risk_level.clone(),
                i.tool_name.clone(),
                i.tool_args.to_string(),
                i.reversible,
                i.selected,
            )
        })
        .collect();
    let _ = db.save_action_plan(
        &plan.id,
        &plan.trigger_title,
        &plan.plain_summary,
        &plan.root_cause,
        status,
        &rows,
    );
}

#[cfg(test)]
mod tests {
    use super::client::{parse_action_plan_json, parse_llm_turn, LlmTurnOutput, RawLlmPlanItem};
    use super::tool_registry::{sanitize_and_truncate, validate_proposed_plan_item};
    use super::ApprovalTokenStore;
    use serde_json::json;

    #[test]
    fn hitl_enforcer_rejects_empty_wrong_and_reused_tokens() {
        let mut store = ApprovalTokenStore::default();
        // No token issued yet
        assert!(store.verify_and_authorize("any", "plan-1", "item-1").is_err());

        let token = store
            .issue("plan-1", &["item-1".to_string()])
            .expect("should issue token");

        // Empty / wrong token / wrong plan / unapproved item MUST fail
        assert!(store.verify_and_authorize("", "plan-1", "item-1").is_err());
        assert!(store.verify_and_authorize("bad-token", "plan-1", "item-1").is_err());
        assert!(store.verify_and_authorize(&token, "plan-other", "item-1").is_err());
        assert!(store.verify_and_authorize(&token, "plan-1", "item-2").is_err());

        // Exact match succeeds while active
        assert!(store.verify_and_authorize(&token, "plan-1", "item-1").is_ok());

        // After revoke (reused token), MUST fail
        store.revoke();
        assert!(store.verify_and_authorize(&token, "plan-1", "item-1").is_err());

        let token2 = store
            .issue("plan-1", &["item-1".to_string()])
            .expect("reissue");
        store.force_expire_for_test();
        assert!(store.verify_and_authorize(&token2, "plan-1", "item-1").is_err());
    }

    #[test]
    fn denylist_guard_blocks_svchost_and_explorer_from_llm() {
        let make_kill = |proc_name: &str| RawLlmPlanItem {
            id: None,
            title: format!("Kill {proc_name}"),
            why_recommended: "test".to_string(),
            risk_level: "MEDIUM".to_string(),
            estimated_impact: "none".to_string(),
            reversible: Some(false),
            reversibility_label: None,
            tool_name: "terminate_user_process".to_string(),
            tool_args: json!({ "processName": proc_name }),
        };

        assert!(validate_proposed_plan_item(0, make_kill("svchost.exe"), false).is_err());
        assert!(validate_proposed_plan_item(1, make_kill("EXPLORER.EXE"), false).is_err());
        assert!(validate_proposed_plan_item(2, make_kill("lsass.exe"), false).is_err());
        assert!(validate_proposed_plan_item(3, make_kill("spotify.exe"), false).is_ok());
    }

    #[test]
    fn privacy_sanitizer_masks_windows_username_and_truncates() {
        let raw = r#"Crash dump at C:\Users\Shiki\AppData\Local\Temp\app.dmp"#;
        let sanitized = sanitize_and_truncate(raw, 4000);
        assert_eq!(
            sanitized,
            r#"Crash dump at C:\Users\<USER>\AppData\Local\Temp\app.dmp"#
        );
        assert!(!sanitized.contains("Shiki"));

        let long_raw = format!(r#"C:\Users\Shiki\{}"#, "a".repeat(200));
        let capped = sanitize_and_truncate(&long_raw, 50);
        assert!(capped.ends_with("... [truncated]"));
        assert!(!capped.contains("Shiki"));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn linux_agent_prompts_avoid_powershell_and_windows_shell_names() {
        let prompt = super::build_system_prompt(false);
        assert!(!prompt.contains("run_readonly_pwsh"));
        assert!(!prompt.contains("run_pwsh_command"));
        assert!(!prompt.contains("explorer.exe"));
        assert!(prompt.contains("systemd-journald"));
    }

    #[test]
    fn action_plan_parser_supports_tool_calls_and_markdown_fences() {
        let tool_resp = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "tool_calls": [{
                        "id": "call_1",
                        "type": "function",
                        "function": {
                            "name": "get_system_telemetry",
                            "arguments": "{}"
                        }
                    }]
                }
            }]
        });
        match parse_llm_turn(&tool_resp).expect("should parse tool call") {
            LlmTurnOutput::ToolCalls { calls, .. } => {
                assert_eq!(calls.len(), 1);
                assert_eq!(calls[0].name, "get_system_telemetry");
            }
            _ => panic!("expected ToolCalls"),
        }

        let fenced = "Here is the plan:\n```json\n{\n  \"triggerTitle\": \"Slow PC\",\n  \"plainSummary\": \"High RAM usage.\",\n  \"rootCause\": \"Cache bloat.\",\n  \"totalEstimatedSavings\": \"+1 GB\",\n  \"items\": [\n    {\n      \"title\": \"Clean temp\",\n      \"whyRecommended\": \"Safe cleanup\",\n      \"riskLevel\": \"LOW\",\n      \"estimatedImpact\": \"+1 GB Disk\",\n      \"toolName\": \"clean_temp_cache\",\n      \"toolArgs\": {\"targets\": [\"user_temp\"]}\n    }\n  ]\n}\n```";
        let plan = parse_action_plan_json(fenced).expect("should parse markdown fenced JSON");
        assert_eq!(plan.items.len(), 1);
        assert_eq!(plan.items[0].tool_name, "clean_temp_cache");

        // Also handle `<think>...</think>` blocks and stray JSON braces in prose before the real plan
        let noisy = "<think>{\"limit\": 8}</think>Checking {\"debug\": true} done:\n{\"triggerTitle\":\"High RAM\",\"plainSummary\":\"RAM at 75%.\",\"rootCause\":\"Bloat\",\"totalEstimatedSavings\":\"+1.2 GB RAM\",\"items\":[{\"title\":\"Run Focus Boost\",\"whyRecommended\":\"Trim idle RAM\",\"riskLevel\":\"LOW\",\"estimatedImpact\":\"+1.2 GB\",\"toolName\":\"run_safe_ram_trim\",\"toolArgs\":{}}]}";
        let noisy_plan = parse_action_plan_json(noisy).expect("should skip think & stray JSON");
        assert_eq!(noisy_plan.items.len(), 1);
        assert_eq!(noisy_plan.items[0].tool_name, "run_safe_ram_trim");
    }

    #[test]
    fn inspect_safe_folders_rejects_disallowed_scopes() {
        use crate::tools::tier1_readonly::inspect_safe_folders_impl;
        assert!(inspect_safe_folders_impl("../../etc/passwd").is_err());
        assert!(inspect_safe_folders_impl("documents").is_err());
        assert!(inspect_safe_folders_impl("desktop").is_err());
        // Whitelisted scopes succeed safely even when empty
        assert!(inspect_safe_folders_impl("crash_dumps").is_ok());
        assert!(inspect_safe_folders_impl("app_caches").is_ok());
    }

    #[test]
    fn resolves_ai_connection_mode_priority_accurately() {
        use super::client::{resolve_ai_config_pure, AiConnectionMode, AiProviderConfig};

        // 1. Managed AWS Cloud wins when no custom BYOK enabled
        let (cfg1, src1) = resolve_ai_config_pure(
            None,
            Some("https://cloud.aegispc.app".to_string()),
            Some("https://api.xkiro.com/v1/chat/completions".to_string()),
            Some("sk-env-key".to_string()),
            Some("qwen/qwen3.8-max:free".to_string()),
        );
        assert_eq!(src1, "aegis_cloud");
        assert_eq!(cfg1.mode, AiConnectionMode::Managed);
        assert_eq!(cfg1.base_url, "https://cloud.aegispc.app/v1/ai/chat/completions");
        assert_eq!(cfg1.model, "aegis-auto");

        // 2. Environment provider keys are ignored when the cloud URL is empty.
        let (cfg2, src2) = resolve_ai_config_pure(
            None,
            None,
            Some("https://api.example.com/v1/chat/completions".to_string()),
            Some("sk-env-key".to_string()),
            Some("some-model".to_string()),
        );
        assert_eq!(src2, "unconfigured");
        assert!(cfg2.api_key.is_empty());

        // 3. Custom BYOK overrides both when explicitly enabled with a key
        let custom = AiProviderConfig {
            mode: AiConnectionMode::Custom,
            base_url: "https://api.openai.com/v1".to_string(),
            api_key: "sk-custom-key".to_string(),
            model: "gpt-4o-mini".to_string(),
            timeout_secs: 45,
            max_tool_iterations: 6,
        };
        let (cfg3, src3) = resolve_ai_config_pure(
            Some(custom),
            Some("https://cloud.aegispc.app".to_string()),
            None,
            Some("sk-env-key".to_string()),
            None,
        );
        assert_eq!(src3, "user_config");
        assert_eq!(cfg3.mode, AiConnectionMode::Custom);
        assert_eq!(cfg3.base_url, "https://api.openai.com/v1/chat/completions");
        assert_eq!(cfg3.api_key, "sk-custom-key");
    }
}
