//! Shared runtime enforcement for admin controls: IP rules, suspension,
//! quota blocks, master + guest kill-switches, and live `system_settings` overrides.

use crate::db::{quota_block_is_active, RuntimeControls, UserRecord};
use crate::rate_limit::extract_client_ip;
use crate::AppState;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::net::{IpAddr, SocketAddr};

pub fn json_error(status: StatusCode, error_code: &str, error: &str) -> Response {
    (
        status,
        Json(json!({
            "ok": false,
            "errorCode": error_code,
            "error": error,
        })),
    )
        .into_response()
}

pub fn runtime_controls(state: &AppState) -> RuntimeControls {
    state.db.runtime_controls(&state.config)
}

pub fn client_ip_string(peer: SocketAddr, headers: &HeaderMap) -> String {
    extract_client_ip(peer, headers).to_string()
}

pub fn reject_if_ip_blocked(state: &AppState, ip: IpAddr) -> Option<Response> {
    match state.db.active_ip_rule(&ip.to_string()) {
        Ok(Some(rule)) if rule.rule_type == "block" => Some(
            (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "ok": false,
                    "errorCode": "IP_BLOCKED",
                    "error": rule.reason.unwrap_or_else(|| "This network is blocked.".to_string()),
                })),
            )
                .into_response(),
        ),
        _ => None,
    }
}

pub fn ip_is_whitelisted(state: &AppState, ip: IpAddr) -> bool {
    matches!(
        state.db.active_ip_rule(&ip.to_string()),
        Ok(Some(rule)) if rule.rule_type == "whitelist"
    )
}

pub fn suspended_response(user: &UserRecord) -> Response {
    let reason = user
        .suspended_reason
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "This account has been suspended.".to_string());
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "ok": false,
            "errorCode": "ACCOUNT_SUSPENDED",
            "error": reason,
            "reason": user.suspended_reason,
        })),
    )
        .into_response()
}

pub fn reject_if_suspended(user: &UserRecord) -> Option<Response> {
    if user.is_suspended {
        Some(suspended_response(user))
    } else {
        None
    }
}

pub fn quota_blocked_response(user: &UserRecord) -> Response {
    let reason = user
        .quota_block_reason
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "AI quota is blocked for this account.".to_string());
    (
        StatusCode::FORBIDDEN,
        Json(json!({
            "ok": false,
            "errorCode": "QUOTA_BLOCKED",
            "error": reason,
            "reason": user.quota_block_reason,
            "blockedUntil": user.quota_blocked_until,
        })),
    )
        .into_response()
}

pub fn reject_if_quota_blocked(user: &UserRecord) -> Option<Response> {
    if quota_block_is_active(user.quota_blocked_until.as_deref()) {
        Some(quota_blocked_response(user))
    } else {
        None
    }
}

pub fn guest_ai_disabled_response() -> Response {
    json_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "GUEST_AI_DISABLED",
        "Guest AI is temporarily disabled. Sign in to continue.",
    )
}

/// Master kill-switch: applies to guests, verified users and admins alike.
pub fn ai_gateway_disabled_response() -> Response {
    json_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "AI_GATEWAY_DISABLED",
        "Aegis Cloud AI Gateway is temporarily paused by the administrator.",
    )
}

pub fn no_active_provider_response() -> Response {
    json_error(
        StatusCode::SERVICE_UNAVAILABLE,
        "AI_NO_ACTIVE_PROVIDER",
        "No active AI provider or model is currently enabled on Aegis Cloud.",
    )
}

/// True only when a chat request could actually be routed right now.
pub fn ai_gateway_ready(state: &AppState) -> bool {
    runtime_controls(state).ai_gateway_enabled
        && state
            .db
            .list_active_route_targets("aegis-auto")
            .map(|targets| !targets.is_empty())
            .unwrap_or(false)
}

pub fn record_traffic(
    state: &AppState,
    event_type: &str,
    user_id: Option<&str>,
    device_id: Option<&str>,
    ip: Option<&str>,
    http_status: Option<i64>,
    model: Option<&str>,
    latency_ms: Option<i64>,
) {
    let _ = state.db.record_traffic_event(
        event_type,
        user_id,
        device_id,
        ip,
        http_status,
        model,
        latency_ms,
    );
}

pub fn record_otp_sent(state: &AppState, user_id: Option<&str>, ip: Option<&str>) {
    record_traffic(state, "otp_sent", user_id, None, ip, Some(200), None, None);
}

pub fn record_auth_fail(state: &AppState, ip: Option<&str>) {
    record_traffic(state, "auth_fail", None, None, ip, Some(401), None, None);
}
