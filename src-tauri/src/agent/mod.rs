//! Agent module placeholder: Gemini API HTTPS client and deterministic State Machine Enforcer.

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AgentState {
    Idle,
    Diagnosing,
    Planning,
    AwaitingApproval,
    Executing,
    Verifying,
    RolledBack,
    Error,
}

pub struct AgentEngine {
    pub state: AgentState,
    pub initialized_at: DateTime<Utc>,
    pub http_client: Client,
}

impl Default for AgentEngine {
    fn default() -> Self {
        Self {
            state: AgentState::Idle,
            initialized_at: Utc::now(),
            http_client: Client::new(),
        }
    }
}
