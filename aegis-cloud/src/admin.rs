//! Strict `/v1/admin/*` REST API for the AegisPC Admin Console.
//! Every mutation writes one `admin_audit_logs` row.

use crate::attestation::MIN_REQUIRED_CLIENT_VERSION;
use crate::controls::{json_error, runtime_controls};
use crate::db::{effective_daily_limit, quota_block_is_active};
use crate::AppState;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration, Utc};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use std::fs;
use std::path::Path as FsPath;

#[derive(Debug, Clone)]
pub struct AdminActor {
    pub user_id: String,
    pub email: String,
}

impl FromRequestParts<AppState> for AdminActor {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        require_admin(state, &parts.headers)
    }
}

pub fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<AdminActor, Response> {
    let claims = crate::auth::authenticate_session(state, headers)?;
    let user = match state.db.get_user_by_id(&claims.sub) {
        Ok(Some(u)) => u,
        Ok(None) => {
            return Err(json_error(
                StatusCode::UNAUTHORIZED,
                "UNAUTHORIZED",
                "Account not found.",
            ))
        }
        Err(e) => {
            return Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response())
        }
    };
    if user.is_suspended {
        return Err(crate::controls::suspended_response(&user));
    }
    if !user.email_verified {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "EMAIL_NOT_VERIFIED",
            "Admin access requires a verified email.",
        ));
    }
    if !state.config.is_admin_email(&user.email) {
        return Err(json_error(
            StatusCode::FORBIDDEN,
            "ADMIN_REQUIRED",
            "Administrator privileges are required.",
        ));
    }
    Ok(AdminActor {
        user_id: user.id,
        email: user.email,
    })
}

fn audit(
    state: &AppState,
    actor: &AdminActor,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    reason: Option<&str>,
    details: Value,
) {
    let details_json = serde_json::to_string(&details).ok();
    let _ = state.db.insert_audit_log(
        &actor.email,
        action,
        target_type,
        target_id,
        reason,
        details_json.as_deref(),
    );
}

fn db_size_bytes(path: &str) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn backup_last_modified(db_path: &str) -> Option<String> {
    let parent = FsPath::new(db_path).parent()?;
    let mut newest: Option<std::time::SystemTime> = None;
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !(name.contains("backup") || name.ends_with(".bak") || name.ends_with(".backup")) {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if let Ok(modified) = meta.modified() {
                newest = Some(match newest {
                    Some(prev) if prev >= modified => prev,
                    _ => modified,
                });
            }
        }
    }
    newest.map(|t| {
        let dt: chrono::DateTime<Utc> = t.into();
        dt.to_rfc3339()
    })
}

#[derive(Debug, Deserialize)]
pub struct OverviewQuery {
    #[serde(default = "default_days")]
    pub days: i64,
}

fn default_days() -> i64 {
    7
}

/// `GET /v1/admin/overview?days=7`
pub async fn overview(
    State(state): State<AppState>,
    admin: AdminActor,
    Query(query): Query<OverviewQuery>,
) -> Response {
    let _ = admin;
    let days = if query.days >= 30 { 30 } else { 7 };
    let counts = match state.db.overview_counts() {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let trends = state.db.overview_trends(days).unwrap_or_default();
    let runtime = runtime_controls(&state);
    (
        StatusCode::OK,
        Json(json!({
            "kpis": {
                "totalUsers": counts.total_users,
                "verifiedUsers": counts.verified_users,
                "unverifiedUsers": counts.unverified_users,
                "suspendedUsers": counts.suspended_users,
                "quotaBlockedUsers": counts.quota_blocked_users,
                "customQuotaUsers": counts.custom_quota_users,
                "activeUsers24h": counts.active_users_24h,
                "activeUsers7d": counts.active_users_7d,
                "totalDevices": counts.total_devices,
                "totalRegisteredDevices": state.db.count_user_devices().unwrap_or(counts.total_devices),
                "activeRelayDesktops": state.relay.counts().0,
                "activeRelayMobiles": state.relay.counts().1,
                "cloudRelayEnabled": runtime.cloud_relay_enabled,
                "aiRequestsToday": counts.ai_requests_today,
                "aiVerifiedToday": counts.ai_verified_today,
                "aiGuestToday": counts.ai_guest_today,
                "aiErrorsToday": counts.ai_errors_today,
                "rateLimitHitsToday": counts.rate_limit_hits_today,
            },
            "resendQuota": {
                "sentToday": counts.otp_sent_today,
                "dailyFreeLimit": 100,
                "sentLast7d": counts.otp_sent_last_7d,
            },
            "trends": trends,
            "vpsPulse": {
                "serviceVersion": env!("CARGO_PKG_VERSION"),
                "uptimeSeconds": state.started_at.elapsed().as_secs(),
                "dbSizeBytes": db_size_bytes(&state.config.database_path),
                "backupLastModified": backup_last_modified(&state.config.database_path),
                "totalAuditLogs": counts.total_audit_logs,
                "totalTrafficEvents": counts.total_traffic_events,
                "health": "healthy",
                "activeModel": runtime.active_ai_model,
                "guestAiEnabled": runtime.guest_ai_enabled,
                "aiGatewayEnabled": runtime.ai_gateway_enabled,
            }
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsersQuery {
    #[serde(default)]
    pub search: String,
    #[serde(default = "default_filter")]
    pub filter: String,
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_limit")]
    pub limit: i64,
}

fn default_filter() -> String {
    "all".to_string()
}
fn default_page() -> i64 {
    1
}
fn default_limit() -> i64 {
    25
}

fn user_list_json(row: &crate::db::AdminUserRow) -> Value {
    json!({
        "id": row.user.id,
        "email": row.user.email,
        "name": row.user.name,
        "picture": row.user.picture,
        "authProvider": row.user.auth_provider,
        "emailVerified": row.user.email_verified,
        "planTier": row.user.plan_tier,
        "isSuspended": row.user.is_suspended,
        "suspendedReason": row.user.suspended_reason,
        "quotaBlockedUntil": row.user.quota_blocked_until,
        "quotaBlockReason": row.user.quota_block_reason,
        "customDailyLimit": row.user.custom_daily_limit,
        "effectiveDailyLimit": row.effective_daily_limit,
        "usedToday": row.used_today,
        "deviceCount": row.device_count,
        "createdAt": row.user.created_at,
        "lastLoginAt": row.user.last_login_at,
    })
}

/// `GET /v1/admin/users`
pub async fn list_users(
    State(state): State<AppState>,
    _admin: AdminActor,
    Query(query): Query<UsersQuery>,
) -> Response {
    let runtime = runtime_controls(&state);
    match state.db.list_admin_users(
        &query.search,
        &query.filter,
        query.page,
        query.limit,
        runtime.verified_daily_limit,
    ) {
        Ok((rows, total)) => {
            let page = query.page.max(1);
            let limit = query.limit.clamp(1, 100);
            let total_pages = if total == 0 {
                0
            } else {
                (total + limit - 1) / limit
            };
            (
                StatusCode::OK,
                Json(json!({
                    "users": rows.iter().map(user_list_json).collect::<Vec<_>>(),
                    "pagination": {
                        "page": page,
                        "limit": limit,
                        "total": total,
                        "totalPages": total_pages,
                    }
                })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `GET /v1/admin/users/{user_id}`
pub async fn get_user(
    State(state): State<AppState>,
    _admin: AdminActor,
    Path(user_id): Path<String>,
) -> Response {
    let user = match state.db.get_user_by_id(&user_id) {
        Ok(Some(u)) => u,
        Ok(None) => {
            return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "User not found.");
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let runtime = runtime_controls(&state);
    let devices = state.db.list_devices(&user.id).unwrap_or_default();
    let sync = state.db.get_sync_profile(&user.id).ok().flatten();
    let recent = state
        .db
        .recent_traffic_for_user(&user.id, 25)
        .unwrap_or_default();
    let audit = state
        .db
        .audit_logs_for_target(&user.id, 50)
        .unwrap_or_default();
    let used_today = state
        .db
        .compute_quota(
            &format!("user:{}", user.id),
            effective_daily_limit(&user, runtime.verified_daily_limit),
        )
        .map(|q| q.used_today)
        .unwrap_or(0);

    (
        StatusCode::OK,
        Json(json!({
            "user": {
                "id": user.id,
                "email": user.email,
                "name": user.name,
                "picture": user.picture,
                "authProvider": user.auth_provider,
                "emailVerified": user.email_verified,
                "planTier": user.plan_tier,
                "isSuspended": user.is_suspended,
                "suspendedReason": user.suspended_reason,
                "quotaBlockedUntil": user.quota_blocked_until,
                "quotaBlocked": quota_block_is_active(user.quota_blocked_until.as_deref()),
                "quotaBlockReason": user.quota_block_reason,
                "customDailyLimit": user.custom_daily_limit,
                "effectiveDailyLimit": effective_daily_limit(&user, runtime.verified_daily_limit),
                "usedToday": used_today,
                "createdAt": user.created_at,
                "lastLoginAt": user.last_login_at,
            },
            "devices": devices,
            "syncSummary": {
                "revision": sync.as_ref().map(|s| s.revision).unwrap_or(0),
                "updatedAt": sync.as_ref().map(|s| s.updated_at.clone()),
            },
            "recentActivity": recent,
            "adminHistory": audit,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ReasonBody {
    #[serde(default)]
    pub reason: Option<String>,
}

fn load_target(state: &AppState, user_id: &str) -> Result<crate::db::UserRecord, Response> {
    match state.db.get_user_by_id(user_id) {
        Ok(Some(u)) => Ok(u),
        Ok(None) => Err(json_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "User not found.",
        )),
        Err(e) => Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response()),
    }
}

/// `POST /v1/admin/users/{user_id}/reset-quota`
pub async fn reset_quota(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    Json(body): Json<ReasonBody>,
) -> Response {
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    match state.db.reset_user_quota_today(&user_id) {
        Ok(marked) => {
            audit(
                &state,
                &admin,
                "reset_quota",
                "user",
                Some(&user_id),
                body.reason.as_deref(),
                json!({ "exemptedLogs": marked }),
            );
            (StatusCode::OK, Json(json!({ "ok": true, "usedToday": 0 }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaBlockBody {
    pub blocked: bool,
    #[serde(default)]
    pub duration_hours: Option<u64>,
    #[serde(default)]
    pub permanent: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `POST /v1/admin/users/{user_id}/quota-block`
pub async fn quota_block(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    Json(body): Json<QuotaBlockBody>,
) -> Response {
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    let blocked_until = if !body.blocked {
        None
    } else if body.permanent.unwrap_or(false) {
        Some("permanent".to_string())
    } else {
        let hours = body.duration_hours.unwrap_or(24).clamp(1, 24 * 366);
        Some((Utc::now() + Duration::hours(hours as i64)).to_rfc3339())
    };
    match state.db.set_user_quota_block(
        &user_id,
        blocked_until.as_deref(),
        if body.blocked {
            body.reason.as_deref()
        } else {
            None
        },
    ) {
        Ok(_) => {
            audit(
                &state,
                &admin,
                if body.blocked {
                    "quota_block"
                } else {
                    "quota_unblock"
                },
                "user",
                Some(&user_id),
                body.reason.as_deref(),
                json!({ "blockedUntil": blocked_until }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "quotaBlockedUntil": blocked_until })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaPatchBody {
    #[serde(default, deserialize_with = "deserialize_optional_nullable_u32")]
    pub custom_daily_limit: Option<Option<u32>>,
    #[serde(default)]
    pub plan_tier: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

fn deserialize_optional_nullable_u32<'de, D>(deserializer: D) -> Result<Option<Option<u32>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Some(Option::<u32>::deserialize(deserializer)?))
}

/// `PATCH /v1/admin/users/{user_id}/quota`
pub async fn patch_quota(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    Json(body): Json<QuotaPatchBody>,
) -> Response {
    let user = match load_target(&state, &user_id) {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let next_limit = match body.custom_daily_limit {
        Some(inner) => inner.map(|n| n as i64),
        None => user.custom_daily_limit,
    };
    match state
        .db
        .set_user_custom_quota(&user_id, next_limit, body.plan_tier.as_deref())
    {
        Ok(_) => {
            audit(
                &state,
                &admin,
                "patch_quota",
                "user",
                Some(&user_id),
                body.reason.as_deref(),
                json!({
                    "customDailyLimit": next_limit,
                    "planTier": body.plan_tier,
                }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "customDailyLimit": next_limit })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `POST /v1/admin/users/{user_id}/verify-email`
pub async fn verify_email(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    Json(body): Json<ReasonBody>,
) -> Response {
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    match state.db.force_verify_email(&user_id) {
        Ok(_) => {
            audit(
                &state,
                &admin,
                "verify_email",
                "user",
                Some(&user_id),
                body.reason.as_deref(),
                json!({ "emailVerified": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true, "emailVerified": true }))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuspendBody {
    pub suspended: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `POST /v1/admin/users/{user_id}/suspend`
pub async fn suspend_user(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    Json(body): Json<SuspendBody>,
) -> Response {
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    match state.db.set_user_suspended(
        &user_id,
        body.suspended,
        if body.suspended {
            body.reason.as_deref()
        } else {
            None
        },
    ) {
        Ok(_) => {
            audit(
                &state,
                &admin,
                if body.suspended { "suspend" } else { "unsuspend" },
                "user",
                Some(&user_id),
                body.reason.as_deref(),
                json!({ "suspended": body.suspended }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "isSuspended": body.suspended })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/admin/users/{user_id}`
pub async fn delete_user(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(user_id): Path<String>,
    body: Option<Json<ReasonBody>>,
) -> Response {
    if admin.user_id == user_id {
        return json_error(
            StatusCode::BAD_REQUEST,
            "CANNOT_DELETE_SELF",
            "Administrators cannot delete their own account.",
        );
    }
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    let reason = body.and_then(|Json(b)| b.reason);
    match state.db.delete_user_by_id(&user_id) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "delete_user",
                "user",
                Some(&user_id),
                reason.as_deref(),
                json!({ "deleted": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "User not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/admin/users/{user_id}/devices/{device_id}`
pub async fn delete_user_device(
    State(state): State<AppState>,
    admin: AdminActor,
    Path((user_id, device_id)): Path<(String, String)>,
) -> Response {
    if let Err(resp) = load_target(&state, &user_id) {
        return resp;
    }
    match state.db.delete_device(&user_id, device_id.trim()) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "revoke_device",
                "device",
                Some(&device_id),
                None,
                json!({ "userId": user_id }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "deletedDeviceId": device_id })),
            )
                .into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `GET /v1/admin/traffic`
pub async fn traffic(State(state): State<AppState>, _admin: AdminActor) -> Response {
    let top_users = state.db.top_ai_subjects_today("user:", 15).unwrap_or_default();
    let top_guests = state.db.top_ai_subjects_today("anon:", 15).unwrap_or_default();
    let top_ips = state.db.top_rate_limited_ips(20).unwrap_or_default();
    let ip_rules = state.db.list_ip_rules().unwrap_or_default();

    let top_users_json: Vec<Value> = top_users
        .into_iter()
        .map(|(subject, count)| {
            let user_id = subject.strip_prefix("user:").unwrap_or(&subject);
            let user = state.db.get_user_by_id(user_id).ok().flatten();
            json!({
                "userId": user_id,
                "email": user.as_ref().map(|u| u.email.clone()),
                "name": user.as_ref().map(|u| u.name.clone()),
                "requestsToday": count,
            })
        })
        .collect();
    let top_guests_json: Vec<Value> = top_guests
        .into_iter()
        .map(|(subject, count)| {
            json!({
                "deviceId": subject.strip_prefix("anon:").unwrap_or(&subject),
                "requestsToday": count,
            })
        })
        .collect();
    let top_ips_json: Vec<Value> = top_ips
        .into_iter()
        .map(|(ip, count)| json!({ "ip": ip, "hits": count }))
        .collect();

    (
        StatusCode::OK,
        Json(json!({
            "topUsersToday": top_users_json,
            "topGuestsToday": top_guests_json,
            "topRateLimitedIps": top_ips_json,
            "ipRules": ip_rules,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpRuleBody {
    pub ip: String,
    pub rule_type: String,
    #[serde(default)]
    pub duration_hours: Option<u64>,
    #[serde(default)]
    pub reason: Option<String>,
}

fn valid_ip(raw: &str) -> Option<String> {
    raw.trim().parse::<std::net::IpAddr>().ok().map(|ip| ip.to_string())
}

/// `POST /v1/admin/ip-rules`
pub async fn create_ip_rule(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<IpRuleBody>,
) -> Response {
    let Some(ip) = valid_ip(&body.ip) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_IP", "Provide a valid IP address.");
    };
    let rule_type = body.rule_type.trim().to_ascii_lowercase();
    if rule_type != "block" && rule_type != "whitelist" {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_RULE_TYPE",
            "ruleType must be 'block' or 'whitelist'.",
        );
    }
    let expires_at = body
        .duration_hours
        .filter(|&h| h > 0)
        .map(|h| (Utc::now() + Duration::hours(h.min(24 * 366) as i64)).to_rfc3339());
    match state.db.upsert_ip_rule(
        &ip,
        &rule_type,
        body.reason.as_deref(),
        expires_at.as_deref(),
        &admin.email,
    ) {
        Ok(()) => {
            audit(
                &state,
                &admin,
                "upsert_ip_rule",
                "ip",
                Some(&ip),
                body.reason.as_deref(),
                json!({ "ruleType": rule_type, "expiresAt": expires_at }),
            );
            (
                StatusCode::OK,
                Json(json!({
                    "ok": true,
                    "ip": ip,
                    "ruleType": rule_type,
                    "expiresAt": expires_at,
                })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/admin/ip-rules/{ip}`
pub async fn delete_ip_rule(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(ip): Path<String>,
) -> Response {
    let decoded = urlencoding_decode(&ip);
    match state.db.delete_ip_rule(&decoded) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "delete_ip_rule",
                "ip",
                Some(&decoded),
                None,
                json!({ "deleted": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true, "ip": decoded }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "IP rule not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

fn urlencoding_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `GET /v1/admin/telemetry/devices`
pub async fn telemetry_devices(State(state): State<AppState>, _admin: AdminActor) -> Response {
    let (versions, os, total) = match state.db.device_version_and_os_counts() {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let pct = |count: i64| -> f64 {
        if total <= 0 {
            0.0
        } else {
            ((count as f64) * 1000.0 / (total as f64)).round() / 10.0
        }
    };
    let version_adoption: Vec<Value> = versions
        .into_iter()
        .map(|(app_version, count)| {
            json!({
                "appVersion": app_version,
                "count": count,
                "percentage": pct(count),
            })
        })
        .collect();
    let os_breakdown: Vec<Value> = os
        .into_iter()
        .map(|(os_family, os_version, count)| {
            json!({
                "osFamily": os_family,
                "osVersion": os_version,
                "count": count,
                "percentage": pct(count),
            })
        })
        .collect();
    let recent = state.db.list_all_devices_recent(50).unwrap_or_default();
    (
        StatusCode::OK,
        Json(json!({
            "versionAdoption": version_adoption,
            "osBreakdown": os_breakdown,
            "recentDevices": recent,
        })),
    )
        .into_response()
}

/// Full live settings state, always read back from SQLite.
fn settings_json(state: &AppState) -> Value {
    let runtime = runtime_controls(state);
    json!({
        "aiGatewayEnabled": runtime.ai_gateway_enabled,
        "guestAiEnabled": runtime.guest_ai_enabled,
        "activeAiModel": runtime.active_ai_model,
        "guestDailyLimit": runtime.guest_daily_limit,
        "verifiedDailyLimit": runtime.verified_daily_limit,
        "anonIpDailyLimit": runtime.anon_ip_daily_limit,
        "autoRoutingStrategy": runtime.auto_routing_strategy,
        "attestationMode": "strict",
        "minClientVersion": MIN_REQUIRED_CLIENT_VERSION,
        "cloudRelayEnabled": runtime.cloud_relay_enabled,
        "activeRelayDesktops": state.relay.counts().0,
        "activeRelayMobiles": state.relay.counts().1,
        "totalRegisteredDevices": state.db.count_user_devices().unwrap_or(0),
    })
}

/// `GET /v1/admin/settings`
pub async fn get_settings(State(state): State<AppState>, _admin: AdminActor) -> Response {
    (StatusCode::OK, Json(settings_json(&state))).into_response()
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatchBody {
    #[serde(default)]
    pub ai_gateway_enabled: Option<bool>,
    #[serde(default)]
    pub guest_ai_enabled: Option<bool>,
    #[serde(default)]
    pub active_ai_model: Option<String>,
    #[serde(default)]
    pub guest_daily_limit: Option<i64>,
    #[serde(default)]
    pub verified_daily_limit: Option<i64>,
    #[serde(default)]
    pub anon_ip_daily_limit: Option<u32>,
    #[serde(default)]
    pub auto_routing_strategy: Option<String>,
    #[serde(default)]
    pub cloud_relay_enabled: Option<bool>,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `PATCH /v1/admin/settings` — partial update; omitted fields keep their current value.
pub async fn patch_settings(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<SettingsPatchBody>,
) -> Response {
    let invalid = |error: &str| json_error(StatusCode::BAD_REQUEST, "INVALID_SETTING", error);
    let mut changes: Vec<(&str, String)> = Vec::new();
    let mut details = serde_json::Map::new();

    if let Some(enabled) = body.ai_gateway_enabled {
        changes.push(("ai_gateway_enabled", enabled.to_string()));
        details.insert("aiGatewayEnabled".to_string(), json!(enabled));
    }
    if let Some(enabled) = body.guest_ai_enabled {
        changes.push(("guest_ai_enabled", enabled.to_string()));
        details.insert("guestAiEnabled".to_string(), json!(enabled));
    }
    if let Some(model) = body.active_ai_model.as_deref().map(str::trim) {
        if model.is_empty() {
            return invalid("activeAiModel cannot be empty.");
        }
        changes.push(("active_ai_model", model.to_string()));
        details.insert("activeAiModel".to_string(), json!(model));
    }
    for (key, field, value) in [
        ("guest_daily_limit", "guestDailyLimit", body.guest_daily_limit),
        ("verified_daily_limit", "verifiedDailyLimit", body.verified_daily_limit),
        (
            "anon_ip_daily_limit",
            "anonIpDailyLimit",
            body.anon_ip_daily_limit.map(i64::from),
        ),
    ] {
        if let Some(limit) = value {
            if limit < 0 {
                return invalid(&format!("{field} must be 0 or greater."));
            }
            changes.push((key, limit.to_string()));
            details.insert(field.to_string(), json!(limit));
        }
    }
    if let Some(strategy) = body.auto_routing_strategy.as_deref() {
        let strategy = strategy.trim().to_ascii_lowercase();
        if strategy != "failover" && strategy != "weighted" {
            return invalid("autoRoutingStrategy must be failover or weighted.");
        }
        details.insert("autoRoutingStrategy".to_string(), json!(strategy));
        changes.push(("auto_routing_strategy", strategy));
    }
    if let Some(enabled) = body.cloud_relay_enabled {
        changes.push(("cloud_relay_enabled", enabled.to_string()));
        details.insert("cloudRelayEnabled".to_string(), json!(enabled));
        if !enabled {
            // Drop live sockets immediately; reconnects will receive 503 until the switch is turned back on.
        }
    }
    if changes.is_empty() {
        // Also reached by the removed `strictClientSigning` toggle, which must not look successful.
        return json_error(
            StatusCode::BAD_REQUEST,
            "NO_SETTINGS_CHANGED",
            "No editable setting was provided. Client attestation is permanently strict.",
        );
    }

    if let Err(e) = state.db.apply_settings_with_audit(
        &changes,
        &admin.email,
        "patch_settings",
        body.reason.as_deref(),
        &Value::Object(details).to_string(),
    ) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response();
    }
    (StatusCode::OK, Json(settings_json(&state))).into_response()
}

#[derive(Debug, Deserialize)]
pub struct AuditQuery {
    #[serde(default = "default_page")]
    pub page: i64,
    #[serde(default = "default_audit_limit")]
    pub limit: i64,
    #[serde(default)]
    pub action: Option<String>,
}

fn default_audit_limit() -> i64 {
    50
}

/// `GET /v1/admin/audit-logs`
pub async fn audit_logs(
    State(state): State<AppState>,
    _admin: AdminActor,
    Query(query): Query<AuditQuery>,
) -> Response {
    match state
        .db
        .list_audit_logs(query.action.as_deref(), query.page, query.limit)
    {
        Ok((rows, total)) => {
            let page = query.page.max(1);
            let limit = query.limit.clamp(1, 200);
            let total_pages = if total == 0 {
                0
            } else {
                (total + limit - 1) / limit
            };
            (
                StatusCode::OK,
                Json(json!({
                    "logs": rows,
                    "pagination": {
                        "page": page,
                        "limit": limit,
                        "total": total,
                        "totalPages": total_pages,
                    }
                })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// Custom headers often carry secondary credentials, so only their names are returned.
fn masked_custom_headers(raw: Option<&str>) -> Value {
    let Some(Value::Object(map)) = raw.and_then(|s| serde_json::from_str::<Value>(s).ok()) else {
        return Value::Null;
    };
    Value::Object(
        map.into_iter()
            .map(|(k, _)| (k, Value::String("********".to_string())))
            .collect(),
    )
}

fn checked_provider_url(state: &AppState, raw: &str, adapter: &str) -> Result<String, Response> {
    let normalized = if adapter == "openai_compatible" {
        crate::providers::normalize_openai_base_url(raw)
    } else {
        raw.trim().trim_end_matches('/').to_string()
    };
    crate::ssrf::validate_provider_url(&normalized, state.config.allow_private_provider_urls)
        .map(|_| normalized)
        .map_err(|e| json_error(StatusCode::BAD_REQUEST, "INVALID_PROVIDER_URL", &e))
}

fn provider_public_json(state: &AppState, provider: &crate::db::AiProviderRecord) -> Value {
    let (model_count, enabled_model_count) = state
        .db
        .model_counts_for_provider(&provider.id)
        .unwrap_or((0, 0));
    json!({
        "id": provider.id,
        "name": provider.name,
        "adapterType": provider.adapter_type,
        "baseUrl": provider.base_url,
        "apiKeyHint": provider.api_key_hint,
        "customHeaders": masked_custom_headers(provider.custom_headers_json.as_deref()),
        "enabled": provider.enabled,
        "priority": provider.priority,
        "weight": provider.weight,
        "healthStatus": provider.health_status,
        "lastLatencyMs": provider.last_latency_ms,
        "lastError": provider.last_error,
        "consecutiveFailures": provider.consecutive_failures,
        "cooldownUntil": provider.cooldown_until,
        "lastCheckedAt": provider.last_checked_at,
        "createdAt": provider.created_at,
        "updatedAt": provider.updated_at,
        "modelCount": model_count,
        "enabledModelCount": enabled_model_count,
    })
}

fn valid_adapter(raw: &str) -> Option<String> {
    match raw.trim() {
        "openai_compatible" | "gemini" | "anthropic" => Some(raw.trim().to_string()),
        _ => None,
    }
}

/// `GET /v1/admin/providers`
pub async fn list_providers(State(state): State<AppState>, _admin: AdminActor) -> Response {
    match state.db.list_ai_providers() {
        Ok(providers) => (
            StatusCode::OK,
            Json(json!({
                "providers": providers.iter().map(|p| provider_public_json(&state, p)).collect::<Vec<_>>()
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderCreateBody {
    pub name: String,
    pub adapter_type: String,
    pub base_url: String,
    pub api_key: String,
    #[serde(default)]
    pub custom_headers: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub priority: Option<i64>,
    #[serde(default)]
    pub weight: Option<i64>,
}

/// `POST /v1/admin/providers`
pub async fn create_provider(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<ProviderCreateBody>,
) -> Response {
    let Some(adapter) = valid_adapter(&body.adapter_type) else {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_ADAPTER",
            "adapterType must be openai_compatible, gemini, or anthropic.",
        );
    };
    if body.name.trim().is_empty() || body.base_url.trim().is_empty() || body.api_key.trim().is_empty()
    {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_PROVIDER",
            "name, baseUrl, and apiKey are required.",
        );
    }
    let encrypted = match crate::crypto::encrypt_secret(
        &state.config.encryption_master_key,
        body.api_key.trim(),
    ) {
        Ok(v) => v,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response()
        }
    };
    let now = chrono::Utc::now().to_rfc3339();
    let base_url = match checked_provider_url(&state, &body.base_url, &adapter) {
        Ok(u) => u,
        Err(resp) => return resp,
    };
    let provider = crate::db::AiProviderRecord {
        id: uuid::Uuid::new_v4().to_string(),
        name: body.name.trim().to_string(),
        adapter_type: adapter,
        base_url,
        api_key_encrypted: encrypted,
        api_key_hint: crate::crypto::mask_secret(body.api_key.trim()),
        custom_headers_json: body.custom_headers.as_ref().map(|v| v.to_string()),
        enabled: body.enabled.unwrap_or(true),
        priority: body.priority.unwrap_or(100),
        weight: body.weight.unwrap_or(100),
        health_status: "unknown".to_string(),
        last_latency_ms: None,
        last_error: None,
        consecutive_failures: 0,
        cooldown_until: None,
        last_checked_at: None,
        created_at: now.clone(),
        updated_at: now,
    };
    match state.db.insert_ai_provider(&provider) {
        Ok(()) => {
            audit(
                &state,
                &admin,
                "create_provider",
                "provider",
                Some(&provider.id),
                None,
                json!({ "name": provider.name, "adapterType": provider.adapter_type }),
            );
            (StatusCode::OK, Json(provider_public_json(&state, &provider))).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPatchBody {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub adapter_type: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub custom_headers: Option<Value>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub priority: Option<i64>,
    #[serde(default)]
    pub weight: Option<i64>,
}

/// `PATCH /v1/admin/providers/{id}`
pub async fn patch_provider(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
    Json(body): Json<ProviderPatchBody>,
) -> Response {
    let Some(mut provider) = state.db.get_ai_provider(&id).ok().flatten() else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found.");
    };
    if let Some(name) = body.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        provider.name = name.to_string();
    }
    if let Some(adapter) = body.adapter_type.as_deref() {
        let Some(adapter) = valid_adapter(adapter) else {
            return json_error(
                StatusCode::BAD_REQUEST,
                "INVALID_ADAPTER",
                "adapterType must be openai_compatible, gemini, or anthropic.",
            );
        };
        provider.adapter_type = adapter;
    }
    if let Some(url) = body.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match checked_provider_url(&state, url, &provider.adapter_type) {
            Ok(u) => provider.base_url = u,
            Err(resp) => return resp,
        }
    }
    if let Some(key) = body.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match crate::crypto::encrypt_secret(&state.config.encryption_master_key, key) {
            Ok(enc) => {
                provider.api_key_encrypted = enc;
                provider.api_key_hint = crate::crypto::mask_secret(key);
            }
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "ok": false, "error": e })),
                )
                    .into_response()
            }
        }
    }
    if let Some(headers) = body.custom_headers {
        provider.custom_headers_json = Some(headers.to_string());
    }
    if let Some(enabled) = body.enabled {
        provider.enabled = enabled;
    }
    if let Some(priority) = body.priority {
        provider.priority = priority;
    }
    if let Some(weight) = body.weight {
        provider.weight = weight;
    }
    provider.updated_at = chrono::Utc::now().to_rfc3339();
    match state.db.update_ai_provider(&provider) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "patch_provider",
                "provider",
                Some(&id),
                None,
                json!({ "name": provider.name, "enabled": provider.enabled }),
            );
            (StatusCode::OK, Json(provider_public_json(&state, &provider))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/admin/providers/{id}`
pub async fn delete_provider(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
) -> Response {
    match state.db.delete_ai_provider(&id) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "delete_provider",
                "provider",
                Some(&id),
                None,
                json!({ "deleted": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `POST /v1/admin/providers/{id}/test`
pub async fn test_provider(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
) -> Response {
    let Some(provider) = state.db.get_ai_provider(&id).ok().flatten() else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found.");
    };
    match crate::providers::test_provider_connection(&state, &provider).await {
        Ok((ok, latency, error)) => {
            audit(
                &state,
                &admin,
                "test_provider",
                "provider",
                Some(&id),
                None,
                json!({ "ok": ok, "latencyMs": latency }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": ok, "latencyMs": latency, "error": error })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `POST /v1/admin/providers/{id}/reset-cooldown`
pub async fn reset_provider_cooldown(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
) -> Response {
    match state.db.reset_provider_cooldown(&id) {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "reset_provider_cooldown",
                "provider",
                Some(&id),
                None,
                json!({ "reset": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `POST /v1/admin/providers/{id}/import-models`
pub async fn import_provider_models(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
) -> Response {
    let Some(provider) = state.db.get_ai_provider(&id).ok().flatten() else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found.");
    };
    match crate::providers::collect_models_from_provider(&state, &provider).await {
        Ok((imported, updated, total)) => {
            audit(
                &state,
                &admin,
                "import_models",
                "provider",
                Some(&id),
                None,
                json!({ "imported": imported, "updated": updated, "total": total }),
            );
            (
                StatusCode::OK,
                Json(json!({ "imported": imported, "updated": updated, "total": total })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ModelSearchQuery {
    #[serde(default)]
    pub search: String,
}

/// `GET /v1/admin/providers/{id}/models`
pub async fn list_provider_models(
    State(state): State<AppState>,
    _admin: AdminActor,
    Path(id): Path<String>,
    Query(query): Query<ModelSearchQuery>,
) -> Response {
    if state.db.get_ai_provider(&id).ok().flatten().is_none() {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Provider not found.");
    }
    match state.db.list_ai_models(&id, &query.search) {
        Ok(models) => (StatusCode::OK, Json(json!({ "models": models }))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPatchBody {
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub supports_vision: Option<bool>,
    #[serde(default)]
    pub supports_tools: Option<bool>,
}

/// `PATCH /v1/admin/models/{id}`
pub async fn patch_model(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
    Json(body): Json<ModelPatchBody>,
) -> Response {
    match state
        .db
        .patch_ai_model(&id, body.enabled, body.supports_vision, body.supports_tools)
    {
        Ok(true) => {
            audit(
                &state,
                &admin,
                "patch_model",
                "model",
                Some(&id),
                None,
                json!({
                    "enabled": body.enabled,
                    "supportsVision": body.supports_vision,
                    "supportsTools": body.supports_tools,
                }),
            );
            let model = state.db.get_ai_model(&id).ok().flatten();
            (StatusCode::OK, Json(json!({ "ok": true, "model": model }))).into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Model not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `POST /v1/admin/models/{id}/probe`
pub async fn probe_model(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(id): Path<String>,
) -> Response {
    let Some(model) = state.db.get_ai_model(&id).ok().flatten() else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Model not found.");
    };
    match crate::providers::probe_model(&state, &model).await {
        Ok((ok, latency, error)) => {
            audit(
                &state,
                &admin,
                "probe_model",
                "model",
                Some(&id),
                None,
                json!({ "ok": ok, "latencyMs": latency }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": ok, "latencyMs": latency, "error": error })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `GET /v1/admin/routing`
pub async fn get_routing(State(state): State<AppState>, _admin: AdminActor) -> Response {
    let runtime = runtime_controls(&state);
    let targets = state.db.list_route_targets("aegis-auto").unwrap_or_default();
    let targets_json: Vec<Value> = targets
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "providerId": t.provider_id,
                "modelId": t.model_id,
                "providerName": t.provider_name,
                "adapterType": t.adapter_type,
                "remoteModelId": t.remote_model_id,
                "displayName": t.display_name,
                "priority": t.priority,
                "weight": t.weight,
                "enabled": t.enabled,
                "healthStatus": t.health_status,
                "cooldownUntil": t.cooldown_until,
            })
        })
        .collect();
    (
        StatusCode::OK,
        Json(json!({
            "strategy": runtime.auto_routing_strategy,
            "circuitBreakerThreshold": runtime.circuit_breaker_threshold,
            "circuitBreakerCooldownSecs": runtime.circuit_breaker_cooldown_secs,
            "targets": targets_json,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutingPutBody {
    pub strategy: String,
    #[serde(default)]
    pub circuit_breaker_threshold: Option<u32>,
    #[serde(default)]
    pub circuit_breaker_cooldown_secs: Option<u64>,
    #[serde(default)]
    pub targets: Vec<RoutingTargetBody>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutingTargetBody {
    pub provider_id: String,
    pub model_id: String,
    #[serde(default = "default_route_priority")]
    pub priority: i64,
    #[serde(default = "default_route_priority")]
    pub weight: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_route_priority() -> i64 {
    100
}
fn default_true() -> bool {
    true
}

/// `PUT /v1/admin/routing`
pub async fn put_routing(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<RoutingPutBody>,
) -> Response {
    let strategy = body.strategy.trim().to_ascii_lowercase();
    if strategy != "failover" && strategy != "weighted" {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_STRATEGY",
            "strategy must be failover or weighted.",
        );
    }
    let mut settings = vec![("auto_routing_strategy", strategy.clone())];
    if let Some(threshold) = body.circuit_breaker_threshold.filter(|&n| n > 0) {
        settings.push(("circuit_breaker_threshold", threshold.to_string()));
    }
    if let Some(secs) = body.circuit_breaker_cooldown_secs.filter(|&n| n > 0) {
        settings.push(("circuit_breaker_cooldown_secs", secs.to_string()));
    }
    let mapped: Vec<(String, String, i64, i64, bool)> = body
        .targets
        .iter()
        .map(|t| {
            (
                t.provider_id.clone(),
                t.model_id.clone(),
                t.priority,
                t.weight,
                t.enabled,
            )
        })
        .collect();
    let saved = state
        .db
        .replace_route_targets("aegis-auto", &mapped)
        .and_then(|()| {
            settings
                .iter()
                .try_for_each(|(key, value)| state.db.upsert_setting(key, value, &admin.email))
        });
    match saved {
        Ok(()) => {
            audit(
                &state,
                &admin,
                "put_routing",
                "routing",
                Some("aegis-auto"),
                None,
                json!({ "strategy": strategy, "targetCount": mapped.len() }),
            );
            get_routing(State(state), admin).await
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct ClientDeviceQuery {
    #[serde(default)]
    pub search: String,
}

/// `GET /v1/admin/client-devices`
pub async fn list_client_devices(
    State(state): State<AppState>,
    _admin: AdminActor,
    Query(query): Query<ClientDeviceQuery>,
) -> Response {
    match state.db.list_client_attestations(&query.search) {
        Ok(devices) => (
            StatusCode::OK,
            Json(json!({
                "attestationMode": "strict",
                "minClientVersion": MIN_REQUIRED_CLIENT_VERSION,
                "devices": devices,
            })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RevokeClientBody {
    pub revoked: bool,
    #[serde(default)]
    pub reason: Option<String>,
}

/// `POST /v1/admin/client-devices/{device_id}/revoke`
pub async fn revoke_client_device(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(device_id): Path<String>,
    Json(body): Json<RevokeClientBody>,
) -> Response {
    match state
        .db
        .set_client_revoked(&device_id, body.revoked, body.reason.as_deref())
    {
        Ok(true) => {
            audit(
                &state,
                &admin,
                if body.revoked {
                    "revoke_client"
                } else {
                    "unrevoke_client"
                },
                "client_device",
                Some(&device_id),
                body.reason.as_deref(),
                json!({ "revoked": body.revoked }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "revoked": body.revoked })),
            )
                .into_response()
        }
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/admin/client-devices/{device_id}`
pub async fn delete_client_device(
    State(state): State<AppState>,
    admin: AdminActor,
    Path(device_id): Path<String>,
) -> Response {
    let deleted = state.db.delete_client_attestation(&device_id).and_then(|deleted| {
        Ok((deleted, !deleted && state.db.get_client_attestation(&device_id)?.is_some()))
    });
    match deleted {
        Ok((true, _)) => {
            audit(
                &state,
                &admin,
                "delete_client",
                "client_device",
                Some(&device_id),
                None,
                json!({ "deleted": true }),
            );
            (StatusCode::OK, Json(json!({ "ok": true, "deleted": 1 }))).into_response()
        }
        Ok((false, true)) => json_error(
            StatusCode::CONFLICT,
            "DEVICE_REVOKED",
            "Restore this device before deleting it. Deleting a revoked device would lift its block.",
        ),
        Ok((false, false)) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Device not found."),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

const MIN_CLEANUP_INACTIVE_DAYS: i64 = 7;
const MAX_CLEANUP_INACTIVE_DAYS: i64 = 3650;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupClientsBody {
    pub inactive_days: i64,
}

/// `POST /v1/admin/client-devices/cleanup`
pub async fn cleanup_client_devices(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<CleanupClientsBody>,
) -> Response {
    if !(MIN_CLEANUP_INACTIVE_DAYS..=MAX_CLEANUP_INACTIVE_DAYS).contains(&body.inactive_days) {
        return json_error(
            StatusCode::BAD_REQUEST,
            "INVALID_INACTIVE_DAYS",
            "inactiveDays must be between 7 and 3650.",
        );
    }
    match state
        .db
        .delete_inactive_client_attestations(body.inactive_days)
    {
        Ok(deleted) => {
            audit(
                &state,
                &admin,
                "cleanup_clients",
                "client_device",
                None,
                None,
                json!({ "inactiveDays": body.inactive_days, "deleted": deleted }),
            );
            (
                StatusCode::OK,
                Json(json!({ "ok": true, "deleted": deleted })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cleanup_client_devices, delete_client_device, get_settings, overview, patch_settings,
        require_admin, reset_quota, CleanupClientsBody, OverviewQuery, ReasonBody,
        SettingsPatchBody,
    };
    use crate::ai_gateway::get_ai_quota;
    use crate::attestation::{error_code_for_test, signed_headers_for_test};
    use crate::auth::{hash_password_argon2, issue_jwt, login_email, LoginRequest};
    use crate::config::AppConfig;
    use crate::db::Db;
    use crate::rate_limit::IpRateLimiter;
    use crate::AppState;
    use axum::extract::{ConnectInfo, Path, Query, State};
    use axum::http::{HeaderMap, HeaderValue, StatusCode};
    use axum::Json;
    use reqwest::Client;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::time::Instant;

    fn test_config(admin_emails: Vec<String>) -> AppConfig {
        AppConfig {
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
            admin_emails,
            encryption_master_key: crate::crypto::sha256_bytes(b"unit-test-secret-key-32bytes-min"),
            client_app_secret: "test-client-secret".to_string(),
            allow_private_provider_urls: true,
        }
    }

    fn test_state(admin_emails: Vec<String>) -> AppState {
        AppState {
            config: test_config(admin_emails),
            db: Db::open_in_memory().expect("db"),
            http: Client::new(),
            provider_http: Client::new(),
            rate_limiter: IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    fn bearer(token: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {token}")).unwrap(),
        );
        headers
    }

    fn verified_user(state: &AppState, email: &str) -> crate::db::UserRecord {
        let hash = hash_password_argon2("Password123!").expect("hash");
        let user = state
            .db
            .create_email_user("Tester", email, &hash)
            .expect("create");
        state
            .db
            .mark_user_verified_and_login(&user.id)
            .expect("verify")
            .expect("exists")
    }

    fn signed_quota_headers(state: &AppState, device_id: &str, jwt: Option<&str>) -> HeaderMap {
        let mut headers = signed_headers_for_test(state, "GET", "/v1/ai/quota", &[], device_id);
        if let Some(jwt) = jwt {
            headers.extend(bearer(jwt));
        }
        headers
    }

    fn peer() -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 40000)
    }

    #[test]
    fn admin_guard_rejects_non_admin_and_allows_configured_admin() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let user = verified_user(&state, "user@example.com");
        let admin_jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        let user_jwt = issue_jwt(&user.id, &user.email, "free", &state.config.jwt_secret).unwrap();

        assert!(require_admin(&state, &HeaderMap::new()).is_err());
        let denied = require_admin(&state, &bearer(&user_jwt)).unwrap_err();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);

        let allowed = require_admin(&state, &bearer(&admin_jwt)).expect("admin allowed");
        assert_eq!(allowed.email, "admin@example.com");

        let closed = test_state(Vec::new());
        let closed_admin = verified_user(&closed, "admin@example.com");
        let closed_jwt = issue_jwt(
            &closed_admin.id,
            &closed_admin.email,
            "free",
            &closed.config.jwt_secret,
        )
        .unwrap();
        let fail_closed = require_admin(&closed, &bearer(&closed_jwt)).unwrap_err();
        assert_eq!(fail_closed.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn admin_reset_quota_and_custom_limit_work_without_losing_analytics() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let user = verified_user(&state, "quota@example.com");
        let admin_jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        let subject = format!("user:{}", user.id);

        state
            .db
            .record_ai_usage(&subject, "qwen/qwen3.8-max:free", 10, 10, 200, 80)
            .unwrap();
        state
            .db
            .record_ai_usage(&subject, "qwen/qwen3.8-max:free", 10, 10, 200, 80)
            .unwrap();
        assert_eq!(state.db.compute_quota(&subject, 45).unwrap().used_today, 2);
        assert_eq!(state.db.count_analytics_usage_today(&subject).unwrap(), 2);

        let actor = require_admin(&state, &bearer(&admin_jwt)).unwrap();
        let resp = reset_quota(
            State(state.clone()),
            actor,
            Path(user.id.clone()),
            Json(ReasonBody {
                reason: Some("support reset".to_string()),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(state.db.compute_quota(&subject, 45).unwrap().used_today, 0);
        assert_eq!(state.db.count_analytics_usage_today(&subject).unwrap(), 2);

        state
            .db
            .set_user_custom_quota(&user.id, Some(3), None)
            .unwrap();
        let loaded = state.db.get_user_by_id(&user.id).unwrap().unwrap();
        assert_eq!(loaded.custom_daily_limit, Some(3));
        assert_eq!(crate::db::effective_daily_limit(&loaded, 45), 3);
    }

    #[tokio::test]
    async fn admin_quota_block_and_suspend_enforce_immediately() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let user = verified_user(&state, "blocked@example.com");
        let jwt = issue_jwt(&user.id, &user.email, "free", &state.config.jwt_secret).unwrap();

        state
            .db
            .set_user_quota_block(&user.id, Some("permanent"), Some("abuse"))
            .unwrap();
        let headers = signed_quota_headers(&state, "device-blocked-1", Some(&jwt));
        let quota_resp = get_ai_quota(State(state.clone()), ConnectInfo(peer()), headers).await;
        assert_eq!(
            error_code_for_test(quota_resp).await,
            (403, "QUOTA_BLOCKED".to_string())
        );

        let login_ok = login_email(
            State(state.clone()),
            ConnectInfo(peer()),
            HeaderMap::new(),
            Json(LoginRequest {
                email: "blocked@example.com".to_string(),
                password: "Password123!".to_string(),
                device_id: None,
                device_name: None,
                os_version: None,
                app_version: None,
            }),
        )
        .await;
        assert_eq!(login_ok.status(), StatusCode::OK);

        state
            .db
            .set_user_suspended(&user.id, true, Some("tos"))
            .unwrap();
        let login_blocked = login_email(
            State(state.clone()),
            ConnectInfo(peer()),
            HeaderMap::new(),
            Json(LoginRequest {
                email: "blocked@example.com".to_string(),
                password: "Password123!".to_string(),
                device_id: None,
                device_name: None,
                os_version: None,
                app_version: None,
            }),
        )
        .await;
        assert_eq!(login_blocked.status(), StatusCode::FORBIDDEN);

        let me = crate::account::get_me(State(state.clone()), bearer(&jwt)).await;
        assert_eq!(me.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn admin_runtime_settings_override_guest_killswitch_and_model() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let admin_jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        let actor = require_admin(&state, &bearer(&admin_jwt)).unwrap();

        let patched = patch_settings(
            State(state.clone()),
            actor,
            Json(SettingsPatchBody {
                guest_ai_enabled: Some(false),
                active_ai_model: Some("live/override-model".to_string()),
                guest_daily_limit: Some(2),
                verified_daily_limit: Some(9),
                anon_ip_daily_limit: Some(4),
                ai_gateway_enabled: None,
                auto_routing_strategy: None,
                cloud_relay_enabled: None,
                reason: Some("maintenance".to_string()),
            }),
        )
        .await;
        assert_eq!(patched.status(), StatusCode::OK);

        let runtime = state.db.runtime_controls(&state.config);
        assert!(!runtime.guest_ai_enabled);
        assert_eq!(runtime.active_ai_model, "live/override-model");
        assert_eq!(runtime.guest_daily_limit, 2);
        assert_eq!(runtime.verified_daily_limit, 9);

        let guest_headers = signed_quota_headers(&state, "device-guest-1", None);
        let guest = get_ai_quota(State(state.clone()), ConnectInfo(peer()), guest_headers).await;
        assert_eq!(
            error_code_for_test(guest).await,
            (503, "GUEST_AI_DISABLED".to_string())
        );

        let actor = require_admin(&state, &bearer(&admin_jwt)).unwrap();
        let settings = get_settings(State(state.clone()), actor).await;
        assert_eq!(settings.status(), StatusCode::OK);

        let actor = require_admin(&state, &bearer(&admin_jwt)).unwrap();
        let ov = overview(State(state), actor, Query(OverviewQuery { days: 7 })).await;
        assert_eq!(ov.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn admin_ip_block_rule_rejects_requests() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        state
            .db
            .upsert_ip_rule(
                "127.0.0.1",
                "block",
                Some("lab block"),
                None,
                "admin@example.com",
            )
            .unwrap();

        let headers = signed_quota_headers(&state, "device-guest-2", None);
        let resp = get_ai_quota(State(state.clone()), ConnectInfo(peer()), headers).await;
        assert_eq!(
            error_code_for_test(resp).await,
            (403, "IP_BLOCKED".to_string())
        );

        let login = login_email(
            State(state),
            ConnectInfo(peer()),
            HeaderMap::new(),
            Json(LoginRequest {
                email: "nobody@example.com".to_string(),
                password: "Password123!".to_string(),
                device_id: None,
                device_name: None,
                os_version: None,
                app_version: None,
            }),
        )
        .await;
        assert_eq!(login.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn partial_admin_settings_patch_persists_to_sqlite_and_writes_audit_log() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        // Goes through real JSON so the camelCase contract is covered too.
        let patch = |body: serde_json::Value| {
            let state = state.clone();
            let actor = require_admin(&state, &bearer(&jwt)).unwrap();
            async move {
                let parsed: SettingsPatchBody = serde_json::from_value(body).unwrap();
                let resp = patch_settings(State(state), actor, Json(parsed)).await;
                let status = resp.status().as_u16();
                let bytes = axum::body::to_bytes(resp.into_body(), 65_536).await.unwrap();
                let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                (status, json)
            }
        };
        let setting = |key: &str| state.db.get_setting(key).unwrap();
        let audit_total = || state.db.list_audit_logs(Some("patch_settings"), 1, 50).unwrap().1;

        let before = (setting("guest_daily_limit"), setting("active_ai_model"));
        let (status, body) = patch(serde_json::json!({ "guestAiEnabled": false })).await;
        assert_eq!(status, 200);
        assert_eq!(setting("guest_ai_enabled").as_deref(), Some("false"));
        assert_eq!((setting("guest_daily_limit"), setting("active_ai_model")), before);
        // Full latest state comes back, not just the changed field.
        assert_eq!(body["guestAiEnabled"], false);
        assert_eq!(body["aiGatewayEnabled"], true);
        assert_eq!(body["attestationMode"], "strict");
        assert_eq!(body["minClientVersion"], "1.2.0");
        for key in ["activeAiModel", "guestDailyLimit", "verifiedDailyLimit", "anonIpDailyLimit"] {
            assert!(!body[key].is_null(), "{key}");
        }
        assert!(body.get("strictClientSigning").is_none());

        let (status, body) = patch(serde_json::json!({
            "aiGatewayEnabled": false, "reason": "incident"
        }))
        .await;
        assert_eq!((status, &body["aiGatewayEnabled"]), (200, &serde_json::json!(false)));
        assert_eq!(body["guestAiEnabled"], false, "earlier patch is kept");
        assert_eq!(setting("ai_gateway_enabled").as_deref(), Some("false"));
        assert!(!state.db.runtime_controls(&state.config).ai_gateway_enabled);

        let (logs, total) = state.db.list_audit_logs(Some("patch_settings"), 1, 50).unwrap();
        assert_eq!(total, 2);
        assert!(logs.iter().all(|l| l.admin_email == "admin@example.com"));
        assert!(logs.iter().any(|l| l.reason.as_deref() == Some("incident")
            && l.details_json.as_deref() == Some(r#"{"aiGatewayEnabled":false}"#)));

        // Invalid or removed fields fail loudly, change nothing and leave no audit row.
        let (status, _) = patch(serde_json::json!({
            "guestAiEnabled": true, "guestDailyLimit": -1
        }))
        .await;
        assert_eq!(status, 400);
        let (status, body) = patch(serde_json::json!({ "strictClientSigning": false })).await;
        assert_eq!((status, &body["errorCode"]), (400, &serde_json::json!("NO_SETTINGS_CHANGED")));
        assert_eq!(setting("guest_ai_enabled").as_deref(), Some("false"));
        assert_eq!(setting("strict_client_signing"), None);
        assert_eq!(audit_total(), 2);
    }

    #[tokio::test]
    async fn deleting_client_devices_never_lifts_a_revocation() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        let actor = || require_admin(&state, &bearer(&jwt)).unwrap();
        for id in ["device-active", "device-revoked"] {
            state
                .db
                .upsert_client_attestation(id, "secret", Some("1.1.0"), Some("Windows"))
                .unwrap();
        }
        state
            .db
            .set_client_revoked("device-revoked", true, Some("abuse"))
            .unwrap();
        let exists = |id: &str| state.db.get_client_attestation(id).unwrap().is_some();
        let delete = |id: &str| {
            delete_client_device(State(state.clone()), actor(), Path(id.to_string()))
        };

        let resp = delete("device-revoked").await;
        assert_eq!(
            error_code_for_test(resp).await,
            (409, "DEVICE_REVOKED".to_string())
        );
        assert!(exists("device-revoked"));

        // Recently seen and revoked devices both survive a cleanup.
        let cleanup = |days: i64| {
            cleanup_client_devices(
                State(state.clone()),
                actor(),
                Json(CleanupClientsBody { inactive_days: days }),
            )
        };
        assert_eq!(cleanup(7).await.status(), StatusCode::OK);
        assert!(exists("device-active"));
        assert_eq!(cleanup(0).await.status(), StatusCode::BAD_REQUEST);
        // A negative window puts the cutoff in the future, so every device counts as inactive.
        assert_eq!(state.db.delete_inactive_client_attestations(-1).unwrap(), 1);
        assert!(!exists("device-active"));
        assert!(exists("device-revoked"));

        state.db.set_client_revoked("device-revoked", false, None).unwrap();
        assert_eq!(delete("device-revoked").await.status(), StatusCode::OK);
        assert!(!exists("device-revoked"));
        assert_eq!(delete("device-revoked").await.status(), StatusCode::NOT_FOUND);

        assert_eq!(state.db.list_audit_logs(Some("delete_client"), 1, 50).unwrap().1, 1);
        assert_eq!(state.db.list_audit_logs(Some("cleanup_clients"), 1, 50).unwrap().1, 1);
    }

    #[tokio::test]
    async fn admin_actions_write_audit_logs() {
        let state = test_state(vec!["admin@example.com".to_string()]);
        let admin = verified_user(&state, "admin@example.com");
        let user = verified_user(&state, "audit@example.com");
        let admin_jwt = issue_jwt(&admin.id, &admin.email, "free", &state.config.jwt_secret).unwrap();
        let actor = require_admin(&state, &bearer(&admin_jwt)).unwrap();

        let resp = reset_quota(
            State(state.clone()),
            actor,
            Path(user.id.clone()),
            Json(ReasonBody {
                reason: Some("audit me".to_string()),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);

        let (logs, total) = state.db.list_audit_logs(Some("reset_quota"), 1, 50).unwrap();
        assert_eq!(total, 1);
        assert_eq!(logs[0].admin_email, "admin@example.com");
        assert_eq!(logs[0].target_id.as_deref(), Some(user.id.as_str()));
        assert_eq!(logs[0].reason.as_deref(), Some("audit me"));
    }
}
