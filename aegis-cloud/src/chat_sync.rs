//! Unified cloud-synced chat history. Titles, pending tasks, and message bodies are AES-256-GCM
//! encrypted at rest and decrypted only in memory for the owning account.

use crate::attestation::attested_device_from_headers;
use crate::auth::authenticate_session;
use crate::controls::json_error;
use crate::crypto::{decrypt_secret, encrypt_secret};
use crate::db::{ChatMessageRow, ChatSessionRow};
use crate::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const MAX_CHAT_BODY_BYTES: usize = 512 * 1024;
const ALLOWED_STATUS: &[&str] = &["idle", "running", "paused_disconnected", "awaiting_approval"];
const ALLOWED_ROLES: &[&str] = &["user", "assistant", "tool", "system"];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListQuery {
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub include_deleted: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpsertBody {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub target_device_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub pending_task: Option<Value>,
    #[serde(default)]
    pub origin_device_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPatchBody {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub target_device_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub pending_task: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageListQuery {
    #[serde(default)]
    pub after_seq: Option<i64>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageInput {
    pub id: String,
    pub role: String,
    pub content: String,
    #[serde(default)]
    pub metadata: Option<Value>,
    #[serde(default)]
    pub origin_device_id: Option<String>,
    #[serde(default)]
    pub seq: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum MessageAppendBody {
    One(ChatMessageInput),
    Batch { messages: Vec<ChatMessageInput> },
}

fn require_user(state: &AppState, headers: &HeaderMap) -> Result<crate::auth::Claims, Response> {
    let claims = authenticate_session(state, headers)?;
    match state.db.get_user_by_id(&claims.sub) {
        Ok(Some(user)) => {
            if let Some(resp) = crate::controls::reject_if_suspended(&user) {
                return Err(resp);
            }
            Ok(claims)
        }
        _ => Err(json_error(
            StatusCode::UNAUTHORIZED,
            "UNAUTHORIZED",
            "Account not found.",
        )),
    }
}

fn encrypt_text(state: &AppState, plain: &str) -> Result<String, Response> {
    encrypt_secret(&state.config.encryption_master_key, plain).map_err(|e| {
        json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e)
    })
}

fn decrypt_text(state: &AppState, packed: &str) -> String {
    decrypt_secret(&state.config.encryption_master_key, packed).unwrap_or_default()
}

fn session_json(state: &AppState, row: &ChatSessionRow) -> Value {
    let pending = row
        .pending_task_encrypted
        .as_deref()
        .map(|packed| decrypt_text(state, packed))
        .filter(|s| !s.is_empty())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    json!({
        "id": row.id,
        "title": decrypt_text(state, &row.title_encrypted),
        "targetDeviceId": row.target_device_id,
        "status": row.status,
        "pendingTask": pending,
        "originDeviceId": row.origin_device_id,
        "createdAt": row.created_at,
        "updatedAt": row.updated_at,
        "deletedAt": row.deleted_at,
    })
}

fn message_json(state: &AppState, row: &ChatMessageRow) -> Value {
    let metadata = row
        .metadata_encrypted
        .as_deref()
        .map(|packed| decrypt_text(state, packed))
        .filter(|s| !s.is_empty())
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    json!({
        "id": row.id,
        "sessionId": row.session_id,
        "role": row.role,
        "content": decrypt_text(state, &row.content_encrypted),
        "metadata": metadata,
        "originDeviceId": row.origin_device_id,
        "seq": row.seq,
        "createdAt": row.created_at,
    })
}

fn valid_session_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() < 8 || trimmed.len() > 80 {
        return None;
    }
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .then(|| trimmed.to_string())
}

/// `GET /v1/chat/sessions`
pub async fn list_sessions(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<SessionListQuery>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state.db.list_chat_sessions(
        &claims.sub,
        query.since.as_deref(),
        query.include_deleted.unwrap_or(false),
    ) {
        Ok(rows) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "sessions": rows.iter().map(|row| session_json(&state, row)).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `POST /v1/chat/sessions`
pub async fn upsert_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<SessionUpsertBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let Some(id) = valid_session_id(&body.id) else {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_SESSION_ID", "Provide a client UUID session id.");
    };
    let status = body.status.as_deref().unwrap_or("idle");
    if !ALLOWED_STATUS.contains(&status) {
        return json_error(StatusCode::BAD_REQUEST, "INVALID_STATUS", "Unsupported chat session status.");
    }
    let existing = state.db.get_chat_session(&claims.sub, &id).ok().flatten();
    if existing.is_none() {
        if let Ok(Some(other)) = state.db.get_chat_session_any(&id) {
            if other.user_id != claims.sub {
                return json_error(StatusCode::CONFLICT, "SESSION_OWNED", "This session id belongs to another account.");
            }
        }
    }
    let now = Utc::now().to_rfc3339();
    let title = body.title.unwrap_or_else(|| "New chat".to_string());
    let title_encrypted = match encrypt_text(&state, &title) {
        Ok(v) => v,
        Err(resp) => return resp,
    };
    let pending_task_encrypted = match body.pending_task {
        Some(task) => match encrypt_text(&state, &task.to_string()) {
            Ok(v) => Some(v),
            Err(resp) => return resp,
        },
        None => existing.as_ref().and_then(|row| row.pending_task_encrypted.clone()),
    };
    let row = ChatSessionRow {
        id: id.clone(),
        user_id: claims.sub.clone(),
        title_encrypted,
        target_device_id: body.target_device_id.or_else(|| existing.as_ref().and_then(|r| r.target_device_id.clone())),
        status: status.to_string(),
        pending_task_encrypted,
        origin_device_id: body
            .origin_device_id
            .or_else(|| attested_device_from_headers(&headers))
            .or_else(|| existing.as_ref().and_then(|r| r.origin_device_id.clone())),
        created_at: existing
            .as_ref()
            .map(|r| r.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
        deleted_at: None,
    };
    if let Err(e) = state.db.upsert_chat_session(&row) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e);
    }
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "session": session_json(&state, &row) })),
    )
        .into_response()
}

/// `PATCH /v1/chat/sessions/{id}`
pub async fn patch_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Json(body): Json<SessionPatchBody>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let Some(mut row) = state.db.get_chat_session(&claims.sub, session_id.trim()).ok().flatten() else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Chat session not found.");
    };
    if row.deleted_at.is_some() {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Chat session not found.");
    }
    if let Some(title) = body.title {
        row.title_encrypted = match encrypt_text(&state, &title) {
            Ok(v) => v,
            Err(resp) => return resp,
        };
    }
    if let Some(target) = body.target_device_id {
        row.target_device_id = Some(target);
    }
    if let Some(status) = body.status {
        if !ALLOWED_STATUS.contains(&status.as_str()) {
            return json_error(StatusCode::BAD_REQUEST, "INVALID_STATUS", "Unsupported chat session status.");
        }
        row.status = status;
    }
    if let Some(task) = body.pending_task {
        row.pending_task_encrypted = match encrypt_text(&state, &task.to_string()) {
            Ok(v) => Some(v),
            Err(resp) => return resp,
        };
    }
    row.updated_at = Utc::now().to_rfc3339();
    if let Err(e) = state.db.upsert_chat_session(&row) {
        return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e);
    }
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "session": session_json(&state, &row) })),
    )
        .into_response()
}

/// `DELETE /v1/chat/sessions/{id}`
pub async fn delete_session(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    match state.db.soft_delete_chat_session(&claims.sub, session_id.trim()) {
        Ok(true) => (StatusCode::OK, Json(json!({ "ok": true, "id": session_id }))).into_response(),
        Ok(false) => json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Chat session not found."),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `GET /v1/chat/sessions/{id}/messages`
pub async fn list_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    Query(query): Query<MessageListQuery>,
) -> Response {
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    if state
        .db
        .get_chat_session(&claims.sub, session_id.trim())
        .ok()
        .flatten()
        .is_none()
    {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Chat session not found.");
    }
    let limit = query.limit.unwrap_or(100).clamp(1, 200);
    match state.db.list_chat_messages(
        &claims.sub,
        session_id.trim(),
        query.after_seq.unwrap_or(0),
        limit,
    ) {
        Ok(rows) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "messages": rows.iter().map(|row| message_json(&state, row)).collect::<Vec<_>>(),
            })),
        )
            .into_response(),
        Err(e) => json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
    }
}

/// `POST /v1/chat/sessions/{id}/messages`
pub async fn append_messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(session_id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if body.len() > MAX_CHAT_BODY_BYTES {
        return json_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "CHAT_PAYLOAD_TOO_LARGE",
            "Chat payload exceeds 512 KB.",
        );
    }
    let claims = match require_user(&state, &headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let parsed: MessageAppendBody = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(_) => return json_error(StatusCode::BAD_REQUEST, "INVALID_JSON", "Chat message payload is invalid."),
    };
    let messages = match parsed {
        MessageAppendBody::One(one) => vec![one],
        MessageAppendBody::Batch { messages } => messages,
    };
    if messages.is_empty() {
        return json_error(StatusCode::BAD_REQUEST, "EMPTY_BATCH", "Provide at least one message.");
    }
    let Some(session) = state
        .db
        .get_chat_session(&claims.sub, session_id.trim())
        .ok()
        .flatten()
        .filter(|row| row.deleted_at.is_none())
    else {
        return json_error(StatusCode::NOT_FOUND, "NOT_FOUND", "Chat session not found.");
    };

    let mut stored = Vec::new();
    let mut latest_seq = 0i64;
    let origin = attested_device_from_headers(&headers);
    for input in messages {
        if !ALLOWED_ROLES.contains(&input.role.as_str()) {
            return json_error(StatusCode::BAD_REQUEST, "INVALID_ROLE", "Unsupported chat message role.");
        }
        let id = if input.id.trim().is_empty() {
            Uuid::new_v4().to_string()
        } else {
            input.id.trim().to_string()
        };
        let seq = match input.seq {
            Some(seq) if seq > 0 => seq,
            _ => state.db.next_chat_seq(&session.id).unwrap_or(1),
        };
        let content_encrypted = match encrypt_text(&state, &input.content) {
            Ok(v) => v,
            Err(resp) => return resp,
        };
        let metadata_encrypted = match input.metadata {
            Some(meta) => match encrypt_text(&state, &meta.to_string()) {
                Ok(v) => Some(v),
                Err(resp) => return resp,
            },
            None => None,
        };
        let row = ChatMessageRow {
            id,
            session_id: session.id.clone(),
            user_id: claims.sub.clone(),
            role: input.role,
            content_encrypted,
            metadata_encrypted,
            origin_device_id: input.origin_device_id.or_else(|| origin.clone()),
            seq,
            created_at: Utc::now().to_rfc3339(),
        };
        match state.db.insert_chat_message(&row) {
            Ok(_) => {
                latest_seq = latest_seq.max(row.seq);
                stored.push(message_json(&state, &row));
            }
            Err(e) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, "INTERNAL_ERROR", &e),
        }
    }

    let refreshed = state
        .db
        .get_chat_session(&claims.sub, &session.id)
        .ok()
        .flatten()
        .unwrap_or(session);
    state.relay.broadcast_user(
        &claims.sub,
        origin.as_deref(),
        &json!({
            "type": "chat_updated",
            "sessionId": refreshed.id,
            "latestSeq": latest_seq,
            "status": refreshed.status,
            "originDeviceId": origin,
        }),
    );

    (
        StatusCode::OK,
        Json(json!({ "ok": true, "messages": stored, "latestSeq": latest_seq })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::db::Db;
    use std::time::Instant;

    fn test_state() -> AppState {
        AppState {
            config: AppConfig {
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
            db: Db::open_in_memory().expect("db"),
            http: reqwest::Client::new(),
            provider_http: reqwest::Client::new(),
            rate_limiter: crate::rate_limit::IpRateLimiter::default(),
            started_at: Instant::now(),
            attestation: crate::attestation::AttestationStore::default(),
            quota_reservations: crate::quota_guard::QuotaReservations::default(),
            relay: crate::relay::RelayHub::default(),
            snapshots: crate::relay::SnapshotCache::default(),
            mobile_oauth: crate::auth::MobileOAuthStore::default(),
        }
    }

    #[test]
    fn chat_sync_encrypts_at_rest_and_syncs_sessions_and_paused_tasks() {
        let state = test_state();
        let hash = crate::auth::hash_password_argon2("Password123!").expect("hash");
        let user = state
            .db
            .create_email_user("Chat", "chat@example.com", &hash)
            .expect("user");
        let title = "Laptop repair";
        let pending = json!({ "reason": "pc_offline", "action": "resync" });
        let row = ChatSessionRow {
            id: "sess-chat-1".to_string(),
            user_id: user.id.clone(),
            title_encrypted: encrypt_secret(&state.config.encryption_master_key, title).unwrap(),
            target_device_id: Some("desk-1".to_string()),
            status: "paused_disconnected".to_string(),
            pending_task_encrypted: Some(
                encrypt_secret(&state.config.encryption_master_key, &pending.to_string()).unwrap(),
            ),
            origin_device_id: Some("phone-1".to_string()),
            created_at: Utc::now().to_rfc3339(),
            updated_at: Utc::now().to_rfc3339(),
            deleted_at: None,
        };
        state.db.upsert_chat_session(&row).expect("upsert");
        let raw = state
            .db
            .raw_chat_title_ciphertext("sess-chat-1")
            .expect("raw")
            .expect("present");
        assert!(raw.starts_with("v1:gcm:"));
        assert!(!raw.contains(title));

        let loaded = state
            .db
            .get_chat_session(&user.id, "sess-chat-1")
            .expect("get")
            .expect("row");
        let decoded = session_json(&state, &loaded);
        assert_eq!(decoded["title"], title);
        assert_eq!(decoded["status"], "paused_disconnected");
        assert_eq!(decoded["pendingTask"]["action"], "resync");

        let message = ChatMessageRow {
            id: "msg-1".to_string(),
            session_id: "sess-chat-1".to_string(),
            user_id: user.id.clone(),
            role: "assistant".to_string(),
            content_encrypted: encrypt_secret(
                &state.config.encryption_master_key,
                "Koneksi terputus — sync ulang?",
            )
            .unwrap(),
            metadata_encrypted: None,
            origin_device_id: Some("phone-1".to_string()),
            seq: 1,
            created_at: Utc::now().to_rfc3339(),
        };
        assert!(state.db.insert_chat_message(&message).expect("insert"));
        assert!(!state.db.insert_chat_message(&message).expect("idempotent"));
        let listed = state
            .db
            .list_chat_messages(&user.id, "sess-chat-1", 0, 100)
            .expect("messages");
        assert_eq!(listed.len(), 1);
        assert_eq!(
            message_json(&state, &listed[0])["content"],
            "Koneksi terputus — sync ulang?"
        );
    }
}
