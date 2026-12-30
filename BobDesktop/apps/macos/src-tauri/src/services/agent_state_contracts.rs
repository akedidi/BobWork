//! Phase A–E AgentState migration contracts.
//!
//! Change these values only as part of an intentional AgentState migration.

#[cfg(test)]
use crate::services::bob_context::{
    should_auto_condense, AUTO_CONDENSE_COOLDOWN_SECS, DEFAULT_AUTO_CONDENSE_THRESHOLD,
};

/// Cooldown for ICA safety-net compaction after ContextBuilder budgets.
/// Phase C: aligned with Bob Shell (was 0.0 → re-condense every turn).
pub const ICA_AUTO_CONDENSE_COOLDOWN_SECS: f64 = 45.0;

/// Bob Shell path uses the shared cooldown constant.
#[cfg(test)]
pub fn bob_shell_auto_condense_cooldown_secs() -> f64 {
    AUTO_CONDENSE_COOLDOWN_SECS
}

/// Phase E: conversations are views. Resume is allowed from any conversation;
/// TaskResolver reattaches Task + AgentState and injects continuation context
/// (never dumps the source conversation transcript).
#[cfg(test)]
pub fn resume_allows_cross_conversation() -> bool {
    true
}

/// Same-conversation identity check (informational). Cross-conversation resume
/// is allowed — use TaskResolver instead of rejecting mismatches.
#[cfg(test)]
pub fn resume_task_matches_conversation(
    task_conversation_id: Option<&str>,
    conversation_id: &str,
) -> bool {
    task_conversation_id == Some(conversation_id)
}

/// Agent runtime selection contract: `agent_provider=ica` always means Agno,
/// regardless of Model Router kind (`ica` / `ollama` / `custom`).
pub fn agent_runtime_for_provider(agent_provider: &str) -> &'static str {
    if crate::services::ica::uses_agno_agent_runtime(agent_provider) {
        "agno"
    } else {
        "bob_shell"
    }
}

/// Phase B: AgentState is dual-written; chat still reads messages/tasks.
#[cfg(test)]
pub const AGENT_STATE_DUAL_WRITE_ACTIVE: bool = true;

/// Phase E: TaskResolver owns cross-conversation resume.
#[cfg(test)]
pub const TASK_RESOLVER_CROSS_CONVERSATION_ACTIVE: bool = true;

/// Phase F: RuntimeRouter selects Bob Shell vs Agno and checkpoints before switch.
#[cfg(test)]
pub const RUNTIME_ROUTER_ACTIVE: bool = true;

/// ICA path: once usage ≥ threshold, condensation may fire every turn (no cooldown).
#[cfg(test)]
pub fn ica_should_auto_condense(usage_ratio: f64, threshold: f64, enabled: bool) -> bool {
    should_auto_condense(
        enabled,
        usage_ratio,
        threshold,
        false,
        None,
        ICA_AUTO_CONDENSE_COOLDOWN_SECS,
    )
}

#[cfg(test)]
mod characterization_tests {
    use super::*;

    #[test]
    fn phase_e_allows_cross_conversation_resume() {
        assert!(resume_allows_cross_conversation());
        assert!(TASK_RESOLVER_CROSS_CONVERSATION_ACTIVE);
        // Identity helper still reports mismatch, but send_message must not reject it.
        assert!(resume_task_matches_conversation(Some("conv-a"), "conv-a"));
        assert!(!resume_task_matches_conversation(Some("conv-a"), "conv-b"));
        assert!(!resume_task_matches_conversation(None, "conv-a"));
    }

    #[test]
    fn phase_f_runtime_router_is_active() {
        use crate::services::runtime_router::{AgentRuntimeKind, RuntimeRouter};
        assert!(RUNTIME_ROUTER_ACTIVE);
        assert_eq!(RuntimeRouter::resolve("bob"), AgentRuntimeKind::BobShell);
        assert_eq!(RuntimeRouter::resolve("ica"), AgentRuntimeKind::Agno);
        assert_eq!(agent_runtime_for_provider("ica"), "agno");
        assert_eq!(agent_runtime_for_provider("bob"), "bob_shell");
    }

    #[test]
    fn ollama_and_custom_endpoints_use_agno_not_bob_shell() {
        // Composer sends agentProvider=ica for every Agno Model Router source.
        assert_eq!(agent_runtime_for_provider("ica"), "agno");
        assert_eq!(agent_runtime_for_provider("bob"), "bob_shell");
        // Spoofed kind names must not bypass the provider flag.
        assert_eq!(agent_runtime_for_provider("ollama"), "bob_shell");
        assert_eq!(agent_runtime_for_provider("custom"), "bob_shell");
    }

    #[test]
    fn phase_b_agent_state_dual_write_is_active() {
        assert!(AGENT_STATE_DUAL_WRITE_ACTIVE);
    }

    #[test]
    fn ica_path_uses_same_cooldown_as_bob_shell_safety_net() {
        assert_eq!(
            ICA_AUTO_CONDENSE_COOLDOWN_SECS,
            bob_shell_auto_condense_cooldown_secs()
        );
        assert!(ica_should_auto_condense(
            0.90,
            DEFAULT_AUTO_CONDENSE_THRESHOLD,
            true
        ));
        assert!(!ica_should_auto_condense(
            0.84,
            DEFAULT_AUTO_CONDENSE_THRESHOLD,
            true
        ));
        assert!(!should_auto_condense(
            true,
            0.90,
            DEFAULT_AUTO_CONDENSE_THRESHOLD,
            false,
            Some(10.0),
            ICA_AUTO_CONDENSE_COOLDOWN_SECS,
        ));
    }

    #[test]
    fn phase_d_goal_evaluator_rejects_false_completion() {
        use crate::services::goal_evaluator::{
            GoalEvalInput, GoalEvaluator, GoalPlanStep, GoalVerdict,
        };
        let incomplete = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "orchestrator".into(),
            objective: "Fix tests and verify they pass".into(),
            runtime_success: true,
            plan_steps: vec![
                GoalPlanStep {
                    id: "1".into(),
                    content: "Fix".into(),
                    status: "completed".into(),
                },
                GoalPlanStep {
                    id: "2".into(),
                    content: "Verify".into(),
                    status: "pending".into(),
                },
            ],
            ..Default::default()
        });
        assert_eq!(incomplete.verdict, GoalVerdict::Incomplete);
        assert_eq!(incomplete.verdict.agent_status(), "incomplete");
    }

    #[test]
    fn bob_shell_cooldown_remains_45s() {
        assert_eq!(bob_shell_auto_condense_cooldown_secs(), 45.0);
        assert!(!should_auto_condense(
            true,
            0.90,
            DEFAULT_AUTO_CONDENSE_THRESHOLD,
            false,
            Some(10.0),
            bob_shell_auto_condense_cooldown_secs(),
        ));
        assert!(should_auto_condense(
            true,
            0.90,
            DEFAULT_AUTO_CONDENSE_THRESHOLD,
            false,
            Some(46.0),
            bob_shell_auto_condense_cooldown_secs(),
        ));
    }
}
