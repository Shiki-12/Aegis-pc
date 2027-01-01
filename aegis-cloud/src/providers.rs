//! Multi-provider adapters: model collection, ping, probe, and chat dispatch.

use crate::crypto::decrypt_secret;
use crate::db::{AiModelRecord, AiProviderRecord, AiRouteTarget};
use crate::ssrf::{read_body_capped, read_json_capped, validate_provider_url, MAX_CHAT_RESPONSE_BYTES, MAX_MODELS_RESPONSE_BYTES, MAX_SMALL_RESPONSE_BYTES};
use crate::AppState;
use chrono::Utc;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{json, Value};
use std::time::Instant;
use uuid::Uuid;

pub fn normalize_openai_base_url(raw: &str) -> String {
    let mut url = raw.trim().trim_end_matches('/').to_string();
    if let Some(stripped) = url.strip_suffix("/chat/completions") {
        url = stripped.trim_end_matches('/').to_string();
    }
    url
}

pub fn join_url(base: &str, path: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let path = path.trim().trim_start_matches('/');
    if path.is_empty() {
        return base.to_string();
    }
    // Avoid `/v1/v1/models` when callers already included the version prefix.
    if base.ends_with("/v1") && path.starts_with("v1/") {
        return format!("{base}/{}", path.trim_start_matches("v1/"));
    }
    format!("{base}/{path}")
}

pub fn looks_like_vision_model(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    [
        "vision", "vl", "4o", "gemini", "claude-3", "claude-4", "qwen3", "pixtral", "llava",
        "gpt-4.1", "gpt-4o",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn apply_custom_headers(builder: reqwest::RequestBuilder, raw: Option<&str>) -> reqwest::RequestBuilder {
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
        return builder;
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        return builder;
    };
    let mut headers = HeaderMap::new();
    for (k, v) in map {
        if let (Ok(name), Some(val)) = (HeaderName::from_bytes(k.as_bytes()), v.as_str()) {
            if let Ok(hv) = HeaderValue::from_str(val) {
                headers.insert(name, hv);
            }
        }
    }
    builder.headers(headers)
}

pub fn decrypt_provider_key(state: &AppState, encrypted: &str) -> Result<String, String> {
    decrypt_secret(&state.config.encryption_master_key, encrypted)
}

/// Keeps `last_error` in step with the latest admin action. A success only clears it when the
/// provider is not currently marked down or cooling, where the stored reason is still relevant.
fn sync_provider_last_error(state: &AppState, provider: &AiProviderRecord, error: Option<&str>) {
    if error.is_some() || !matches!(provider.health_status.as_str(), "down" | "cooldown") {
        let _ = state.db.set_provider_last_error(&provider.id, error);
    }
}

pub async fn collect_models_from_provider(
    state: &AppState,
    provider: &AiProviderRecord,
) -> Result<(i64, i64, i64), String> {
    let result = import_models(state, provider).await;
    sync_provider_last_error(state, provider, result.as_ref().err().map(String::as_str));
    result
}

async fn import_models(
    state: &AppState,
    provider: &AiProviderRecord,
) -> Result<(i64, i64, i64), String> {
    let api_key = decrypt_provider_key(state, &provider.api_key_encrypted)?;
    let collected = match provider.adapter_type.as_str() {
        "gemini" => collect_gemini_models(state, provider, &api_key).await?,
        "anthropic" => collect_anthropic_models(state, provider, &api_key).await?,
        _ => collect_openai_models(state, provider, &api_key).await?,
    };

    let mut imported = 0i64;
    let mut updated = 0i64;
    for item in collected {
        let now = Utc::now().to_rfc3339();
        let inserted = state.db.upsert_ai_model(&AiModelRecord {
            id: Uuid::new_v4().to_string(),
            provider_id: provider.id.clone(),
            remote_model_id: item.remote_model_id,
            display_name: item.display_name,
            owned_by: item.owned_by,
            context_window: item.context_window,
            supports_vision: item.supports_vision,
            supports_tools: true,
            enabled: true,
            probe_status: "untested".to_string(),
            last_probe_latency_ms: None,
            last_probe_error: None,
            last_checked_at: None,
            created_at: now,
        })?;
        if inserted {
            imported += 1;
        } else {
            updated += 1;
        }
    }
    let total = imported + updated;
    Ok((imported, updated, total))
}

struct CollectedModel {
    remote_model_id: String,
    display_name: String,
    owned_by: Option<String>,
    context_window: Option<i64>,
    supports_vision: bool,
}

async fn collect_openai_models(
    state: &AppState,
    provider: &AiProviderRecord,
    api_key: &str,
) -> Result<Vec<CollectedModel>, String> {
    guard_url(state, &provider.base_url)?;
    let url = join_url(&normalize_openai_base_url(&provider.base_url), "models");
    let req = apply_custom_headers(
        state.provider_http.get(&url).bearer_auth(api_key),
        provider.custom_headers_json.as_deref(),
    );
    let resp = req
        .send()
        .await
        .map_err(sanitize_http_error)?;
    if !resp.status().is_success() {
        return Err(read_http_error(resp, api_key).await);
    }
    let body: Value = read_json_capped(resp, MAX_MODELS_RESPONSE_BYTES)
        .await
        .map_err(|e| format!("Provider models JSON error: {e}"))?;
    let items = body
        .get("data")
        .and_then(|v| v.as_array())
        .cloned()
        .or_else(|| body.get("models").and_then(|v| v.as_array()).cloned())
        .or_else(|| body.as_array().cloned())
        .unwrap_or_default();
    Ok(items
        .into_iter()
        .filter_map(|item| {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .or_else(|| item.as_str())?
                .to_string();
            let display = item
                .get("display_name")
                .or_else(|| item.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or(&id)
                .to_string();
            let owned = item
                .get("owned_by")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let ctx = item
                .get("context_length")
                .or_else(|| item.get("context_window"))
                .and_then(|v| v.as_i64());
            Some(CollectedModel {
                supports_vision: looks_like_vision_model(&id),
                remote_model_id: id,
                display_name: display,
                owned_by: owned,
                context_window: ctx,
            })
        })
        .collect())
}

async fn collect_gemini_models(
    state: &AppState,
    provider: &AiProviderRecord,
    api_key: &str,
) -> Result<Vec<CollectedModel>, String> {
    guard_url(state, &provider.base_url)?;
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        // The API key travels in a header, never in the URL, so it cannot leak through logs.
        let mut url = format!(
            "{}?pageSize=100",
            join_url(provider.base_url.trim_end_matches('/'), "models")
        );
        if let Some(token) = page_token.as_deref() {
            url.push_str("&pageToken=");
            url.push_str(&urlencoding_lite(token));
        }
        let req = apply_custom_headers(
            state.provider_http.get(&url).header("x-goog-api-key", api_key),
            provider.custom_headers_json.as_deref(),
        );
        let resp = req
            .send()
            .await
            .map_err(sanitize_http_error)?;
        if !resp.status().is_success() {
            return Err(read_http_error(resp, api_key).await);
        }
        let body: Value = read_json_capped(resp, MAX_MODELS_RESPONSE_BYTES)
            .await
            .map_err(|e| format!("Gemini models JSON error: {e}"))?;
        if let Some(models) = body.get("models").and_then(|v| v.as_array()) {
            for item in models {
                let methods = item
                    .get("supportedGenerationMethods")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                let supports_generate = methods.iter().any(|m| m.as_str() == Some("generateContent"));
                if !supports_generate {
                    continue;
                }
                let raw_name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let id = raw_name.strip_prefix("models/").unwrap_or(raw_name).to_string();
                if id.is_empty() {
                    continue;
                }
                let display = item
                    .get("displayName")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&id)
                    .to_string();
                let ctx = item.get("inputTokenLimit").and_then(|v| v.as_i64());
                out.push(CollectedModel {
                    supports_vision: true,
                    remote_model_id: id,
                    display_name: display,
                    owned_by: Some("google".to_string()),
                    context_window: ctx,
                });
            }
        }
        page_token = body
            .get("nextPageToken")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        if page_token.is_none() {
            break;
        }
    }
    Ok(out)
}

async fn collect_anthropic_models(
    state: &AppState,
    provider: &AiProviderRecord,
    api_key: &str,
) -> Result<Vec<CollectedModel>, String> {
    guard_url(state, &provider.base_url)?;
    let mut out = Vec::new();
    let mut after_id: Option<String> = None;
    loop {
        let mut url = join_url(provider.base_url.trim_end_matches('/'), "v1/models");
        url.push_str("?limit=100");
        if let Some(id) = after_id.as_deref() {
            url.push_str("&after_id=");
            url.push_str(&urlencoding_lite(id));
        }
        let req = apply_custom_headers(
            state
                .provider_http
                .get(&url)
                .header("x-api-key", api_key)
                .header("anthropic-version", "2023-06-01"),
            provider.custom_headers_json.as_deref(),
        );
        let resp = req
            .send()
            .await
            .map_err(sanitize_http_error)?;
        if !resp.status().is_success() {
            return Err(read_http_error(resp, api_key).await);
        }
        let body: Value = read_json_capped(resp, MAX_MODELS_RESPONSE_BYTES)
            .await
            .map_err(|e| format!("Anthropic models JSON error: {e}"))?;
        if let Some(models) = body.get("data").and_then(|v| v.as_array()) {
            for item in models {
                let Some(id) = item.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let display = item
                    .get("display_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(id)
                    .to_string();
                out.push(CollectedModel {
                    supports_vision: looks_like_vision_model(id) || id.contains("claude-3") || id.contains("claude-4"),
                    remote_model_id: id.to_string(),
                    display_name: display,
                    owned_by: Some("anthropic".to_string()),
                    context_window: None,
                });
            }
        }
        let has_more = body.get("has_more").and_then(|v| v.as_bool()).unwrap_or(false);
        after_id = body
            .get("last_id")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if !has_more || after_id.is_none() {
            break;
        }
    }
    Ok(out)
}

const MAX_ERROR_DETAIL_CHARS: usize = 220;

/// Masks the provider's own key plus anything that looks like a credential, then flattens whitespace.
fn redact_secrets(raw: &str, api_key: &str) -> String {
    let mut text = raw.to_string();
    if !api_key.is_empty() {
        text = text.replace(api_key, "[redacted]");
        text = text.replace(&urlencoding_lite(api_key), "[redacted]");
    }
    let is_token_char = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '*');
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    let flush = |token: &mut String, out: &mut String| {
        let lower = token.to_ascii_lowercase();
        let known_prefix = ["sk-", "xai-", "gsk_", "aiza", "eyj", "ghp_", "key-"]
            .iter()
            .any(|p| lower.starts_with(p) && token.len() >= 12);
        let opaque = token.len() >= 32
            && token.chars().any(|c| c.is_ascii_digit())
            && token.chars().any(|c| c.is_ascii_alphabetic());
        out.push_str(if known_prefix || opaque { "[redacted]" } else { token });
        token.clear();
    };
    for ch in text.chars() {
        if is_token_char(ch) {
            token.push(ch);
        } else {
            flush(&mut token, &mut out);
            out.push(ch);
        }
    }
    flush(&mut token, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `HTTP 400 — Incorrect API key provided...` from any provider's error body.
fn describe_http_error(status: u16, body: &Value, api_key: &str) -> String {
    let non_empty = |v: &Value| v.as_str().filter(|s| !s.trim().is_empty()).map(str::to_string);
    // Gemini may wrap the error object in an array.
    let root = body.get(0).unwrap_or(body);
    let detail = root
        .pointer("/error/message")
        .and_then(non_empty)
        .or_else(|| root.get("error").and_then(non_empty))
        .or_else(|| root.get("message").and_then(non_empty))
        .or_else(|| root.get("detail").and_then(non_empty))
        .or_else(|| root.get("raw").and_then(non_empty))
        .or_else(|| match root {
            Value::Null => None,
            Value::Object(map) if map.is_empty() || map.contains_key("raw") => None,
            other => Some(other.to_string()),
        })
        .map(|raw| redact_secrets(&raw, api_key))
        .filter(|s| !s.is_empty());
    match detail {
        Some(text) if text.chars().count() > MAX_ERROR_DETAIL_CHARS => {
            let short: String = text.chars().take(MAX_ERROR_DETAIL_CHARS).collect();
            format!("HTTP {status} \u{2014} {}...", short.trim_end())
        }
        Some(text) => format!("HTTP {status} \u{2014} {text}"),
        None => format!("HTTP {status}"),
    }
}

/// Same as `describe_http_error`, for callers that only hold the encrypted key.
pub fn provider_error_message(
    state: &AppState,
    api_key_encrypted: &str,
    status: u16,
    body: &Value,
) -> String {
    match decrypt_provider_key(state, api_key_encrypted) {
        Ok(key) => describe_http_error(status, body, &key),
        Err(_) => format!("HTTP {status}"),
    }
}

async fn read_http_error(resp: reqwest::Response, api_key: &str) -> String {
    let status = resp.status().as_u16();
    let text = read_body_capped(resp, MAX_SMALL_RESPONSE_BYTES)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let body = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }));
    describe_http_error(status, &body, api_key)
}

fn guard_url(state: &AppState, base_url: &str) -> Result<(), String> {
    validate_provider_url(base_url, state.config.allow_private_provider_urls)
        .map(|_| ())
        .map_err(|e| format!("Provider URL rejected: {e}"))
}

async fn parse_provider_json(resp: reqwest::Response, max_bytes: usize) -> Value {
    match read_body_capped(resp, max_bytes).await {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            serde_json::from_str(&text).unwrap_or_else(|_| json!({ "raw": text }))
        }
        Err(e) => json!({ "raw": e }),
    }
}

fn sanitize_http_error(err: reqwest::Error) -> String {
    if err.is_timeout() {
        "upstream timeout".to_string()
    } else if err.is_connect() {
        "upstream connect error".to_string()
    } else {
        "upstream request failed".to_string()
    }
}

fn urlencoding_lite(raw: &str) -> String {
    let mut out = String::new();
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub async fn test_provider_connection(
    state: &AppState,
    provider: &AiProviderRecord,
) -> Result<(bool, i64, Option<String>), String> {
    let api_key = decrypt_provider_key(state, &provider.api_key_encrypted)?;
    guard_url(state, &provider.base_url)?;
    let started = Instant::now();
    let result = match provider.adapter_type.as_str() {
        "gemini" => {
            let url = format!(
                "{}?pageSize=1",
                join_url(provider.base_url.trim_end_matches('/'), "models")
            );
            state
                .provider_http
                .get(url)
                .header("x-goog-api-key", &api_key)
                .send()
                .await
        }
        "anthropic" => {
            let url = join_url(provider.base_url.trim_end_matches('/'), "v1/models");
            state
                .provider_http
                .get(url)
                .header("x-api-key", &api_key)
                .header("anthropic-version", "2023-06-01")
                .send()
                .await
        }
        _ => {
            let url = join_url(&normalize_openai_base_url(&provider.base_url), "models");
            apply_custom_headers(
                state.provider_http.get(url).bearer_auth(&api_key),
                provider.custom_headers_json.as_deref(),
            )
            .send()
            .await
        }
    };
    let latency = started.elapsed().as_millis() as i64;
    match result {
        Ok(resp) if resp.status().is_success() => {
            let _ = state.db.update_provider_health(
                &provider.id,
                "healthy",
                Some(latency),
                None,
                0,
                None,
            );
            Ok((true, latency, None))
        }
        Ok(resp) => {
            let err = read_http_error(resp, &api_key).await;
            let _ = state.db.update_provider_health(
                &provider.id,
                "down",
                Some(latency),
                Some(&err),
                provider.consecutive_failures,
                provider.cooldown_until.as_deref(),
            );
            Ok((false, latency, Some(err)))
        }
        Err(e) => {
            let err = sanitize_http_error(e);
            let _ = state.db.update_provider_health(
                &provider.id,
                "down",
                Some(latency),
                Some(&err),
                provider.consecutive_failures,
                provider.cooldown_until.as_deref(),
            );
            Ok((false, latency, Some(err)))
        }
    }
}

pub async fn probe_model(state: &AppState, model: &AiModelRecord) -> Result<(bool, i64, Option<String>), String> {
    let provider = state
        .db
        .get_ai_provider(&model.provider_id)?
        .ok_or_else(|| "Provider not found.".to_string())?;
    let target = AiRouteTarget {
        id: String::new(),
        route_name: "probe".to_string(),
        provider_id: provider.id.clone(),
        model_id: model.id.clone(),
        priority: 100,
        weight: 100,
        enabled: true,
        provider_name: provider.name.clone(),
        adapter_type: provider.adapter_type.clone(),
        base_url: provider.base_url.clone(),
        api_key_encrypted: provider.api_key_encrypted.clone(),
        custom_headers_json: provider.custom_headers_json.clone(),
        remote_model_id: model.remote_model_id.clone(),
        display_name: model.display_name.clone(),
        provider_priority: provider.priority,
        health_status: provider.health_status.clone(),
        cooldown_until: provider.cooldown_until.clone(),
        consecutive_failures: provider.consecutive_failures,
    };
    let payload = json!({
        "model": model.remote_model_id,
        "messages": [{ "role": "user", "content": "Reply with OK" }],
        "max_tokens": 4
    });
    let started = Instant::now();
    let result = dispatch_chat(state, &target, &payload).await;
    let latency = started.elapsed().as_millis() as i64;
    match result {
        Ok((status, _)) if (200..300).contains(&status) => {
            let _ = state.db.update_model_probe(&model.id, "ok", Some(latency), None);
            sync_provider_last_error(state, &provider, None);
            Ok((true, latency, None))
        }
        Ok((status, body)) => {
            let err = provider_error_message(state, &provider.api_key_encrypted, status, &body);
            sync_provider_last_error(state, &provider, Some(&err));
            let _ = state
                .db
                .update_model_probe(&model.id, "error", Some(latency), Some(&err));
            Ok((false, latency, Some(err)))
        }
        Err(e) => {
            sync_provider_last_error(state, &provider, Some(&e));
            let _ = state
                .db
                .update_model_probe(&model.id, "error", Some(latency), Some(&e));
            Ok((false, latency, Some(e)))
        }
    }
}

pub async fn dispatch_chat(
    state: &AppState,
    target: &AiRouteTarget,
    openai_payload: &Value,
) -> Result<(u16, Value), String> {
    let api_key = decrypt_provider_key(state, &target.api_key_encrypted)?;
    guard_url(state, &target.base_url)?;
    match target.adapter_type.as_str() {
        "gemini" => dispatch_gemini(state, target, &api_key, openai_payload).await,
        "anthropic" => dispatch_anthropic(state, target, &api_key, openai_payload).await,
        _ => dispatch_openai(state, target, &api_key, openai_payload).await,
    }
}

async fn dispatch_openai(
    state: &AppState,
    target: &AiRouteTarget,
    api_key: &str,
    openai_payload: &Value,
) -> Result<(u16, Value), String> {
    let mut payload = openai_payload.clone();
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(
            "model".to_string(),
            Value::String(target.remote_model_id.clone()),
        );
    }
    let url = join_url(
        &normalize_openai_base_url(&target.base_url),
        "chat/completions",
    );
    let req = apply_custom_headers(
        state
            .provider_http
            .post(url)
            .bearer_auth(api_key)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload),
        target.custom_headers_json.as_deref(),
    );
    let resp = req
        .send()
        .await
        .map_err(sanitize_http_error)?;
    let status = resp.status().as_u16();
    let parsed = parse_provider_json(resp, MAX_CHAT_RESPONSE_BYTES).await;
    Ok((status, parsed))
}

async fn dispatch_gemini(
    state: &AppState,
    target: &AiRouteTarget,
    api_key: &str,
    openai_payload: &Value,
) -> Result<(u16, Value), String> {
    let gemini_body = openai_to_gemini(openai_payload);
    let url = join_url(
        target.base_url.trim_end_matches('/'),
        &format!("models/{}:generateContent", target.remote_model_id),
    );
    let resp = state
        .provider_http
        .post(url)
        .header("x-goog-api-key", api_key)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&gemini_body)
        .send()
        .await
        .map_err(sanitize_http_error)?;
    let status = resp.status().as_u16();
    let parsed: Value = parse_provider_json(resp, MAX_CHAT_RESPONSE_BYTES).await;
    if (200..300).contains(&status) {
        Ok((status, gemini_to_openai(&parsed, &target.remote_model_id)))
    } else {
        Ok((status, parsed))
    }
}

async fn dispatch_anthropic(
    state: &AppState,
    target: &AiRouteTarget,
    api_key: &str,
    openai_payload: &Value,
) -> Result<(u16, Value), String> {
    let body = openai_to_anthropic(openai_payload, &target.remote_model_id);
    let url = join_url(target.base_url.trim_end_matches('/'), "v1/messages");
    let resp = state
        .provider_http
        .post(url)
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .json(&body)
        .send()
        .await
        .map_err(sanitize_http_error)?;
    let status = resp.status().as_u16();
    let parsed: Value = parse_provider_json(resp, MAX_CHAT_RESPONSE_BYTES).await;
    if (200..300).contains(&status) {
        Ok((status, anthropic_to_openai(&parsed, &target.remote_model_id)))
    } else {
        Ok((status, parsed))
    }
}

fn openai_to_gemini(payload: &Value) -> Value {
    let mut contents = Vec::new();
    let mut system_parts = Vec::new();
    if let Some(messages) = payload.get("messages").and_then(|v| v.as_array()) {
        for msg in messages {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let parts = openai_content_to_gemini_parts(msg.get("content"));
            if role == "system" {
                system_parts.extend(parts);
                continue;
            }
            let gemini_role = if role == "assistant" { "model" } else { "user" };
            contents.push(json!({ "role": gemini_role, "parts": parts }));
        }
    }
    let mut body = json!({ "contents": contents });
    if !system_parts.is_empty() {
        body["systemInstruction"] = json!({ "parts": system_parts });
    }
    if let Some(temp) = payload.get("temperature") {
        body["generationConfig"] = json!({ "temperature": temp });
    }
    if let Some(max) = payload.get("max_tokens") {
        if body.get("generationConfig").is_none() {
            body["generationConfig"] = json!({});
        }
        body["generationConfig"]["maxOutputTokens"] = max.clone();
    }
    if let Some(tools) = payload.get("tools").and_then(|v| v.as_array()) {
        let decls: Vec<Value> = tools
            .iter()
            .filter_map(|t| t.get("function").cloned())
            .map(|f| {
                json!({
                    "name": f.get("name"),
                    "description": f.get("description"),
                    "parameters": f.get("parameters"),
                })
            })
            .collect();
        if !decls.is_empty() {
            body["tools"] = json!([{ "functionDeclarations": decls }]);
        }
    }
    body
}

fn openai_content_to_gemini_parts(content: Option<&Value>) -> Vec<Value> {
    match content {
        Some(Value::String(s)) => vec![json!({ "text": s })],
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let ty = item.get("type").and_then(|v| v.as_str()).unwrap_or("text");
                if ty == "text" {
                    Some(json!({ "text": item.get("text").and_then(|v| v.as_str()).unwrap_or("") }))
                } else if ty == "image_url" {
                    let url = item
                        .get("image_url")
                        .and_then(|v| v.get("url"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    parse_data_uri(url).map(|(mime, data)| {
                        json!({ "inline_data": { "mime_type": mime, "data": data } })
                    })
                } else {
                    None
                }
            })
            .collect(),
        _ => vec![json!({ "text": "" })],
    }
}

fn gemini_to_openai(body: &Value, model: &str) -> Value {
    let text = body
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|v| v.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    let mut tool_calls = Vec::new();
    if let Some(parts) = body
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array())
    {
        for (i, part) in parts.iter().enumerate() {
            if let Some(fc) = part.get("functionCall") {
                tool_calls.push(json!({
                    "id": format!("call_{i}"),
                    "type": "function",
                    "function": {
                        "name": fc.get("name"),
                        "arguments": fc.get("args").map(|a| a.to_string()).unwrap_or_else(|| "{}".to_string()),
                    }
                }));
            }
        }
    }
    let mut message = json!({ "role": "assistant", "content": text });
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    json!({
        "id": format!("gemini-{}", Uuid::new_v4()),
        "object": "chat.completion",
        "model": model,
        "choices": [{ "index": 0, "message": message, "finish_reason": "stop" }],
        "usage": {
            "prompt_tokens": body.pointer("/usageMetadata/promptTokenCount").and_then(|v| v.as_i64()).unwrap_or(0),
            "completion_tokens": body.pointer("/usageMetadata/candidatesTokenCount").and_then(|v| v.as_i64()).unwrap_or(0),
        }
    })
}

fn openai_to_anthropic(payload: &Value, model: &str) -> Value {
    let mut messages = Vec::new();
    let mut system = String::new();
    if let Some(items) = payload.get("messages").and_then(|v| v.as_array()) {
        for msg in items {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            if role == "system" {
                if let Some(s) = msg.get("content").and_then(|v| v.as_str()) {
                    if !system.is_empty() {
                        system.push('\n');
                    }
                    system.push_str(s);
                }
                continue;
            }
            messages.push(json!({
                "role": if role == "assistant" { "assistant" } else { "user" },
                "content": openai_content_to_anthropic(msg.get("content")),
            }));
        }
    }
    let mut body = json!({
        "model": model,
        "max_tokens": payload.get("max_tokens").and_then(|v| v.as_i64()).unwrap_or(1024),
        "messages": messages,
    });
    if !system.is_empty() {
        body["system"] = Value::String(system);
    }
    if let Some(temp) = payload.get("temperature") {
        body["temperature"] = temp.clone();
    }
    if let Some(tools) = payload.get("tools").and_then(|v| v.as_array()) {
        let mapped: Vec<Value> = tools
            .iter()
            .filter_map(|t| t.get("function"))
            .map(|f| {
                json!({
                    "name": f.get("name"),
                    "description": f.get("description"),
                    "input_schema": f.get("parameters").cloned().unwrap_or(json!({"type":"object"})),
                })
            })
            .collect();
        if !mapped.is_empty() {
            body["tools"] = Value::Array(mapped);
        }
    }
    body
}

fn openai_content_to_anthropic(content: Option<&Value>) -> Value {
    match content {
        Some(Value::String(s)) => Value::String(s.clone()),
        Some(Value::Array(items)) => {
            let mapped: Vec<Value> = items
                .iter()
                .filter_map(|item| {
                    let ty = item.get("type").and_then(|v| v.as_str()).unwrap_or("text");
                    if ty == "text" {
                        Some(json!({ "type": "text", "text": item.get("text").and_then(|v| v.as_str()).unwrap_or("") }))
                    } else if ty == "image_url" {
                        let url = item
                            .get("image_url")
                            .and_then(|v| v.get("url"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("");
                        parse_data_uri(url).map(|(mime, data)| {
                            json!({
                                "type": "image",
                                "source": { "type": "base64", "media_type": mime, "data": data }
                            })
                        })
                    } else {
                        None
                    }
                })
                .collect();
            Value::Array(mapped)
        }
        _ => Value::String(String::new()),
    }
}

fn anthropic_to_openai(body: &Value, model: &str) -> Value {
    let mut text = String::new();
    let mut tool_calls = Vec::new();
    if let Some(content) = body.get("content").and_then(|v| v.as_array()) {
        for (i, block) in content.iter().enumerate() {
            match block.get("type").and_then(|v| v.as_str()) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(|v| v.as_str()) {
                        text.push_str(t);
                    }
                }
                Some("tool_use") => {
                    tool_calls.push(json!({
                        "id": block.get("id").cloned().unwrap_or(json!(format!("call_{i}"))),
                        "type": "function",
                        "function": {
                            "name": block.get("name"),
                            "arguments": block.get("input").map(|v| v.to_string()).unwrap_or_else(|| "{}".to_string()),
                        }
                    }));
                }
                _ => {}
            }
        }
    }
    let mut message = json!({ "role": "assistant", "content": text });
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    json!({
        "id": body.get("id").cloned().unwrap_or(json!(format!("anthropic-{}", Uuid::new_v4()))),
        "object": "chat.completion",
        "model": model,
        "choices": [{ "index": 0, "message": message, "finish_reason": body.get("stop_reason").cloned().unwrap_or(json!("stop")) }],
        "usage": {
            "prompt_tokens": body.pointer("/usage/input_tokens").and_then(|v| v.as_i64()).unwrap_or(0),
            "completion_tokens": body.pointer("/usage/output_tokens").and_then(|v| v.as_i64()).unwrap_or(0),
        }
    })
}

fn parse_data_uri(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.split(';').next().unwrap_or("image/jpeg").to_string();
    Some((mime, data.to_string()))
}

pub fn order_route_targets(strategy: &str, mut targets: Vec<AiRouteTarget>) -> Vec<AiRouteTarget> {
    if strategy == "weighted" {
        weighted_shuffle(&mut targets);
        targets
    } else {
        targets.sort_by(|a, b| {
            a.priority
                .cmp(&b.priority)
                .then(a.provider_priority.cmp(&b.provider_priority))
        });
        targets
    }
}

fn weighted_shuffle(targets: &mut Vec<AiRouteTarget>) {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let mut remaining = std::mem::take(targets);
    while !remaining.is_empty() {
        let total: i64 = remaining.iter().map(|t| t.weight.max(1)).sum();
        let mut pick = rng.gen_range(0..total.max(1));
        let mut idx = 0usize;
        for (i, t) in remaining.iter().enumerate() {
            pick -= t.weight.max(1);
            if pick < 0 {
                idx = i;
                break;
            }
        }
        targets.push(remaining.remove(idx));
    }
}

pub fn is_failover_status(code: u16) -> bool {
    matches!(code, 409 | 429 | 500 | 502 | 503 | 504) || code >= 500
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_errors_keep_the_reason_but_never_the_secret() {
        let key = "abc+secret/123";
        let cases = [
            (json!({"error": {"message": "Incorrect API key provided"}}), "HTTP 400 \u{2014} Incorrect API key provided"),
            (json!([{"error": {"message": "API key not valid"}}]), "HTTP 400 \u{2014} API key not valid"),
            (json!({"error": "no credit"}), "HTTP 400 \u{2014} no credit"),
            (json!({"raw": "<html>\n  Bad   gateway</html>"}), "HTTP 400 \u{2014} <html> Bad gateway</html>"),
            (json!({"code": 7}), "HTTP 400 \u{2014} {\"code\":7}"),
            (json!({"raw": ""}), "HTTP 400"),
        ];
        for (body, expected) in cases {
            assert_eq!(describe_http_error(400, &body, key), expected);
        }

        let leaky = json!({"error": {"message": format!(
            "Bad key {key} or abc%2Bsecret%2F123 or sk-proj-ABCDEF123456 or 0123456789abcdef0123456789abcdef"
        )}});
        assert_eq!(
            describe_http_error(401, &leaky, key),
            "HTTP 401 \u{2014} Bad key [redacted] or [redacted] or [redacted] or [redacted]"
        );

        let long = describe_http_error(500, &json!({"error": "word ".repeat(200)}), key);
        assert!(long.chars().count() <= MAX_ERROR_DETAIL_CHARS + 15);
        assert!(long.ends_with("..."));
    }
}
