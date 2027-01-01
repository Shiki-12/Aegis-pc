//! Managed OpenAI-Compatible AI Gateway (`POST /v1/ai/chat/completions`).
//! - Keeps upstream API keys strictly on the server, encrypted in `ai_providers`.
//! - Ignores the client's `model`; routing uses only enabled targets, providers and models in SQLite.
//!   There is no `.env` fallback: with zero active targets the gateway answers `AI_NO_ACTIVE_PROVIDER`.
//! - Enforces the master/guest kill-switches, strict client attestation and daily quotas.

use crate::attestation::enforce_client_attestation;
use crate::auth::{extract_bearer_token, verify_jwt};
use crate::controls::{
    ai_gateway_disabled_response, client_ip_string, guest_ai_disabled_response, ip_is_whitelisted,
    no_active_provider_response, record_traffic, reject_if_ip_blocked, reject_if_quota_blocked, reject_if_suspended, runtime_controls,
};
use crate::db::effective_daily_limit;
use crate::db::AiRouteTarget;
use crate::providers::{
    dispatch_chat, is_failover_status, order_route_targets, provider_error_message,
};
use crate::rate_limit::{extract_client_ip, short_ip_hash};
use crate::AppState;
use axum::body::Bytes;

/// Upper bound for a single completion, so one request cannot pin an upstream provider.
const MAX_OUTPUT_TOKENS: i64 = 8192;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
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
        if (claims.iat as i64) < state.db.sessions_valid_after(&claims.sub).unwrap_or(i64::MAX) {
            return Err((
                StatusCode::UNAUTHORIZED,
                Json(json!({
                    "ok": false,
                    "errorCode": "SESSION_REVOKED",
                    "error": "Your session has ended. Please sign in again."
                })),
            )
                .into_response());
        }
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
    if let Err(resp) =
        enforce_client_attestation(&state, &Method::GET, "/v1/ai/quota", &headers, &[])
    {
        return resp;
    }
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
    if let Some(max) = forwarded.get("max_tokens") {
        let requested = max.as_i64().unwrap_or(MAX_OUTPUT_TOKENS);
        forwarded.insert(
            "max_tokens".to_string(),
            Value::from(requested.clamp(1, MAX_OUTPUT_TOKENS)),
        );
    }

    Ok(Value::Object(forwarded))
}

fn friendly_all_targets_failed() -> Response {
    (
        StatusCode::BAD_GATEWAY,
        Json(json!({
            "ok": false,
            "errorCode": "AI_UPSTREAM_UNAVAILABLE",
            "error": "All AI providers are temporarily unavailable. Please retry shortly.",
        })),
    )
        .into_response()
}

/// `POST /v1/ai/chat/completions`
pub async fn chat_completions(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    raw_body: Bytes,
) -> Response {
    // Master kill-switch first: before attestation, quota and routing, for every caller.
    if !runtime_controls(&state).ai_gateway_enabled {
        return ai_gateway_disabled_response();
    }
    if let Err(resp) = enforce_client_attestation(
        &state,
        &Method::POST,
        "/v1/ai/chat/completions",
        &headers,
        &raw_body,
    ) {
        return resp;
    }

    let mut body: Value = match serde_json::from_slice(&raw_body) {
        Ok(v) => v,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "Request body must be valid JSON." })),
            )
                .into_response();
        }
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
    // Checked before the rate limiter and quota so an empty pool never costs the caller anything.
    let targets = match state.db.list_active_route_targets("aegis-auto") {
        Ok(t) => t,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };
    if targets.is_empty() {
        record_traffic(
            &state,
            "ai_5xx",
            caller.user_id.as_deref(),
            caller.device_id.as_deref(),
            Some(&ip_str),
            Some(503),
            None,
            None,
        );
        return no_active_provider_response();
    }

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
            Some("aegis-auto"),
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
            Some("aegis-auto"),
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
    // Held until this handler returns, so parallel requests cannot all pass the same quota check.
    let Some(_reservation) =
        state
            .quota_reservations
            .try_reserve(&caller.subject_key, quota.used_today, quota.daily_limit)
    else {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "ok": false,
                "errorCode": "QUOTA_BUSY",
                "error": "Too many AI requests are already in progress for this account. Please retry shortly.",
            })),
        )
            .into_response();
    };

    // Only allow safe OpenAI Chat Completions fields. Never log `messages` or image data URLs.
    let forwarded = match build_forwarded_payload(&mut body, "aegis-auto") {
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
    let routed = route_chat_completions(&state, &forwarded, targets).await;
    let latency_ms = started.elapsed().as_millis() as i64;

    match routed {
        Ok(success) => {
            let prompt_tokens = success
                .body
                .get("usage")
                .and_then(|u| u.get("prompt_tokens"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let completion_tokens = success
                .body
                .get("usage")
                .and_then(|u| u.get("completion_tokens"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let _ = state.db.record_ai_usage(
                &caller.subject_key,
                &success.model,
                prompt_tokens,
                completion_tokens,
                success.status as i64,
                latency_ms,
            );
            record_traffic(
                &state,
                "ai_ok",
                caller.user_id.as_deref(),
                caller.device_id.as_deref(),
                Some(&ip_str),
                Some(success.status as i64),
                Some(&success.model),
                Some(latency_ms),
            );
            let next_remaining = (quota.remaining_today - 1).max(0);
            let axum_status = StatusCode::from_u16(success.status).unwrap_or(StatusCode::OK);
            let mut resp = (axum_status, Json(success.body)).into_response();
            if let Ok(hv) = HeaderValue::from_str(&next_remaining.to_string()) {
                resp.headers_mut().insert("x-aegis-quota-remaining", hv);
            }
            if let Ok(hv) = HeaderValue::from_str(&success.provider_name) {
                resp.headers_mut().insert("x-aegis-routed-provider", hv);
            }
            resp
        }
        Err(fail) => {
            let event_type = if fail.status == 429 {
                "ai_429"
            } else {
                "ai_5xx"
            };
            record_traffic(
                &state,
                event_type,
                caller.user_id.as_deref(),
                caller.device_id.as_deref(),
                Some(&ip_str),
                Some(fail.status as i64),
                Some("aegis-auto"),
                Some(latency_ms),
            );
            friendly_all_targets_failed()
        }
    }
}

#[derive(Debug)]
struct RouteSuccess {
    status: u16,
    body: Value,
    provider_name: String,
    model: String,
}

#[derive(Debug)]
struct RouteFailure {
    status: u16,
}

async fn route_chat_completions(
    state: &AppState,
    forwarded: &Value,
    targets: Vec<AiRouteTarget>,
) -> Result<RouteSuccess, RouteFailure> {
    let runtime = runtime_controls(state);
    let ordered = order_route_targets(&runtime.auto_routing_strategy, targets);
    let mut last_status = 502u16;
    for target in ordered {
        let started = Instant::now();
        match dispatch_chat(state, &target, forwarded).await {
            Ok((status, body)) if (200..400).contains(&status) => {
                let latency_ms = started.elapsed().as_millis() as i64;
                let _ = state
                    .db
                    .record_provider_success(&target.provider_id, latency_ms);
                return Ok(RouteSuccess {
                    status,
                    body,
                    provider_name: target.provider_name,
                    model: target.remote_model_id,
                });
            }
            Ok((status, body)) => {
                last_status = status;
                if is_failover_status(status) {
                    let _ = state.db.record_provider_failure(
                        &target.provider_id,
                        &provider_error_message(state, &target.api_key_encrypted, status, &body),
                        runtime.circuit_breaker_threshold,
                        runtime.circuit_breaker_cooldown_secs,
                    );
                } else if matches!(status, 401..=404) {
                    // Bad key, no credit or unknown model: show it to the admin. 400/422 are skipped
                    // because those bodies can quote the user's own prompt.
                    let _ = state.db.set_provider_last_error(
                        &target.provider_id,
                        Some(&provider_error_message(
                            state,
                            &target.api_key_encrypted,
                            status,
                            &body,
                        )),
                    );
                }
                continue;
            }
            Err(err) => {
                last_status = 502;
                let _ = state.db.record_provider_failure(
                    &target.provider_id,
                    &err,
                    runtime.circuit_breaker_threshold,
                    runtime.circuit_breaker_cooldown_secs,
                );
                continue;
            }
        }
    }
    Err(RouteFailure { status: last_status })
}

#[cfg(test)]
mod tests {
    use crate::attestation::{error_code_for_test, signed_headers_for_test};
    use axum::body::Bytes;
    use axum::extract::{ConnectInfo, State};
    use axum::http::HeaderValue;

    #[test]
    fn upstream_conflict_and_gateway_errors_do_not_consume_quota() {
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

    fn test_state() -> crate::AppState {
        crate::AppState {
            config: crate::config::AppConfig {
                bind_addr: "127.0.0.1".to_string(),
                port: 0,
                database_path: ":memory:".to_string(),
                jwt_secret: "unit-test-secret-key-32bytes-min".to_string(),
                google_client_id: None,
                google_client_secret: None,
                google_web_client_id: None,
                google_web_client_secret: None,
                google_oauth_redirect_uri: "https://api.aegispc.web.id/v1/auth/google/callback".to_string(),
                resend_api_key: None,
                email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
                otp_ttl_minutes: 10,
                otp_resend_cooldown_secs: 60,
                free_daily_ai_limit: 45,
                anon_daily_ai_limit: 5,
                ai_ip_per_minute_limit: 12,
                ai_anon_ip_daily_limit: 10,
                auth_ip_per_minute_limit: 10,
                admin_emails: Vec::new(),
                encryption_master_key: crate::crypto::sha256_bytes(b"unit-test-secret-key-32bytes-min"),
                client_app_secret: "test-client-secret".to_string(),
                allow_private_provider_urls: true,
            },
            db: crate::db::Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            provider_http: reqwest::Client::new(),
            rate_limiter: crate::rate_limit::IpRateLimiter::default(),
            started_at: std::time::Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    async fn route(
        state: &crate::AppState,
        payload: &serde_json::Value,
    ) -> Result<super::RouteSuccess, super::RouteFailure> {
        let targets = state.db.list_active_route_targets("aegis-auto").unwrap();
        super::route_chat_completions(state, payload, targets).await
    }

    const CHAT_BODY: &[u8] = br#"{"messages":[{"role":"user","content":"hi"}]}"#;

    /// Sends one fully signed chat request; `bearer` is a JWT for signed-in callers.
    async fn chat(
        state: &crate::AppState,
        device_id: &str,
        bearer: Option<&str>,
    ) -> (u16, String) {
        let mut headers = signed_headers_for_test(
            state,
            "POST",
            "/v1/ai/chat/completions",
            CHAT_BODY,
            device_id,
        );
        if let Some(token) = bearer {
            headers.insert(
                "authorization",
                HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
            );
        }
        let resp = super::chat_completions(
            State(state.clone()),
            ConnectInfo("127.0.0.1:40000".parse().unwrap()),
            headers,
            Bytes::from_static(CHAT_BODY),
        )
        .await;
        error_code_for_test(resp).await
    }

    fn jwt_for(state: &crate::AppState, email: &str) -> (String, String) {
        let user = state.db.create_email_user("Tester", email, "hash").unwrap();
        state.db.mark_user_verified_and_login(&user.id).unwrap();
        let jwt =
            crate::auth::issue_jwt(&user.id, email, "free", &state.config.jwt_secret).unwrap();
        (user.id, jwt)
    }

    #[tokio::test]
    async fn master_ai_gateway_killswitch_blocks_both_guest_and_verified_users() {
        let mut state = test_state();
        state.config.admin_emails = vec!["admin@example.com".to_string()];
        let url = spawn_mock(200).await;
        insert_provider_with_model(&state, "Live", &url, 1, 100);
        let (user_id, user_jwt) = jwt_for(&state, "user@example.com");
        let (_, admin_jwt) = jwt_for(&state, "admin@example.com");

        assert_eq!(chat(&state, "device-kill-1", None).await.0, 200);
        assert_eq!(chat(&state, "device-kill-1", Some(&user_jwt)).await.0, 200);

        state
            .db
            .upsert_setting("ai_gateway_enabled", "false", "admin@example.com")
            .unwrap();
        let paused = (503, "AI_GATEWAY_DISABLED".to_string());
        assert_eq!(chat(&state, "device-kill-1", None).await, paused);
        assert_eq!(chat(&state, "device-kill-1", Some(&user_jwt)).await, paused);
        assert_eq!(chat(&state, "device-kill-1", Some(&admin_jwt)).await, paused);
        assert!(!crate::controls::ai_gateway_ready(&state));

        // Only the two requests made while the gateway was on used any quota.
        let used = |key: &str| state.db.compute_quota(key, 45).unwrap().used_today;
        assert_eq!(used("anon:device-kill-1"), 1);
        assert_eq!(used(&format!("user:{user_id}")), 1);

        // Re-enabled with only the guest switch off: guests blocked, signed-in users served.
        state
            .db
            .upsert_setting("ai_gateway_enabled", "true", "admin@example.com")
            .unwrap();
        state
            .db
            .upsert_setting("guest_ai_enabled", "false", "admin@example.com")
            .unwrap();
        assert_eq!(
            chat(&state, "device-kill-1", None).await,
            (503, "GUEST_AI_DISABLED".to_string())
        );
        assert_eq!(chat(&state, "device-kill-1", Some(&user_jwt)).await.0, 200);
    }

    #[tokio::test]
    async fn zero_active_route_targets_returns_503_without_env_fallback() {
        let url = spawn_mock(200).await;
        let state = test_state();
        // Nothing is configured from the environment; an empty pool must answer 503.
        let empty = (503, "AI_NO_ACTIVE_PROVIDER".to_string());
        assert_eq!(chat(&state, "device-empty-1", None).await, empty);

        // Disabling the target, the provider or the model each empties the pool.
        let (provider_id, model_id) = insert_provider_with_model(&state, "Solo", &url, 1, 100);
        let set_target = |enabled: bool| {
            state
                .db
                .replace_route_targets(
                    "aegis-auto",
                    &[(provider_id.clone(), model_id.clone(), 1, 100, enabled)],
                )
                .unwrap()
        };
        assert_eq!(chat(&state, "device-empty-1", None).await.0, 200);
        set_target(false);
        assert_eq!(chat(&state, "device-empty-1", None).await, empty);
        set_target(true);
        let mut provider = state.db.get_ai_provider(&provider_id).unwrap().unwrap();
        provider.enabled = false;
        state.db.update_ai_provider(&provider).unwrap();
        assert_eq!(chat(&state, "device-empty-1", None).await, empty);
        provider.enabled = true;
        state.db.update_ai_provider(&provider).unwrap();
        assert_eq!(chat(&state, "device-empty-1", None).await.0, 200);
        state.db.delete_ai_provider(&provider_id).unwrap();
        assert_eq!(chat(&state, "device-empty-1", None).await, empty);

        let quota = state.db.compute_quota("anon:device-empty-1", 5).unwrap();
        assert_eq!(quota.used_today, 2, "only the two served requests count");
    }

    async fn spawn_mock(status: u16) -> String {
        use axum::routing::post;
        use axum::{Json, Router};
        let app = Router::new().route(
            "/chat/completions",
            post(move || async move {
                (
                    axum::http::StatusCode::from_u16(status).unwrap(),
                    Json(serde_json::json!({
                        "choices": [{ "message": { "role": "assistant", "content": "OK" } }],
                        "usage": { "prompt_tokens": 1, "completion_tokens": 1 }
                    })),
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        format!("http://{addr}")
    }

    fn insert_provider_with_model(
        state: &crate::AppState,
        name: &str,
        base_url: &str,
        priority: i64,
        weight: i64,
    ) -> (String, String) {
        let now = chrono::Utc::now().to_rfc3339();
        let provider_id = uuid::Uuid::new_v4().to_string();
        let model_id = uuid::Uuid::new_v4().to_string();
        let encrypted =
            crate::crypto::encrypt_secret(&state.config.encryption_master_key, "sk-test-key").unwrap();
        state
            .db
            .insert_ai_provider(&crate::db::AiProviderRecord {
                id: provider_id.clone(),
                name: name.to_string(),
                adapter_type: "openai_compatible".to_string(),
                base_url: base_url.to_string(),
                api_key_encrypted: encrypted,
                api_key_hint: "••••-key".to_string(),
                custom_headers_json: None,
                enabled: true,
                priority,
                weight,
                health_status: "unknown".to_string(),
                last_latency_ms: None,
                last_error: None,
                consecutive_failures: 0,
                cooldown_until: None,
                last_checked_at: None,
                created_at: now.clone(),
                updated_at: now.clone(),
            })
            .unwrap();
        state
            .db
            .upsert_ai_model(&crate::db::AiModelRecord {
                id: model_id.clone(),
                provider_id: provider_id.clone(),
                remote_model_id: format!("{name}-model"),
                display_name: format!("{name}-model"),
                owned_by: None,
                context_window: None,
                supports_vision: false,
                supports_tools: true,
                enabled: true,
                probe_status: "untested".to_string(),
                last_probe_latency_ms: None,
                last_probe_error: None,
                last_checked_at: None,
                created_at: now,
            })
            .unwrap();
        state
            .db
            .insert_route_target("aegis-auto", &provider_id, &model_id, priority, weight)
            .unwrap();
        (provider_id, model_id)
    }

    #[tokio::test]
    async fn auto_router_failover_skips_failing_provider_and_triggers_cooldown() {
        let state = test_state();
        let fail_url = spawn_mock(503).await;
        let ok_url = spawn_mock(200).await;
        let (fail_id, _) = insert_provider_with_model(&state, "Failing", &fail_url, 1, 100);
        let _ = insert_provider_with_model(&state, "Healthy", &ok_url, 2, 100);
        state
            .db
            .upsert_setting("circuit_breaker_threshold", "1", "test")
            .unwrap();
        state
            .db
            .upsert_setting("auto_routing_strategy", "failover", "test")
            .unwrap();

        let payload = serde_json::json!({
            "model": "aegis-auto",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        let result = route(&state, &payload)
            .await
            .expect("failover should succeed");
        assert_eq!(result.provider_name, "Healthy");
        let failed = state.db.get_ai_provider(&fail_id).unwrap().unwrap();
        assert_eq!(failed.health_status, "cooldown");
        assert!(failed.cooldown_until.is_some());
        assert_eq!(failed.consecutive_failures, 1);
    }

    #[tokio::test]
    async fn auto_router_weighted_distributes_and_falls_back_cleanly() {
        let state = test_state();
        let a_url = spawn_mock(200).await;
        let b_url = spawn_mock(200).await;
        let _ = insert_provider_with_model(&state, "Alpha", &a_url, 100, 50);
        let _ = insert_provider_with_model(&state, "Beta", &b_url, 100, 50);

        let targets = state.db.list_active_route_targets("aegis-auto").unwrap();
        let mut first_alpha = 0;
        let mut first_beta = 0;
        for _ in 0..80 {
            let ordered = crate::providers::order_route_targets("weighted", targets.clone());
            if ordered[0].provider_name == "Alpha" {
                first_alpha += 1;
            } else {
                first_beta += 1;
            }
        }
        assert!(first_alpha > 10, "weighted routing should pick Alpha sometimes");
        assert!(first_beta > 10, "weighted routing should pick Beta sometimes");

        let fail_url = spawn_mock(503).await;
        let ok_url = spawn_mock(200).await;
        let state = test_state();
        let _ = insert_provider_with_model(&state, "Alpha", &fail_url, 100, 100);
        let _ = insert_provider_with_model(&state, "Beta", &ok_url, 100, 1);
        state
            .db
            .upsert_setting("auto_routing_strategy", "weighted", "test")
            .unwrap();
        // Force Alpha to be attempted by making it the only high-weight target; fallback still works
        // even if weighted shuffle picks the failing provider first.
        let payload = serde_json::json!({
            "model": "aegis-auto",
            "messages": [{ "role": "user", "content": "hi" }]
        });
        let mut saw_success = false;
        for _ in 0..8 {
            if let Ok(result) = route(&state, &payload).await {
                assert_eq!(result.provider_name, "Beta");
                saw_success = true;
                break;
            }
        }
        assert!(saw_success, "weighted router must fail over to the healthy provider");
    }
}
