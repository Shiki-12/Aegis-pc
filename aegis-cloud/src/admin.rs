//! Strict `/v1/admin/*` REST API for the AegisPC Admin Console.
//! Every mutation writes one `admin_audit_logs` row.

use crate::auth::authenticate_request;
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
    let claims = authenticate_request(headers, &state.config.jwt_secret)?;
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
        let hours = body.duration_hours.unwrap_or(24).max(1);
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
        .map(|h| (Utc::now() + Duration::hours(h as i64)).to_rfc3339());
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
    let mut out = String::new();
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(v as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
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

/// `GET /v1/admin/settings`
pub async fn get_settings(State(state): State<AppState>, _admin: AdminActor) -> Response {
    let runtime = runtime_controls(&state);
    (
        StatusCode::OK,
        Json(json!({
            "guestAiEnabled": runtime.guest_ai_enabled,
            "activeAiModel": runtime.active_ai_model,
            "guestDailyLimit": runtime.guest_daily_limit,
            "verifiedDailyLimit": runtime.verified_daily_limit,
            "anonIpDailyLimit": runtime.anon_ip_daily_limit,
        })),
    )
        .into_response()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsPatchBody {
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
    pub reason: Option<String>,
}

/// `PATCH /v1/admin/settings`
pub async fn patch_settings(
    State(state): State<AppState>,
    admin: AdminActor,
    Json(body): Json<SettingsPatchBody>,
) -> Response {
    if let Some(enabled) = body.guest_ai_enabled {
        if let Err(e) = state.db.upsert_setting(
            "guest_ai_enabled",
            if enabled { "true" } else { "false" },
            &admin.email,
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }
    if let Some(model) = body.active_ai_model.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        if let Err(e) = state
            .db
            .upsert_setting("active_ai_model", model, &admin.email)
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }
    if let Some(limit) = body.guest_daily_limit.filter(|&n| n >= 0) {
        if let Err(e) =
            state
                .db
                .upsert_setting("guest_daily_limit", &limit.to_string(), &admin.email)
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }
    if let Some(limit) = body.verified_daily_limit.filter(|&n| n >= 0) {
        if let Err(e) = state.db.upsert_setting(
            "verified_daily_limit",
            &limit.to_string(),
            &admin.email,
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }
    if let Some(limit) = body.anon_ip_daily_limit {
        if let Err(e) = state.db.upsert_setting(
            "anon_ip_daily_limit",
            &limit.to_string(),
            &admin.email,
        ) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    }

    audit(
        &state,
        &admin,
        "patch_settings",
        "settings",
        None,
        body.reason.as_deref(),
        json!({
            "guestAiEnabled": body.guest_ai_enabled,
            "activeAiModel": body.active_ai_model,
            "guestDailyLimit": body.guest_daily_limit,
            "verifiedDailyLimit": body.verified_daily_limit,
            "anonIpDailyLimit": body.anon_ip_daily_limit,
        }),
    );

    get_settings(State(state), admin).await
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

#[cfg(test)]
mod tests {
    use super::{
        get_settings, overview, patch_settings, require_admin, reset_quota, OverviewQuery,
        ReasonBody, SettingsPatchBody,
    };
    use crate::ai_gateway::get_ai_quota;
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
            resend_api_key: None,
            email_from: "AegisPC <auth@aegispc.web.id>".to_string(),
            otp_ttl_minutes: 10,
            otp_resend_cooldown_secs: 60,
            xkiro_base_url: "https://api.xkiro.com/v1/chat/completions".to_string(),
            xkiro_api_key: Some("test-key".to_string()),
            xkiro_model: "qwen/qwen3.8-max:free".to_string(),
            free_daily_ai_limit: 45,
            anon_daily_ai_limit: 5,
            ai_ip_per_minute_limit: 12,
            ai_anon_ip_daily_limit: 10,
            auth_ip_per_minute_limit: 10,
            admin_emails,
        }
    }

    fn test_state(admin_emails: Vec<String>) -> AppState {
        AppState {
            config: test_config(admin_emails),
            db: Db::open_in_memory().expect("db"),
            http: Client::new(),
            rate_limiter: IpRateLimiter::default(),
            started_at: Instant::now(),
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
        let quota_resp = get_ai_quota(State(state.clone()), ConnectInfo(peer()), bearer(&jwt)).await;
        assert_eq!(quota_resp.status(), StatusCode::FORBIDDEN);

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

        let mut guest_headers = HeaderMap::new();
        guest_headers.insert(
            "x-aegis-device-id",
            HeaderValue::from_static("device-guest-1"),
        );
        let guest = get_ai_quota(State(state.clone()), ConnectInfo(peer()), guest_headers).await;
        assert_eq!(guest.status(), StatusCode::SERVICE_UNAVAILABLE);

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

        let mut headers = HeaderMap::new();
        headers.insert(
            "x-aegis-device-id",
            HeaderValue::from_static("device-guest-2"),
        );
        let resp = get_ai_quota(State(state.clone()), ConnectInfo(peer()), headers).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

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
