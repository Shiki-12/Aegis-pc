//! OpenAI-Compatible Provider-Agnostic AI HTTPS Client (`src-tauri/src/agent/client.rs`).
//! Supports 2 clean modes:
//! - **`managed` (DEFAULT — Zero Setup):**
//!   1. If `AEGIS_CLOUD_URL` is configured -> `<AEGIS_CLOUD_URL>/v1/ai/chat/completions`
//!      (sends `Authorization: Bearer <aegis_jwt>` when signed in, or `X-Aegis-Device-Id: <device_id>`).
//!   2. Local `.env` fallback (`XKIRO_BASE_URL`, `XKIRO_API_KEY`, `XKIRO_MODEL`).
//! - **`custom` (OPTIONAL — Bring Your Own API Key / BYOK):**
//!   Uses user-supplied `baseUrl`, `apiKey`, and `model` saved in `%APPDATA%\AegisPC\ai_config.json`.

use crate::account::load_cloud_jwt;
use crate::i18n::tr;
use crate::preferences::{load_preferences, resolve_cloud_url};
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const DEFAULT_AI_ENDPOINT: &str = "https://api.xkiro.com/v1/chat/completions";
pub const DEFAULT_AI_MODEL: &str = "qwen/qwen3.8-max:free";
pub const DEFAULT_TIMEOUT_SECS: u64 = 45;
pub const DEFAULT_MAX_TOOL_ITERATIONS: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiConnectionMode {
    Managed,
    Custom,
}

impl Default for AiConnectionMode {
    fn default() -> Self {
        Self::Managed
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderConfig {
    #[serde(default)]
    pub mode: AiConnectionMode,
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    pub model: String,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_max_iterations")]
    pub max_tool_iterations: u8,
}

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_max_iterations() -> u8 {
    DEFAULT_MAX_TOOL_ITERATIONS
}

impl Default for AiProviderConfig {
    fn default() -> Self {
        Self {
            mode: AiConnectionMode::Managed,
            base_url: DEFAULT_AI_ENDPOINT.to_string(),
            api_key: String::new(),
            model: DEFAULT_AI_MODEL.to_string(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            max_tool_iterations: DEFAULT_MAX_TOOL_ITERATIONS,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderConfigView {
    pub mode: String, // "managed" | "custom"
    pub base_url: String,
    pub model: String,
    pub has_api_key: bool,
    pub api_key_masked: String,
    /// `"aegis_cloud" | "env_direct" | "user_config" | "unconfigured"`
    pub source: String,
    pub cloud_url: Option<String>,
    pub timeout_secs: u64,
    pub max_tool_iterations: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub model_used: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallItem {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

#[derive(Debug, Clone)]
pub enum LlmTurnOutput {
    ToolCalls {
        assistant_content: Option<String>,
        raw_tool_calls: Value,
        calls: Vec<ToolCallItem>,
    },
    FinalContent {
        content: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawLlmPlanItem {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub why_recommended: String,
    #[serde(default = "default_low_risk")]
    pub risk_level: String,
    #[serde(default)]
    pub estimated_impact: String,
    #[serde(default)]
    pub reversible: Option<bool>,
    #[serde(default)]
    pub reversibility_label: Option<String>,
    pub tool_name: String,
    #[serde(default = "default_empty_obj")]
    pub tool_args: Value,
}

fn default_low_risk() -> String {
    "LOW".to_string()
}

fn default_empty_obj() -> Value {
    json!({})
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawLlmActionPlan {
    #[serde(default)]
    pub trigger_title: Option<String>,
    #[serde(alias = "whatHappened", default)]
    pub plain_summary: String,
    #[serde(default)]
    pub root_cause: String,
    #[serde(alias = "estimatedSavings", default)]
    pub total_estimated_savings: String,
    #[serde(default)]
    pub items: Vec<RawLlmPlanItem>,
}

fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|base| base.join("AegisPC").join("ai_config.json"))
}

pub fn mask_api_key(key: &str) -> String {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.len() <= 8 {
        return "****".to_string();
    }
    let prefix = &trimmed[..3];
    let suffix = &trimmed[trimmed.len() - 4..];
    format!("{prefix}****{suffix}")
}

fn load_user_config_file() -> Option<AiProviderConfig> {
    let path = config_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<AiProviderConfig>(&raw).ok()
}

/// Pure deterministic resolver (testable without mutating disk):
/// Priority:
/// 1. If `user_cfg.mode == Custom` and key present -> `user_config` (BYOK).
/// 2. Else `managed`: if `cloud_url` present -> `aegis_cloud` (`<cloud_url>/v1/ai/chat/completions`).
/// 3. Else fallback to `.env` (`env_direct`).
pub fn resolve_ai_config_pure(
    user_cfg: Option<AiProviderConfig>,
    cloud_url: Option<String>,
    env_url: Option<String>,
    env_key: Option<String>,
    env_model: Option<String>,
) -> (AiProviderConfig, &'static str) {
    let clean_env_key = env_key
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.contains("your_xkiro_api_key_here"));
    let clean_env_model = env_model
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_AI_MODEL.to_string());
    let clean_env_url = normalize_endpoint_url(env_url.as_deref().unwrap_or(DEFAULT_AI_ENDPOINT));

    if let Some(mut u) = user_cfg {
        if u.mode == AiConnectionMode::Custom && !u.api_key.trim().is_empty() {
            u.base_url = normalize_endpoint_url(&u.base_url);
            if u.model.trim().is_empty() {
                u.model = clean_env_model;
            }
            u.timeout_secs = u.timeout_secs.clamp(10, 120);
            u.max_tool_iterations = u.max_tool_iterations.clamp(1, 10);
            return (u, "user_config");
        }
    }

    if let Some(url) = cloud_url.map(|s| s.trim().trim_end_matches('/').to_string()).filter(|s| !s.is_empty()) {
        return (
            AiProviderConfig {
                mode: AiConnectionMode::Managed,
                base_url: format!("{url}/v1/ai/chat/completions"),
                api_key: String::new(),
                model: clean_env_model,
                timeout_secs: DEFAULT_TIMEOUT_SECS,
                max_tool_iterations: DEFAULT_MAX_TOOL_ITERATIONS,
            },
            "aegis_cloud",
        );
    }

    if let Some(k) = clean_env_key {
        return (
            AiProviderConfig {
                mode: AiConnectionMode::Managed,
                base_url: clean_env_url,
                api_key: k,
                model: clean_env_model,
                timeout_secs: DEFAULT_TIMEOUT_SECS,
                max_tool_iterations: DEFAULT_MAX_TOOL_ITERATIONS,
            },
            "env_direct",
        );
    }

    (
        AiProviderConfig {
            mode: AiConnectionMode::Managed,
            base_url: clean_env_url,
            api_key: String::new(),
            model: clean_env_model,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            max_tool_iterations: DEFAULT_MAX_TOOL_ITERATIONS,
        },
        "unconfigured",
    )
}

pub fn resolve_ai_config() -> (AiProviderConfig, &'static str) {
    resolve_ai_config_pure(
        load_user_config_file(),
        resolve_cloud_url(),
        std::env::var("XKIRO_BASE_URL").ok(),
        std::env::var("XKIRO_API_KEY").ok(),
        std::env::var("XKIRO_MODEL").ok(),
    )
}

pub fn normalize_endpoint_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return DEFAULT_AI_ENDPOINT.to_string();
    }
    if trimmed.ends_with("/chat/completions") {
        trimmed.to_string()
    } else if trimmed.ends_with("/v1") {
        format!("{trimmed}/chat/completions")
    } else {
        trimmed.to_string()
    }
}

pub fn build_config_view() -> AiProviderConfigView {
    let (cfg, source) = resolve_ai_config();
    let user_has_key = load_user_config_file()
        .map(|u| !u.api_key.trim().is_empty())
        .unwrap_or(false);
    AiProviderConfigView {
        mode: match cfg.mode {
            AiConnectionMode::Custom => "custom".to_string(),
            AiConnectionMode::Managed => "managed".to_string(),
        },
        base_url: cfg.base_url,
        model: cfg.model,
        has_api_key: source == "aegis_cloud" || source == "env_direct" || user_has_key || !cfg.api_key.is_empty(),
        api_key_masked: if source == "aegis_cloud" {
            "Managed Cloud".to_string()
        } else {
            mask_api_key(&cfg.api_key)
        },
        source: source.to_string(),
        cloud_url: resolve_cloud_url(),
        timeout_secs: cfg.timeout_secs,
        max_tool_iterations: cfg.max_tool_iterations,
    }
}

pub fn save_user_ai_config(
    mode: Option<String>,
    base_url: String,
    api_key_opt: Option<String>,
    model: String,
) -> Result<AiProviderConfigView, String> {
    let parsed_mode = match mode.as_deref().unwrap_or("custom").trim().to_ascii_lowercase().as_str() {
        "managed" => AiConnectionMode::Managed,
        _ => AiConnectionMode::Custom,
    };

    let normalized_url = normalize_endpoint_url(&base_url);
    if !(normalized_url.starts_with("https://") || normalized_url.starts_with("http://")) {
        return Err(tr(
            "Base URL must start with https:// or http://.",
            "Base URL harus diawali https:// atau http://.",
        )
        .to_string());
    }

    let trimmed_model = model.trim();
    if trimmed_model.is_empty() {
        return Err(tr("Model name cannot be empty.", "Nama model tidak boleh kosong.").to_string());
    }

    let existing = load_user_config_file().unwrap_or_default();
    let next_key = match api_key_opt {
        Some(ref raw) if !raw.trim().is_empty() => raw.trim().to_string(),
        _ => existing.api_key,
    };

    let cfg = AiProviderConfig {
        mode: parsed_mode,
        base_url: normalized_url,
        api_key: next_key,
        model: trimmed_model.to_string(),
        timeout_secs: existing.timeout_secs.clamp(10, 120),
        max_tool_iterations: existing.max_tool_iterations.clamp(1, 10),
    };

    let path = config_path()
        .ok_or_else(|| "Could not resolve local AppData config directory.".to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config directory: {e}"))?;
    }
    let body = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("Failed to serialize AI config: {e}"))?;
    std::fs::write(&path, body).map_err(|e| format!("Failed to write ai_config.json: {e}"))?;

    Ok(build_config_view())
}

fn extract_json_object_slice(raw: &str) -> Option<Value> {
    if let Ok(val) = serde_json::from_str::<Value>(raw.trim()) {
        return Some(val);
    }
    let start = raw.find('{')?;
    serde_json::from_str::<Value>(&raw[start..]).ok()
}

pub fn extract_provider_error_message(raw: &str) -> Option<String> {
    let val = extract_json_object_slice(raw)?;
    if let Some(err) = val.get("error") {
        if let Some(s) = err.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
        if let Some(s) = err
            .get("message")
            .and_then(|m| m.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_string());
        }
    }
    val.get("message")
        .and_then(|m| m.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn parse_http_status_from_error(raw: &str) -> Option<u16> {
    let marker = "HTTP ";
    let idx = raw.find(marker)?;
    let digits: String = raw[idx + marker.len()..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn looks_like_raw_json(raw: &str) -> bool {
    raw.contains('{') && raw.contains('}')
}

/// Maps upstream AI failures to a clean bilingual message. Never returns raw JSON.
pub fn format_friendly_ai_error(status: Option<u16>, raw: &str) -> String {
    if raw.contains("GUEST_QUOTA_EXCEEDED") || raw.contains("SESSION_EXPIRED") {
        return raw.to_string();
    }

    let code = status.or_else(|| parse_http_status_from_error(raw));
    match code {
        Some(409) => tr(
            "The AI service is momentarily busy processing a previous request. Please tap Retry.",
            "Layanan AI sedang sibuk memproses permintaan sebelumnya. Silakan klik Coba Lagi.",
        )
        .to_string(),
        Some(429) => tr(
            "The AI provider is temporarily rate-limited. Wait a few seconds and tap Retry.",
            "Penyedia AI sedang membatasi permintaan sementara. Tunggu beberapa detik lalu klik Coba Lagi.",
        )
        .to_string(),
        Some(502 | 503 | 504) => tr(
            "Could not reach the AI service right now. Please tap Retry.",
            "Layanan AI sedang tidak dapat dijangkau saat ini. Silakan klik Coba Lagi.",
        )
        .to_string(),
        _ => {
            let lower = raw.to_ascii_lowercase();
            if lower.contains("timed out") || lower.contains("timeout") || lower.contains("network error")
            {
                return tr(
                    "Could not reach the AI service right now. Please tap Retry.",
                    "Layanan AI sedang tidak dapat dijangkau saat ini. Silakan klik Coba Lagi.",
                )
                .to_string();
            }
            if let Some(extracted) = extract_provider_error_message(raw) {
                if !looks_like_raw_json(&extracted) {
                    return extracted;
                }
            }
            if looks_like_raw_json(raw) {
                tr(
                    "Could not reach the AI service right now. Please tap Retry.",
                    "Layanan AI sedang tidak dapat dijangkau saat ini. Silakan klik Coba Lagi.",
                )
                .to_string()
            } else {
                raw.to_string()
            }
        }
    }
}

fn is_retryable_ai_status(status: StatusCode) -> bool {
    matches!(status.as_u16(), 409 | 502 | 503 | 504)
}

/// Managed Cloud already retries 409/502/503/504 internally. Desktop must not stack another 3× loop
/// on that path (3×3 = 9). Custom BYOK / Xkiro still retries those HTTP statuses here.
fn should_retry_http_status(source: &str, status: StatusCode) -> bool {
    source != "aegis_cloud" && is_retryable_ai_status(status)
}

fn retry_backoff_ms(attempt: u32) -> u64 {
    if attempt == 0 {
        1500
    } else {
        3000
    }
}

pub async fn send_chat_completion(
    cfg: &AiProviderConfig,
    source: &str,
    messages: &[Value],
    tools: Option<&[Value]>,
) -> Result<Value, String> {
    if source == "unconfigured" {
        return Err(tr(
            "AI engine is not configured. Configure Aegis Cloud URL, add XKIRO_API_KEY in .env, or enable Custom Provider in Settings.",
            "AI engine belum dikonfigurasi. Atur URL Aegis Cloud, isi XKIRO_API_KEY di .env, atau aktifkan Custom Provider di Pengaturan.",
        )
        .to_string());
    }

    let client = Client::builder()
        .timeout(Duration::from_secs(cfg.timeout_secs.clamp(10, 120)))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut payload = json!({
        "model": cfg.model,
        "messages": messages,
        "temperature": 0.2,
        "max_tokens": 2800,
    });
    if let Some(t) = tools {
        if !t.is_empty() {
            payload["tools"] = Value::Array(t.to_vec());
            payload["tool_choice"] = json!("auto");
        }
    }

    let mut last_err = String::new();
    for attempt in 0..=2u32 {
        let mut req = client
            .post(&cfg.base_url)
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&payload);

        if source == "aegis_cloud" {
            if let Some(jwt) = load_cloud_jwt() {
                req = req.bearer_auth(jwt);
            } else {
                let device_id = load_preferences().device_id;
                req = req.header("X-Aegis-Device-Id", device_id);
            }
        } else {
            req = req.bearer_auth(cfg.api_key.trim());
        }

        match req.send().await {
            Ok(r) => {
                let status = r.status();
                if status.is_success() {
                    return r
                        .json::<Value>()
                        .await
                        .map_err(|e| format!("Invalid JSON response from AI provider: {e}"));
                }

                let retryable = should_retry_http_status(source, status);
                let body_snippet = r.text().await.unwrap_or_default();
                if status == StatusCode::UNAUTHORIZED && source == "aegis_cloud" && load_cloud_jwt().is_some() {
                    crate::account::clear_local_session();
                    return Err(tr(
                        "SESSION_EXPIRED: Your session expired — please sign in again.",
                        "SESSION_EXPIRED: Sesi Anda berakhir — silakan masuk kembali.",
                    )
                    .to_string());
                }
                if status == StatusCode::TOO_MANY_REQUESTS && source == "aegis_cloud" {
                    if let Ok(val) = serde_json::from_str::<Value>(&body_snippet) {
                        let code = val.get("errorCode").and_then(|v| v.as_str()).unwrap_or("");
                        let msg = val.get("error").and_then(|v| v.as_str()).unwrap_or("");
                        if code == "GUEST_QUOTA_EXCEEDED" && !msg.is_empty() {
                            return Err(format!("GUEST_QUOTA_EXCEEDED: {msg}"));
                        }
                        if !msg.is_empty() {
                            return Err(format_friendly_ai_error(Some(429), msg));
                        }
                    }
                    return Err(format_friendly_ai_error(Some(429), &body_snippet));
                }
                last_err = format_friendly_ai_error(Some(status.as_u16()), &body_snippet);

                if retryable && attempt < 2 {
                    tokio::time::sleep(Duration::from_millis(retry_backoff_ms(attempt))).await;
                    continue;
                }
                return Err(last_err);
            }
            Err(e) => {
                last_err = if e.is_timeout() {
                    format_friendly_ai_error(None, "AI request timed out")
                } else {
                    format_friendly_ai_error(None, &format!("AI network error: {e}"))
                };
                if attempt < 2 && (e.is_timeout() || e.is_connect()) {
                    tokio::time::sleep(Duration::from_millis(retry_backoff_ms(attempt))).await;
                    continue;
                }
                return Err(last_err);
            }
        }
    }

    Err(last_err)
}

pub fn parse_llm_turn(response: &Value) -> Result<LlmTurnOutput, String> {
    let message = response
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("message"))
        .ok_or_else(|| "AI response missing choices[0].message".to_string())?;

    let content_str = message.get("content").and_then(|c| {
        if let Some(s) = c.as_str() {
            Some(s.to_string())
        } else if let Some(arr) = c.as_array() {
            let joined: String = arr
                .iter()
                .filter_map(|part| part.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("\n");
            if joined.is_empty() { None } else { Some(joined) }
        } else {
            None
        }
    });
    let reasoning_str = message
        .get("reasoning_content")
        .and_then(|r| r.as_str())
        .map(|s| s.to_string());

    if let Some(raw_calls) = message.get("tool_calls").and_then(|tc| tc.as_array()) {
        if !raw_calls.is_empty() {
            let mut calls = Vec::with_capacity(raw_calls.len());
            for (idx, tc) in raw_calls.iter().enumerate() {
                let id = tc
                    .get("id")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("call_{idx}"));
                let func = tc.get("function").unwrap_or(&Value::Null);
                let name = func
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if name.is_empty() {
                    continue;
                }
                let args = match func.get("arguments") {
                    Some(Value::String(s)) => {
                        serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({}))
                    }
                    Some(Value::Object(map)) => Value::Object(map.clone()),
                    _ => json!({}),
                };
                calls.push(ToolCallItem {
                    id,
                    name,
                    arguments: args,
                });
            }
            if !calls.is_empty() {
                return Ok(LlmTurnOutput::ToolCalls {
                    assistant_content: content_str,
                    raw_tool_calls: Value::Array(raw_calls.clone()),
                    calls,
                });
            }
        }
    }

    let text = match content_str {
        Some(ref s) if !s.trim().is_empty() => s.clone(),
        _ => reasoning_str.unwrap_or_default(),
    };
    if let Some(inline_call) = try_extract_inline_tool_call(&text) {
        let synthetic_raw = json!([{
            "id": inline_call.id,
            "type": "function",
            "function": {
                "name": inline_call.name,
                "arguments": inline_call.arguments.to_string(),
            }
        }]);
        return Ok(LlmTurnOutput::ToolCalls {
            assistant_content: None,
            raw_tool_calls: synthetic_raw,
            calls: vec![inline_call],
        });
    }

    Ok(LlmTurnOutput::FinalContent { content: text })
}

fn try_extract_inline_tool_call(text: &str) -> Option<ToolCallItem> {
    let json_slice = extract_json_object(text)?;
    let val: Value = serde_json::from_str(&json_slice).ok()?;
    let inner = val.get("tool_call").or_else(|| val.get("function_call"))?;
    let name = inner.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let args = inner.get("arguments").cloned().unwrap_or_else(|| json!({}));
    Some(ToolCallItem {
        id: format!("inline_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
        name,
        arguments: args,
    })
}

/// Removes `<think>...</think>` reasoning blocks emitted by Qwen/DeepSeek-style models.
pub fn strip_thinking_blocks(raw: &str) -> String {
    let mut out = raw.to_string();
    while let Some(start) = out.find("<think>") {
        if let Some(rel_end) = out[start..].find("</think>") {
            let end = start + rel_end + "</think>".len();
            out.replace_range(start..end, "");
        } else {
            out.truncate(start);
            break;
        }
    }
    out
}

pub fn extract_json_object(raw: &str) -> Option<String> {
    let cleaned = strip_thinking_blocks(raw);
    let trimmed = cleaned.trim();
    if let Some(start) = trimmed.find("```") {
        let after_fence = &trimmed[start + 3..];
        let body = if let Some(nl) = after_fence.find('\n') {
            &after_fence[nl + 1..]
        } else {
            after_fence
        };
        if let Some(end) = body.find("```") {
            let candidate = body[..end].trim();
            if candidate.starts_with('{') && candidate.ends_with('}') {
                return Some(candidate.to_string());
            }
            if let Some(slice) = slice_balanced_braces(candidate) {
                return Some(slice);
            }
        }
    }
    slice_balanced_braces(trimmed)
}

fn collect_all_json_candidates(input: &str) -> Vec<String> {
    let cleaned = strip_thinking_blocks(input);
    let mut candidates = Vec::new();
    let mut search_from = 0usize;

    // 1. Collect all ``` fenced blocks first (highest priority)
    while let Some(rel_start) = cleaned[search_from..].find("```") {
        let start = search_from + rel_start;
        let after_fence = &cleaned[start + 3..];
        let body = if let Some(nl) = after_fence.find('\n') {
            &after_fence[nl + 1..]
        } else {
            after_fence
        };
        if let Some(end) = body.find("```") {
            let block = body[..end].trim();
            if let Some(slice) = slice_balanced_braces(block) {
                candidates.push(slice);
            }
            search_from = start + 3 + (after_fence.len() - body.len()) + end + 3;
        } else {
            break;
        }
    }

    // 2. Collect every balanced top-level `{ ... }` object across cleaned text
    let mut cursor = 0usize;
    while cursor < cleaned.len() {
        let Some(rel_brace) = cleaned[cursor..].find('{') else {
            break;
        };
        let brace_pos = cursor + rel_brace;
        if let Some(obj) = slice_balanced_braces(&cleaned[brace_pos..]) {
            let advance = obj.len().max(1);
            candidates.push(obj);
            cursor = brace_pos + advance;
        } else {
            break;
        }
    }
    candidates
}

fn slice_balanced_braces(input: &str) -> Option<String> {
    let start = input.find('{')?;
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in input[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    let end = start + offset + ch.len_utf8();
                    return Some(input[start..end].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

pub fn parse_action_plan_json(raw: &str) -> Result<RawLlmActionPlan, String> {
    let candidates = collect_all_json_candidates(raw);
    let mut last_err: Option<String> = None;

    // Prefer the candidate that parses as a valid Action Plan WITH non-empty `items`
    for cand in &candidates {
        match serde_json::from_str::<RawLlmActionPlan>(cand) {
            Ok(plan) if !plan.items.is_empty() => return Ok(plan),
            Ok(plan) if !plan.plain_summary.trim().is_empty() => return Ok(plan),
            Ok(_) => {
                last_err = Some("Parsed JSON object contained no Action Plan items.".to_string());
            }
            Err(e) => {
                last_err = Some(format!("Failed to parse Action Plan JSON: {e}"));
            }
        }
    }

    Err(last_err
        .unwrap_or_else(|| "AI did not return a valid JSON Action Plan object.".to_string()))
}

#[tauri::command]
pub fn get_ai_provider_config() -> AiProviderConfigView {
    build_config_view()
}

#[tauri::command]
pub fn save_ai_provider_config(
    mode: Option<String>,
    base_url: String,
    api_key_opt: Option<String>,
    model: String,
) -> Result<AiProviderConfigView, String> {
    save_user_ai_config(mode, base_url, api_key_opt, model)
}

#[tauri::command]
pub async fn test_ai_connection() -> Result<AiConnectionTestResult, String> {
    let (cfg, source) = resolve_ai_config();
    if source == "unconfigured" {
        return Ok(AiConnectionTestResult {
            ok: false,
            latency_ms: 0,
            model_used: cfg.model,
            message: tr(
                "No AI backend configured yet. Set AEGIS_CLOUD_URL, XKIRO_API_KEY in .env, or enable Custom Provider.",
                "Backend AI belum dikonfigurasi. Atur AEGIS_CLOUD_URL, XKIRO_API_KEY di .env, atau aktifkan Custom Provider.",
            )
            .to_string(),
        });
    }

    let started = Instant::now();
    let messages = vec![json!({ "role": "user", "content": "Respond with exactly: OK" })];
    let mut test_cfg = cfg.clone();
    test_cfg.timeout_secs = 20;

    match send_chat_completion(&test_cfg, source, &messages, None).await {
        Ok(resp) => {
            let latency_ms = started.elapsed().as_millis() as u64;
            let model_used = resp
                .get("model")
                .and_then(|v| v.as_str())
                .unwrap_or(&cfg.model)
                .to_string();
            Ok(AiConnectionTestResult {
                ok: true,
                latency_ms,
                model_used,
                message: tr(
                    "Connection successful! Aegis AI is ready for autonomous tool calling.",
                    "Koneksi berhasil! Aegis AI siap untuk tool calling otonom.",
                )
                .to_string(),
            })
        }
        Err(err) => Ok(AiConnectionTestResult {
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            model_used: cfg.model,
            message: err,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        format_friendly_ai_error, is_retryable_ai_status, retry_backoff_ms, should_retry_http_status,
    };
    use crate::i18n::{set_active_lang, Lang};
    use reqwest::StatusCode;

    #[test]
    fn friendly_error_hides_raw_409_json() {
        set_active_lang(Lang::En);
        let raw = r#"AI provider HTTP 409 Conflict: {"error":{"message":"A duplicate request is already being processed","type":"conflict"}}"#;
        let friendly = format_friendly_ai_error(Some(409), raw);
        assert!(!friendly.contains('{'));
        assert!(!friendly.contains("duplicate request"));
        assert!(friendly.contains("momentarily busy"));
        assert!(friendly.contains("Retry"));

        set_active_lang(Lang::Id);
        let friendly_id = format_friendly_ai_error(Some(409), raw);
        assert!(!friendly_id.contains('{'));
        assert!(friendly_id.contains("sibuk"));
        set_active_lang(Lang::En);
    }

    #[test]
    fn friendly_error_preserves_quota_and_session_codes() {
        let quota = "GUEST_QUOTA_EXCEEDED: Daily guest AI quota reached (5/5).";
        assert_eq!(format_friendly_ai_error(Some(429), quota), quota);
        let expired = "SESSION_EXPIRED: Your session expired — please sign in again.";
        assert_eq!(format_friendly_ai_error(Some(401), expired), expired);
    }

    #[test]
    fn retry_guard_covers_conflict_and_gateway_failures() {
        assert!(is_retryable_ai_status(StatusCode::CONFLICT));
        assert!(is_retryable_ai_status(StatusCode::BAD_GATEWAY));
        assert!(is_retryable_ai_status(StatusCode::SERVICE_UNAVAILABLE));
        assert!(is_retryable_ai_status(StatusCode::GATEWAY_TIMEOUT));
        assert!(!is_retryable_ai_status(StatusCode::TOO_MANY_REQUESTS));
        assert!(!is_retryable_ai_status(StatusCode::UNAUTHORIZED));
        assert_eq!(retry_backoff_ms(0), 1500);
        assert_eq!(retry_backoff_ms(1), 3000);

        // Managed Cloud already retries upstream; desktop must not stack another HTTP 409/5xx loop.
        assert!(!should_retry_http_status("aegis_cloud", StatusCode::CONFLICT));
        assert!(!should_retry_http_status("aegis_cloud", StatusCode::BAD_GATEWAY));
        assert!(!should_retry_http_status("aegis_cloud", StatusCode::GATEWAY_TIMEOUT));
        assert!(should_retry_http_status("custom", StatusCode::CONFLICT));
        assert!(should_retry_http_status("xkiro", StatusCode::SERVICE_UNAVAILABLE));
    }
}
