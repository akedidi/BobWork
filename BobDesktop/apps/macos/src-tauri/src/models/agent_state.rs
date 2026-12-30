//! Canonical harness AgentState (Phase B).
//!
//! Compact durable state owned by Bob Work — independent of Bob Shell / Agno.
//! Large payloads stay as artifact refs; this model never embeds raw tool dumps.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateIdentity {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    pub task_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateGoal {
    pub objective: String,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub success_criteria: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateExecution {
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_step: Option<String>,
    #[serde(default)]
    pub iteration: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_runtime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_model_provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatePlan {
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub completed_steps: Vec<String>,
    #[serde(default)]
    pub pending_steps: Vec<String>,
    #[serde(default)]
    pub blocked_steps: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateObservations {
    #[serde(default)]
    pub recent_observations: Vec<String>,
    #[serde(default)]
    pub tool_result_refs: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateArtifactRef {
    pub artifact_id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateContext {
    #[serde(default)]
    pub relevant_decisions: Vec<String>,
    #[serde(default)]
    pub relevant_facts: Vec<String>,
    #[serde(default)]
    pub active_constraints: Vec<String>,
    #[serde(default)]
    pub unresolved_issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatePermissions {
    #[serde(default)]
    pub enabled_skills: Vec<String>,
    #[serde(default)]
    pub enabled_plugins: Vec<String>,
    #[serde(default)]
    pub enabled_mcp: Vec<String>,
    #[serde(default)]
    pub enabled_tools: Vec<String>,
    #[serde(default)]
    pub filesystem_permissions: Vec<String>,
    #[serde(default)]
    pub network_permissions: Vec<String>,
}

/// Compact harness AgentState — dual-written beside tasks/messages (Phase B).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentState {
    pub identity: AgentStateIdentity,
    pub goal: AgentStateGoal,
    pub execution: AgentStateExecution,
    #[serde(default)]
    pub plan: AgentStatePlan,
    #[serde(default)]
    pub observations: AgentStateObservations,
    #[serde(default)]
    pub artifacts: Vec<AgentStateArtifactRef>,
    #[serde(default)]
    pub context: AgentStateContext,
    #[serde(default)]
    pub permissions: AgentStatePermissions,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct BeginAgentStateInput {
    pub task_id: String,
    pub conversation_id: Option<String>,
    pub workspace_id: Option<String>,
    pub run_id: Option<String>,
    pub objective: String,
    pub current_runtime: String,
    pub current_model_provider: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentStateCheckpoint {
    pub id: String,
    pub agent_state_id: String,
    pub sequence: i64,
    pub reason: String,
    pub state_json: String,
    pub created_at: String,
}
