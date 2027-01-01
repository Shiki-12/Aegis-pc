//! Full Multi-Turn Agentic Chat Orchestrator (`src-tauri/src/agent/chat.rs`).
//! Supports:
//! - Persistent multi-session chat history in SQLite (`chat_sessions` & `chat_messages`)
//! - Hardware Anchor Summary auto-injected into system prompt (zero invented specs)
//! - Autonomous Tier-1 tool calling with duplicate-call loop guard (max 6 iterations)
//! - Enforceable HITL meta-tool `propose_action_plan` (NEVER directly executes Tier-2 mutations)
//! - Inline approval/rejection via single-use UUID `approval_token` + Before vs After verification
//! - Real-time streaming events (`aegis://chat-event`) + cancellation (`AtomicBool`)

use crate::agent::attachments::{
    build_multimodal_user_content, build_text_only_fallback_content,
    format_history_attachment_placeholder, is_vision_rejection_error,
    sanitize_attachment_for_db, ChatAttachmentInput, ChatAttachmentMeta,
};
use crate::agent::client::{
    format_friendly_ai_error, parse_llm_turn, resolve_ai_config, send_chat_completion,
    strip_thinking_blocks, LlmTurnOutput, RawLlmPlanItem,
};
use crate::agent::tool_registry::{
    build_chat_tool_schemas, execute_approved_tier2_tool, execute_tier1_tool,
    sanitize_and_truncate, validate_proposed_plan_item, PlanItemDto,
};
use crate::agent::{
    persist_plan_to_db, sha256_hex, ActionPlanDto, ApprovalTokenStore, BeforeAfterComparisonDto,
};
use crate::daemon::TelemetryState;
use crate::db::{ChatMessageRow, ChatSessionRow, DbState, NewRollbackSession};
use crate::fleet::{FleetRole, FleetState};
use crate::i18n::{active_lang, tr, tr_owned, Lang};
use crate::monitor::hardware::{format_hardware_anchor_summary, get_hardware_profile_cached};
use crate::monitor::MonitorState;
use crate::privilege::is_current_process_elevated;
use crate::tools::denylist::sanitize_user_path;
use crate::tools::tier2_mutating::create_windows_restore_point_impl;
use chrono::Local;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

pub const EVENT_CHAT_EVENT: &str = "aegis://chat-event";
const MAX_HISTORY_MESSAGES: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatToolCallRecord {
    pub id: String,
    pub tool_name: String,
    pub tier: String,
    pub args_json: String,
    pub output_summary: String,
    pub duration_ms: u64,
    pub success: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatActionPlanCard {
    /// `"AWAITING_HUMAN_APPROVAL" | "EXECUTING" | "COMPLETED" | "REJECTED"`
    pub status: String,
    pub plan: ActionPlanDto,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageDto {
    pub id: String,
    pub session_id: String,
    pub role: String,
    pub content: String,
    pub tool_calls: Vec<ChatToolCallRecord>,
    #[serde(default)]
    pub attachments: Vec<ChatAttachmentMeta>,
    pub action_plan_id: Option<String>,
    pub action_plan: Option<ChatActionPlanCard>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatEventPayload {
    pub session_id: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args_json: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub success: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<ChatActionPlanCard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<ChatMessageDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRunStatus {
    pub session_id: String,
    pub is_running: bool,
    pub phase: String,
    pub status_text: Option<String>,
    pub active_tool_name: Option<String>,
    pub live_trace_steps: Vec<ChatToolCallRecord>,
    pub pending_approval: Option<ChatActionPlanCard>,
    pub pending_approval_plan_id: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Default)]
pub struct ChatRuntimeState {
    cancel_flags: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
    run_status: Arc<Mutex<HashMap<String, SessionRunStatus>>>,
    token_store: Arc<Mutex<ApprovalTokenStore>>,
    claimed_plans: Arc<Mutex<HashSet<String>>>,
}

struct SessionRunGuard {
    runtime: ChatRuntimeState,
    session_id: String,
}

impl Drop for SessionRunGuard {
    fn drop(&mut self) {
        self.runtime.finish_session_run(&self.session_id);
    }
}

impl ChatRuntimeState {
    fn try_begin_session_run(&self, session_id: &str) -> Result<Arc<AtomicBool>, String> {
        let flag = Arc::new(AtomicBool::new(false));
        let mut map = self
            .cancel_flags
            .lock()
            .map_err(|e| format!("Chat session lock error: {e}"))?;
        if map.contains_key(session_id) {
            return Err(tr(
                "A reply is already being generated for this conversation. Please wait or tap Stop.",
                "Balasan untuk percakapan ini masih dibuat. Tunggu sebentar atau klik Stop.",
            )
            .to_string());
        }
        map.insert(session_id.to_string(), Arc::clone(&flag));
        drop(map);
        self.begin_run_status(session_id);
        Ok(flag)
    }

    fn cancel_session_run(&self, session_id: &str) {
        if let Ok(map) = self.cancel_flags.lock() {
            if let Some(flag) = map.get(session_id) {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }

    fn finish_session_run(&self, session_id: &str) {
        if let Ok(mut map) = self.cancel_flags.lock() {
            map.remove(session_id);
        }
        if let Ok(mut runs) = self.run_status.lock() {
            if let Some(status) = runs.get_mut(session_id) {
                status.is_running = false;
                status.active_tool_name = None;
                if status.pending_approval.is_some() {
                    status.phase = "awaiting_approval".to_string();
                } else if status.last_error.is_some() {
                    status.phase = "error".to_string();
                } else if status.phase != "error" {
                    status.phase = "idle".to_string();
                }
            }
        }
    }

    fn begin_run_status(&self, session_id: &str) {
        if let Ok(mut runs) = self.run_status.lock() {
            runs.insert(
                session_id.to_string(),
                SessionRunStatus {
                    session_id: session_id.to_string(),
                    is_running: true,
                    phase: "thinking".to_string(),
                    status_text: None,
                    active_tool_name: None,
                    live_trace_steps: Vec::new(),
                    pending_approval: None,
                    pending_approval_plan_id: None,
                    last_error: None,
                },
            );
        }
    }

    fn note_chat_event(&self, payload: &ChatEventPayload) {
        let Ok(mut runs) = self.run_status.lock() else {
            return;
        };
        let status = runs.entry(payload.session_id.clone()).or_insert_with(|| SessionRunStatus {
            session_id: payload.session_id.clone(),
            is_running: false,
            phase: "idle".to_string(),
            status_text: None,
            active_tool_name: None,
            live_trace_steps: Vec::new(),
            pending_approval: None,
            pending_approval_plan_id: None,
            last_error: None,
        });
        match payload.kind.as_str() {
            "thinking" => {
                status.is_running = true;
                status.phase = "thinking".to_string();
                status.status_text = payload.detail.clone();
                status.active_tool_name = None;
                status.last_error = None;
            }
            "tool_start" => {
                status.is_running = true;
                status.phase = "executing_tool".to_string();
                status.active_tool_name = payload.tool_name.clone();
                status.status_text = payload.tool_name.clone();
            }
            "tool_done" => {
                status.is_running = true;
                status.phase = "thinking".to_string();
                status.active_tool_name = None;
                if let Some(tool_name) = payload.tool_name.clone() {
                    status.live_trace_steps.push(ChatToolCallRecord {
                        id: format!("{}-{}", tool_name, status.live_trace_steps.len()),
                        tool_name: tool_name.clone(),
                        tier: if tool_name == "propose_action_plan" {
                            "HITL_PLAN".to_string()
                        } else {
                            "TIER_1".to_string()
                        },
                        args_json: payload.args_json.clone().unwrap_or_else(|| "{}".to_string()),
                        output_summary: payload.output_summary.clone().unwrap_or_default(),
                        duration_ms: payload.duration_ms.unwrap_or(0),
                        success: payload.success.unwrap_or(true),
                    });
                }
            }
            "plan_proposed" => {
                if let Some(plan) = payload.plan.clone() {
                    status.pending_approval_plan_id = Some(plan.plan.id.clone());
                    status.pending_approval = Some(strip_plan_token(plan));
                    status.phase = "awaiting_approval".to_string();
                }
            }
            "error" => {
                status.is_running = false;
                status.phase = "error".to_string();
                status.active_tool_name = None;
                status.last_error = payload.detail.clone();
                status.status_text = payload.detail.clone();
            }
            "assistant_message" => {
                status.is_running = false;
                status.active_tool_name = None;
                status.status_text = None;
                let plan = payload
                    .plan
                    .clone()
                    .or_else(|| payload.message.as_ref().and_then(|msg| msg.action_plan.clone()));
                if let Some(plan) = plan {
                    if plan.status == "AWAITING_HUMAN_APPROVAL" {
                        status.pending_approval_plan_id = Some(plan.plan.id.clone());
                        status.pending_approval = Some(strip_plan_token(plan));
                        status.phase = "awaiting_approval".to_string();
                    } else {
                        status.pending_approval = None;
                        status.pending_approval_plan_id = None;
                        status.phase = "idle".to_string();
                    }
                } else if status.pending_approval.is_some() {
                    status.phase = "awaiting_approval".to_string();
                } else {
                    status.phase = "idle".to_string();
                }
            }
            _ => {}
        }
    }

    fn session_run_status(&self, session_id: &str) -> Option<SessionRunStatus> {
        let runs = self.run_status.lock().ok()?;
        runs.get(session_id).cloned().map(sanitize_run_status)
    }

    pub(crate) fn active_agent_runs(&self) -> Vec<SessionRunStatus> {
        let Ok(runs) = self.run_status.lock() else {
            return Vec::new();
        };
        let mut active: Vec<SessionRunStatus> = runs
            .values()
            .filter(|status| status.is_running || status.pending_approval.is_some())
            .cloned()
            .map(sanitize_run_status)
            .collect();
        active.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        active
    }

    fn try_claim_plan(&self, plan_id: &str) -> Result<(), String> {
        let mut claimed = self
            .claimed_plans
            .lock()
            .map_err(|e| format!("Plan claim lock error: {e}"))?;
        if !claimed.insert(plan_id.to_string()) {
            return Err("This Action Plan is already being executed or was already used.".to_string());
        }
        Ok(())
    }
}

fn row_to_dto(row: ChatMessageRow) -> ChatMessageDto {
    let tool_calls: Vec<ChatToolCallRecord> = row
        .tool_calls_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let attachments: Vec<ChatAttachmentMeta> = row
        .attachments_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let action_plan: Option<ChatActionPlanCard> = row
        .action_plan_json
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok());

    ChatMessageDto {
        id: row.id,
        session_id: row.session_id,
        role: row.role,
        content: row.content,
        tool_calls,
        attachments,
        action_plan_id: row.action_plan_id,
        action_plan,
        created_at: row.created_at,
    }
}

fn strip_plan_token(mut plan: ChatActionPlanCard) -> ChatActionPlanCard {
    plan.plan.approval_token = None;
    plan
}

fn sanitize_run_status(mut status: SessionRunStatus) -> SessionRunStatus {
    if let Some(plan) = status.pending_approval.take() {
        status.pending_approval = Some(strip_plan_token(plan));
    }
    status
}

fn emit_chat(app: &AppHandle, payload: ChatEventPayload) {
    if let Some(runtime) = app.try_state::<ChatRuntimeState>() {
        runtime.note_chat_event(&payload);
    }
    let _ = app.emit(EVENT_CHAT_EVENT, payload);
}

fn build_chat_system_prompt(hw_anchor: &str, is_admin: bool, is_fleet_server: bool) -> String {
    let lang_rule = match active_lang() {
        Lang::En => "Respond in clear, calm, helpful American English (`en-US`). Never use British spellings or emojis.",
        Lang::Id => "Balas dalam Bahasa Indonesia yang natural, tenang, ramah, dan mudah dipahami (pertahankan istilah teknis umum seperti CPU, RAM, GPU, Disk, Cache, Startup, Driver, Winget, DNS, Rollback). Jangan gunakan emoji.",
    };
    let priv_label = if is_admin { "Administrator" } else { "Standard User" };
    let fleet_line = if is_fleet_server {
        "Fleet Status: Fleet Server ACTIVE (you may call `get_fleet_summary` and propose `fleet_dispatch_action`)."
    } else {
        "Fleet Status: Standalone / Client (local PC only)."
    };

    format!(
        "You are **Aegis**, the expert autonomous Windows Systems Engineer inside **AegisPC**.
You are in a multi-turn conversational chat with the user. Answer naturally using clean Markdown (headings, bullets, bold, inline code, tables when helpful).

### Verified Hardware Anchor (Real Facts — Never Guess Differently)
{hw_anchor}
Privilege Mode: {priv_label}
{fleet_line}

### Hybrid PowerShell Agent Harness
- **Fast native tools (<10ms):** `get_system_telemetry` (CPU/RAM/Disk/Health/Thermal/Power), `get_hardware_profile`, `list_top_processes`, `get_network_hogs`.
- **Deep read-only PowerShell (`run_readonly_pwsh`):** Guarded by Rust static checks + native PowerShell AST parser. Always pipe through `Select-Object -First 20` and `ConvertTo-Json -Depth 3 -Compress` so output stays compact:
  - *Process Forensics:* `Get-CimInstance Win32_Process -Filter \"Name='...'\" | Select-Object ProcessId,ParentProcessId,ExecutablePath,CommandLine | ConvertTo-Json -Compress` & `Get-AuthenticodeSignature '<path>' | Select-Object Status,SignerCertificate`
  - *Port / Socket:* `Get-NetTCPConnection -State Listen,Established | Select-Object -First 25 LocalPort,RemoteAddress,RemotePort,OwningProcess | ConvertTo-Json -Compress`
  - *Crash Logs:* `Get-WinEvent -FilterHashtable @{{LogName='Application';Level=1,2}} -MaxEvents 15 | Select-Object TimeCreated,Id,ProviderName,Message | ConvertTo-Json -Compress`
  - *Installed / Outdated Apps:* `winget upgrade --include-unknown`

### Tool-Use Rules
1. If the user asks a general question or a spec question already answered by the Hardware Anchor above, answer directly and concisely without wasting tool calls.
2. Start with fast native tools when sufficient; use `run_readonly_pwsh` for deep inspection (process origin, Parent PID, digital signatures, ports, services, scheduled tasks, event logs, drivers, winget, Docker/WSL, PATH).
3. Never invent file paths, signatures, temperatures, crash codes, or RAM slot counts. If a field is missing or null, state honestly that Windows did not expose it.
4. NEVER attempt mutations or secret-file reads (`.env`, `.ssh`, cookies, credentials) inside `run_readonly_pwsh`.
5. For ANY system change, ALWAYS call `propose_action_plan`. Prefer specific native Tier-2 tools first (`clean_temp_cache`, `terminate_user_process`, `disable_startup_item`, `set_power_profile`, `winget_install_or_upgrade`, `winget_repair_package`, `flush_network_and_dns`, `run_safe_ram_trim`, `restart_problem_device`); use `run_pwsh_command` (`{{\"script\": \"...\", \"description\": \"...\"}}`) for custom PowerShell fixes. You NEVER execute mutations directly.
6. Never propose terminating protected Windows system processes (`system`, `csrss.exe`, `wininit.exe`, `services.exe`, `lsass.exe`, `winlogon.exe`, `svchost.exe`, `explorer.exe`).
7. Avoid repeating identical tool calls with the same arguments.
8. {lang_rule}"
    )
}

/// Validates and parses the `propose_action_plan` meta-tool payload into a safe `ChatActionPlanCard`.
/// Blocks any protected Windows process or non-whitelisted tool.
pub fn parse_and_validate_proposed_plan(
    args: &Value,
    is_fleet_server: bool,
) -> Result<(ChatActionPlanCard, Vec<String>), String> {
    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Recommended Action Plan");
    let what_happened = args
        .get("whatHappened")
        .or_else(|| args.get("plainSummary"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let root_cause = args
        .get("rootCause")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let estimated_savings = args
        .get("estimatedSavings")
        .or_else(|| args.get("totalEstimatedSavings"))
        .and_then(|v| v.as_str())
        .unwrap_or("Safe optimization");

    let parsed_string_items: Option<Vec<Value>> = args
        .get("items")
        .and_then(|v| v.as_str())
        .and_then(|s| serde_json::from_str::<Vec<Value>>(s.trim()).ok());
    let raw_items: &[Value] = if let Some(arr) = args.get("items").and_then(|v| v.as_array()) {
        arr.as_slice()
    } else if let Some(ref arr) = parsed_string_items {
        arr.as_slice()
    } else {
        return Err("propose_action_plan requires a non-empty 'items' array.".to_string());
    };

    let mut validated: Vec<PlanItemDto> = Vec::new();
    let mut blocked_reasons: Vec<String> = Vec::new();

    for (idx, item_val) in raw_items.iter().enumerate() {
        let tool_name = item_val
            .get("toolName")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();

        let tool_args: Value = if let Some(obj) = item_val.get("toolArgs") {
            match obj {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                other => other.clone(),
            }
        } else if let Some(args_val) = item_val.get("argsJson") {
            match args_val {
                Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| json!({})),
                other => other.clone(),
            }
        } else {
            json!({})
        };

        let raw = RawLlmPlanItem {
            id: None,
            title: item_val
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or(&tool_name)
                .to_string(),
            why_recommended: item_val
                .get("whyRecommended")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            risk_level: item_val
                .get("riskLevel")
                .and_then(|v| v.as_str())
                .unwrap_or("LOW")
                .to_string(),
            estimated_impact: item_val
                .get("estimatedImpact")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            reversible: None,
            reversibility_label: item_val
                .get("reversibility")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string()),
            tool_name,
            tool_args,
        };

        match validate_proposed_plan_item(idx, raw, is_fleet_server) {
            Ok(valid) => validated.push(valid),
            Err(reason) => blocked_reasons.push(reason),
        }
    }

    if validated.is_empty() {
        return Err(if blocked_reasons.is_empty() {
            "No valid action items provided.".to_string()
        } else {
            format!("All proposed items were blocked: {}", blocked_reasons.join(" | "))
        });
    }

    let plan_id = format!("plan-{}", &Uuid::new_v4().simple().to_string()[..10]);
    let plan = ActionPlanDto {
        id: plan_id,
        scenario_id: None,
        created_at: Local::now().format("%H:%M:%S").to_string(),
        trigger_title: sanitize_user_path(title),
        plain_summary: sanitize_user_path(what_happened),
        root_cause: sanitize_user_path(root_cause),
        total_estimated_savings: sanitize_user_path(estimated_savings),
        auto_snapshot_ready: true,
        approval_token: None,
        items: validated,
        before_after: None,
    };

    Ok((
        ChatActionPlanCard {
            status: "AWAITING_HUMAN_APPROVAL".to_string(),
            plan,
        },
        blocked_reasons,
    ))
}

fn canonical_tool_call_key(tool_name: &str, args: &Value) -> String {
    format!("{}::{}", tool_name.trim(), args)
}

#[derive(Default)]
struct DuplicateToolGuard {
    seen: HashSet<String>,
}

impl DuplicateToolGuard {
    /// Returns `true` if this exact `(tool_name, args)` call is new and allowed to run.
    fn check_and_record(&mut self, tool_name: &str, args: &Value) -> bool {
        self.seen.insert(canonical_tool_call_key(tool_name, args))
    }
}

fn derive_session_title(first_message: &str) -> String {
    let cleaned = sanitize_user_path(first_message)
        .replace('\n', " ")
        .trim()
        .to_string();
    let short: String = cleaned.chars().take(48).collect();
    if short.is_empty() {
        "New Chat".to_string()
    } else if cleaned.chars().count() > 48 {
        format!("{}...", short.trim_end())
    } else {
        short
    }
}

fn build_attached_context_block(
    attach_flags: &str,
    telemetry: &TelemetryState,
    fleet: &FleetState,
) -> String {
    let lower = attach_flags.to_ascii_lowercase();
    let mut parts = Vec::new();
    if lower.contains("telemetry") {
        let snap = telemetry.get_latest();
        parts.push(format!(
            "[Attached Live Telemetry] CPU {}% | RAM {}% ({:.1}/{:.1} GB) | Disk C: {:.1} GB free ({}%) | Health {}/100",
            snap.cpu_percent,
            snap.ram_percent,
            snap.ram_used_gb,
            snap.ram_total_gb,
            snap.disk_free_gb,
            snap.disk_free_percent,
            snap.health_score
        ));
    }
    if lower.contains("hardware") {
        let hw = get_hardware_profile_cached();
        parts.push(format!(
            "[Attached Hardware Specs]\n{}",
            format_hardware_anchor_summary(&hw)
        ));
    }
    if lower.contains("fleet") {
        let fs = fleet.snapshot();
        if fs.role == FleetRole::Server {
            let online = fs.nodes.iter().filter(|n| n.status == "ONLINE").count();
            let summary: Vec<String> = fs
                .nodes
                .iter()
                .take(8)
                .map(|n| format!("{} ({}, CPU {}%, RAM {}%)", n.display_name, n.status, n.cpu_percent, n.ram_percent))
                .collect();
            parts.push(format!(
                "[Attached Fleet Summary] {}/{} online: {}",
                online,
                fs.nodes.len(),
                summary.join("; ")
            ));
        }
    }
    parts.join("\n")
}

// ---------------------------------------------------------------------------
// Tauri Commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_chat_sessions(
    app: AppHandle,
    db: State<'_, DbState>,
) -> Result<Vec<ChatSessionRow>, String> {
    let _ = crate::account::chat_sync::pull_cloud_chat(&app).await;
    let cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || cloned.list_chat_sessions(80))
        .await
        .map_err(|e| format!("List chat sessions task failed: {e}"))?
}

#[tauri::command]
pub async fn create_chat_session(
    app: AppHandle,
    db: State<'_, DbState>,
    title: Option<String>,
) -> Result<ChatSessionRow, String> {
    let cloned = db.inner().clone();
    let label = title.unwrap_or_else(|| tr("New Chat", "Chat Baru").to_string());
    let created = tokio::task::spawn_blocking(move || cloned.create_chat_session(&label))
        .await
        .map_err(|e| format!("Create chat session task failed: {e}"))??;
    crate::account::chat_sync::spawn_push_session(app, created.id.clone());
    Ok(created)
}

#[tauri::command]
pub async fn get_chat_messages(
    db: State<'_, DbState>,
    session_id: String,
) -> Result<Vec<ChatMessageDto>, String> {
    let cloned = db.inner().clone();
    tokio::task::spawn_blocking(move || {
        cloned
            .get_chat_messages(&session_id)
            .map(|rows| rows.into_iter().map(row_to_dto).collect())
    })
    .await
    .map_err(|e| format!("Get chat messages task failed: {e}"))?
}

#[tauri::command]
pub async fn rename_chat_session(
    app: AppHandle,
    db: State<'_, DbState>,
    session_id: String,
    title: String,
) -> Result<bool, String> {
    let cloned = db.inner().clone();
    let sid = session_id.clone();
    let renamed = tokio::task::spawn_blocking(move || cloned.rename_chat_session(&session_id, &title))
        .await
        .map_err(|e| format!("Rename chat session task failed: {e}"))??;
    if renamed {
        crate::account::chat_sync::spawn_push_session(app, sid);
    }
    Ok(renamed)
}

#[tauri::command]
pub async fn delete_chat_session(
    db: State<'_, DbState>,
    session_id: String,
) -> Result<bool, String> {
    let cloned = db.inner().clone();
    let sid = session_id.clone();
    let deleted = tokio::task::spawn_blocking(move || cloned.delete_chat_session(&session_id))
        .await
        .map_err(|e| format!("Delete chat session task failed: {e}"))??;
    if deleted {
        crate::account::chat_sync::spawn_push_delete(sid);
    }
    Ok(deleted)
}

#[tauri::command]
pub fn cancel_chat_generation(
    chat_runtime: State<'_, ChatRuntimeState>,
    session_id: String,
) {
    chat_runtime.cancel_session_run(&session_id);
}

#[tauri::command]
pub async fn send_chat_message(
    app: AppHandle,
    chat_runtime: State<'_, ChatRuntimeState>,
    telemetry: State<'_, TelemetryState>,
    monitor: State<'_, MonitorState>,
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    session_id: String,
    message: String,
    attach_context: Option<String>,
    attachments: Option<Vec<ChatAttachmentInput>>,
    retry_last: Option<bool>,
) -> Result<ChatMessageDto, String> {
    let retry_last = retry_last.unwrap_or(false);
    let user_text = message.trim();
    let live_attachments: Vec<ChatAttachmentInput> = attachments
        .unwrap_or_default()
        .into_iter()
        .take(4)
        .collect();
    if user_text.is_empty() && live_attachments.is_empty() {
        return Err("Message cannot be empty.".to_string());
    }

    let cancel_flag = chat_runtime.try_begin_session_run(&session_id)?;
    let _run_guard = SessionRunGuard {
        runtime: chat_runtime.inner().clone(),
        session_id: session_id.clone(),
    };
    let db_cloned = db.inner().clone();

    let db_attachments: Vec<ChatAttachmentMeta> = live_attachments
        .iter()
        .map(sanitize_attachment_for_db)
        .collect();
    let attachments_json_opt: Option<String> = if db_attachments.is_empty() {
        None
    } else {
        serde_json::to_string(&db_attachments).ok()
    };

    // Load history before inserting the new user message so sliding window is exact
    let existing_rows = {
        let sid = session_id.clone();
        let d = db_cloned.clone();
        tokio::task::spawn_blocking(move || d.get_chat_messages(&sid))
            .await
            .map_err(|e| format!("History load error: {e}"))
            .and_then(|inner| inner)
    };
    let existing_rows = match existing_rows {
        Ok(rows) => rows,
        Err(err) => {
            return Err(err);
        }
    };

    // Auto-title empty session from first user message or first attachment name
    if !retry_last && existing_rows.is_empty() {
        let sid = session_id.clone();
        let seed_title = if !user_text.is_empty() {
            user_text.to_string()
        } else {
            live_attachments
                .first()
                .map(|a| a.file_name.clone())
                .unwrap_or_else(|| "New Chat".to_string())
        };
        let auto_title = derive_session_title(&seed_title);
        let d = db_cloned.clone();
        let _ = tokio::task::spawn_blocking(move || d.rename_chat_session(&sid, &auto_title)).await;
    }

    // Persist clean user message with lightweight attachment metadata.
    // Retry reuses the already-saved last user turn so the transcript does not duplicate.
    let history_for_llm = if retry_last && existing_rows.last().map(|r| r.role.as_str()) == Some("user")
    {
        let mut rows = existing_rows;
        rows.pop();
        rows
    } else {
        let sid = session_id.clone();
        let msg_txt = user_text.to_string();
        let att_json = attachments_json_opt.clone();
        let d = db_cloned.clone();
        let insert_res = tokio::task::spawn_blocking(move || {
            d.insert_chat_message(&sid, "user", &msg_txt, None, None, None, att_json.as_deref())
        })
        .await
        .map_err(|e| format!("Save user message error: {e}"))
        .and_then(|inner| inner);
        if let Err(err) = insert_res {
            return Err(err);
        }
        crate::account::chat_sync::spawn_push_session(app.clone(), session_id.clone());
        existing_rows
    };

    emit_chat(
        &app,
        ChatEventPayload {
            session_id: session_id.clone(),
            kind: "thinking".to_string(),
            detail: Some(tr("Analyzing your request...", "Menganalisis pertanyaan Anda...").to_string()),
            tool_name: None,
            args_json: None,
            output_summary: None,
            duration_ms: None,
            success: None,
            plan: None,
            message: None,
        },
    );

    let (cfg, source) = resolve_ai_config();
    if source == "unconfigured" {
        let reply_text = tr(
            "Aegis AI is currently offline / unconfigured. Configure the Aegis Cloud URL, or add a Custom Provider in **Settings -> AI Engine**.",
            "Aegis AI sedang offline / belum dikonfigurasi. Atur URL Aegis Cloud, atau tambahkan Custom Provider di **Pengaturan -> AI Engine**.",
        )
        .to_string();
        let sid = session_id.clone();
        let d = db_cloned.clone();
        let row = tokio::task::spawn_blocking(move || {
            d.insert_chat_message(&sid, "assistant", &reply_text, None, None, None, None)
        })
        .await
        .map_err(|e| format!("Save fallback error: {e}"))??;
        crate::account::chat_sync::spawn_push_session(app.clone(), session_id.clone());
        let dto = row_to_dto(row);
        emit_chat(
            &app,
            ChatEventPayload {
                session_id,
                kind: "assistant_message".to_string(),
                detail: None,
                tool_name: None,
                args_json: None,
                output_summary: None,
                duration_ms: None,
                success: None,
                plan: None,
                message: Some(dto.clone()),
            },
        );
        return Ok(dto);
    }

    let hw = tokio::task::spawn_blocking(get_hardware_profile_cached)
        .await
        .unwrap_or_default();
    let hw_anchor = format_hardware_anchor_summary(&hw);
    let is_fleet_server = fleet.snapshot().role == FleetRole::Server;
    let is_admin = is_current_process_elevated();
    let system_prompt = build_chat_system_prompt(&hw_anchor, is_admin, is_fleet_server);

    let mut llm_messages: Vec<Value> = vec![json!({
        "role": "system",
        "content": system_prompt,
    })];

    let skip_count = history_for_llm.len().saturating_sub(MAX_HISTORY_MESSAGES);
    for hist in history_for_llm.into_iter().skip(skip_count) {
        if hist.role == "user" || hist.role == "assistant" {
            let mut content = sanitize_user_path(&hist.content);
            if let Some(att_json) = hist.attachments_json.as_deref() {
                let placeholder = format_history_attachment_placeholder(att_json);
                if !placeholder.is_empty() {
                    if content.is_empty() {
                        content = placeholder;
                    } else {
                        content = format!("{placeholder}\n\n{content}");
                    }
                }
            }
            if let Some(plan_json) = hist.action_plan_json {
                if let Ok(card) = serde_json::from_str::<ChatActionPlanCard>(&plan_json) {
                    content.push_str(&format!(
                        "\n[Action Plan '{}' status: {}]",
                        card.plan.trigger_title, card.status
                    ));
                }
            }
            llm_messages.push(json!({
                "role": hist.role,
                "content": content,
            }));
        }
    }

    let attached_block = attach_context
        .as_deref()
        .map(|flags| build_attached_context_block(flags, telemetry.inner(), fleet.inner()))
        .unwrap_or_default();

    let effective_user_text = if user_text.is_empty() {
        tr(
            "Please analyze the attached file(s) and explain any key findings or issues.",
            "Tolong analisis file lampiran ini dan jelaskan temuan atau masalah pentingnya.",
        )
        .to_string()
    } else {
        user_text.to_string()
    };

    let text_with_context = if attached_block.is_empty() {
        effective_user_text.clone()
    } else {
        format!("{attached_block}\n\n{effective_user_text}")
    };

    let (live_user_content, has_live_media) =
        build_multimodal_user_content(&text_with_context, &live_attachments);
    let user_msg_index = llm_messages.len();
    llm_messages.push(json!({
        "role": "user",
        "content": live_user_content,
    }));

    let tool_schemas = build_chat_tool_schemas(is_fleet_server);
    let max_iters = cfg.max_tool_iterations.clamp(1, 6);
    let mut tool_records: Vec<ChatToolCallRecord> = Vec::new();
    let mut proposed_plan: Option<ChatActionPlanCard> = None;
    let mut dup_guard = DuplicateToolGuard::default();
    let mut final_text = String::new();
    let mut vision_fallback_used = false;

    for _iter in 0..max_iters {
        if cancel_flag.load(Ordering::SeqCst) {
            break;
        }

        let resp = match send_chat_completion(&cfg, source, &llm_messages, Some(&tool_schemas)).await {
            Ok(v) => v,
            Err(err) => {
                // 1x graceful fallback when upstream model rejects multimodal image/array content
                if has_live_media && !vision_fallback_used && is_vision_rejection_error(&err) {
                    vision_fallback_used = true;
                    let fallback_text =
                        build_text_only_fallback_content(&text_with_context, &live_attachments);
                    if let Some(slot) = llm_messages.get_mut(user_msg_index) {
                        slot["content"] = Value::String(fallback_text);
                    }
                    emit_chat(
                        &app,
                        ChatEventPayload {
                            session_id: session_id.clone(),
                            kind: "thinking".to_string(),
                            detail: Some(
                                tr(
                                    "Current model does not support vision — retrying in text mode...",
                                    "Model saat ini belum mendukung gambar — mencoba ulang dalam mode teks...",
                                )
                                .to_string(),
                            ),
                            tool_name: None,
                            args_json: None,
                            output_summary: None,
                            duration_ms: None,
                            success: None,
                            plan: None,
                            message: None,
                        },
                    );
                    match send_chat_completion(&cfg, source, &llm_messages, Some(&tool_schemas)).await {
                        Ok(retry_v) => retry_v,
                        Err(retry_err) => {
                            let friendly = format_friendly_ai_error(None, &retry_err);
                            emit_chat(
                                &app,
                                ChatEventPayload {
                                    session_id: session_id.clone(),
                                    kind: "error".to_string(),
                                    detail: Some(friendly.clone()),
                                    tool_name: None,
                                    args_json: None,
                                    output_summary: None,
                                    duration_ms: None,
                                    success: Some(false),
                                    plan: None,
                                    message: None,
                                },
                            );
                            return Err(friendly);
                        }
                    }
                } else {
                    let friendly = format_friendly_ai_error(None, &err);
                    emit_chat(
                        &app,
                        ChatEventPayload {
                            session_id: session_id.clone(),
                            kind: "error".to_string(),
                            detail: Some(friendly.clone()),
                            tool_name: None,
                            args_json: None,
                            output_summary: None,
                            duration_ms: None,
                            success: Some(false),
                            plan: None,
                            message: None,
                        },
                    );
                    return Err(friendly);
                }
            }
        };

        if cancel_flag.load(Ordering::SeqCst) {
            break;
        }

        let parsed = match parse_llm_turn(&resp) {
            Ok(p) => p,
            Err(err) => {
                return Err(err);
            }
        };

        match parsed {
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
                    let cleaned = strip_thinking_blocks(&txt);
                    if !cleaned.trim().is_empty() {
                        assistant_msg["content"] = Value::String(cleaned);
                    }
                }
                llm_messages.push(assistant_msg);

                for call in calls {
                    if cancel_flag.load(Ordering::SeqCst) {
                        break;
                    }

                    let args_cap = if call.name == "run_readonly_pwsh" {
                        2_400
                    } else {
                        600
                    };
                    let args_str = sanitize_and_truncate(&call.arguments.to_string(), args_cap);
                    let start = Instant::now();

                    emit_chat(
                        &app,
                        ChatEventPayload {
                            session_id: session_id.clone(),
                            kind: "tool_start".to_string(),
                            detail: None,
                            tool_name: Some(call.name.clone()),
                            args_json: Some(args_str.clone()),
                            output_summary: None,
                            duration_ms: None,
                            success: None,
                            plan: None,
                            message: None,
                        },
                    );

                    // Prevent duplicate identical tool calls looping forever
                    if !dup_guard.check_and_record(&call.name, &call.arguments) {
                        let skip_msg = "Skipped duplicate identical tool call; reuse previous result.".to_string();
                        let ms = start.elapsed().as_millis() as u64;
                        emit_chat(
                            &app,
                            ChatEventPayload {
                                session_id: session_id.clone(),
                                kind: "tool_done".to_string(),
                                detail: None,
                                tool_name: Some(call.name.clone()),
                                args_json: Some(args_str),
                                output_summary: Some(skip_msg.clone()),
                                duration_ms: Some(ms),
                                success: Some(true),
                                plan: None,
                                message: None,
                            },
                        );
                        llm_messages.push(json!({
                            "role": "tool",
                            "tool_call_id": call.id,
                            "content": json!({ "note": skip_msg }).to_string(),
                        }));
                        continue;
                    }

                    // Special HITL meta-tool: NEVER mutates OS directly!
                    if call.name == "propose_action_plan" {
                        let (tool_payload, summary, ok) = match parse_and_validate_proposed_plan(&call.arguments, is_fleet_server) {
                            Ok((card, blocked)) => {
                                persist_plan_to_db(&db_cloned, &card.plan, "AWAITING_HUMAN_APPROVAL");
                                let approval_app = app.clone();
                                let approval_payload = json!({
                                    "sessionId": session_id,
                                    "planId": card.plan.id,
                                    "title": card.plan.trigger_title,
                                    "summary": card.plan.plain_summary
                                });
                                tauri::async_runtime::spawn(async move {
                                    crate::relay::emit_approval_needed(&approval_app, approval_payload).await;
                                });
                                emit_chat(
                                    &app,
                                    ChatEventPayload {
                                        session_id: session_id.clone(),
                                        kind: "plan_proposed".to_string(),
                                        detail: None,
                                        tool_name: Some(call.name.clone()),
                                        args_json: None,
                                        output_summary: None,
                                        duration_ms: None,
                                        success: Some(true),
                                        plan: Some(card.clone()),
                                        message: None,
                                    },
                                );
                                let count = card.plan.items.len();
                                let sum = if blocked.is_empty() {
                                    format!("Proposed {count} safe action(s) awaiting human approval.")
                                } else {
                                    format!("Proposed {count} safe action(s); blocked {} unsafe item(s).", blocked.len())
                                };
                                let payload = json!({
                                    "status": "AWAITING_HUMAN_APPROVAL",
                                    "planId": card.plan.id,
                                    "acceptedCount": count,
                                    "blockedReasons": blocked,
                                    "note": "Action Plan card is now visible to the user. Summarize it briefly and ask them to review & click Approve & Execute."
                                })
                                .to_string();
                                proposed_plan = Some(card);
                                (payload, sum, true)
                            }
                            Err(err) => (
                                json!({ "status": "REJECTED_BY_GUARD", "error": err }).to_string(),
                                err,
                                false,
                            ),
                        };

                        let ms = start.elapsed().as_millis() as u64;
                        tool_records.push(ChatToolCallRecord {
                            id: call.id.clone(),
                            tool_name: call.name.clone(),
                            tier: "HITL_PLAN".to_string(),
                            args_json: args_str.clone(),
                            output_summary: summary.clone(),
                            duration_ms: ms,
                            success: ok,
                        });
                        emit_chat(
                            &app,
                            ChatEventPayload {
                                session_id: session_id.clone(),
                                kind: "tool_done".to_string(),
                                detail: None,
                                tool_name: Some(call.name.clone()),
                                args_json: Some(args_str),
                                output_summary: Some(summary),
                                duration_ms: Some(ms),
                                success: Some(ok),
                                plan: None,
                                message: None,
                            },
                        );
                        llm_messages.push(json!({
                            "role": "tool",
                            "tool_call_id": call.id,
                            "content": tool_payload,
                        }));
                        continue;
                    }

                    // Normal Tier-1 read-only diagnostic tool
                    let t_name = call.name.clone();
                    let t_args = call.arguments.clone();
                    let tel_c = telemetry.inner().clone();
                    let mon_c = monitor.inner().clone();
                    let flt_c = fleet.inner().clone();
                    let (tool_payload, tool_summary) = tokio::task::spawn_blocking(move || {
                        execute_tier1_tool(&t_name, &t_args, &tel_c, &mon_c, &flt_c)
                    })
                    .await
                    .unwrap_or_else(|e| (json!({ "error": e.to_string() }).to_string(), e.to_string()));

                    let ms = start.elapsed().as_millis() as u64;
                    let ok = if tool_summary.starts_with("Blocked unknown tool:")
                        || tool_summary.starts_with("BLOCKED_BY_READONLY_GUARD:")
                    {
                        false
                    } else if call.name == "run_readonly_pwsh" {
                        serde_json::from_str::<Value>(&tool_payload)
                            .ok()
                            .and_then(|v| v.get("ok").and_then(|b| b.as_bool()))
                            .unwrap_or(true)
                    } else {
                        true
                    };
                    tool_records.push(ChatToolCallRecord {
                        id: call.id.clone(),
                        tool_name: call.name.clone(),
                        tier: "TIER_1".to_string(),
                        args_json: args_str.clone(),
                        output_summary: tool_summary.clone(),
                        duration_ms: ms,
                        success: ok,
                    });

                    let _ = db_cloned.insert_audit_log(
                        "AI_CHAT",
                        &call.name,
                        "TIER_1",
                        &call.arguments.to_string(),
                        &tool_summary,
                        ok,
                        ms as i64,
                    );

                    emit_chat(
                        &app,
                        ChatEventPayload {
                            session_id: session_id.clone(),
                            kind: "tool_done".to_string(),
                            detail: None,
                            tool_name: Some(call.name.clone()),
                            args_json: Some(args_str),
                            output_summary: Some(tool_summary),
                            duration_ms: Some(ms),
                            success: Some(ok),
                            plan: None,
                            message: None,
                        },
                    );

                    llm_messages.push(json!({
                        "role": "tool",
                        "tool_call_id": call.id,
                        "content": tool_payload,
                    }));
                }
            }
            LlmTurnOutput::FinalContent { content } => {
                final_text = strip_thinking_blocks(&content).trim().to_string();
                break;
            }
        }
    }

    let was_canceled = cancel_flag.load(Ordering::SeqCst);

    if final_text.is_empty() {
        if was_canceled {
            final_text = tr("Generation stopped.", "Pembuatan jawaban dihentikan.").to_string();
        } else if proposed_plan.is_some() {
            final_text = tr(
                "I prepared a safe Action Plan below. Please review each step and click **Approve & Execute** when ready.",
                "Saya telah menyiapkan Action Plan aman di bawah ini. Silakan tinjau setiap langkah lalu klik **Setujui & Jalankan** bila sudah siap.",
            )
            .to_string();
        } else {
            final_text = tr(
                "I finished checking the system tools. Let me know if you want a deeper diagnosis or a specific fix.",
                "Pemeriksaan tool sistem selesai. Beri tahu saya jika Anda ingin diagnosis lebih dalam atau perbaikan tertentu.",
            )
            .to_string();
        }
    }

    let tool_calls_json = if tool_records.is_empty() {
        None
    } else {
        serde_json::to_string(&tool_records).ok()
    };
    let action_plan_id = proposed_plan.as_ref().map(|p| p.plan.id.clone());
    let action_plan_json = proposed_plan
        .as_ref()
        .and_then(|p| serde_json::to_string(p).ok());

    let sid = session_id.clone();
    let txt_clone = final_text.clone();
    let saved_row = tokio::task::spawn_blocking(move || {
        db_cloned.insert_chat_message(
            &sid,
            "assistant",
            &txt_clone,
            tool_calls_json.as_deref(),
            action_plan_id.as_deref(),
            action_plan_json.as_deref(),
            None,
        )
    })
    .await
    .map_err(|e| format!("Save assistant message error: {e}"))??;
    crate::account::chat_sync::spawn_push_session(app.clone(), session_id.clone());

    let dto = row_to_dto(saved_row);
    emit_chat(
        &app,
        ChatEventPayload {
            session_id,
            kind: "assistant_message".to_string(),
            detail: None,
            tool_name: None,
            args_json: None,
            output_summary: None,
            duration_ms: None,
            success: Some(true),
            plan: None,
            message: Some(dto.clone()),
        },
    );

    Ok(dto)
}

#[tauri::command]
pub fn get_active_agent_runs(chat_runtime: State<'_, ChatRuntimeState>) -> Vec<SessionRunStatus> {
    chat_runtime.active_agent_runs()
}

#[tauri::command]
pub fn get_session_run_status(
    chat_runtime: State<'_, ChatRuntimeState>,
    session_id: String,
) -> Option<SessionRunStatus> {
    chat_runtime.session_run_status(&session_id)
}

#[tauri::command]
pub async fn approve_chat_action_plan(
    app: AppHandle,
    chat_runtime: State<'_, ChatRuntimeState>,
    telemetry: State<'_, TelemetryState>,
    fleet: State<'_, FleetState>,
    db: State<'_, DbState>,
    session_id: String,
    message_id: String,
    plan_id: String,
    selected_item_ids: Vec<String>,
) -> Result<ChatMessageDto, String> {
    if selected_item_ids.is_empty() {
        return Err(tr(
            "Select at least one action before approving.",
            "Pilih minimal satu tindakan sebelum menyetujui.",
        )
        .to_string());
    }

    let db_cloned = db.inner().clone();
    let sid_read = session_id.clone();
    let msg_row = tokio::task::spawn_blocking(move || db_cloned.get_chat_messages(&sid_read))
        .await
        .map_err(|e| format!("DB task error: {e}"))??
        .into_iter()
        .find(|m| m.id == message_id)
        .ok_or_else(|| "Chat message not found.".to_string())?;

    let mut card: ChatActionPlanCard = msg_row
        .action_plan_json
        .as_deref()
        .ok_or_else(|| "No Action Plan attached to this chat message.".to_string())
        .and_then(|s| serde_json::from_str(s).map_err(|e| format!("Invalid plan JSON: {e}")))?;

    if card.plan.id != plan_id {
        return Err("Target plan_id does not match this message's Action Plan.".to_string());
    }
    if card.status != "AWAITING_HUMAN_APPROVAL" {
        return Err("This Action Plan is no longer awaiting approval.".to_string());
    }
    db.inner().claim_action_plan_for_execution(&plan_id)?;
    chat_runtime.try_claim_plan(&plan_id)?;

    // Persist EXECUTING immediately so a replayed approve cannot run the same plan twice.
    card.status = "EXECUTING".to_string();
    if let Ok(executing_json) = serde_json::to_string(&card) {
        let _ = db.inner().update_chat_message_plan(&message_id, &executing_json);
    }

    // Issue single-use HITL approval token strictly bound to `(plan_id, selected_item_ids)`
    let approval_token = {
        let mut store = chat_runtime
            .token_store
            .lock()
            .map_err(|e| format!("Token lock error: {e}"))?;
        store.issue(&plan_id, &selected_item_ids)?
    };

    card.plan.approval_token = Some(approval_token.clone());
    card.status = "EXECUTING".to_string();
    let _ = db
        .inner()
        .update_action_plan_status(&plan_id, "EXECUTING", Some(&sha256_hex(&approval_token)));

    let tel_before = telemetry.inner().get_latest();
    let has_high_risk = card
        .plan
        .items
        .iter()
        .any(|i| selected_item_ids.contains(&i.id) && i.risk_level == "HIGH");

    let mut restore_point_name: Option<String> = None;
    if has_high_risk && is_current_process_elevated() {
        let db_rp = db.inner().clone();
        let desc = format!("AegisPC Chat Plan {plan_id}");
        if let Ok(Ok(rp_msg)) = tokio::task::spawn_blocking(move || {
            create_windows_restore_point_impl(&db_rp, &desc)
        })
        .await
        {
            restore_point_name = Some(rp_msg);
        }
    }

    let mut done_count = 0usize;
    for item in &mut card.plan.items {
        if !selected_item_ids.contains(&item.id) {
            item.selected = false;
            item.status = "SKIPPED".to_string();
            let _ = db.inner().update_plan_item_status(&item.id, "SKIPPED");
            continue;
        }
        item.selected = true;

        // Enforce HITL token check before EVERY Tier-2 execution
        let auth = chat_runtime
            .token_store
            .lock()
            .map_err(|e| format!("Token lock error: {e}"))
            .and_then(|s| s.verify_and_authorize(&approval_token, &plan_id, &item.id));
        if auth.is_err() {
            item.status = "FAILED".to_string();
            continue;
        }

        item.status = "EXECUTING".to_string();
        let step_start = Instant::now();
        let item_c = item.clone();
        let db_c = db.inner().clone();
        let flt_c = fleet.inner().clone();
        let exec_res = tokio::task::spawn_blocking(move || {
            execute_approved_tier2_tool(&item_c, &db_c, &flt_c)
        })
        .await
        .map_err(|e| format!("Execution task failed: {e}"))
        .and_then(|r| r);
        let ms = step_start.elapsed().as_millis() as i64;

        match exec_res {
            Ok(summary) => {
                item.status = "DONE".to_string();
                done_count += 1;
                let _ = db.inner().update_plan_item_status(&item.id, "DONE");
                let _ = db.inner().insert_audit_log(
                    "CHAT_HITL_APPROVED",
                    &item.tool_name,
                    "TIER_2",
                    &item.tool_args.to_string(),
                    &summary,
                    true,
                    ms,
                );
            }
            Err(err) => {
                item.status = "FAILED".to_string();
                let _ = db.inner().update_plan_item_status(&item.id, "FAILED");
                let _ = db.inner().insert_audit_log(
                    "CHAT_HITL_APPROVED",
                    &item.tool_name,
                    "TIER_2",
                    &item.tool_args.to_string(),
                    &err,
                    false,
                    ms,
                );
            }
        }
    }

    // Revoke single-use token immediately after execution
    if let Ok(mut store) = chat_runtime.token_store.lock() {
        store.revoke();
    }

    tokio::time::sleep(Duration::from_millis(900)).await;
    let tel_after = telemetry.inner().get_latest();
    let ram_saved_gb = ((((i32::from(tel_before.ram_percent) - i32::from(tel_after.ram_percent)) as f64)
        / 100.0)
        * tel_before.ram_total_gb
        * 100.0)
        .round()
        / 100.0;
    let disk_saved_gb = ((tel_after.disk_free_gb - tel_before.disk_free_gb) * 100.0).round() / 100.0;
    let note = tr_owned(
        format!("Verified live telemetry after {done_count} approved action(s)."),
        format!("Telemetri langsung terverifikasi setelah {done_count} tindakan disetujui."),
    );

    card.plan.before_after = Some(BeforeAfterComparisonDto {
        ram_before_percent: i32::from(tel_before.ram_percent),
        ram_after_percent: i32::from(tel_after.ram_percent),
        ram_saved_gb: ram_saved_gb.max(0.0),
        disk_before_free_gb: tel_before.disk_free_gb,
        disk_after_free_gb: tel_after.disk_free_gb,
        disk_saved_gb: disk_saved_gb.max(0.0),
        health_before: i32::from(tel_before.health_score),
        health_after: i32::from(tel_after.health_score),
        verification_note: note,
    });
    card.status = "COMPLETED".to_string();

    let summary_ba = format!(
        "RAM {}% -> {}% | Disk C: {:.1} -> {:.1} GB | Health {} -> {}",
        tel_before.ram_percent,
        tel_after.ram_percent,
        tel_before.disk_free_gb,
        tel_after.disk_free_gb,
        tel_before.health_score,
        tel_after.health_score
    );
    let _ = db.inner().insert_rollback_session(NewRollbackSession {
        trigger_title: card.plan.trigger_title.clone(),
        category: "ai_chat".to_string(),
        summary_before_after: summary_ba,
        saved_ram_mb: (ram_saved_gb.max(0.0) * 1024.0),
        saved_disk_mb: (disk_saved_gb.max(0.0) * 1024.0),
        actions_count: done_count as i64,
        snapshot_payload_json: json!({ "planId": plan_id, "sessionId": session_id }).to_string(),
        restore_point_name,
        can_rollback: card
            .plan
            .items
            .iter()
            .any(|i| i.selected && i.reversible && i.status == "DONE"),
    });
    let _ = db
        .inner()
        .update_action_plan_status(&plan_id, "COMPLETED", None);

    let updated_json = serde_json::to_string(&card)
        .map_err(|e| format!("Failed to serialize completed plan card: {e}"))?;
    let db_u = db.inner().clone();
    let mid_u = message_id.clone();
    tokio::task::spawn_blocking(move || db_u.update_chat_message_plan(&mid_u, &updated_json))
        .await
        .map_err(|e| format!("DB update task failed: {e}"))??;

    let mut updated_row = msg_row;
    updated_row.action_plan_json = Some(serde_json::to_string(&card).unwrap_or_default());
    let dto = row_to_dto(updated_row);
    emit_chat(
        &app,
        ChatEventPayload {
            session_id,
            kind: "assistant_message".to_string(),
            detail: None,
            tool_name: None,
            args_json: None,
            output_summary: None,
            duration_ms: None,
            success: Some(true),
            plan: Some(card),
            message: Some(dto.clone()),
        },
    );
    Ok(dto)
}

#[tauri::command]
pub async fn reject_chat_action_plan(
    app: AppHandle,
    chat_runtime: State<'_, ChatRuntimeState>,
    db: State<'_, DbState>,
    session_id: String,
    message_id: String,
    plan_id: String,
) -> Result<ChatMessageDto, String> {
    if let Ok(mut store) = chat_runtime.token_store.lock() {
        store.revoke();
    }
    let db_c = db.inner().clone();
    let sid_read = session_id.clone();
    let mut msg_row = tokio::task::spawn_blocking(move || db_c.get_chat_messages(&sid_read))
        .await
        .map_err(|e| format!("DB task error: {e}"))??
        .into_iter()
        .find(|m| m.id == message_id)
        .ok_or_else(|| "Chat message not found.".to_string())?;

    let mut card: ChatActionPlanCard = msg_row
        .action_plan_json
        .as_deref()
        .ok_or_else(|| "No Action Plan attached.".to_string())
        .and_then(|s| serde_json::from_str(s).map_err(|e| format!("Invalid plan JSON: {e}")))?;

    if card.plan.id != plan_id {
        return Err("Target plan_id does not match.".to_string());
    }

    card.status = "REJECTED".to_string();
    let _ = db
        .inner()
        .update_action_plan_status(&plan_id, "REJECTED", None);
    let _ = db.inner().insert_audit_log(
        "USER",
        "reject_chat_action_plan",
        "HITL",
        &plan_id,
        "Chat Action Plan rejected by user; zero mutations executed.",
        true,
        0,
    );

    let updated_json = serde_json::to_string(&card)
        .map_err(|e| format!("Failed to serialize rejected plan card: {e}"))?;
    let updated_json_for_db = updated_json.clone();
    let db_u = db.inner().clone();
    let mid_u = message_id.clone();
    tokio::task::spawn_blocking(move || db_u.update_chat_message_plan(&mid_u, &updated_json_for_db))
        .await
        .map_err(|e| format!("DB update task failed: {e}"))??;
    
    msg_row.action_plan_json = Some(updated_json);
    let dto = row_to_dto(msg_row);
    emit_chat(
        &app,
        ChatEventPayload {
            session_id,
            kind: "assistant_message".to_string(),
            detail: None,
            tool_name: None,
            args_json: None,
            output_summary: None,
            duration_ms: None,
            success: Some(true),
            plan: Some(card),
            message: Some(dto.clone()),
        },
    );
    Ok(dto)
}

#[cfg(test)]
mod tests {
    use super::{parse_and_validate_proposed_plan, DuplicateToolGuard};
    use serde_json::json;

    #[test]
    fn propose_action_plan_blocks_protected_windows_processes() {
        let payload_bad = json!({
            "title": "Unsafe Plan",
            "whatHappened": "Test",
            "rootCause": "Test",
            "items": [
                {
                    "title": "Kill svchost",
                    "toolName": "terminate_user_process",
                    "argsJson": "{\"processName\":\"svchost.exe\"}",
                    "whyRecommended": "bad",
                    "riskLevel": "HIGH"
                },
                {
                    "title": "Kill explorer",
                    "toolName": "terminate_user_process",
                    "argsJson": "{\"processName\":\"EXPLORER.EXE\"}",
                    "whyRecommended": "bad",
                    "riskLevel": "HIGH"
                }
            ]
        });
        assert!(parse_and_validate_proposed_plan(&payload_bad, false).is_err());

        let payload_mixed = json!({
            "title": "Mixed Plan",
            "whatHappened": "High RAM",
            "rootCause": "Cache bloat",
            "items": [
                {
                    "title": "Kill svchost",
                    "toolName": "terminate_user_process",
                    "argsJson": "{\"processName\":\"svchost.exe\"}",
                    "whyRecommended": "bad",
                    "riskLevel": "HIGH"
                },
                {
                    "title": "Clean Temp",
                    "toolName": "clean_temp_cache",
                    "argsJson": "{\"targets\":[\"user_temp\"]}",
                    "whyRecommended": "Free disk",
                    "riskLevel": "LOW"
                }
            ]
        });
        let (card, blocked) =
            parse_and_validate_proposed_plan(&payload_mixed, false).expect("safe item kept");
        assert_eq!(card.status, "AWAITING_HUMAN_APPROVAL");
        assert_eq!(card.plan.items.len(), 1);
        assert_eq!(card.plan.items[0].tool_name, "clean_temp_cache");
        assert_eq!(blocked.len(), 1);

        // Fallback: stringified `items` array + structured `toolArgs` object
        let payload_stringified = json!({
            "title": "Stop Leftover Updater",
            "whatHappened": "Old process stayed running",
            "rootCause": "Locked executable during update",
            "items": serde_json::to_string(&json!([
                {
                    "title": "Terminate agy.exe.old",
                    "toolName": "terminate_user_process",
                    "toolArgs": { "processName": "agy.exe.old" },
                    "whyRecommended": "Reclaim ~170 MB RAM",
                    "riskLevel": "MEDIUM"
                }
            ])).expect("serialize items")
        });
        let (card2, blocked2) =
            parse_and_validate_proposed_plan(&payload_stringified, false).expect("stringified items parsed");
        assert!(blocked2.is_empty());
        assert_eq!(card2.plan.items.len(), 1);
        assert_eq!(card2.plan.items[0].tool_args["processName"], "agy.exe.old");

        let lowered = json!({
            "title": "Silent upgrade",
            "whatHappened": "Outdated runtime",
            "rootCause": "Old package",
            "items": [{
                "title": "Upgrade VC runtime",
                "toolName": "winget_install_or_upgrade",
                "toolArgs": { "packageId": "Microsoft.VisualStudioCode" },
                "whyRecommended": "stability",
                "riskLevel": "LOW"
            }]
        });
        let (card3, _) = parse_and_validate_proposed_plan(&lowered, false).expect("winget kept");
        assert_eq!(card3.plan.items[0].risk_level, "HIGH");
        assert!(card3.plan.items[0].command_preview.contains("Microsoft.VisualStudioCode")
            || card3.plan.items[0].tool_args["packageId"] == "Microsoft.VisualStudioCode");

        let pwsh_alias = json!({
            "title": "Flush DNS",
            "whatHappened": "Stale DNS",
            "rootCause": "Cache",
            "items": [{
                "title": "Flush DNS",
                "toolName": "run_pwsh_command",
                "toolArgs": { "command": "ipconfig /flushdns", "description": "Flush DNS cache" },
                "whyRecommended": "refresh resolver",
                "riskLevel": "LOW"
            }]
        });
        let (card4, _) = parse_and_validate_proposed_plan(&pwsh_alias, false).expect("pwsh alias");
        assert_eq!(card4.plan.items[0].tool_args["script"], "ipconfig /flushdns");
        assert_eq!(card4.plan.items[0].command_preview, "ipconfig /flushdns");
        assert_ne!(card4.plan.items[0].risk_level, "LOW");
    }

    #[test]
    fn single_flight_rejects_overlapping_session_generation() {
        let runtime = super::ChatRuntimeState::default();
        let first = runtime.try_begin_session_run("sess-1").expect("first run starts");
        let second = runtime.try_begin_session_run("sess-1");
        assert!(second.is_err());
        runtime.finish_session_run("sess-1");
        assert!(runtime.try_begin_session_run("sess-1").is_ok());
        first.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    #[test]
    fn run_status_survives_until_lock_release_and_hides_approval_token() {
        let runtime = super::ChatRuntimeState::default();
        let _flag = runtime.try_begin_session_run("sess-live").expect("run starts");
        let started = runtime.session_run_status("sess-live").expect("status");
        assert!(started.is_running);
        assert_eq!(started.phase, "thinking");

        runtime.note_chat_event(&super::ChatEventPayload {
            session_id: "sess-live".to_string(),
            kind: "tool_start".to_string(),
            detail: None,
            tool_name: Some("get_disk_health".to_string()),
            args_json: Some("{}".to_string()),
            output_summary: None,
            duration_ms: None,
            success: None,
            plan: None,
            message: None,
        });
        let executing = runtime.session_run_status("sess-live").expect("tool status");
        assert_eq!(executing.phase, "executing_tool");
        assert_eq!(executing.active_tool_name.as_deref(), Some("get_disk_health"));

        let mut plan = super::ChatActionPlanCard {
            status: "AWAITING_HUMAN_APPROVAL".to_string(),
            plan: crate::agent::ActionPlanDto {
                id: "plan-live".to_string(),
                scenario_id: None,
                created_at: "now".to_string(),
                trigger_title: "Disk".to_string(),
                plain_summary: "Check".to_string(),
                root_cause: "Health".to_string(),
                total_estimated_savings: "0".to_string(),
                auto_snapshot_ready: false,
                approval_token: Some("secret-token".to_string()),
                items: Vec::new(),
                before_after: None,
            },
        };
        runtime.note_chat_event(&super::ChatEventPayload {
            session_id: "sess-live".to_string(),
            kind: "plan_proposed".to_string(),
            detail: None,
            tool_name: None,
            args_json: None,
            output_summary: None,
            duration_ms: None,
            success: Some(true),
            plan: Some(plan.clone()),
            message: None,
        });
        runtime.finish_session_run("sess-live");
        let finished = runtime.session_run_status("sess-live").expect("finished");
        assert!(!finished.is_running);
        assert_eq!(finished.phase, "awaiting_approval");
        assert_eq!(
            finished.pending_approval.as_ref().and_then(|card| card.plan.approval_token.as_deref()),
            None
        );
        assert_eq!(finished.pending_approval_plan_id.as_deref(), Some("plan-live"));
        assert!(runtime.active_agent_runs().iter().any(|run| run.session_id == "sess-live"));
        assert!(runtime.try_begin_session_run("sess-live").is_ok());
        plan.plan.approval_token = None;
    }

    #[test]
    fn prevents_identical_repeated_tool_call_loops() {
        let mut guard = DuplicateToolGuard::default();
        assert!(guard.check_and_record("get_hardware_profile", &json!({})));
        assert!(!guard.check_and_record("get_hardware_profile", &json!({})));
        assert!(guard.check_and_record("list_top_processes", &json!({ "limit": 8 })));
        assert!(!guard.check_and_record("list_top_processes", &json!({ "limit": 8 })));
        assert!(guard.check_and_record("list_top_processes", &json!({ "limit": 12 })));
    }
}
