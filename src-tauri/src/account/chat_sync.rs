//! Unified cloud-synced chat history.
//! Guest mode stays 100% local. Signed-in accounts pull/push `/v1/chat/*` with JWT + attestation.
//! Raw attachment bytes are never uploaded; only filename / mime / kind metadata is synced.

use crate::account::client_attestation::{apply_signed_headers, attest_and_sign};
use crate::account::load_cloud_jwt;
use crate::db::{ChatMessageRow, DbState};
use crate::preferences::{load_preferences, resolve_cloud_url};
use serde_json::{json, Value};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

const MAX_PUSH_BYTES: usize = 512 * 1024;

fn strip_heavy_attachments(raw: Option<&str>) -> Option<Value> {
    let text = raw?;
    let parsed: Value = serde_json::from_str(text).ok()?;
    let items = parsed.as_array()?;
    let light: Vec<Value> = items
        .iter()
        .map(|item| {
            json!({
                "filename": item.get("fileName").or_else(|| item.get("filename")).cloned().unwrap_or(Value::Null),
                "mimeType": item.get("mimeType").cloned().unwrap_or(Value::Null),
                "kind": item.get("kind").cloned().unwrap_or(Value::Null)
            })
        })
        .collect();
    Some(json!({ "attachments": light }))
}

async fn signed_chat_request(
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let Some(cloud_url) = resolve_cloud_url() else {
        return Err("Aegis Cloud URL is not configured.".to_string());
    };
    let Some(jwt) = load_cloud_jwt() else {
        return Err("Not signed in.".to_string());
    };
    let body_bytes = body
        .map(|v| serde_json::to_vec(v).unwrap_or_default())
        .unwrap_or_default();
    if body_bytes.len() > MAX_PUSH_BYTES {
        return Err("Chat payload exceeds 512 KB.".to_string());
    }
    let sign_path = path.split('?').next().unwrap_or(path);
    let signed = attest_and_sign(&cloud_url, method, sign_path, &body_bytes).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("HTTP error: {e}"))?;
    let url = format!("{cloud_url}{path}");
    let mut req = match method {
        "GET" => client.get(url),
        "POST" => client.post(url),
        "PATCH" => client.patch(url),
        "DELETE" => client.delete(url),
        _ => return Err("Unsupported method.".to_string()),
    }
    .bearer_auth(jwt);
    if body.is_some() {
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body_bytes);
    }
    let resp = apply_signed_headers(req, &signed)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Aegis Cloud chat: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Chat sync failed ({})", resp.status().as_u16()));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| format!("Invalid chat sync JSON: {e}"))
}

pub fn merge_remote_messages(db: &DbState, session_id: &str, messages: &[Value]) -> usize {
    let mut inserted = 0usize;
    for msg in messages {
        let id = msg.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("assistant");
        let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let created = msg
            .get("createdAt")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let origin = msg.get("originDeviceId").and_then(|v| v.as_str());
        let seq = msg.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
        let metadata = msg.get("metadata").map(|v| v.to_string());
        if id.is_empty() {
            continue;
        }
        if db
            .insert_synced_chat_message_if_absent(
                id,
                session_id,
                role,
                content,
                created,
                origin,
                seq,
                metadata.as_deref(),
            )
            .unwrap_or(false)
        {
            inserted += 1;
        }
    }
    inserted
}

pub async fn pull_cloud_chat(app: &AppHandle) -> Result<bool, String> {
    if load_cloud_jwt().is_none() {
        return Ok(false);
    }
    let Some(db) = app.try_state::<DbState>() else {
        return Ok(false);
    };
    let listed = signed_chat_request("GET", "/v1/chat/sessions?includeDeleted=true", None).await?;
    let sessions = listed
        .get("sessions")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    for session in sessions {
        let id = session.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if id.is_empty() {
            continue;
        }
        let deleted = session.get("deletedAt").and_then(|v| v.as_str());
        let title = session.get("title").and_then(|v| v.as_str()).unwrap_or("New Chat");
        let created = session.get("createdAt").and_then(|v| v.as_str()).unwrap_or("");
        let updated = session.get("updatedAt").and_then(|v| v.as_str()).unwrap_or(created);
        let status = session.get("status").and_then(|v| v.as_str()).unwrap_or("idle");
        let target = session.get("targetDeviceId").and_then(|v| v.as_str());
        let origin = session.get("originDeviceId").and_then(|v| v.as_str());
        let pending = session.get("pendingTask").map(|v| v.to_string());
        db.upsert_synced_chat_session(
            id,
            title,
            created,
            updated,
            target,
            status,
            pending.as_deref(),
            origin,
            deleted,
        )?;
        if deleted.is_some() {
            continue;
        }
        let after = db.chat_session_sync_seq(id);
        let path = format!("/v1/chat/sessions/{id}/messages?afterSeq={after}&limit=200");
        if let Ok(payload) = signed_chat_request("GET", &path, None).await {
            let messages = payload
                .get("messages")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            merge_remote_messages(db.inner(), id, &messages);
        }
    }
    let _ = app.emit("aegis://cloud-chat-updated", json!({ "ok": true }));
    Ok(true)
}

pub fn spawn_push_session(app: AppHandle, session_id: String) {
    if load_cloud_jwt().is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let _ = push_session(&app, &session_id).await;
    });
}

pub fn spawn_push_delete(session_id: String) {
    if load_cloud_jwt().is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let path = format!("/v1/chat/sessions/{session_id}");
        let _ = signed_chat_request("DELETE", &path, None).await;
    });
}

async fn push_session(app: &AppHandle, session_id: &str) -> Result<(), String> {
    let Some(db) = app.try_state::<DbState>() else {
        return Ok(());
    };
    let sessions = db.list_chat_sessions(200).unwrap_or_default();
    let Some(session) = sessions.into_iter().find(|s| s.id == session_id) else {
        return Ok(());
    };
    let prefs = load_preferences();
    let body = json!({
        "id": session.id,
        "title": session.title,
        "status": "idle",
        "originDeviceId": prefs.device_id
    });
    signed_chat_request("POST", "/v1/chat/sessions", Some(&body)).await?;
    let messages = db.list_chat_messages_for_sync(session_id).unwrap_or_default();
    let mut batch = Vec::new();
    for (idx, msg) in messages.iter().enumerate() {
        batch.push(message_to_cloud(msg, idx as i64 + 1, &prefs.device_id));
    }
    if batch.is_empty() {
        return Ok(());
    }
    let payload = json!({ "messages": batch });
    let path = format!("/v1/chat/sessions/{session_id}/messages");
    let _ = signed_chat_request("POST", &path, Some(&payload)).await;
    Ok(())
}

fn message_to_cloud(msg: &ChatMessageRow, seq: i64, device_id: &str) -> Value {
    json!({
        "id": msg.id,
        "role": msg.role,
        "content": msg.content,
        "metadata": strip_heavy_attachments(msg.attachments_json.as_deref()),
        "originDeviceId": device_id,
        "seq": seq
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DbState;

    #[test]
    fn chat_sync_merges_remote_messages_idempotently() {
        let db = DbState::init_in_memory().expect("db");
        db.upsert_synced_chat_session(
            "chat-sync-session-01",
            "Phone thread",
            "2026-01-01 00:00:00",
            "2026-01-01 00:01:00",
            Some("desk-1"),
            "paused_disconnected",
            Some(r#"{"reason":"offline"}"#),
            Some("phone-1"),
            None,
        )
        .expect("upsert");
        let remote = vec![
            json!({
                "id": "msg-remote-1",
                "role": "user",
                "content": "Scan this PC",
                "seq": 1,
                "createdAt": "2026-01-01 00:00:10",
                "originDeviceId": "phone-1"
            }),
            json!({
                "id": "msg-remote-2",
                "role": "assistant",
                "content": "Waiting for the desktop.",
                "seq": 2,
                "createdAt": "2026-01-01 00:00:12",
                "originDeviceId": "phone-1"
            }),
        ];
        assert_eq!(merge_remote_messages(&db, "chat-sync-session-01", &remote), 2);
        assert_eq!(merge_remote_messages(&db, "chat-sync-session-01", &remote), 0);
        let rows = db.get_chat_messages("chat-sync-session-01").expect("messages");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].content, "Scan this PC");
        assert_eq!(db.chat_session_sync_seq("chat-sync-session-01"), 2);

        db.upsert_synced_chat_session(
            "chat-sync-session-01",
            "Phone thread",
            "2026-01-01 00:00:00",
            "2026-01-01 00:02:00",
            None,
            "idle",
            None,
            None,
            Some("2026-01-01 00:02:00"),
        )
        .expect("delete");
        assert!(db
            .list_chat_sessions(10)
            .expect("list")
            .iter()
            .all(|s| s.id != "chat-sync-session-01"));
    }
}
