//! Authenticated Account Profile, Device Management & Cloud Sync endpoints.

use crate::auth::authenticate_session as authenticate_request;
use crate::controls::{reject_if_suspended, runtime_controls};
use crate::db::effective_daily_limit;
use crate::AppState;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

const MAX_SYNC_PAYLOAD_BYTES: usize = 512 * 1024;
const FORBIDDEN_SYNC_KEYS: &[&str] = &[
    "apikey",
    "api_key",
    "secret",
    "clientsecret",
    "client_secret",
    "password",
    "refreshtoken",
    "refresh_token",
    "accesstoken",
    "access_token",
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPutRequest {
    #[serde(default = "default_empty_obj")]
    pub preferences: Value,
    #[serde(default)]
    pub history: Vec<Value>,
}

fn default_empty_obj() -> Value {
    json!({})
}

/// Recursively checks JSON objects and arrays to ensure clients never upload API keys or secrets.
pub fn contains_forbidden_secret_key(value: &Value) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if FORBIDDEN_SYNC_KEYS.iter().any(|&f| f == lower) {
                    return Some(k.clone());
                }
                if let Some(hit) = contains_forbidden_secret_key(v) {
                    return Some(hit);
                }
            }
            None
        }
        Value::Array(items) => {
            for item in items {
                if let Some(hit) = contains_forbidden_secret_key(item) {
                    return Some(hit);
                }
            }
            None
        }
        _ => None,
    }
}

fn reject_suspended_claims(state: &AppState, user_id: &str) -> Option<axum::response::Response> {
    match state.db.get_user_by_id(user_id) {
        Ok(Some(user)) => reject_if_suspended(&user),
        _ => None,
    }
}

/// `GET /v1/account/me` & `GET /v1/account/overview`
pub async fn get_me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let user = match state.db.get_user_by_id(&claims.sub) {
        Ok(Some(u)) => u,
        Ok(None) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "ok": false, "error": "Account not found." })),
            )
                .into_response();
        }
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "error": e })),
            )
                .into_response();
        }
    };

    if let Some(resp) = reject_if_suspended(&user) {
        return resp;
    }

    let runtime = runtime_controls(&state);
    let daily_limit = effective_daily_limit(&user, runtime.verified_daily_limit);
    let subject_key = format!("user:{}", user.id);
    let quota = state
        .db
        .compute_quota(&subject_key, daily_limit)
        .unwrap_or(crate::db::QuotaStatus {
            tier: "verified".to_string(),
            daily_limit,
            used_today: 0,
            remaining_today: daily_limit,
        });
    let devices = state.db.list_devices(&user.id).unwrap_or_default();
    let device_count = devices.len();
    let sync_meta = state.db.get_sync_profile(&user.id).ok().flatten();
    let sync_revision = sync_meta.as_ref().map(|s| s.revision).unwrap_or(0);
    let sync_updated_at = sync_meta.as_ref().map(|s| s.updated_at.clone());

    (
        StatusCode::OK,
        Json(json!({
            "user": {
                "id": user.id,
                "email": user.email,
                "name": user.name,
                "picture": user.picture,
                "planTier": user.plan_tier,
                "emailVerified": user.email_verified,
                "authProvider": user.auth_provider,
                "createdAt": user.created_at,
                "lastLoginAt": user.last_login_at,
                "isAdmin": state.config.is_admin_email(&user.email),
            },
            "isAdmin": state.config.is_admin_email(&user.email),
            "quota": quota,
            "syncRevision": sync_revision,
            "deviceCount": device_count,
            "devices": devices,
            "sync": {
                "revision": sync_revision,
                "updatedAt": sync_updated_at,
                // Browser account pages cannot sign device attestation, so the
                // preference snapshot is included here. Secrets are never stored in sync.
                "preferences": sync_meta.as_ref().map(|s| s.preferences.clone()).unwrap_or_else(|| json!({})),
            }
        })),
    )
        .into_response()
}

/// `GET /v1/account/overview` — Alias for dashboard summary payload.
pub async fn get_overview(State(state): State<AppState>, headers: HeaderMap) -> Response {
    get_me(State(state), headers).await
}

/// `GET /v1/account/devices` — Lists devices linked to the authenticated account.
pub async fn list_devices(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Some(resp) = reject_suspended_claims(&state, &claims.sub) {
        return resp;
    }

    match state.db.list_devices(&claims.sub) {
        Ok(devices) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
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

/// `GET /v1/account/sync`
pub async fn get_sync(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Some(resp) = reject_suspended_claims(&state, &claims.sub) {
        return resp;
    }

    match state.db.get_sync_profile(&claims.sub) {
        Ok(Some(profile)) => (StatusCode::OK, Json(profile)).into_response(),
        Ok(None) => (
            StatusCode::OK,
            Json(json!({
                "preferences": {},
                "history": [],
                "revision": 0,
                "updatedAt": null,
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

/// `PUT /v1/account/sync`
pub async fn put_sync(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(payload): Json<SyncPutRequest>,
) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Some(resp) = reject_suspended_claims(&state, &claims.sub) {
        return resp;
    }

    let estimated_size = serde_json::to_vec(&payload.preferences)
        .map(|v| v.len())
        .unwrap_or(0)
        + serde_json::to_vec(&payload.history)
            .map(|v| v.len())
            .unwrap_or(0);
    if estimated_size > MAX_SYNC_PAYLOAD_BYTES {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "ok": false, "error": "Sync payload exceeds maximum size of 512 KB." })),
        )
            .into_response();
    }

    if let Some(bad_key) = contains_forbidden_secret_key(&payload.preferences) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": format!("Sensitive field '{bad_key}' is not allowed in cloud sync.") })),
        )
            .into_response();
    }
    for entry in &payload.history {
        if let Some(bad_key) = contains_forbidden_secret_key(entry) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": format!("Sensitive field '{bad_key}' is not allowed in sync history.") })),
            )
                .into_response();
        }
    }

    match state
        .db
        .upsert_sync_profile(&claims.sub, &payload.preferences, &payload.history)
    {
        Ok((revision, updated_at)) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "revision": revision,
                "updatedAt": updated_at,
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

/// `DELETE /v1/account/me` — Permanently deletes user account (cascades sync profiles & devices).
pub async fn delete_me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Some(resp) = reject_suspended_claims(&state, &claims.sub) {
        return resp;
    }

    match state.db.delete_user_by_id(&claims.sub) {
        Ok(true) => (
            StatusCode::OK,
            Json(json!({ "ok": true })),
        )
            .into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Account not found." })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// `DELETE /v1/account/devices/{device_id}`
pub async fn delete_device(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(device_id): Path<String>,
) -> Response {
    let claims = match authenticate_request(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if let Some(resp) = reject_suspended_claims(&state, &claims.sub) {
        return resp;
    }

    match state.db.delete_device(&claims.sub, device_id.trim()) {
        Ok(true) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "deletedDeviceId": device_id })),
        )
            .into_response(),
        Ok(false) => (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": "Device not found." })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}
