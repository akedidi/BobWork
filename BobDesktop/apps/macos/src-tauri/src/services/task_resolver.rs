//! TaskResolver (Phase E) — continue a Task from any conversation view.
//!
//! Conversations are views. AgentState + Task are the durable SoT. Cross-
//! conversation resume restores goal/plan/progress without dumping the source
//! conversation transcript into the new context.

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::agent_state::AgentState;
use crate::models::task::Task;
use crate::services::agent_state::AgentStateStore;
use crate::services::context_builder::agent_state_projection;
use crate::services::conversation::ConversationService;
use crate::services::task::TaskService;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone)]
pub struct ResolvedTaskContinuation {
    pub task: Task,
    #[allow(dead_code)]
    pub agent_state: Option<AgentState>,
    /// True when the target conversation differs from the task's stored view.
    pub cross_conversation: bool,
    pub source_conversation_id: Option<String>,
    /// Compact continuation block for ContextBuilder / prompt (never full Conv A).
    pub continuation_block: String,
}

pub struct TaskResolver;

impl TaskResolver {
    pub fn new() -> Self {
        Self
    }

    /// Resolve an explicit `resume_task_id` for continuation in `target_conversation_id`.
    pub fn resolve_for_resume(
        &self,
        db: &Database,
        task_id: &str,
        target_conversation_id: &str,
        using_shell_resume: bool,
    ) -> AppResult<ResolvedTaskContinuation> {
        let task = TaskService::new()
            .get_by_id(db, task_id)?
            .ok_or_else(|| AppError::NotFound("Tâche à reprendre introuvable".into()))?;

        let restored_away: bool = db.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM bob_checkpoints WHERE task_id=?1 AND active=0)",
            [task_id],
            |row| row.get(0),
        )?;
        if restored_away {
            return Err(AppError::ValidationFailed(
                "Cette tâche appartient à un échange annulé. Reprenez depuis la conversation restaurée.".into(),
            ));
        }

        if matches!(task.state.as_str(), "starting" | "running" | "queued") {
            return Err(AppError::ValidationFailed(
                "Cette tâche est encore en cours d’exécution.".into(),
            ));
        }
        if using_shell_resume && (task.shell_task_id.is_none() || !task.resumable) {
            return Err(AppError::ValidationFailed(
                "Cette tâche n’est pas reprenable par Bob Shell.".into(),
            ));
        }

        let source_conversation_id = task.conversation_id.clone();
        let cross_conversation = source_conversation_id.as_deref() != Some(target_conversation_id);

        let agent_state = AgentStateStore::new().get_by_task_id(db, task_id)?;
        let continuation_block = build_continuation_block(
            db,
            &task,
            agent_state.as_ref(),
            source_conversation_id.as_deref(),
            cross_conversation,
        );

        Ok(ResolvedTaskContinuation {
            task,
            agent_state,
            cross_conversation,
            source_conversation_id,
            continuation_block,
        })
    }

    /// After a successful resolve, reattach Task + AgentState to the active conversation view.
    pub fn reattach_to_conversation(
        &self,
        db: &Database,
        task_id: &str,
        target_conversation_id: &str,
    ) -> AppResult<()> {
        TaskService::new().reattach_conversation(db, task_id, target_conversation_id)?;
        let _ =
            AgentStateStore::new().reattach_conversation(db, task_id, target_conversation_id)?;
        Ok(())
    }

    /// Find the latest incomplete AgentState task for a workspace/project (optional NL helper).
    #[allow(dead_code)]
    pub fn resolve_latest_incomplete(
        &self,
        db: &Database,
        project_id: Option<&str>,
    ) -> AppResult<Option<Task>> {
        let conn = db.connection();
        let mut stmt = conn
            .prepare(
                "SELECT t.id FROM tasks t
                 INNER JOIN agent_states a ON a.task_id = t.id
                 WHERE a.status IN ('incomplete','blocked','running')
                   AND t.state NOT IN ('starting','running','queued')
                   AND NOT EXISTS (SELECT 1 FROM bob_checkpoints c WHERE c.task_id=t.id AND c.active=0)
                   AND (?1 IS NULL OR t.project_id = ?1)
                 ORDER BY a.updated_at DESC
                 LIMIT 1",
            )
            .map_err(|e| AppError::Database(e.to_string()))?;
        let task_id: Option<String> = stmt
            .query_row(params![project_id], |row| row.get(0))
            .optional()
            .map_err(|e| AppError::Database(e.to_string()))?;
        match task_id {
            Some(id) => TaskService::new().get_by_id(db, &id),
            None => Ok(None),
        }
    }
}

fn build_continuation_block(
    db: &Database,
    task: &Task,
    agent_state: Option<&AgentState>,
    source_conversation_id: Option<&str>,
    cross_conversation: bool,
) -> String {
    let mut sections = Vec::new();
    if cross_conversation {
        sections.push(
            "Task continuation (cross-conversation): restore this Task/AgentState. Do NOT expect the previous conversation transcript.".to_string(),
        );
    } else {
        sections.push("Task continuation: resume this Task/AgentState.".to_string());
    }
    sections.push(format!("task_id: {}", task.id));
    sections.push(format!("objective: {}", task.objective.trim()));

    if let Some(state) = agent_state {
        sections.push(agent_state_projection(
            &state.goal.objective,
            &state.execution.status,
            state.execution.current_step.as_deref(),
            &state.goal.constraints,
            &state.context.unresolved_issues,
        ));
        if !state.plan.pending_steps.is_empty() {
            sections.push(format!(
                "pending_steps:\n- {}",
                state.plan.pending_steps.join("\n- ")
            ));
        }
        if !state.plan.completed_steps.is_empty() {
            let recent: Vec<_> = state
                .plan
                .completed_steps
                .iter()
                .rev()
                .take(6)
                .cloned()
                .collect();
            sections.push(format!(
                "recent_completed_steps:\n- {}",
                recent.into_iter().rev().collect::<Vec<_>>().join("\n- ")
            ));
        }
        if !state.observations.recent_observations.is_empty() {
            let recent: Vec<_> = state
                .observations
                .recent_observations
                .iter()
                .rev()
                .take(4)
                .cloned()
                .collect();
            sections.push(format!(
                "recent_observations:\n- {}",
                recent.into_iter().rev().collect::<Vec<_>>().join("\n- ")
            ));
        }
    } else if let Some(summary) = task
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
    {
        let clipped: String = summary.chars().take(900).collect();
        sections.push(format!("task_summary:\n{clipped}"));
    }

    // Warm memory from the *source* conversation only (summary), never full messages.
    if cross_conversation {
        if let Some(source_id) = source_conversation_id {
            if let Ok(state) = ConversationService::new().context_state(db, source_id) {
                let warm = state.summary.trim();
                if !warm.is_empty() {
                    let clipped: String = warm.chars().take(1_200).collect();
                    sections.push(format!("source_conversation_warm_summary:\n{clipped}"));
                }
            }
        }
    }

    sections.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::agent_state::BeginAgentStateInput;
    use crate::models::conversation::CreateConversationInput;
    use crate::models::task::CreateTaskInput;

    fn test_db() -> Database {
        let db = Database::new_in_memory().expect("db");
        db.run_migrations().expect("migrations");
        db
    }

    #[test]
    fn allows_cross_conversation_resume_and_builds_continuation_without_source_transcript() {
        let db = test_db();
        let conv_a = ConversationService::new()
            .create(
                &db,
                CreateConversationInput {
                    title: "Conv A".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conv a");
        let conv_b = ConversationService::new()
            .create(
                &db,
                CreateConversationInput {
                    title: "Conv B".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conv b");
        let task = TaskService::new()
            .create(
                &db,
                CreateTaskInput {
                    objective: "Fix tests and verify they pass".into(),
                    project_id: None,
                    conversation_id: Some(conv_a.id.clone()),
                    mode: Some("orchestrator".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .expect("task");
        TaskService::new()
            .update_state(&db, &task.id, "failed")
            .expect("state");
        let _ = AgentStateStore::new()
            .begin_run(
                &db,
                BeginAgentStateInput {
                    task_id: task.id.clone(),
                    conversation_id: Some(conv_a.id.clone()),
                    workspace_id: None,
                    run_id: Some("run-1".into()),
                    objective: task.objective.clone(),
                    current_runtime: "agno".into(),
                    current_model_provider: "ica".into(),
                },
            )
            .expect("agent state");
        let _ = ConversationService::new().save_context_summary(
            &db,
            &conv_a.id,
            "Decided to fix auth tests first. Open TODO: re-run suite.",
            &[],
            0,
        );

        let resolved = TaskResolver::new()
            .resolve_for_resume(&db, &task.id, &conv_b.id, false)
            .expect("resolve");
        assert!(resolved.cross_conversation);
        assert!(resolved.agent_state.is_some());
        assert_eq!(
            resolved.source_conversation_id.as_deref(),
            Some(conv_a.id.as_str())
        );
        assert!(resolved.continuation_block.contains("task_id:"));
        assert!(resolved.continuation_block.contains("Fix tests"));
        assert!(resolved
            .continuation_block
            .contains("source_conversation_warm_summary"));
        assert!(resolved
            .continuation_block
            .contains("Do NOT expect the previous conversation transcript"));
        assert!(!resolved.continuation_block.contains("[User]:"));

        TaskResolver::new()
            .reattach_to_conversation(&db, &task.id, &conv_b.id)
            .expect("reattach");
        let updated = TaskService::new()
            .get_by_id(&db, &task.id)
            .unwrap()
            .unwrap();
        assert_eq!(updated.conversation_id.as_deref(), Some(conv_b.id.as_str()));
        let state = AgentStateStore::new()
            .get_by_task_id(&db, &task.id)
            .unwrap()
            .unwrap();
        assert_eq!(
            state.identity.conversation_id.as_deref(),
            Some(conv_b.id.as_str())
        );
    }

    #[test]
    fn rejects_active_task_resume() {
        let db = test_db();
        let conv = ConversationService::new()
            .create(
                &db,
                CreateConversationInput {
                    title: "Conv".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conv");
        let task = TaskService::new()
            .create(
                &db,
                CreateTaskInput {
                    objective: "Running".into(),
                    project_id: None,
                    conversation_id: Some(conv.id.clone()),
                    mode: Some("agent".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .expect("task");
        TaskService::new()
            .update_state(&db, &task.id, "running")
            .expect("running");
        let err = TaskResolver::new()
            .resolve_for_resume(&db, &task.id, &conv.id, false)
            .expect_err("active");
        assert!(err.to_string().contains("encore en cours"));
    }

    #[test]
    fn same_conversation_resume_omits_source_warm_label() {
        let db = test_db();
        let conv = ConversationService::new()
            .create(
                &db,
                CreateConversationInput {
                    title: "Same".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conv");
        let task = TaskService::new()
            .create(
                &db,
                CreateTaskInput {
                    objective: "Continue".into(),
                    project_id: None,
                    conversation_id: Some(conv.id.clone()),
                    mode: Some("agent".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .expect("task");
        TaskService::new()
            .update_state(&db, &task.id, "failed")
            .expect("state");
        let resolved = TaskResolver::new()
            .resolve_for_resume(&db, &task.id, &conv.id, false)
            .expect("resolve");
        assert!(!resolved.cross_conversation);
        assert!(!resolved
            .continuation_block
            .contains("source_conversation_warm_summary"));
    }
}
