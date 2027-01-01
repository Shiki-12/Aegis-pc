//! Remote RPC executor for paired Android phones.
//! Read-only actions work whenever Cloud Remote is on. Mutating control requires
//! `allowRemoteControl` and still goes through the Protected Process Denylist / HITL tools.

use crate::agent::client::RawLlmPlanItem;
use crate::agent::tool_registry::{
    execute_approved_tier2_tool, validate_proposed_plan_item, PlanItemDto,
};
use crate::db::DbState;
use crate::fleet::FleetState;
use crate::monitor::hidden_command;
use crate::monitor::processes::{
    run_safe_ram_trim_impl, terminate_app_group_impl, terminate_process_safe_impl,
};
use crate::preferences::load_preferences;
use crate::relay::e2ee::unix_ms_now;
use crate::relay::keys::PairedPhone;
use crate::relay::messages::{
    show_device_message_toast, validate_incoming_send_message, RelayMessage,
};
use crate::relay::{CloudRelayState, EVENT_RELAY_MESSAGE};
use crate::tools::denylist::is_protected_process;
use crate::tools::tier1_readonly::{
    check_driver_health_impl, get_thermal_and_power_impl, read_windows_event_logs_impl,
    scan_reclaimable_cache_impl,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};
use uuid::Uuid;

const MAX_SCAN_BYTES: usize = 24 * 1024;
const CONTROL_ACTIONS: &[&str] = &[
    "kill_process",
    "focus_boost",
    "flush_dns",
    "lock_screen",
    "sleep_pc",
    "toggle_pill",
    "deep_audit",
];

#[derive(Clone)]
struct StagedPlan {
    plan_id: String,
    title: String,
    items: Vec<PlanItemDto>,
}

fn staged_plans() -> &'static Mutex<HashMap<String, StagedPlan>> {
    static PLANS: OnceLock<Mutex<HashMap<String, StagedPlan>>> = OnceLock::new();
    PLANS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn control_requires_flag(action: &str) -> bool {
    matches!(action, "approve_plan" | "reject_plan" | "control_action")
}

pub fn reject_if_control_disabled(allow_remote_control: bool, action: &str) -> Option<Value> {
    if control_requires_flag(action) && !allow_remote_control {
        Some(json!({
            "ok": false,
            "errorCode": "REMOTE_CONTROL_DISABLED",
            "error": "Remote control is turned off on this PC."
        }))
    } else {
        None
    }
}

pub fn is_whitelisted_control_action(action: &str) -> bool {
    CONTROL_ACTIONS.contains(&action)
}

/// Resolves the desired Floating Pill target state for `control_action` -> `toggle_pill`.
/// If `params.enabled` is explicitly provided, honors that boolean; otherwise inverts `currently_open`.
pub fn resolve_toggle_pill_target(params: &Value, currently_open: bool) -> bool {
    match params.get("enabled").and_then(|v| v.as_bool()) {
        Some(explicit) => explicit,
        None => !currently_open,
    }
}

pub fn process_is_blocked(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    is_protected_process(&lower)
        || lower.contains("aegis")
        || lower == "aegis-pc.exe"
        || lower == "aegispc.exe"
}

pub async fn execute_rpc(
    app: &AppHandle,
    action: &str,
    params: &Value,
    allow_remote_control: bool,
    from_phone: Option<&PairedPhone>,
) -> Value {
    if let Some(denied) = reject_if_control_disabled(allow_remote_control, action) {
        return denied;
    }
    match action {
        "ping_sync" => ping_sync(allow_remote_control),
        "remote_scan" => remote_scan(app, params),
        "stage_plan" => stage_plan(app, params),
        "approve_plan" => approve_plan(app, params).await,
        "reject_plan" => reject_plan_with_db(app, params),
        "control_action" => control_action(app, params).await,
        "send_message" => handle_send_message(app, params, from_phone),
        "resync" => resync(app, allow_remote_control),
        _ => json!({
            "ok": false,
            "errorCode": "INVALID_ACTION",
            "error": "Unsupported remote action."
        }),
    }
}

fn handle_send_message(
    app: &AppHandle,
    params: &Value,
    from_phone: Option<&PairedPhone>,
) -> Value {
    let prefs = load_preferences();
    let default_sender = from_phone
        .map(|p| p.mobile_name.as_str())
        .unwrap_or("Phone");
    let valid = match validate_incoming_send_message(params, default_sender, prefs.cloud_remote_enabled) {
        Ok(v) => v,
        Err(err_val) => return err_val,
    };

    let delivered_at = unix_ms_now();
    let msg = RelayMessage {
        message_id: valid.message_id.clone(),
        direction: "incoming".to_string(),
        mobile_device_id: from_phone
            .map(|p| p.mobile_device_id.clone())
            .unwrap_or_default(),
        sender_name: valid.sender_name.clone(),
        title: valid.title.clone(),
        body: valid.body.clone(),
        urgent: valid.urgent,
        timestamp_ms: delivered_at,
    };

    if let Some(relay_state) = app.try_state::<CloudRelayState>() {
        relay_state.record_message(app, msg.clone());
    } else if let Some(db) = app.try_state::<DbState>() {
        let _ = db.insert_relay_message(&(&msg).into());
    }

    let _ = app.emit(EVENT_RELAY_MESSAGE, msg.clone());
    show_device_message_toast(app, &msg.sender_name, &msg.title, &msg.body, msg.urgent);

    json!({
        "ok": true,
        "messageId": valid.message_id,
        "deliveredAt": delivered_at
    })
}

fn ping_sync(allow_remote_control: bool) -> Value {
    let prefs = load_preferences();
    json!({
        "ok": true,
        "desktopName": std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".to_string()),
        "appVersion": env!("CARGO_PKG_VERSION"),
        "cloudRemoteEnabled": prefs.cloud_remote_enabled,
        "allowRemoteControl": allow_remote_control,
        "timestamp": chrono::Utc::now().timestamp_millis()
    })
}

fn clip_json(value: Value) -> Value {
    let encoded = serde_json::to_vec(&value).unwrap_or_default();
    if encoded.len() <= MAX_SCAN_BYTES {
        return value;
    }
    json!({
        "ok": true,
        "truncated": true,
        "note": "Diagnostic payload was clipped to 24 KB."
    })
}

fn remote_scan(app: &AppHandle, params: &Value) -> Value {
    let scope = params
        .get("scope")
        .and_then(|v| v.as_str())
        .unwrap_or("quick");
    let telemetry = app
        .try_state::<crate::daemon::TelemetryState>()
        .map(|s| s.get_latest());
    let details = app
        .try_state::<crate::monitor::MonitorState>()
        .map(|m| m.sample_remote_details());

    let (battery_pct, battery_charging) = crate::monitor::thermal::read_battery_telemetry();
    let mut out = json!({
        "ok": true,
        "scope": scope,
        "healthScore": telemetry.as_ref().map(|t| t.health_score).unwrap_or(0),
        "cpuPct": telemetry.as_ref().map(|t| t.cpu_percent).unwrap_or(0),
        "ramPct": telemetry.as_ref().map(|t| t.ram_percent).unwrap_or(0),
        "ramUsedGb": telemetry.as_ref().map(|t| t.ram_used_gb).unwrap_or(0.0),
        "ramTotalGb": telemetry.as_ref().map(|t| t.ram_total_gb).unwrap_or(0.0),
        "diskFreeGb": telemetry.as_ref().map(|t| t.disk_free_gb).unwrap_or(0.0),
        "diskPct": telemetry.as_ref().map(|t| 100u8.saturating_sub(t.disk_free_percent)).unwrap_or(0),
        "batteryPct": battery_pct,
        "batteryCharging": battery_charging,
    });

    if matches!(scope, "processes" | "full" | "quick") {
        if let Some((grouped, _, _)) = details.as_ref() {
            let top: Vec<Value> = grouped
                .apps
                .iter()
                .take(12)
                .map(|app| {
                    json!({
                        "name": app.friendly_name,
                        "cpu": app.total_cpu_percent,
                        "ramMb": app.total_ram_mb,
                        "pids": app.pids,
                        "protected": app.is_protected || app.is_self_runtime
                    })
                })
                .collect();
            out["topApps"] = json!(top);
        }
    }
    if matches!(scope, "network" | "full") {
        if let Some((_, net, _)) = details.as_ref() {
            out["netDownMbps"] = json!((net.total_download_bps as f64) / 125_000.0);
            out["netUpMbps"] = json!((net.total_upload_bps as f64) / 125_000.0);
            out["established"] = json!(net.established_count);
        }
    }
    if matches!(scope, "storage" | "full" | "quick") {
        let cache = scan_reclaimable_cache_impl();
        out["reclaimableTargets"] = json!(cache.len());
        out["reclaimableMb"] = json!(cache.iter().map(|c| c.size_mb).sum::<f64>());
    }
    if matches!(scope, "thermal" | "full") {
        let _ = get_thermal_and_power_impl();
        if let Some((_, _, snap)) = details.as_ref() {
            if let Some(t) = snap {
                out["tempC"] = json!(t.cpu_temp_c.or(t.gpu_temp_c));
            }
        }
    }
    if matches!(scope, "events" | "full") {
        let events = read_windows_event_logs_impl(24, 8);
        out["recentEvents"] = json!(events.iter().take(8).map(|e| json!({
            "source": e.provider_name,
            "id": e.event_id,
            "level": e.level,
            "message": e.plain_explanation.chars().take(180).collect::<String>()
        })).collect::<Vec<_>>());
        let drivers = check_driver_health_impl();
        out["problemDevices"] = json!(drivers.problem_devices.len());
    }
    clip_json(out)
}

fn stage_plan(app: &AppHandle, params: &Value) -> Value {
    let title = params
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Remote action plan")
        .chars()
        .take(80)
        .collect::<String>();
    let summary = params
        .get("summary")
        .and_then(|v| v.as_str())
        .unwrap_or("Review the proposed safe actions before anything changes.")
        .chars()
        .take(240)
        .collect::<String>();
    let actions = params
        .get("actions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if actions.is_empty() {
        return json!({ "ok": false, "errorCode": "EMPTY_PLAN", "error": "Provide at least one action." });
    }
    let mut items = Vec::new();
    for (idx, raw_val) in actions.iter().enumerate() {
        let raw: RawLlmPlanItem = match serde_json::from_value(raw_val.clone()) {
            Ok(v) => v,
            Err(_) => {
                return json!({
                    "ok": false,
                    "errorCode": "INVALID_PLAN_ITEM",
                    "error": "Each action must include a whitelisted toolName."
                });
            }
        };
        match validate_proposed_plan_item(idx, raw, false) {
            Ok(item) => items.push(item),
            Err(reason) => {
                return json!({
                    "ok": false,
                    "errorCode": "PLAN_REJECTED",
                    "error": reason
                });
            }
        }
    }
    let plan_id = format!("plan-{}", Uuid::new_v4().simple());
    let risk_level = items
        .iter()
        .map(|i| i.risk_level.as_str())
        .max_by_key(|r| match *r {
            "HIGH" => 3,
            "MEDIUM" => 2,
            _ => 1,
        })
        .unwrap_or("LOW")
        .to_string();
    if let Some(db) = app.try_state::<DbState>() {
        let rows: Vec<_> = items
            .iter()
            .map(|item| {
                (
                    item.id.clone(),
                    item.title.clone(),
                    item.why_recommended.clone(),
                    item.risk_level.clone(),
                    item.tool_name.clone(),
                    item.tool_args.to_string(),
                    item.reversible,
                    item.selected,
                )
            })
            .collect();
        let _ = db.save_action_plan(
            &plan_id,
            &title,
            &summary,
            "Remote plan staged from a paired phone.",
            "AWAITING_HUMAN_APPROVAL",
            &rows,
        );
    }
    if let Ok(mut guard) = staged_plans().lock() {
        guard.insert(
            plan_id.clone(),
            StagedPlan {
                plan_id: plan_id.clone(),
                title: title.clone(),
                items: items.clone(),
            },
        );
    }
    json!({
        "ok": true,
        "planId": plan_id,
        "title": title,
        "summary": summary,
        "riskLevel": risk_level,
        "actions": items.iter().map(|item| json!({
            "id": item.id,
            "title": item.title,
            "toolName": item.tool_name,
            "riskLevel": item.risk_level
        })).collect::<Vec<_>>()
    })
}

async fn approve_plan(app: &AppHandle, params: &Value) -> Value {
    let plan_id = params
        .get("planId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let staged = staged_plans()
        .lock()
        .ok()
        .and_then(|g| g.get(&plan_id).cloned());
    let Some(plan) = staged else {
        return json!({ "ok": false, "errorCode": "PLAN_NOT_FOUND", "error": "No staged plan matches that planId." });
    };
    let Some(db) = app.try_state::<DbState>() else {
        return json!({ "ok": false, "error": "Local database is unavailable." });
    };
    let Some(fleet) = app.try_state::<FleetState>() else {
        return json!({ "ok": false, "error": "Fleet state is unavailable." });
    };
    if let Err(e) = db.claim_action_plan_for_execution(&plan.plan_id) {
        return json!({ "ok": false, "error": e });
    }
    let token = Uuid::new_v4().to_string();
    let token_hash = {
        use sha2::{Digest, Sha256};
        hex::encode(Sha256::digest(token.as_bytes()))
    };
    let _ = db.update_action_plan_status(&plan.plan_id, "EXECUTING", Some(&token_hash));

    let before = app
        .try_state::<crate::daemon::TelemetryState>()
        .map(|s| s.get_latest());
    let mut results = Vec::new();
    let mut ok = true;
    for item in &plan.items {
        if process_item_blocked(item) {
            ok = false;
            results.push(json!({ "id": item.id, "ok": false, "error": "Protected process blocked." }));
            continue;
        }
        match execute_approved_tier2_tool(item, db.inner(), fleet.inner()) {
            Ok(summary) => results.push(json!({ "id": item.id, "ok": true, "summary": summary })),
            Err(err) => {
                ok = false;
                results.push(json!({ "id": item.id, "ok": false, "error": err }));
            }
        }
    }
    let after = app
        .try_state::<crate::daemon::TelemetryState>()
        .map(|s| s.get_latest());
    let _ = db.insert_rollback_session(crate::db::NewRollbackSession {
        trigger_title: plan.title.clone(),
        category: "REMOTE_HITL".to_string(),
        summary_before_after: format!(
            "health {} -> {}",
            before.as_ref().map(|t| t.health_score).unwrap_or(0),
            after.as_ref().map(|t| t.health_score).unwrap_or(0)
        ),
        saved_ram_mb: 0.0,
        saved_disk_mb: 0.0,
        actions_count: plan.items.len() as i64,
        snapshot_payload_json: json!({ "planId": plan.plan_id, "results": results }).to_string(),
        restore_point_name: None,
        can_rollback: false,
    });
    let _ = db.insert_audit_log(
        "REMOTE_PHONE",
        "approve_plan",
        "TIER_2",
        &json!({ "planId": plan.plan_id }).to_string(),
        if ok { "Remote plan executed." } else { "Remote plan finished with errors." },
        ok,
        0,
    );
    let _ = db.update_action_plan_status(
        &plan.plan_id,
        if ok { "COMPLETED" } else { "FAILED" },
        None,
    );
    if let Ok(mut guard) = staged_plans().lock() {
        guard.remove(&plan.plan_id);
    }
    json!({
        "ok": ok,
        "planId": plan.plan_id,
        "results": results
    })
}

fn process_item_blocked(item: &PlanItemDto) -> bool {
    if item.tool_name != "terminate_user_process" {
        return false;
    }
    let name = item
        .tool_args
        .get("processName")
        .or_else(|| item.tool_args.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    process_is_blocked(name)
}

fn reject_plan(params: &Value) -> Value {
    let plan_id = params
        .get("planId")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if let Ok(mut guard) = staged_plans().lock() {
        guard.remove(&plan_id);
    }
    json!({ "ok": true, "planId": plan_id, "status": "REJECTED" })
}

fn reject_plan_with_db(app: &AppHandle, params: &Value) -> Value {
    let result = reject_plan(params);
    if let Some(plan_id) = params.get("planId").and_then(|v| v.as_str()) {
        if let Some(db) = app.try_state::<DbState>() {
            let _ = db.update_action_plan_status(plan_id, "REJECTED", None);
        }
    }
    result
}

async fn control_action(app: &AppHandle, params: &Value) -> Value {
    let action = params
        .get("name")
        .or_else(|| params.get("action"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !is_whitelisted_control_action(action) {
        return json!({
            "ok": false,
            "errorCode": "INVALID_ACTION",
            "error": "That remote control action is not allowed."
        });
    }
    match action {
        "kill_process" => kill_process(params),
        "focus_boost" => match run_safe_ram_trim_impl() {
            Ok(res) => json!({ "ok": true, "trimmedProcesses": res.trimmed_processes }),
            Err(e) => json!({ "ok": false, "error": e }),
        },
        "flush_dns" => flush_dns(),
        "lock_screen" => lock_screen(),
        "sleep_pc" => sleep_pc(),
        "toggle_pill" => {
            let currently_open = crate::pill_window::is_pill_active(app);
            let target = resolve_toggle_pill_target(params, currently_open);
            match crate::pill_window::toggle_floating_pill(app.clone(), Some(target)).await {
                Ok(open) => json!({
                    "ok": true,
                    "action": "toggle_pill",
                    "pillActive": open
                }),
                Err(e) => json!({
                    "ok": false,
                    "action": "toggle_pill",
                    "pillActive": crate::pill_window::is_pill_active(app),
                    "error": e
                }),
            }
        }
        "deep_audit" => {
            let _ = app.emit("aegis://remote-trigger-audit", "deep_audit");
            json!({ "ok": true, "started": true })
        }
        _ => json!({ "ok": false, "errorCode": "INVALID_ACTION" }),
    }
}

fn kill_process(params: &Value) -> Value {
    if let Some(pid) = params.get("pid").and_then(|v| v.as_u64()) {
        let mut name = params
            .get("appName")
            .or_else(|| params.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if name.is_empty() {
            if let Ok(mut sys) = sysinfo::System::new() {
                sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
                if let Some(proc_info) = sys.process(sysinfo::Pid::from_u32(pid as u32)) {
                    name = proc_info.name().to_string_lossy().into_owned();
                }
            }
        }
        if !name.is_empty() && process_is_blocked(&name) {
            return json!({ "ok": false, "errorCode": "PROTECTED_PROCESS", "error": "That process is protected." });
        }
        match terminate_process_safe_impl(pid as u32, &name) {
            Ok(msg) => json!({ "ok": true, "summary": msg }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    } else if let Some(app_name) = params.get("appName").and_then(|v| v.as_str()) {
        if process_is_blocked(app_name) {
            return json!({ "ok": false, "errorCode": "PROTECTED_PROCESS", "error": "That process is protected." });
        }
        match terminate_app_group_impl(app_name, Vec::new()) {
            Ok(msg) => json!({ "ok": true, "summary": msg }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    } else {
        json!({ "ok": false, "error": "Provide pid or appName." })
    }
}

fn flush_dns() -> Value {
    match hidden_command("ipconfig").args(["/flushdns"]).output() {
        Ok(out) if out.status.success() => json!({ "ok": true }),
        Ok(out) => json!({ "ok": false, "error": String::from_utf8_lossy(&out.stderr).to_string() }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    }
}

fn lock_screen() -> Value {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Shutdown::LockWorkStation;
        match unsafe { LockWorkStation() } {
            Ok(()) => json!({ "ok": true }),
            Err(e) => json!({ "ok": false, "error": e.to_string() }),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        json!({ "ok": false, "error": "Lock is supported on Windows only." })
    }
}

fn sleep_pc() -> Value {
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::System::Power::SetSuspendState;
        let ok = unsafe { SetSuspendState(0, 1, 0) };
        if ok != 0 {
            json!({ "ok": true })
        } else {
            match hidden_command("rundll32")
                .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                .output()
            {
                Ok(_) => json!({ "ok": true, "fallback": true }),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        json!({ "ok": false, "error": "Sleep is supported on Windows only." })
    }
}

fn resync(app: &AppHandle, allow_remote_control: bool) -> Value {
    let scan = remote_scan(app, &json!({ "scope": "quick" }));
    let runs = app
        .try_state::<crate::agent::chat::ChatRuntimeState>()
        .map(|s| s.active_agent_runs())
        .unwrap_or_default();
    json!({
        "ok": true,
        "status": ping_sync(allow_remote_control),
        "snapshot": scan,
        "activeRuns": runs
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_rpc_rejects_control_when_disabled_and_enforces_denylist() {
        let denied = reject_if_control_disabled(false, "approve_plan").expect("must deny");
        assert_eq!(denied["errorCode"], "REMOTE_CONTROL_DISABLED");
        assert!(reject_if_control_disabled(false, "ping_sync").is_none());
        assert!(reject_if_control_disabled(false, "send_message").is_none());
        assert!(reject_if_control_disabled(true, "control_action").is_none());
        assert!(!is_whitelisted_control_action("run_pwsh_command"));
        assert!(is_whitelisted_control_action("flush_dns"));
        assert!(process_is_blocked("lsass.exe"));
        assert!(process_is_blocked("aegis-pc.exe"));
        assert!(!process_is_blocked("notepad.exe"));
    }

    #[test]
    fn toggle_pill_honors_explicit_enabled_and_inverts_when_omitted() {
        // Explicit true/false always wins regardless of current window state
        assert!(resolve_toggle_pill_target(&json!({ "name": "toggle_pill", "enabled": true }), false));
        assert!(resolve_toggle_pill_target(&json!({ "name": "toggle_pill", "enabled": true }), true));
        assert!(!resolve_toggle_pill_target(&json!({ "name": "toggle_pill", "enabled": false }), true));
        assert!(!resolve_toggle_pill_target(&json!({ "name": "toggle_pill", "enabled": false }), false));

        // Omitted `enabled` inverts the actual current state of floating-pill
        assert!(resolve_toggle_pill_target(&json!({ "name": "toggle_pill" }), false));
        assert!(!resolve_toggle_pill_target(&json!({ "name": "toggle_pill" }), true));
    }

    #[test]
    fn send_message_rpc_validation_enforces_limits_and_allows_without_remote_control() {
        assert!(!control_requires_flag("send_message"));
        assert!(reject_if_control_disabled(false, "send_message").is_none());

        let ok = validate_incoming_send_message(
            &json!({
                "messageId": "m-42",
                "title": "  Urgent Ping  ",
                "body": "Check render progress",
                "urgent": true,
                "senderName": "Infinix X6873"
            }),
            "Fallback",
            true,
        )
        .expect("valid send_message must pass");
        assert_eq!(ok.message_id, "m-42");
        assert_eq!(ok.title, "Urgent Ping");
        assert_eq!(ok.body, "Check render progress");
        assert!(ok.urgent);
        assert_eq!(ok.sender_name, "Infinix X6873");

        let err = validate_incoming_send_message(
            &json!({ "messageId": "m-43", "title": "Hi", "body": "   " }),
            "Phone",
            true,
        )
        .expect_err("empty body must be rejected");
        assert_eq!(err["errorCode"], "INVALID_MESSAGE");
    }
}
