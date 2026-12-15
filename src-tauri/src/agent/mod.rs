//! Agent module placeholder: Xkiro API HTTPS client (`api.xkiro.com`) and deterministic State Machine Enforcer.

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};

pub const DEFAULT_XKIRO_ENDPOINT: &str = "https://api.xkiro.com/v1/chat/completions";
pub const DEFAULT_XKIRO_MODEL: &str = "qwen/qwen3.8-max:free";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentState {
    Monitoring,
    Triggered,
    Diagnosing,
    Planning,
    AwaitingHumanApproval,
    Snapshotting,
    Executing,
    Verifying,
    Completed,
    RolledBack,
}

pub struct AgentEngine {
    pub state: AgentState,
    pub endpoint: String,
    pub model: String,
    pub initialized_at: DateTime<Utc>,
    pub http_client: Client,
}

impl Default for AgentEngine {
    fn default() -> Self {
        let endpoint = std::env::var("XKIRO_BASE_URL")
            .unwrap_or_else(|_| DEFAULT_XKIRO_ENDPOINT.to_string());
        let model = std::env::var("XKIRO_MODEL")
            .unwrap_or_else(|_| DEFAULT_XKIRO_MODEL.to_string());

        Self {
            state: AgentState::Monitoring,
            endpoint,
            model,
            initialized_at: Utc::now(),
            http_client: Client::new(),
        }
    }
}
