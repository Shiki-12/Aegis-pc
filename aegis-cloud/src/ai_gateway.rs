//! Managed OpenAI-Compatible AI Gateway (`POST /v1/ai/chat/completions`).
//! - Keeps upstream API keys (`XKIRO_API_KEY`) strictly on the server.
//! - Forces `model` to `XKIRO_MODEL` from server `.env` (prevents client model spoofing).
//! - Enforces daily quotas for both authenticated users (`Bearer JWT`) and anonymous devices (`X-Aegis-Device-Id`).

use crate::auth::{extract_bearer_token, verify_jwt};
use crate::controls::{
    client_ip_string, guest_ai_disabled_response, ip_is_whitelisted, record_traffic,
    reject_if_ip_blocked, reject_if_quota_blocked, reject_if_suspended, runtime_controls,
};
use crate::db::effective_daily_limit;
use crate::rate_limit::{extract_client_ip, short_ip_hash};
use crate::AppState;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::time::Instant;

fn sanitize_device_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 4 || trimmed.len() > 128 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

struct ResolvedCaller {
    subject_key: String,
    daily_limit: i64,
    tier: &'static str,
    user_id: Option<String>,
    device_id: Option<String>,
}

/// Resolves caller identity from either `Bearer JWT` or `X-Aegis-Device-Id`.
fn resolve_caller(headers: &HeaderMap, state: &AppState) -> Result<ResolvedCaller, Response> {
    let runtime = runtime_controls(state);
    if let Some(token) = extract_bearer_token(headers) {
        let claims = verify_jwt(token, &state.config.jwt_secret).map_err(|msg| {
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response()
        })?;
        match state.db.get_user_by_id(&claims.sub) {
            Ok(Some(user)) if user.email_verified => {
                if let Some(resp) = reject_if_suspended(&user) {
                    return Err(resp);
                }
                if let Some(resp) = reject_if_quota_blocked(&user) {
                    return Err(resp);
                }
                return Ok(ResolvedCaller {
                    subject_key: format!("user:{}", claims.sub),
                    daily_limit: effective_daily_limit(&user, runtime.verified_daily_limit),
                    tier: "verified",
                    user_id: Some(user.id),
                    device_id: None,
                });
            }
            Ok(Some(user)) => {
                if let Some(resp) = reject_if_suspended(&user) {
                    return Err(resp);
                }
                return Err((
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "ok": false,
                        "errorCode": "EMAIL_NOT_VERIFIED",
                        "error": "Please verify your email address to unlock verified AI quota."
                    })),
                )
                    .into_response());
            }
            Ok(None) => {
                return Err((
                    StatusCode::UNAUTHORIZED,
                    Json(json!({ "ok": false, "error": "Account not found." })),
                )
                    .into_response());
            }
            Err(e) => {
                return Err((
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": e })),
                )
                    .into_response());
            }
        }
    }

    if !runtime.guest_ai_enabled {
        return Err(guest_ai_disabled_response());
    }

    if let Some(raw_dev) = headers
        .get("x-aegis-device-id")
        .and_then(|v| v.to_str().ok())
    {
        if let Some(clean_id) = sanitize_device_id(raw_dev) {
            return Ok(ResolvedCaller {
                subject_key: format!("anon:{clean_id}"),
                daily_limit: runtime.guest_daily_limit,
                tier: "guest",
                user_id: None,
                device_id: Some(clean_id),
            });
        }
    }

    Err((
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "ok": false,
            "error": "Provide Authorization: Bearer <JWT> or a valid X-Aegis-Device-Id header."
        })),
    )
        .into_response())
}

/// `GET /v1/ai/quota` — Returns current daily AI quota for Guest or Verified caller.
pub async fn get_ai_quota(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    let client_ip = extract_client_ip(peer, &headers);
    if let Some(resp) = reject_if_ip_blocked(&state, client_ip) {
        return resp;
    }
    let caller = match resolve_caller(&headers, &state) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    match state.db.compute_quota(&caller.subject_key, caller.daily_limit) {
        Ok(quota) => (StatusCode::OK, Json(quota)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// Builds the sanitized upstream OpenAI-compatible payload.
/// Forces `model` to the server-configured value and forwards `messages` verbatim,
/// supporting both plain-string `content` and multimodal arrays (`text` + `image_url`).
pub(crate) fn build_forwarded_payload(body: &mut Value, forced_model: &str) -> Result<Value, &'static str> {
    let Some(obj) = body.as_object_mut() else {
        return Err("Request body must be a JSON object.");
    };

    let mut forwarded = serde_json::Map::new();
    forwarded.insert("model".to_string(), Value::String(forced_model.to_string()));
    for allowed_key in ["messages", "tools", "tool_choice", "temperature", "max_tokens"] {
        if let Some(v) = obj.remove(allowed_key) {
            forwarded.insert(allowed_key.to_string(), v);
        }
    }

    if !forwarded.contains_key("messages") {
        return Err("Missing required 'messages' array.");
    }

    Ok(Value::Object(forwarded))
}

fn is_retryable_upstream_status(code: u16) -> bool {
    matches!(code, 409 | 502 | 503 | 504)
}

fn should_commit_quota(status: u16) -> bool {
    (200..400).contains(&status)
}

fn retry_backoff_ms(attempt: u32) -> u64 {
    if attempt == 0 {
        1500
    } else {
        3000
    }
}

async fn post_upstream_with_retry(
    state: &AppState,
    api_key: &str,
    forwarded: &Value,
) -> Result<reqwest::Response, reqwest::Error> {
    let mut last_err: Option<reqwest::Error> = None;
    for attempt in 0..=2u32 {
        match state
            .http
            .post(&state.config.xkiro_base_url)
            .bearer_auth(api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(forwarded)
            .send()
            .await
        {
            Ok(upstream) => {
                let status = upstream.status();
                if is_retryable_upstream_status(status.as_u16()) && attempt < 2 {
                    let _ = upstream.bytes().await;
                    tokio::time::sleep(std::time::Duration::from_millis(retry_backoff_ms(attempt)))
                        .await;
                    continue;
                }
                return Ok(upstream);
            }
            Err(e) => {
                let retry = attempt < 2 && (e.is_timeout() || e.is_connect());
                last_err = Some(e);
                if retry {
                    tokio::time::sleep(std::time::Duration::from_millis(retry_backoff_ms(attempt)))
                        .await;
                    continue;
                }
                break;
            }
        }
    }
    Err(last_err.expect("upstream retry loop must return a response or error"))
}

/// `POST /v1/ai/chat/completions`
pub async fn chat_completions(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(mut body): Json<Value>,
) -> Response {
    let Some(ref api_key) = state.config.xkiro_api_key else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ok": false, "error": "Managed AI Gateway is not configured on this server." })),
        )
            .into_response();
    };

    let client_ip = extract_client_ip(peer, &headers);
    let ip_str = client_ip_string(peer, &headers);
    if let Some(resp) = reject_if_ip_blocked(&state, client_ip) {
        record_traffic(
            &state,
            "ai_blocked",
            None,
            None,
            Some(&ip_str),
            Some(403),
            None,
            None,
        );
        return resp;
    }

    let caller = match resolve_caller(&headers, &state) {
        Ok(c) => c,
        Err(resp) => {
            let status = resp.status().as_u16() as i64;
            if status == 403 || status == 503 {
                record_traffic(
                    &state,
                    "ai_blocked",
                    None,
                    None,
                    Some(&ip_str),
                    Some(status),
                    None,
                    None,
                );
            }
            return resp;
        }
    };
    let is_anon = caller.tier == "guest";
    let runtime = runtime_controls(&state);
    let skip_anon_daily = is_anon && ip_is_whitelisted(&state, client_ip);
    if let Err(retry_after) = state.rate_limiter.check_and_hit_ai(
        client_ip,
        is_anon && !skip_anon_daily,
        state.config.ai_ip_per_minute_limit,
        runtime.anon_ip_daily_limit,
    ) {
        tracing::warn!(
            "Rate-limited AI request (ip_hash={}, anon={}, retry_after={}s)",
            short_ip_hash(client_ip),
            is_anon,
            retry_after
        );
        record_traffic(
            &state,
            "ai_429",
            caller.user_id.as_deref(),
            caller.device_id.as_deref(),
            Some(&ip_str),
            Some(429),
            Some(&runtime.active_ai_model),
            None,
        );
        let error_code = if is_anon {
            "GUEST_QUOTA_EXCEEDED"
        } else {
            "RATE_LIMITED"
        };
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": error_code,
                "error": format!("Too many AI requests from this network. Please retry in {retry_after}s."),
                "retryAfterSecs": retry_after,
            })),
        )
            .into_response();
        if let Ok(hv) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(axum::http::header::RETRY_AFTER, hv);
        }
        return resp;
    }

    let quota = match state.db.compute_quota(&caller.subject_key, caller.daily_limit) {
        Ok(q) => q,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if quota.remaining_today <= 0 {
        record_traffic(
            &state,
            "ai_429",
            caller.user_id.as_deref(),
            caller.device_id.as_deref(),
            Some(&ip_str),
            Some(429),
            Some(&runtime.active_ai_model),
            None,
        );
        let (error_code, message) = if is_anon {
            (
                "GUEST_QUOTA_EXCEEDED",
                format!(
                    "Daily guest AI quota reached ({}/{}). Sign in with Google or verify an email account to unlock {} daily requests.",
                    quota.used_today, quota.daily_limit, runtime.verified_daily_limit
                ),
            )
        } else {
            (
                "DAILY_QUOTA_EXCEEDED",
                format!(
                    "Daily AI quota reached ({}/{}). Please try again tomorrow.",
                    quota.used_today, quota.daily_limit
                ),
            )
        };
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": error_code,
                "error": message,
                "quota": quota,
            })),
        )
            .into_response();
        if let Ok(val) = HeaderValue::from_str("0") {
            resp.headers_mut().insert("x-aegis-quota-remaining", val);
        }
        return resp;
    }

    // Only allow safe OpenAI Chat Completions fields & FORCE server-configured model.
    // Never log `messages` or base64 `image_url` data URLs.
    let forwarded = match build_forwarded_payload(&mut body, &runtime.active_ai_model) {
        Ok(payload) => payload,
        Err(msg) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": msg })),
            )
                .into_response();
        }
    };

    let started = Instant::now();
    let upstream_res = post_upstream_with_retry(&state, api_key, &forwarded).await;

    let latency_ms = started.elapsed().as_millis() as i64;

    match upstream_res {
        Ok(upstream) => {
            let status_code = upstream.status();
            let raw_text = upstream.text().await.unwrap_or_default();
            let parsed_json: Value = serde_json::from_str(&raw_text)
                .unwrap_or_else(|_| json!({ "raw": raw_text }));

            let prompt_tokens = parsed_json
                .get("usage")
                .and_then(|u| u.get("prompt_tokens"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let completion_tokens = parsed_json
                .get("usage")
                .and_then(|u| u.get("completion_tokens"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);

            // Commit at most one quota unit, and only after a successful upstream response.
            // Transient 409/502/503/504 (after internal retries) and network errors never decrement the daily cap.
            let next_remaining = if should_commit_quota(status_code.as_u16()) {
                let _ = state.db.record_ai_usage(
                    &caller.subject_key,
                    &runtime.active_ai_model,
                    prompt_tokens,
                    completion_tokens,
                    status_code.as_u16() as i64,
                    latency_ms,
                );
                (quota.remaining_today - 1).max(0)
            } else {
                quota.remaining_today
            };

            let event_type = if should_commit_quota(status_code.as_u16()) {
                "ai_ok"
            } else if status_code.as_u16() == 429 {
                "ai_429"
            } else if status_code.as_u16() >= 500 {
                "ai_5xx"
            } else {
                "ai_blocked"
            };
            record_traffic(
                &state,
                event_type,
                caller.user_id.as_deref(),
                caller.device_id.as_deref(),
                Some(&ip_str),
                Some(status_code.as_u16() as i64),
                Some(&runtime.active_ai_model),
                Some(latency_ms),
            );

            let axum_status =
                StatusCode::from_u16(status_code.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
            let mut resp = (axum_status, Json(parsed_json)).into_response();
            if let Ok(hv) = HeaderValue::from_str(&next_remaining.to_string()) {
                resp.headers_mut().insert("x-aegis-quota-remaining", hv);
            }
            resp
        }
        Err(e) => {
            tracing::warn!("Upstream AI gateway error: {e}");
            record_traffic(
                &state,
                "ai_5xx",
                caller.user_id.as_deref(),
                caller.device_id.as_deref(),
                Some(&ip_str),
                Some(502),
                Some(&runtime.active_ai_model),
                Some(latency_ms),
            );
            (
                StatusCode::BAD_GATEWAY,
                Json(json!({ "ok": false, "error": "Upstream AI provider unreachable." })),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_retryable_upstream_status, retry_backoff_ms, should_commit_quota};

    #[test]
    fn retries_conflict_and_temporary_gateway_failures_only() {
        assert!(is_retryable_upstream_status(409));
        assert!(is_retryable_upstream_status(502));
        assert!(is_retryable_upstream_status(503));
        assert!(is_retryable_upstream_status(504));
        assert!(!is_retryable_upstream_status(429));
        assert!(!is_retryable_upstream_status(401));
        assert_eq!(retry_backoff_ms(0), 1500);
        assert_eq!(retry_backoff_ms(1), 3000);
    }

    #[test]
    fn upstream_conflict_and_gateway_errors_do_not_consume_quota() {
        assert!(!should_commit_quota(409));
        assert!(!should_commit_quota(502));
        assert!(!should_commit_quota(503));
        assert!(!should_commit_quota(504));
        assert!(should_commit_quota(200));

        let db = crate::db::Db::open_in_memory().expect("db");
        let subject = "anon:device-guest-quota-safe";
        let limit = 5;
        assert_eq!(db.compute_quota(subject, limit).unwrap().used_today, 0);
        assert_eq!(db.compute_quota(subject, limit).unwrap().remaining_today, 5);

        for code in [409_i64, 502, 503, 504] {
            db.record_ai_usage(subject, "qwen/qwen3.8-max:free", 0, 0, code, 80)
                .expect("transient log");
        }
        let after_failures = db.compute_quota(subject, limit).expect("after failures");
        assert_eq!(after_failures.used_today, 0);
        assert_eq!(after_failures.remaining_today, 5);

        db.record_ai_usage(subject, "qwen/qwen3.8-max:free", 12, 18, 200, 120)
            .expect("success");
        let after_ok = db.compute_quota(subject, limit).expect("after ok");
        assert_eq!(after_ok.used_today, 1);
        assert_eq!(after_ok.remaining_today, 4);
    }
}
