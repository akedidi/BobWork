//! GoalEvaluator v1 (Phase D).
//!
//! Deterministic heuristics over structured plan + run observables.
//! Never treats “model stopped calling tools” as proof the goal is met.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoalVerdict {
    Complete,
    Incomplete,
    Replan,
    Retry,
    Blocked,
    Failed,
}

impl GoalVerdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::Replan => "replan",
            Self::Retry => "retry",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
        }
    }

    /// AgentState.execution.status dual-write label.
    pub fn agent_status(self) -> &'static str {
        match self {
            Self::Complete => "completed",
            Self::Incomplete | Self::Replan | Self::Retry => "incomplete",
            Self::Blocked => "blocked",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalPlanStep {
    pub id: String,
    pub content: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalEvaluation {
    pub verdict: GoalVerdict,
    pub reason: String,
    pub completed_steps: Vec<String>,
    pub pending_steps: Vec<String>,
    pub blocked_steps: Vec<String>,
    pub evidence: Vec<String>,
}

impl GoalEvaluation {
    /// A runtime exit is only a candidate success. Goal completion is granted
    /// exclusively by this verdict.
    pub fn permits_completion(&self) -> bool {
        self.verdict == GoalVerdict::Complete
    }

    #[cfg(test)]
    pub fn is_recoverable(&self) -> bool {
        matches!(
            self.verdict,
            GoalVerdict::Incomplete | GoalVerdict::Replan | GoalVerdict::Retry
        )
    }

    pub fn blocking_message(&self) -> String {
        let pending = if self.pending_steps.is_empty() {
            String::new()
        } else {
            format!(" Étapes à terminer : {}.", self.pending_steps.join("; "))
        };
        let message = match self.verdict {
            GoalVerdict::Incomplete => "La tâche n’a pas pu être finalisée.",
            GoalVerdict::Replan => "La tâche doit être réorganisée avant de continuer.",
            GoalVerdict::Retry => "La tâche doit être relancée.",
            GoalVerdict::Blocked => "La tâche attend une action avant de pouvoir continuer.",
            GoalVerdict::Failed => "La tâche n’a pas pu aboutir.",
            GoalVerdict::Complete => "La tâche est terminée.",
        };
        // `reason` and verdict names are diagnostics for logs and AgentState.
        // They contain implementation vocabulary that must not reach the chat.
        format!("{message}{pending}")
    }

    pub fn constrain_outcome(
        &self,
        runtime_success: bool,
        runtime_error: Option<String>,
    ) -> (bool, Option<String>) {
        if runtime_success && self.permits_completion() {
            (true, None)
        } else if runtime_success {
            (false, Some(self.blocking_message()))
        } else {
            (
                false,
                runtime_error.or_else(|| Some(self.blocking_message())),
            )
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct GoalEvalInput {
    pub mode: String,
    pub objective: String,
    pub cancelled: bool,
    pub awaiting_permission: bool,
    pub runtime_success: bool,
    pub error: Option<String>,
    pub plan_steps: Vec<GoalPlanStep>,
    pub file_changes_count: usize,
    pub output_excerpt: String,
}

pub struct GoalEvaluator;

impl GoalEvaluator {
    pub fn evaluate(input: &GoalEvalInput) -> GoalEvaluation {
        let mode = normalize_mode(&input.mode);
        let steps = normalize_steps(&input.plan_steps);
        let completed = steps
            .iter()
            .filter(|step| is_done(&step.status))
            .map(|step| step.content.clone())
            .collect::<Vec<_>>();
        let pending = steps
            .iter()
            .filter(|step| is_open(&step.status))
            .map(|step| step.content.clone())
            .collect::<Vec<_>>();
        let blocked = steps
            .iter()
            .filter(|step| is_blocked(&step.status))
            .map(|step| step.content.clone())
            .collect::<Vec<_>>();
        let failed_steps = steps
            .iter()
            .filter(|step| is_failed(&step.status))
            .map(|step| step.content.clone())
            .collect::<Vec<_>>();

        if input.awaiting_permission {
            return GoalEvaluation {
                verdict: GoalVerdict::Blocked,
                reason: "En attente d’une permission utilisateur.".into(),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["awaiting_permission".into()],
            };
        }
        if input.cancelled {
            return GoalEvaluation {
                verdict: GoalVerdict::Blocked,
                reason: "Exécution annulée avant validation de l’objectif.".into(),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["cancelled".into()],
            };
        }
        if let Some(error) = input
            .error
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            return GoalEvaluation {
                verdict: GoalVerdict::Failed,
                reason: format!("Erreur runtime : {error}"),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["runtime_error".into()],
            };
        }
        // Plan produces a proposal for review. Pending implementation work is
        // intentional and must never trigger an automatic implementation retry.
        if matches!(mode, EvalMode::Plan)
            && input.runtime_success
            && !input.output_excerpt.trim().is_empty()
        {
            return GoalEvaluation {
                verdict: GoalVerdict::Complete,
                reason: "Mode Plan : proposition fournie pour validation, sans implémentation."
                    .into(),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["plan_ready_for_review".into()],
            };
        }
        if !failed_steps.is_empty() {
            return GoalEvaluation {
                verdict: GoalVerdict::Failed,
                reason: format!(
                    "Des étapes du plan ont échoué : {}",
                    failed_steps.join("; ")
                ),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["plan_step_failed".into()],
            };
        }
        if !blocked.is_empty() {
            return GoalEvaluation {
                verdict: GoalVerdict::Blocked,
                reason: format!("Des étapes du plan sont bloquées : {}", blocked.join("; ")),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["plan_step_blocked".into()],
            };
        }

        // Ask / quick chat: a successful answer is enough.
        if matches!(mode, EvalMode::Ask) {
            if input.runtime_success {
                return GoalEvaluation {
                    verdict: GoalVerdict::Complete,
                    reason: "Mode Ask : réponse fournie sans outil bloqué.".into(),
                    completed_steps: completed,
                    pending_steps: pending,
                    blocked_steps: blocked,
                    evidence: vec!["ask_runtime_success".into()],
                };
            }
            return GoalEvaluation {
                verdict: GoalVerdict::Failed,
                reason: "Mode Ask : la session s’est terminée sans succès.".into(),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["ask_runtime_failed".into()],
            };
        }

        if !pending.is_empty() {
            let verdict = if looks_like_wrong_strategy(&input.output_excerpt) {
                GoalVerdict::Replan
            } else {
                GoalVerdict::Incomplete
            };
            return GoalEvaluation {
                verdict,
                reason: format!(
                    "Plan encore ouvert ({} étape(s) pending/in_progress).",
                    pending.len()
                ),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["open_plan_steps".into()],
            };
        }

        if !steps.is_empty() {
            // Structured plan fully closed.
            if input.runtime_success {
                return GoalEvaluation {
                    verdict: GoalVerdict::Complete,
                    reason: "Toutes les étapes du plan sont terminées.".into(),
                    completed_steps: completed,
                    pending_steps: pending,
                    blocked_steps: blocked,
                    evidence: vec!["plan_all_done".into()],
                };
            }
            return GoalEvaluation {
                verdict: GoalVerdict::Retry,
                reason: "Plan fermé mais le runtime n’a pas signalé un succès.".into(),
                completed_steps: completed,
                pending_steps: pending,
                blocked_steps: blocked,
                evidence: vec!["plan_done_runtime_not_success".into()],
            };
        }

        // No structured plan.
        match mode {
            EvalMode::Plan => {
                if input.runtime_success && !input.output_excerpt.trim().is_empty() {
                    GoalEvaluation {
                        verdict: GoalVerdict::Complete,
                        reason: "Mode Plan : livrable textuel sans étapes ouvertes.".into(),
                        completed_steps: completed,
                        pending_steps: pending,
                        blocked_steps: blocked,
                        evidence: vec!["plan_mode_textual".into()],
                    }
                } else {
                    GoalEvaluation {
                        verdict: GoalVerdict::Incomplete,
                        reason: "Mode Plan : aucun plan structuré ni livrable clair.".into(),
                        completed_steps: completed,
                        pending_steps: pending,
                        blocked_steps: blocked,
                        evidence: vec!["plan_mode_missing_structure".into()],
                    }
                }
            }
            EvalMode::Orchestrator => {
                // Never equate "no more tools" with goal completion.
                if objective_looks_multi_step(&input.objective) {
                    GoalEvaluation {
                        verdict: GoalVerdict::Incomplete,
                        reason: "Objectif multi-étapes sans plan structuré vérifiable.".into(),
                        completed_steps: completed,
                        pending_steps: pending,
                        blocked_steps: blocked,
                        evidence: vec![
                            "no_plan".into(),
                            format!("file_changes={}", input.file_changes_count),
                        ],
                    }
                } else if input.runtime_success {
                    GoalEvaluation {
                        verdict: GoalVerdict::Complete,
                        reason: "Objectif simple, session réussie, pas d’étape ouverte.".into(),
                        completed_steps: completed,
                        pending_steps: pending,
                        blocked_steps: blocked,
                        evidence: vec!["simple_objective_success".into()],
                    }
                } else {
                    GoalEvaluation {
                        verdict: GoalVerdict::Failed,
                        reason: "Session non réussie sans plan à inspecter.".into(),
                        completed_steps: completed,
                        pending_steps: pending,
                        blocked_steps: blocked,
                        evidence: vec!["runtime_not_success".into()],
                    }
                }
            }
            EvalMode::Ask => unreachable!(),
        }
    }
}

#[derive(Clone, Copy)]
enum EvalMode {
    Ask,
    Plan,
    Orchestrator,
}

fn normalize_mode(mode: &str) -> EvalMode {
    match mode.trim().to_ascii_lowercase().as_str() {
        "ask" | "quick_chat" => EvalMode::Ask,
        "plan" | "planning" => EvalMode::Plan,
        _ => EvalMode::Orchestrator,
    }
}

fn normalize_steps(steps: &[GoalPlanStep]) -> Vec<GoalPlanStep> {
    steps
        .iter()
        .map(|step| GoalPlanStep {
            id: step.id.trim().to_string(),
            content: step.content.trim().to_string(),
            status: normalize_status(&step.status),
        })
        .filter(|step| !step.content.is_empty())
        .collect()
}

fn normalize_status(status: &str) -> String {
    let value = status.trim().to_ascii_lowercase();
    match value.as_str() {
        "completed" | "complete" | "done" | "finished" | "success" | "succeeded" => {
            "completed".into()
        }
        "skipped" | "skip" | "cancelled" | "canceled" => "skipped".into(),
        "failed" | "error" | "errored" => "failed".into(),
        "blocked" | "waiting" | "awaiting" | "awaiting_approval" | "awaiting_info" => {
            "blocked".into()
        }
        "in_progress" | "in-progress" | "running" | "active" => "in_progress".into(),
        _ => "pending".into(),
    }
}

fn is_done(status: &str) -> bool {
    matches!(status, "completed" | "skipped")
}

fn is_open(status: &str) -> bool {
    matches!(status, "pending" | "in_progress")
}

fn is_blocked(status: &str) -> bool {
    status == "blocked"
}

fn is_failed(status: &str) -> bool {
    status == "failed"
}

fn objective_looks_multi_step(objective: &str) -> bool {
    let lower = objective.to_ascii_lowercase();
    let action_markers = [
        "fix",
        "corrig",
        "test",
        "verify",
        "vérif",
        "implement",
        "refactor",
        "migrate",
        "deploy",
        "inspect",
        "analyse",
        "analyze",
    ];
    // Length alone says nothing about task complexity: capability labels and
    // arbitrary test strings can easily make an otherwise simple prompt long.
    // Require at least two distinct action intents before demanding a plan.
    action_markers
        .iter()
        .filter(|marker| lower.contains(**marker))
        .count()
        >= 2
}

fn looks_like_wrong_strategy(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    [
        "wrong approach",
        "different approach",
        "need to replan",
        "replan",
        "autre approche",
        "replanifier",
        "mauvaise stratégie",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

/// Extract plan steps from conversation `plan_activities` JSON (latest snapshot).
pub fn plan_steps_from_activities(activities: &serde_json::Value, mode: &str) -> Vec<GoalPlanStep> {
    let Some(items) = activities.as_array() else {
        return Vec::new();
    };
    let mut verified_terminal_success = false;
    for activity in items.iter().rev() {
        if is_successful_terminal_activity(activity) {
            let terminal_mode = activity
                .pointer("/payload/mode")
                .and_then(serde_json::Value::as_str)
                .unwrap_or(mode);
            verified_terminal_success = !matches!(normalize_mode(terminal_mode), EvalMode::Plan);
            continue;
        }
        let payload = activity.get("payload").unwrap_or(activity);
        let mut steps = extract_steps_from_payload(payload);
        if !steps.is_empty() {
            if verified_terminal_success {
                complete_single_open_step(&mut steps);
            }
            return steps;
        }
    }
    Vec::new()
}

fn is_successful_terminal_activity(activity: &serde_json::Value) -> bool {
    let event_type = activity
        .get("eventType")
        .or_else(|| activity.get("event_type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    if !matches!(event_type, "run_finished" | "session_completed") {
        return false;
    }
    activity
        .get("payload")
        .and_then(|payload| payload.get("status"))
        .and_then(serde_json::Value::as_str)
        .is_some_and(|status| matches!(status, "success" | "ok" | "completed"))
}

fn complete_single_open_step(steps: &mut [GoalPlanStep]) -> bool {
    let open = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| is_open(&normalize_status(&step.status)))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if let [index] = open.as_slice() {
        steps[*index].status = "completed".into();
        true
    } else {
        false
    }
}

fn extract_steps_from_payload(payload: &serde_json::Value) -> Vec<GoalPlanStep> {
    for key in ["todos", "steps", "items", "tasks"] {
        if let Some(array) = payload.get(key).and_then(|value| value.as_array()) {
            let steps = array
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    if let Some(object) = item.as_object() {
                        let content = object
                            .get("content")
                            .or_else(|| object.get("title"))
                            .or_else(|| object.get("text"))
                            .or_else(|| object.get("description"))
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        if content.is_empty() {
                            return None;
                        }
                        let id = object
                            .get("id")
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        let status = object
                            .get("status")
                            .and_then(|value| value.as_str())
                            .unwrap_or("pending")
                            .to_string();
                        return Some(GoalPlanStep {
                            id: if id.is_empty() {
                                format!("step-{}", index + 1)
                            } else {
                                id
                            },
                            content,
                            status,
                        });
                    }
                    item.as_str().map(|content| GoalPlanStep {
                        id: format!("step-{}", index + 1),
                        content: content.trim().to_string(),
                        status: "pending".into(),
                    })
                })
                .collect::<Vec<_>>();
            if steps.len() >= 1 {
                return steps;
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plan_is_ready_for_review_with_pending_implementation_steps() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "plan".into(),
            objective: "Implement a new feature".into(),
            runtime_success: true,
            output_excerpt: "Here is the proposed plan. Please review before switching to Agent."
                .into(),
            plan_steps: vec![GoalPlanStep {
                id: "implement".into(),
                content: "Implement after approval".into(),
                status: "pending".into(),
            }],
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Complete);
        assert_eq!(evaluation.pending_steps, vec!["Implement after approval"]);
        assert!(evaluation.completed_steps.is_empty());
        assert!(evaluation
            .evidence
            .contains(&"plan_ready_for_review".into()));
    }

    #[test]
    fn ask_success_is_complete() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "ask".into(),
            objective: "What is 2+2?".into(),
            runtime_success: true,
            output_excerpt: "4".into(),
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Complete);
    }

    #[test]
    fn orchestrator_open_plan_is_incomplete_not_complete() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "orchestrator".into(),
            objective: "Fix tests and verify they pass".into(),
            runtime_success: true,
            plan_steps: vec![
                GoalPlanStep {
                    id: "1".into(),
                    content: "Inspect failures".into(),
                    status: "completed".into(),
                },
                GoalPlanStep {
                    id: "2".into(),
                    content: "Re-run suite".into(),
                    status: "pending".into(),
                },
            ],
            output_excerpt: "I fixed the code.".into(),
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Incomplete);
        assert!(evaluation
            .pending_steps
            .iter()
            .any(|step| step.contains("Re-run")));
    }

    #[test]
    fn false_completion_without_plan_stays_incomplete_for_multi_step_goal() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "agent".into(),
            objective: "Analyse the repo, fix the tests and verify they all pass".into(),
            runtime_success: true,
            file_changes_count: 3,
            output_excerpt: "Done.".into(),
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Incomplete);
        assert!(evaluation.evidence.iter().any(|item| item == "no_plan"));
    }

    #[test]
    fn closed_plan_is_complete() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "orchestrator".into(),
            objective: "Ship feature".into(),
            runtime_success: true,
            plan_steps: vec![
                GoalPlanStep {
                    id: "a".into(),
                    content: "Implement".into(),
                    status: "completed".into(),
                },
                GoalPlanStep {
                    id: "b".into(),
                    content: "Verify".into(),
                    status: "completed".into(),
                },
            ],
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Complete);
    }

    #[test]
    fn only_complete_verdict_permits_runtime_completion() {
        let complete = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "ask".into(),
            runtime_success: true,
            output_excerpt: "answer".into(),
            ..Default::default()
        });
        let incomplete = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "orchestrator".into(),
            objective: "Inspect, implement, test and verify the complete feature".into(),
            runtime_success: true,
            output_excerpt: "Stopped.".into(),
            ..Default::default()
        });

        assert!(complete.permits_completion());
        assert!(!incomplete.permits_completion());
        assert!(incomplete.is_recoverable());
        assert!(incomplete
            .blocking_message()
            .starts_with("La tâche n’a pas pu être finalisée."));
        assert_eq!(complete.constrain_outcome(true, None), (true, None));
        let (success, error) = incomplete.constrain_outcome(true, None);
        assert!(!success);
        assert!(error.is_some_and(|message| message.contains("pas pu être finalisée")));
    }

    #[test]
    fn permission_wait_is_blocked() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "orchestrator".into(),
            awaiting_permission: true,
            runtime_success: false,
            ..Default::default()
        });
        assert_eq!(evaluation.verdict, GoalVerdict::Blocked);
    }

    #[test]
    fn extracts_steps_from_plan_activities_payload() {
        let activities = json!([{
            "toolName": "todo_write",
            "payload": {
                "todos": [
                    {"id": "inspect", "content": "Inspect", "status": "completed"},
                    {"id": "fix", "content": "Fix", "status": "in_progress"}
                ]
            }
        }]);
        let steps = plan_steps_from_activities(&activities, "orchestrator");
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1].status, "in_progress");
    }

    #[test]
    fn successful_terminal_activity_closes_only_the_last_stale_step() {
        let activities = json!([
            {
                "toolName": "todo_write",
                "payload": { "todos": [
                    {"id": "research", "content": "Rechercher", "status": "in_progress"}
                ] }
            },
            {
                "eventType": "session_completed",
                "payload": {"status": "success", "runtime": "agno"}
            }
        ]);

        let steps = plan_steps_from_activities(&activities, "orchestrator");
        assert_eq!(steps[0].status, "completed");
    }

    #[test]
    fn successful_terminal_activity_does_not_hide_multiple_open_steps() {
        let activities = json!([
            {
                "toolName": "todo_write",
                "payload": { "todos": [
                    {"id": "research", "content": "Rechercher", "status": "in_progress"},
                    {"id": "summarize", "content": "Résumer", "status": "pending"}
                ] }
            },
            {
                "eventType": "session_completed",
                "payload": {"status": "success"}
            }
        ]);

        let steps = plan_steps_from_activities(&activities, "orchestrator");
        assert_eq!(steps[0].status, "in_progress");
        assert_eq!(steps[1].status, "pending");
    }

    #[test]
    fn successful_plan_proposal_keeps_future_implementation_pending() {
        let activities = json!([
            {
                "toolName": "todo_write",
                "payload": { "todos": [
                    {"id": "implement", "content": "Implement the feature", "status": "pending"}
                ] }
            },
            {
                "eventType": "session_completed",
                "payload": {"status": "success"}
            }
        ]);
        for mode in ["plan", "planning"] {
            let steps = plan_steps_from_activities(&activities, mode);
            assert_eq!(steps[0].status, "pending");
        }
        assert_eq!(
            plan_steps_from_activities(&activities, "orchestrator")[0].status,
            "completed"
        );
        let mut recorded_activities = activities;
        recorded_activities[1]["payload"]["mode"] = json!("plan");
        assert_eq!(
            plan_steps_from_activities(&recorded_activities, "orchestrator")[0].status,
            "pending"
        );
    }

    #[test]
    fn long_arbitrary_prompt_is_not_mistaken_for_a_multi_step_goal() {
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "agent".into(),
            objective: "Agentic Canva Design Sandbox V2 eeeedeee ECC Agentic Engineeringgevvedvzvdzvezva eeeedeee Fédère efgvez".into(),
            runtime_success: true,
            output_excerpt: "Je n’ai pas compris la demande.".into(),
            ..Default::default()
        });

        assert_eq!(evaluation.verdict, GoalVerdict::Complete);
        assert!(evaluation.permits_completion());
    }
}
