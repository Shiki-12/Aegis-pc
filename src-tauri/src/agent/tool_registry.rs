//! Autonomous Agent Tool Registry (`src-tauri/src/agent/tool_registry.rs`).
//! - Defines strict OpenAI JSON Schemas for all Tier-1 Read-Only tools (`get_fleet_summary` only when Fleet Server).
//! - Sanitizes (`<USER>`) and truncates (<= 4,000 chars) every tool output before sending to the LLM API.
//! - Strictly validates LLM-proposed Tier-2 actions against whitelist & `denylist.rs` before HITL presentation.
//! - Dispatches approved Tier-2 actions deterministically through existing Rust modules.

use crate::agent::client::RawLlmPlanItem;
use crate::daemon::TelemetryState;
use crate::db::DbState;
use crate::fleet::{FleetRole, FleetState};
use crate::i18n::{tr, tr_owned};
use crate::monitor::hardware::get_hardware_profile_cached;
use crate::monitor::startup_services::{collect_startup_and_services, toggle_startup_app_impl};
#[cfg(target_os = "windows")]
use crate::monitor::hidden_command;
use crate::monitor::MonitorState;
use crate::tools::denylist::{is_protected_process, sanitize_user_path};
use crate::tools::pwsh_harness::{
    execute_approved_pwsh, execute_readonly_pwsh, validate_tier2_pwsh_safety,
};
use crate::tools::tier1_readonly::{
    check_driver_health_impl, check_winget_packages_impl, get_thermal_and_power_impl,
    inspect_safe_folders_impl, read_windows_event_logs_impl, scan_reclaimable_cache_impl,
};
use crate::tools::tier2_mutating::{
    clean_temp_cache_impl, restart_problem_device_impl, set_power_profile_impl,
    validate_winget_package_id, winget_repair_package_impl, winget_upgrade_package_impl,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const MAX_TOOL_OUTPUT_CHARS: usize = 4_000;

/// Exact Tier-2 whitelisted tool names allowed from LLM Action Plans.
pub const ALLOWED_TIER2_TOOLS: &[&str] = &[
    "clean_temp_cache",
    "terminate_user_process",
    "disable_startup_item",
    "set_power_profile",
    "winget_install_or_upgrade",
    "winget_repair_package",
    "flush_network_and_dns",
    "run_safe_ram_trim",
    "restart_problem_device",
    "fleet_dispatch_action",
    "run_pwsh_command",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItemDto {
    pub id: String,
    pub title: String,
    pub why_recommended: String,
    pub risk_level: String,
    pub estimated_impact: String,
    pub reversible: bool,
    pub reversibility_label: String,
    pub tool_name: String,
    pub tool_args: Value,
    /// Exact command / argument payload shown on the HITL approval card.
    #[serde(default)]
    pub command_preview: String,
    pub selected: bool,
    pub status: String,
}

/// Applies privacy path masking (`C:\Users\<USER>\...`) and caps payload length safely on UTF-8 boundaries.
pub fn sanitize_and_truncate(raw: &str, max_chars: usize) -> String {
    let masked = sanitize_user_path(raw);
    if masked.chars().count() <= max_chars {
        return masked;
    }
    let mut out: String = masked.chars().take(max_chars).collect();
    out.push_str("\n... [truncated]");
    out
}

/// Streamlined OpenAI-compatible tool catalog sent to the LLM (5 core read-only tools +
/// Returns whether a Tier-2 tool is permitted under the active platform capabilities.
pub fn is_tier2_tool_supported(
    tool: &str,
    caps: &crate::platform::PlatformCapabilities,
) -> bool {
    match tool {
        "clean_temp_cache" => caps.cache_cleanup,
        "terminate_user_process" => true,
        "disable_startup_item" => caps.xdg_autostart || caps.task_manager_startup,
        "set_power_profile" => caps.power_profile_mutations,
        "winget_install_or_upgrade" | "winget_repair_package" => {
            caps.winget && caps.package_mutations
        }
        "flush_network_and_dns" => {
            caps.powershell_diagnostics
                || (cfg!(target_os = "linux")
                    && crate::platform::helper::probe_helper_status().available)
        }
        "run_pwsh_command" => caps.powershell_diagnostics,
        "run_safe_ram_trim" => caps.ram_trim,
        "restart_problem_device" => caps.hardware_mutations,
        "fleet_dispatch_action" => true,
        _ => false,
    }
}

/// Builds the streamlined tool schema array (core telemetry + platform-appropriate diagnostics +
/// optional `get_fleet_summary` + optional HITL `propose_action_plan`).
/// Legacy Tier-1 functions remain intact in `tier1_readonly.rs` and `execute_tier1_tool()`.
pub fn get_agent_tools_schema(include_fleet: bool, include_propose_plan: bool) -> Vec<Value> {
    let caps = crate::platform::collect_platform_capabilities();
    let mut tools = vec![
        json!({
            "type": "function",
            "function": {
                "name": "get_system_telemetry",
                "description": if caps.powershell_diagnostics {
                    "Get live Windows CPU %, RAM GB/%, Disk C: free GB/%, uptime, Health Score, plus concise thermal and power plan summary (<10ms)."
                } else {
                    "Get live system CPU %, RAM GB/%, root disk free GB/%, uptime, Health Score, plus concise thermal and power profile summary (<10ms)."
                },
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_hardware_profile",
                "description": "Get cached hardware specs (About Computer): OS build, CPU model/cores/cache, RAM & slots (when accessible), GPU/VRAM, Display, NVMe/SSD health, Motherboard/BIOS, and Battery.",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "list_top_processes",
                "description": "List heaviest grouped applications with RAM MB/%, CPU %, PIDs, and isProtected flag.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 20, "description": "Max apps to return (default 8)" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_network_hogs",
                "description": "List top applications consuming internet bandwidth (downloadMbps, uploadMbps, sessionTotalMb).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "limit": { "type": "integer", "minimum": 1, "maximum": 15, "description": "Max apps to return (default 6)" }
                    }
                }
            }
        }),
    ];

    if caps.powershell_diagnostics {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "run_readonly_pwsh",
                "description": "Run a flexible read-only PowerShell diagnostic guarded by Rust static checks + native PowerShell AST Parser::ParseInput. Use for process forensics (path, parent PID, command line, Authenticode signature), TCP/UDP ports, Event Viewer crash logs, Windows Services, Scheduled Tasks, PnP drivers, winget upgrade/list, caches, PATH, Docker/WSL, or directory metadata. Mutations and secret files (.env, .ssh, cookies, credentials) are strictly blocked.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "script": {
                            "type": "string",
                            "description": "Read-only PowerShell script (max 2000 chars, no redirection, no backticks). Pipe through Select-Object -First 20 and ConvertTo-Json -Depth 3 -Compress for compact output."
                        },
                        "reason": {
                            "type": "string",
                            "description": "Short plain-language reason describing what this inspection checks."
                        }
                    },
                    "required": ["script", "reason"]
                }
            }
        }));
    } else {
        // Non-Windows platforms expose native read-only diagnostic probes instead of PowerShell.
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "read_windows_event_logs",
                "description": "Read recent system crash and error events from the native journal (read-only, sanitized paths).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "hours": { "type": "integer", "minimum": 1, "maximum": 168, "description": "Lookback window in hours (default 48)" }
                    }
                }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "audit_startup_items",
                "description": "List desktop autostart entries and whether they are enabled.",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "scan_reclaimable_cache",
                "description": "Scan whitelisted user cache directories and XDG Trash sizes (read-only).",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "check_driver_health",
                "description": "Inspect PCI/kernel driver bindings and firmware inventory (read-only).",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "check_winget_packages",
                "description": "Check available package updates via native package managers (DNF/APT/pacman/zypper/Flatpak, read-only).",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "inspect_safe_folders",
                "description": "Inspect metadata-only sizes inside whitelisted safe scopes (crash_dumps, temp_breakdown, app_caches).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "scope": { "type": "string", "enum": ["crash_dumps", "temp_breakdown", "app_caches"] }
                    },
                    "required": ["scope"]
                }
            }
        }));
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "get_thermal_and_power",
                "description": "Read native thermal sensors, battery/AC status, and active power profile (read-only).",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
    }

    if include_fleet {
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "get_fleet_summary",
                "description": "Summarize connected Fleet Client PCs: specs, live CPU/RAM/Mbps, online status, and watchlist flags.",
                "parameters": { "type": "object", "properties": {}, "additionalProperties": false }
            }
        }));
    }

    if include_propose_plan {
        let allowed_plan_tools: Vec<&str> = ALLOWED_TIER2_TOOLS
            .iter()
            .copied()
            .filter(|tool| {
                (*tool != "fleet_dispatch_action" || include_fleet)
                    && is_tier2_tool_supported(tool, &caps)
            })
            .collect();
        tools.push(json!({
            "type": "function",
            "function": {
                "name": "propose_action_plan",
                "description": "Propose a safe Human-in-the-Loop Action Plan whenever system changes are needed. NEVER executes automatically; the user reviews checkboxes and exact commands, then clicks Approve & Execute.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "Short clear plan title" },
                        "whatHappened": { "type": "string", "description": "1-2 plain sentences summarizing the issue" },
                        "rootCause": { "type": "string", "description": "Evidence-backed root cause from tool outputs" },
                        "estimatedSavings": { "type": "string", "description": "Short savings summary e.g. '+1.2 GB RAM, +1.8 GB Disk'" },
                        "items": {
                            "type": "array",
                            "minItems": 1,
                            "description": "JSON array of action objects (NEVER pass a stringified JSON string).",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "title": { "type": "string" },
                                    "toolName": {
                                        "type": "string",
                                        "enum": allowed_plan_tools
                                    },
                                    "toolArgs": {
                                        "type": "object",
                                        "description": if caps.powershell_diagnostics {
                                            "Structured arguments object for toolName, e.g. {\"processName\":\"app.exe\"}, {\"targets\":[\"user_temp\"]}, {\"script\":\"ipconfig /flushdns\",\"description\":\"Flush DNS cache\"}, or {}."
                                        } else {
                                            "Structured arguments object for toolName, e.g. {\"processName\":\"firefox\"}, {\"targets\":[\"user_temp\",\"browser_cache\"]}, {\"itemId\":\"entry.desktop\"}, {\"mode\":\"Balanced\"}, or {}."
                                        }
                                    },
                                    "whyRecommended": { "type": "string" },
                                    "riskLevel": { "type": "string", "enum": ["LOW", "MEDIUM", "HIGH"] },
                                    "reversibility": { "type": "string" },
                                    "estimatedImpact": { "type": "string" }
                                },
                                "required": ["title", "toolName", "whyRecommended", "riskLevel"]
                            }
                        }
                    },
                    "required": ["title", "whatHappened", "rootCause", "items"]
                }
            }
        }));
    }

    tools
}

/// Builds streamlined Tier-1 tool schemas for non-chat autonomous audit.
pub fn build_tier1_tool_schemas(is_fleet_server: bool) -> Vec<Value> {
    get_agent_tools_schema(is_fleet_server, false)
}

/// Builds streamlined tool schemas for `Aegis Chat` (5 core + optional Fleet + `propose_action_plan`).
pub fn build_chat_tool_schemas(is_fleet_server: bool) -> Vec<Value> {
    get_agent_tools_schema(is_fleet_server, true)
}

/// Executes a whitelisted Tier-1 Read-Only tool and returns `(sanitized_json_for_llm, concise_ui_summary)`.
pub fn execute_tier1_tool(
    tool_name: &str,
    args: &Value,
    telemetry: &TelemetryState,
    monitor: &MonitorState,
    fleet: &FleetState,
) -> (String, String) {
    let raw_result = match tool_name {
        "get_system_telemetry" => {
            let snap = telemetry.get_latest();
            let tp = get_thermal_and_power_impl();
            let disk_label = if cfg!(target_os = "windows") { "Disk C:" } else { "Disk:" };
            let summary = format!(
                "CPU {}% | RAM {}% ({:.1}/{:.1} GB) | {disk_label} {:.1} GB free | Score {}/100 | Plan: {}",
                snap.cpu_percent,
                snap.ram_percent,
                snap.ram_used_gb,
                snap.ram_total_gb,
                snap.disk_free_gb,
                snap.health_score,
                tp.active_power_plan.as_deref().unwrap_or("Unknown")
            );
            let combined = json!({
                "telemetry": snap,
                "powerPlan": tp.active_power_plan,
                "sensorCount": tp.sensors.len(),
                "sensors": tp.sensors.into_iter().take(6).collect::<Vec<_>>(),
            });
            (combined.to_string(), summary)
        }
        "run_readonly_pwsh" => {
            let script = args
                .get("script")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let reason = args
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("PowerShell read-only inspection");
            let res = execute_readonly_pwsh(script, reason);
            let summary = if res.ok {
                let first_line = res
                    .stdout
                    .lines()
                    .find(|l| !l.trim().is_empty())
                    .unwrap_or("Completed (no output)")
                    .trim();
                let short: String = first_line.chars().take(160).collect();
                format!("{reason} -> {short}")
            } else {
                let err_line = res
                    .stderr
                    .lines()
                    .next()
                    .unwrap_or("Blocked or failed")
                    .trim();
                err_line.chars().take(200).collect()
            };
            let payload = serde_json::to_string(&res).unwrap_or_else(|_| "{}".to_string());
            let max_out = crate::tools::pwsh_harness::MAX_PWSH_OUTPUT_CHARS + 500;
            return (
                sanitize_and_truncate(&payload, max_out),
                sanitize_and_truncate(&summary, 240),
            );
        }
        "get_hardware_profile" => {
            let hw = get_hardware_profile_cached().to_sanitized_llm_profile();
            let slots_info = match (hw.ram_slots_used, hw.ram_slots_total) {
                (Some(u), Some(t)) => format!(" ({u}/{t} slots)"),
                (Some(u), None) => format!(" ({u} slots)"),
                _ => String::new(),
            };
            let summary = format!(
                "{} {} | {} | {}{} | GPU: {}",
                if hw.system_type.is_empty() { "PC" } else { &hw.system_type },
                hw.model,
                hw.cpu_model,
                hw.ram_summary,
                slots_info,
                hw.gpu_name
            );
            (serde_json::to_string(&hw).unwrap_or_else(|_| "{}".to_string()), summary)
        }
        "list_top_processes" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(8)
                .clamp(1, 20) as usize;
            let (grouped, _, _) = monitor.sample_remote_details();
            let apps: Vec<_> = grouped
                .apps
                .into_iter()
                .take(limit)
                .map(|a| {
                    json!({
                        "friendlyName": a.friendly_name,
                        "processName": a.process_name,
                        "processCount": a.process_count,
                        "totalRamMb": a.total_ram_mb,
                        "ramSharePercent": a.ram_share_percent,
                        "totalCpuPercent": a.total_cpu_percent,
                        "isProtected": a.is_protected,
                        "severity": a.severity,
                    })
                })
                .collect();
            let summary = format!("{} heavy app groups inspected", apps.len());
            (json!({ "apps": apps }).to_string(), summary)
        }
        "get_network_hogs" => {
            let limit = args
                .get("limit")
                .and_then(|v| v.as_u64())
                .unwrap_or(6)
                .clamp(1, 15) as usize;
            let (_, net, _) = monitor.sample_remote_details();
            let summary = format!(
                "Active download {:.2} Mbps / upload {:.2} Mbps ({} connections)",
                net.total_download_bps as f64 * 8.0 / 1_000_000.0,
                net.total_upload_bps as f64 * 8.0 / 1_000_000.0,
                net.connections.len()
            );
            let top_apps: Vec<_> = net.app_usage.into_iter().take(limit).collect();
            let payload = json!({
                "totalDownloadBps": net.total_download_bps,
                "totalUploadBps": net.total_upload_bps,
                "establishedCount": net.established_count,
                "topApps": top_apps,
            });
            (payload.to_string(), summary)
        }
        "read_windows_event_logs" => {
            let hours = args
                .get("hours")
                .and_then(|v| v.as_u64())
                .unwrap_or(48)
                .clamp(1, 168) as u32;
            let entries = read_windows_event_logs_impl(hours, 15);
            let summary = format!("{} crash/error events in last {}h", entries.len(), hours);
            (
                serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_string()),
                summary,
            )
        }
        "audit_startup_items" => {
            let snap = collect_startup_and_services();
            let enabled_count = snap.startup_apps.iter().filter(|a| a.enabled).count();
            let items: Vec<_> = snap
                .startup_apps
                .into_iter()
                .take(25)
                .map(|a| {
                    json!({
                        "id": a.id,
                        "name": a.name,
                        "location": a.location,
                        "enabled": a.enabled,
                        "impact": a.impact_hint,
                    })
                })
                .collect();
            let summary = format!("{} startup apps ({} enabled)", items.len(), enabled_count);
            (json!({ "startupApps": items }).to_string(), summary)
        }
        "scan_reclaimable_cache" => {
            let targets = scan_reclaimable_cache_impl();
            let total_mb: f64 = targets.iter().map(|t| t.size_mb).sum();
            let summary = format!("{:.1} MB reclaimable across {} targets", total_mb, targets.len());
            (
                serde_json::to_string(&targets).unwrap_or_else(|_| "[]".to_string()),
                summary,
            )
        }
        "check_driver_health" => {
            let report = check_driver_health_impl();
            let summary = format!(
                "{} problem devices, {} key drivers",
                report.problem_devices.len(),
                report.key_drivers.len()
            );
            (
                serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string()),
                summary,
            )
        }
        "check_winget_packages" => {
            let report = check_winget_packages_impl();
            let summary = format!("{} packages with updates available", report.items.len());
            (
                serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string()),
                summary,
            )
        }
        "inspect_safe_folders" => {
            let scope = args
                .get("scope")
                .and_then(|v| v.as_str())
                .unwrap_or("crash_dumps");
            match inspect_safe_folders_impl(scope) {
                Ok(report) => {
                    let summary = format!(
                        "Scope '{}' -> {} entries ({:.1} MB)",
                        report.scope,
                        report.entries.len(),
                        report.total_size_mb
                    );
                    (
                        serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_string()),
                        summary,
                    )
                }
                Err(err) => (json!({ "error": err }).to_string(), err),
            }
        }
        "get_thermal_and_power" => {
            let summary_obj = get_thermal_and_power_impl();
            let summary = format!(
                "{} sensors | Plan: {}",
                summary_obj.sensors.len(),
                summary_obj.active_power_plan.as_deref().unwrap_or("Unknown")
            );
            (
                serde_json::to_string(&summary_obj).unwrap_or_else(|_| "{}".to_string()),
                summary,
            )
        }
        "get_fleet_summary" => {
            let snap = fleet.snapshot();
            if snap.role != FleetRole::Server {
                return (
                    json!({ "error": "This PC is not running as Fleet Server." }).to_string(),
                    "Fleet Server inactive".to_string(),
                );
            }
            let nodes: Vec<_> = snap
                .nodes
                .iter()
                .map(|n| {
                    json!({
                        "nodeId": n.node_id,
                        "displayName": n.display_name,
                        "ip": n.ip_address,
                        "status": n.status,
                        "healthScore": n.health_score,
                        "cpuPercent": n.cpu_percent,
                        "ramPercent": n.ram_percent,
                        "downloadMbps": n.download_mbps,
                        "flags": n.flags.iter().map(|f| format!("{}:{}", f.kind, f.detail)).collect::<Vec<_>>(),
                        "topHeavyApps": n.top_heavy_apps.iter().take(3).map(|a| format!("{} ({:.0} MB)", a.process_name, a.total_ram_mb)).collect::<Vec<_>>(),
                        "cpuModel": n.hardware.cpu_model.clone(),
                        "ramSummary": n.hardware.ram_summary.clone(),
                    })
                })
                .collect();
            let online = snap.nodes.iter().filter(|n| n.status == "ONLINE").count();
            let summary = format!("{}/{} Fleet PCs online", online, snap.nodes.len());
            (
                json!({ "serverName": snap.server_name, "nodes": nodes }).to_string(),
                summary,
            )
        }
        other => (
            json!({ "error": format!("Unknown or disallowed Tier-1 tool: {other}") }).to_string(),
            format!("Blocked unknown tool: {other}"),
        ),
    };

    let sanitized_payload = sanitize_and_truncate(&raw_result.0, MAX_TOOL_OUTPUT_CHARS);
    let sanitized_summary = sanitize_and_truncate(&raw_result.1, 240);
    (sanitized_payload, sanitized_summary)
}

fn risk_rank(level: &str) -> u8 {
    match level.trim().to_ascii_uppercase().as_str() {
        "HIGH" => 3,
        "MEDIUM" => 2,
        _ => 1,
    }
}

fn canonical_tool_risk(tool: &str, forced_min_risk: Option<&str>) -> &'static str {
    if let Some(forced) = forced_min_risk {
        return if forced == "HIGH" { "HIGH" } else { "MEDIUM" };
    }
    match tool {
        "clean_temp_cache" | "flush_network_and_dns" | "run_safe_ram_trim" | "set_power_profile" => {
            "LOW"
        }
        "terminate_user_process" | "disable_startup_item" | "fleet_dispatch_action"
        | "run_pwsh_command" => "MEDIUM",
        "winget_install_or_upgrade" | "winget_repair_package" | "restart_problem_device" => "HIGH",
        _ => "MEDIUM",
    }
}

fn normalize_plan_tool_args(tool: &str, args: &Value) -> Value {
    let mut obj = match args {
        Value::Object(map) => map.clone(),
        Value::String(s) => serde_json::from_str::<serde_json::Map<String, Value>>(s)
            .unwrap_or_default(),
        _ => serde_json::Map::new(),
    };

    let take_alias = |obj: &mut serde_json::Map<String, Value>, canonical: &str, aliases: &[&str]| {
        if obj.get(canonical).and_then(|v| v.as_str()).map(|s| !s.trim().is_empty()).unwrap_or(false)
        {
            return;
        }
        for alias in aliases {
            if let Some(val) = obj.get(*alias).cloned() {
                obj.insert(canonical.to_string(), val);
                break;
            }
        }
    };

    match tool {
        "run_pwsh_command" => {
            take_alias(&mut obj, "script", &["command", "pwsh", "query", "powershell"]);
        }
        "terminate_user_process" => {
            take_alias(&mut obj, "processName", &["name", "process", "image"]);
        }
        "winget_install_or_upgrade" | "winget_repair_package" => {
            take_alias(&mut obj, "packageId", &["package_id", "id", "package"]);
        }
        "disable_startup_item" => {
            take_alias(&mut obj, "itemId", &["item_id", "id"]);
        }
        "restart_problem_device" => {
            take_alias(&mut obj, "instanceId", &["instance_id", "id"]);
        }
        "set_power_profile" => {
            take_alias(&mut obj, "mode", &["powerPlan", "plan", "guid"]);
        }
        _ => {}
    }
    Value::Object(obj)
}

fn build_command_preview(tool: &str, args: &Value) -> String {
    if tool == "run_pwsh_command" {
        if let Some(script) = args.get("script").and_then(|v| v.as_str()) {
            return script.to_string();
        }
    }
    format!("{tool} {}", args)
}

/// Validates and converts an LLM-proposed `RawLlmPlanItem` into a safe `PlanItemDto`.
/// Returns `Err(reason)` if the tool is not whitelisted, targets a protected Windows process,
/// uses an invalid winget package ID, or requires Fleet Server when inactive.
pub fn validate_proposed_plan_item(
    idx: usize,
    raw: RawLlmPlanItem,
    is_fleet_server: bool,
) -> Result<PlanItemDto, String> {
    let tool_owned = raw.tool_name.trim().to_string();
    let tool = tool_owned.as_str();
    if !ALLOWED_TIER2_TOOLS.contains(&tool) {
        return Err(format!("Blocked non-whitelisted tool '{tool}'."));
    }
    let mut raw = raw;
    raw.tool_args = normalize_plan_tool_args(tool, &raw.tool_args);

    let caps = crate::platform::collect_platform_capabilities();
    if !is_tier2_tool_supported(tool, &caps) {
        return Err(format!(
            "Blocked tool '{tool}' because it is not enabled on this platform."
        ));
    }

    if tool == "fleet_dispatch_action" && !is_fleet_server {
        return Err("Blocked 'fleet_dispatch_action' because Fleet Server is not active.".to_string());
    }

    // Enforce Protected Windows Process Denylist on process termination proposals
    if tool == "terminate_user_process" {
        let proc_name = raw
            .tool_args
            .get("processName")
            .or_else(|| raw.tool_args.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if proc_name.is_empty() {
            return Err("Blocked 'terminate_user_process' with empty processName.".to_string());
        }
        if is_protected_process(proc_name) {
            return Err(format!(
                "DENYLIST BLOCK: Refusing to terminate protected Windows process '{proc_name}'."
            ));
        }
    }

    // Enforce strict winget ID validation
    if tool == "winget_install_or_upgrade" || tool == "winget_repair_package" {
        let pkg_id = raw
            .tool_args
            .get("packageId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        validate_winget_package_id(pkg_id)?;
    }

    // Enforce denylist on fleet remote terminate actions
    if tool == "fleet_dispatch_action" {
        let action_type = raw
            .tool_args
            .get("actionType")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if action_type == "terminate_app" {
            let proc_name = raw
                .tool_args
                .get("processName")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if is_protected_process(proc_name) {
                return Err(format!(
                    "DENYLIST BLOCK: Refusing remote terminate of protected process '{proc_name}'."
                ));
            }
        }
        let target_node = raw
            .tool_args
            .get("targetNodeId")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if target_node.trim().is_empty() {
            return Err("Blocked 'fleet_dispatch_action' without targetNodeId.".to_string());
        }
    }

    // Enforce Hard Catastrophic Denylist on Tier-2 PowerShell scripts
    let mut forced_min_risk: Option<&'static str> = None;
    if tool == "run_pwsh_command" {
        let script = raw
            .tool_args
            .get("script")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if script.is_empty() {
            return Err("Blocked 'run_pwsh_command' without the exact script that will run.".to_string());
        }
        let min_risk = validate_tier2_pwsh_safety(script)?;
        forced_min_risk = Some(min_risk);
    }

    // Determine canonical risk & reversibility defaults per tool
    let (default_risk, default_rev, default_rev_label) = match tool {
        "clean_temp_cache" => (
            "LOW",
            false,
            if cfg!(target_os = "windows") {
                tr("Permanent (Temp Files)", "Permanen (File Temp)")
            } else {
                tr("Permanent (User Cache / Trash)", "Permanen (Cache Pengguna / Trash)")
            },
        ),
        "flush_network_and_dns" | "run_safe_ram_trim" => (
            "LOW",
            true,
            tr("Auto-Recover Safe", "Pulih Otomatis Aman"),
        ),
        "set_power_profile" => (
            "LOW",
            true,
            tr("Rollback Supported", "Dapat di-Rollback"),
        ),
        "terminate_user_process" => (
            "MEDIUM",
            true,
            tr("Relaunchable App", "Dapat Dibuka Ulang"),
        ),
        "disable_startup_item" => (
            "MEDIUM",
            true,
            tr("Rollback Supported", "Dapat di-Rollback"),
        ),
        "fleet_dispatch_action" => (
            "MEDIUM",
            true,
            tr("Logged & Notified", "Tercatat & Ternotifikasi"),
        ),
        "run_pwsh_command" => (
            forced_min_risk.unwrap_or("MEDIUM"),
            false,
            tr("Review Exact Script", "Tinjau Skrip Eksak"),
        ),
        "winget_install_or_upgrade" | "winget_repair_package" | "restart_problem_device" => (
            "HIGH",
            true,
            if caps.windows_restore_points {
                tr("Restore Point Recommended", "Disarankan Restore Point")
            } else {
                tr("Review Carefully", "Tinjau Hati-hati")
            },
        ),
        _ => ("MEDIUM", false, tr("Review Carefully", "Tinjau Hati-hati")),
    };

    let risk_level = {
        let requested = match raw.risk_level.trim().to_ascii_uppercase().as_str() {
            "LOW" => "LOW",
            "HIGH" => "HIGH",
            "MEDIUM" => "MEDIUM",
            _ => default_risk,
        };
        let floor = canonical_tool_risk(tool, forced_min_risk);
        // The model may raise risk, but it must never lower a tool below its canonical floor.
        if risk_rank(requested) > risk_rank(floor) {
            requested
        } else {
            floor
        }
    }
    .to_string();

    let id = raw
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("item_{}", idx + 1));

    Ok(PlanItemDto {
        id,
        title: sanitize_user_path(raw.title.trim()),
        why_recommended: sanitize_user_path(raw.why_recommended.trim()),
        risk_level,
        estimated_impact: sanitize_user_path(raw.estimated_impact.trim()),
        reversible: raw.reversible.unwrap_or(default_rev),
        reversibility_label: raw
            .reversibility_label
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| default_rev_label.to_string()),
        tool_name: tool.to_string(),
        command_preview: build_command_preview(tool, &raw.tool_args),
        tool_args: raw.tool_args,
        selected: true,
        status: "PENDING".to_string(),
    })
}

/// Executes a single approved Tier-2 tool item deterministically.
/// Always re-validates `denylist.rs` at execution time (defense-in-depth).
pub fn execute_approved_tier2_tool(
    item: &PlanItemDto,
    db: &DbState,
    fleet: &FleetState,
) -> Result<String, String> {
    let caps = crate::platform::collect_platform_capabilities();
    if !is_tier2_tool_supported(item.tool_name.as_str(), &caps) {
        return Err(format!(
            "Blocked Tier-2 tool '{}' because it is not enabled on this platform.",
            item.tool_name
        ));
    }
    match item.tool_name.as_str() {
        "clean_temp_cache" => {
            let targets: Vec<String> = item
                .tool_args
                .get("targets")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .filter(|v: &Vec<String>| !v.is_empty())
                .unwrap_or_else(|| vec!["user_temp".to_string(), "shader_cache".to_string()]);
            let res = clean_temp_cache_impl(db, targets);
            Ok(tr_owned(
                format!("Freed {:.1} MB ({} files deleted).", res.freed_mb, res.deleted_files),
                format!("Membebaskan {:.1} MB ({} file dihapus).", res.freed_mb, res.deleted_files),
            ))
        }
        "terminate_user_process" => {
            let proc_name = item
                .tool_args
                .get("processName")
                .or_else(|| item.tool_args.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if is_protected_process(proc_name) {
                return Err(format!(
                    "Protected Windows process '{proc_name}' cannot be terminated."
                ));
            }
            if let Some(pid) = item.tool_args.get("pid").and_then(|v| v.as_u64()) {
                crate::monitor::processes::terminate_process_safe_impl(pid as u32, proc_name)
            } else {
                // Find matching PIDs safely via sysinfo
                let mut sys = sysinfo::System::new()
                    .map_err(|e| format!("Failed to initialize system scanner: {e}"))?;
                sys.refresh_processes_specifics(
                    sysinfo::ProcessesToUpdate::All,
                    true,
                    crate::monitor::processes::process_refresh_kind(),
                );
                let target_lower = proc_name.to_ascii_lowercase();
                let pids: Vec<u32> = sys
                    .processes()
                    .iter()
                    .filter(|(_, p)| crate::monitor::processes::is_real_process(p))
                    .filter(|(_, p)| {
                        crate::monitor::processes::resolve_process_name(p).to_ascii_lowercase()
                            == target_lower
                    })
                    .map(|(pid, _)| pid.as_u32())
                    .collect();
                if pids.is_empty() {
                    return Ok(tr_owned(
                        format!("{proc_name} is no longer running."),
                        format!("{proc_name} sudah tidak berjalan."),
                    ));
                }
                crate::monitor::processes::terminate_app_group_impl(proc_name, pids)
            }
        }
        "disable_startup_item" => {
            let item_id = item
                .tool_args
                .get("itemId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing itemId for disable_startup_item.".to_string())?;
            let was_enabled = collect_startup_and_services()
                .startup_apps
                .into_iter()
                .find(|a| a.id == item_id)
                .map(|a| a.enabled);
            let msg = toggle_startup_app_impl(item_id, false)?;
            if was_enabled != Some(false) {
                let _ = db.insert_rollback_session(crate::db::NewRollbackSession {
                    trigger_title: tr_owned(
                        format!("Disabled Startup Item: {item_id}"),
                        format!("Menonaktifkan Item Startup: {item_id}"),
                    ),
                    category: "startup_item".to_string(),
                    summary_before_after: format!("{item_id}: enabled -> disabled"),
                    saved_ram_mb: 0.0,
                    saved_disk_mb: 0.0,
                    actions_count: 1,
                    snapshot_payload_json: serde_json::json!({
                        "itemId": item_id,
                        "previousEnabled": was_enabled.unwrap_or(true),
                        "newEnabled": false,
                    })
                    .to_string(),
                    restore_point_name: None,
                    can_rollback: true,
                });
            }
            Ok(msg)
        }
        "set_power_profile" => {
            let mode = item
                .tool_args
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("Balanced");
            let mapped = match mode {
                "PowerSaver" | "power_saver" => "power_saver",
                "HighPerformance" | "high_performance" | "HighPerf" => "high_performance",
                "Balanced" | "balanced" => "balanced",
                other => other,
            };
            set_power_profile_impl(db, "AI_AGENT", mapped, true).map(|p| {
                if cfg!(target_os = "windows") {
                    tr_owned(
                        format!("Switched Power Plan to {}.", p.friendly_name),
                        format!("Mengubah Power Plan ke {}.", p.friendly_name),
                    )
                } else {
                    tr_owned(
                        format!("Switched power profile to {}.", p.friendly_name),
                        format!("Mengubah profil daya ke {}.", p.friendly_name),
                    )
                }
            })
        }
        "winget_install_or_upgrade" => {
            let pkg_id = item
                .tool_args
                .get("packageId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing packageId.".to_string())?;
            winget_upgrade_package_impl(db, pkg_id)
        }
        "winget_repair_package" => {
            let pkg_id = item
                .tool_args
                .get("packageId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing packageId.".to_string())?;
            winget_repair_package_impl(db, pkg_id)
        }
        "flush_network_and_dns" => {
            #[cfg(target_os = "windows")]
            {
                let out = hidden_command("ipconfig")
                    .arg("/flushdns")
                    .output()
                    .map_err(|e| format!("Failed to run ipconfig /flushdns: {e}"))?;
                if out.status.success() {
                    Ok(tr("Windows DNS cache flushed.", "Cache DNS Windows berhasil disegarkan.").to_string())
                } else {
                    Err(tr("DNS flush returned non-zero status.", "Flush DNS gagal.").to_string())
                }
            }
            #[cfg(target_os = "linux")]
            {
                crate::platform::helper::call_flush_dns()
            }
            #[cfg(not(any(target_os = "windows", target_os = "linux")))]
            {
                Err("DNS flush is not supported on this platform.".to_string())
            }
        }
        "run_safe_ram_trim" => {
            let res = crate::monitor::processes::run_safe_ram_trim_impl()?;
            Ok(tr_owned(
                format!("Focus Boost trimmed {:.0} MB working set.", res.freed_mb),
                format!("Focus Boost membebaskan {:.0} MB working set.", res.freed_mb),
            ))
        }
        "restart_problem_device" => {
            let instance_id = item
                .tool_args
                .get("instanceId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing instanceId.".to_string())?;
            let device_class = item
                .tool_args
                .get("deviceClass")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            restart_problem_device_impl(db, instance_id, device_class)
        }
        "run_pwsh_command" => {
            let script = item
                .tool_args
                .get("script")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing script for run_pwsh_command.".to_string())?;
            let res = execute_approved_pwsh(script)?;
            let summary = if res.stdout.trim().is_empty() {
                tr(
                    "PowerShell command executed successfully.",
                    "Perintah PowerShell berhasil dijalankan.",
                )
                .to_string()
            } else {
                let preview: String = res.stdout.trim().chars().take(240).collect();
                preview
            };
            Ok(summary)
        }
        "fleet_dispatch_action" => {
            let target_node_id = item
                .tool_args
                .get("targetNodeId")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "Missing targetNodeId.".to_string())?;
            let action_type = item
                .tool_args
                .get("actionType")
                .and_then(|v| v.as_str())
                .unwrap_or("focus_boost");
            let process_name = item
                .tool_args
                .get("processName")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let reason = item
                .tool_args
                .get("reason")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            fleet.dispatch_command_internal(
                Some(db),
                target_node_id,
                action_type,
                process_name,
                None,
                None,
                reason,
                None,
                None,
                None,
            )
        }
        other => Err(format!("Disallowed Tier-2 tool '{other}'.")),
    }
}

#[cfg(test)]
mod tests {
    use super::is_tier2_tool_supported;

    #[test]
    fn gates_tier2_tools_by_platform_capabilities() {
        let caps = crate::platform::collect_platform_capabilities();
        assert!(is_tier2_tool_supported("terminate_user_process", &caps));
        assert!(is_tier2_tool_supported("disable_startup_item", &caps));
        assert_eq!(is_tier2_tool_supported("clean_temp_cache", &caps), caps.cache_cleanup);
        assert_eq!(
            is_tier2_tool_supported("run_pwsh_command", &caps),
            caps.powershell_diagnostics
        );
        assert_eq!(is_tier2_tool_supported("run_safe_ram_trim", &caps), caps.ram_trim);
        assert_eq!(
            is_tier2_tool_supported("set_power_profile", &caps),
            caps.power_profile_mutations
        );
        assert_eq!(
            is_tier2_tool_supported("restart_problem_device", &caps),
            caps.hardware_mutations
        );
        assert!(!is_tier2_tool_supported("arbitrary_shell", &caps));
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn linux_tool_schemas_expose_native_probes_and_hide_windows_tools() {
        let chat_tools = super::build_chat_tool_schemas(false);
        let names: Vec<&str> = chat_tools
            .iter()
            .filter_map(|t| t["function"]["name"].as_str())
            .collect();
        assert!(names.contains(&"inspect_safe_folders"));
        assert!(names.contains(&"read_windows_event_logs"));
        assert!(names.contains(&"audit_startup_items"));
        assert!(names.contains(&"scan_reclaimable_cache"));
        assert!(names.contains(&"check_driver_health"));
        assert!(names.contains(&"check_winget_packages"));
        assert!(names.contains(&"get_thermal_and_power"));
        assert!(!names.contains(&"run_readonly_pwsh"));

        let plan_schema = chat_tools
            .iter()
            .find(|t| t["function"]["name"].as_str() == Some("propose_action_plan"))
            .expect("propose_action_plan must be present");
        let enum_vals: Vec<&str> = plan_schema["function"]["parameters"]["properties"]["items"]
            ["items"]["properties"]["toolName"]["enum"]
            .as_array()
            .expect("toolName enum must be array")
            .iter()
            .filter_map(|v| v.as_str())
            .collect();
        assert!(!enum_vals.contains(&"run_pwsh_command"));
        assert!(!enum_vals.contains(&"winget_install_or_upgrade"));
        assert!(!enum_vals.contains(&"winget_repair_package"));
        assert!(!enum_vals.contains(&"run_safe_ram_trim"));
        assert!(enum_vals.contains(&"clean_temp_cache"));
        assert!(enum_vals.contains(&"disable_startup_item"));
    }
}
