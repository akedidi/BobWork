//! Public execution contract shared by Bob Shell and Agno. No model reasoning.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus { Completed, AwaitingApproval, Cancelled, Failed }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunResult {
    pub status: RunStatus,
    pub provider: String,
    pub summary: String,
    pub deliverable_paths: Vec<String>,
    pub error: Option<String>,
}

pub fn run_status(success: bool, cancelled: bool, awaiting_permission: bool, error: Option<&str>) -> RunStatus {
    if cancelled { RunStatus::Cancelled }
    else if awaiting_permission { RunStatus::AwaitingApproval }
    else if !success || error.is_some_and(|e| !e.trim().is_empty()) { RunStatus::Failed }
    else { RunStatus::Completed }
}

/// Tool protocols can report failures as text, JSON or MCP envelopes.
pub fn tool_result_succeeded(result: &str) -> bool {
    if result.trim_start().to_ascii_uppercase().starts_with("ERROR:") { return false; }
    let Ok(Value::Object(value)) = serde_json::from_str::<Value>(result) else { return true; };
    !value.get("error").is_some_and(|e| !e.is_null() && e != false && e != "")
        && value.get("isError").and_then(Value::as_bool) != Some(true)
        && value.get("ok").and_then(Value::as_bool) != Some(false)
        && value.get("success").and_then(Value::as_bool) != Some(false)
        && !value.get("status").and_then(Value::as_str).is_some_and(|s| matches!(s, "error" | "failed" | "denied" | "cancelled"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_wait_is_not_cancellation_or_success() {
        assert_eq!(run_status(true,false,true,None),RunStatus::AwaitingApproval);
        assert_eq!(run_status(true,true,true,None),RunStatus::Cancelled);
        assert_eq!(run_status(true,false,false,Some("broken")),RunStatus::Failed);
        assert_eq!(run_status(true,false,false,None),RunStatus::Completed);
    }
    #[test]
    fn tool_failures_have_the_same_meaning_across_runtime_protocols() {
        for text in ["ERROR: denied", "  error: failed",r#"{"error":{"code":"denied"}}"#,r#"{"isError":true,"content":[]}"#,r#"{"ok":false}"#,r#"{"success":false}"#,r#"{"status":"failed"}"#] { assert!(!tool_result_succeeded(text),"{text}"); }
        for text in ["", "plain output", "false",r#"{"count":0}"#,r#"{"error":null,"ok":true}"#,r#"{"error":false}"#] { assert!(tool_result_succeeded(text),"{text}"); }
    }
    #[test]
    fn result_roundtrips_with_stable_public_field_names() {
        let result=AgentRunResult { status:RunStatus::AwaitingApproval,provider:"ica".into(),summary:"Approval pending".into(),deliverable_paths:vec![],error:None };
        let value=serde_json::to_value(&result).unwrap();
        assert_eq!(value["status"],"awaiting_approval"); assert!(value.get("deliverablePaths").is_some());
        assert_eq!(serde_json::from_value::<AgentRunResult>(value).unwrap(),result);
    }
}
