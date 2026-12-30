//! AgentStateStore — SQLite persistence for harness AgentState (Phase B).
//!
//! Dual-write only: messages/tasks remain the live chat path. This store builds
//! the durable task-centric state that later phases (ContextBuilder, GoalEvaluator,
//! TaskResolver) will read without depending on Agno or Bob Shell internals.

use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::agent_state::{
    AgentState, AgentStateArtifactRef, AgentStateCheckpoint, AgentStateContext,
    AgentStateExecution, AgentStateGoal, AgentStateIdentity, AgentStateObservations,
    AgentStatePermissions, AgentStatePlan, BeginAgentStateInput,
};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use uuid::Uuid;

pub struct AgentStateStore;

impl AgentStateStore {
    pub fn new() -> Self {
        Self
    }

    /// Create or refresh AgentState when a Task run starts (dual-write).
    pub fn begin_run(&self, db: &Database, input: BeginAgentStateInput) -> AppResult<AgentState> {
        let now = Utc::now().to_rfc3339();
        if let Some(mut existing) = self.get_by_task_id(db, &input.task_id)? {
            existing.identity.run_id = input.run_id.clone();
            if let Some(conversation_id) = input.conversation_id.clone() {
                existing.identity.conversation_id = Some(conversation_id);
            }
            if existing.identity.workspace_id.is_none() {
                existing.identity.workspace_id = input.workspace_id.clone();
            }
            if existing.goal.objective.trim().is_empty() {
                existing.goal.objective = input.objective.clone();
            }
            existing.execution.status = "running".into();
            existing.execution.iteration = existing.execution.iteration.saturating_add(1);
            existing.execution.current_runtime = Some(input.current_runtime.clone());
            existing.execution.current_model_provider = Some(input.current_model_provider.clone());
            existing.updated_at = now;
            self.persist(db, &existing)?;
            let _ = self.checkpoint(db, &existing.id(), "run_begin");
            return Ok(existing);
        }

        let state = AgentState {
            identity: AgentStateIdentity {
                id: format!("as_{}", Uuid::new_v4()),
                workspace_id: input.workspace_id,
                task_id: input.task_id,
                conversation_id: input.conversation_id,
                run_id: input.run_id,
            },
            goal: AgentStateGoal {
                objective: input.objective,
                constraints: Vec::new(),
                success_criteria: Vec::new(),
            },
            execution: AgentStateExecution {
                status: "running".into(),
                current_step: None,
                iteration: 1,
                current_runtime: Some(input.current_runtime),
                current_model_provider: Some(input.current_model_provider),
            },
            plan: AgentStatePlan::default(),
            observations: AgentStateObservations::default(),
            artifacts: Vec::new(),
            context: AgentStateContext::default(),
            permissions: AgentStatePermissions::default(),
            created_at: now.clone(),
            updated_at: now,
        };
        self.persist(db, &state)?;
        let _ = self.checkpoint(db, &state.identity.id, "run_begin");
        Ok(state)
    }

    /// Mark AgentState finished after a session completes (dual-write).
    pub fn finish_run(
        &self,
        db: &Database,
        task_id: &str,
        status: &str,
        error: Option<&str>,
        observation: Option<&str>,
    ) -> AppResult<Option<AgentState>> {
        let Some(mut state) = self.get_by_task_id(db, task_id)? else {
            return Ok(None);
        };
        state.execution.status = status.to_string();
        if let Some(error) = error.filter(|value| !value.trim().is_empty()) {
            push_capped(&mut state.observations.errors, error, 12);
        }
        if let Some(observation) = observation.filter(|value| !value.trim().is_empty()) {
            let clipped: String = observation.chars().take(400).collect();
            push_capped(&mut state.observations.recent_observations, &clipped, 16);
        }
        state.updated_at = Utc::now().to_rfc3339();
        self.persist(db, &state)?;
        let _ = self.checkpoint(db, &state.identity.id, &format!("run_{status}"));
        Ok(Some(state))
    }

    /// Persist GoalEvaluator verdict + structured plan onto AgentState (Phase D).
    pub fn apply_goal_evaluation(
        &self,
        db: &Database,
        task_id: &str,
        evaluation: &crate::services::goal_evaluator::GoalEvaluation,
        plan_steps: &[crate::services::goal_evaluator::GoalPlanStep],
    ) -> AppResult<Option<AgentState>> {
        let Some(mut state) = self.get_by_task_id(db, task_id)? else {
            return Ok(None);
        };
        state.execution.status = evaluation.verdict.agent_status().to_string();
        state.execution.current_step = evaluation
            .pending_steps
            .first()
            .cloned()
            .or_else(|| evaluation.completed_steps.last().cloned());
        state.plan.steps = plan_steps.iter().map(|step| step.content.clone()).collect();
        state.plan.completed_steps = evaluation.completed_steps.clone();
        state.plan.pending_steps = evaluation.pending_steps.clone();
        state.plan.blocked_steps = evaluation.blocked_steps.clone();
        push_capped(
            &mut state.observations.recent_observations,
            &format!(
                "GoalEvaluator:{} — {}",
                evaluation.verdict.as_str(),
                evaluation.reason
            ),
            16,
        );
        if matches!(
            evaluation.verdict,
            crate::services::goal_evaluator::GoalVerdict::Failed
        ) {
            push_capped(&mut state.observations.errors, &evaluation.reason, 12);
        }
        if !evaluation.pending_steps.is_empty() {
            state.context.unresolved_issues = evaluation.pending_steps.clone();
        }
        state.updated_at = Utc::now().to_rfc3339();
        self.persist(db, &state)?;
        let _ = self.checkpoint(
            db,
            &state.identity.id,
            &format!("goal_{}", evaluation.verdict.as_str()),
        );
        Ok(Some(state))
    }

    /// Phase E: move AgentState's conversation view pointer after cross-conversation resume.
    pub fn reattach_conversation(
        &self,
        db: &Database,
        task_id: &str,
        conversation_id: &str,
    ) -> AppResult<Option<AgentState>> {
        let Some(mut state) = self.get_by_task_id(db, task_id)? else {
            return Ok(None);
        };
        if state.identity.conversation_id.as_deref() == Some(conversation_id) {
            return Ok(Some(state));
        }
        state.identity.conversation_id = Some(conversation_id.to_string());
        state.updated_at = Utc::now().to_rfc3339();
        self.persist(db, &state)?;
        let _ = self.checkpoint(db, &state.identity.id, "reattach_conversation");
        Ok(Some(state))
    }

    pub fn get_by_task_id(&self, db: &Database, task_id: &str) -> AppResult<Option<AgentState>> {
        let conn = db.connection();
        let row = conn
            .query_row(
                "SELECT id, workspace_id, task_id, conversation_id, run_id,
                        objective, constraints_json, success_criteria_json,
                        status, current_step, iteration, current_runtime, current_model_provider,
                        plan_json, observations_json, artifacts_json, context_json, permissions_json,
                        created_at, updated_at
                 FROM agent_states WHERE task_id = ?1",
                params![task_id],
                |row| {
                    Ok(RawAgentStateRow {
                        id: row.get(0)?,
                        workspace_id: row.get(1)?,
                        task_id: row.get(2)?,
                        conversation_id: row.get(3)?,
                        run_id: row.get(4)?,
                        objective: row.get(5)?,
                        constraints_json: row.get(6)?,
                        success_criteria_json: row.get(7)?,
                        status: row.get(8)?,
                        current_step: row.get(9)?,
                        iteration: row.get(10)?,
                        current_runtime: row.get(11)?,
                        current_model_provider: row.get(12)?,
                        plan_json: row.get(13)?,
                        observations_json: row.get(14)?,
                        artifacts_json: row.get(15)?,
                        context_json: row.get(16)?,
                        permissions_json: row.get(17)?,
                        created_at: row.get(18)?,
                        updated_at: row.get(19)?,
                    })
                },
            )
            .optional()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_state))
    }

    pub fn get_by_id(&self, db: &Database, id: &str) -> AppResult<Option<AgentState>> {
        let conn = db.connection();
        let row = conn
            .query_row(
                "SELECT id, workspace_id, task_id, conversation_id, run_id,
                        objective, constraints_json, success_criteria_json,
                        status, current_step, iteration, current_runtime, current_model_provider,
                        plan_json, observations_json, artifacts_json, context_json, permissions_json,
                        created_at, updated_at
                 FROM agent_states WHERE id = ?1",
                params![id],
                |row| {
                    Ok(RawAgentStateRow {
                        id: row.get(0)?,
                        workspace_id: row.get(1)?,
                        task_id: row.get(2)?,
                        conversation_id: row.get(3)?,
                        run_id: row.get(4)?,
                        objective: row.get(5)?,
                        constraints_json: row.get(6)?,
                        success_criteria_json: row.get(7)?,
                        status: row.get(8)?,
                        current_step: row.get(9)?,
                        iteration: row.get(10)?,
                        current_runtime: row.get(11)?,
                        current_model_provider: row.get(12)?,
                        plan_json: row.get(13)?,
                        observations_json: row.get(14)?,
                        artifacts_json: row.get(15)?,
                        context_json: row.get(16)?,
                        permissions_json: row.get(17)?,
                        created_at: row.get(18)?,
                        updated_at: row.get(19)?,
                    })
                },
            )
            .optional()
            .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(row.map(row_to_state))
    }

    pub fn checkpoint(
        &self,
        db: &Database,
        agent_state_id: &str,
        reason: &str,
    ) -> AppResult<AgentStateCheckpoint> {
        let Some(state) = self.get_by_id(db, agent_state_id)? else {
            return Err(AppError::NotFound(
                "AgentState introuvable pour checkpoint".into(),
            ));
        };
        let now = Utc::now().to_rfc3339();
        let conn = db.connection();
        let next_seq: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(sequence), 0) + 1 FROM agent_state_checkpoints WHERE agent_state_id = ?1",
                params![agent_state_id],
                |row| row.get(0),
            )
            .unwrap_or(1);
        let checkpoint = AgentStateCheckpoint {
            id: format!("asc_{}", Uuid::new_v4()),
            agent_state_id: agent_state_id.to_string(),
            sequence: next_seq,
            reason: reason.to_string(),
            state_json: serde_json::to_string(&state)
                .map_err(|e| AppError::Database(e.to_string()))?,
            created_at: now,
        };
        conn.execute(
            "INSERT INTO agent_state_checkpoints (id, agent_state_id, sequence, reason, state_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                checkpoint.id,
                checkpoint.agent_state_id,
                checkpoint.sequence,
                checkpoint.reason,
                checkpoint.state_json,
                checkpoint.created_at,
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(checkpoint)
    }

    #[cfg(test)]
    pub fn latest_checkpoint(
        &self,
        db: &Database,
        agent_state_id: &str,
    ) -> AppResult<Option<AgentStateCheckpoint>> {
        let conn = db.connection();
        conn.query_row(
            "SELECT id, agent_state_id, sequence, reason, state_json, created_at
             FROM agent_state_checkpoints
             WHERE agent_state_id = ?1
             ORDER BY sequence DESC LIMIT 1",
            params![agent_state_id],
            |row| {
                Ok(AgentStateCheckpoint {
                    id: row.get(0)?,
                    agent_state_id: row.get(1)?,
                    sequence: row.get(2)?,
                    reason: row.get(3)?,
                    state_json: row.get(4)?,
                    created_at: row.get(5)?,
                })
            },
        )
        .optional()
        .map_err(|e| AppError::Database(e.to_string()))
    }

    fn persist(&self, db: &Database, state: &AgentState) -> AppResult<()> {
        let conn = db.connection();
        let constraints = serde_json::to_string(&state.goal.constraints)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let success_criteria = serde_json::to_string(&state.goal.success_criteria)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let plan =
            serde_json::to_string(&state.plan).map_err(|e| AppError::Database(e.to_string()))?;
        let observations = serde_json::to_string(&state.observations)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let artifacts = serde_json::to_string(&state.artifacts)
            .map_err(|e| AppError::Database(e.to_string()))?;
        let context =
            serde_json::to_string(&state.context).map_err(|e| AppError::Database(e.to_string()))?;
        let permissions = serde_json::to_string(&state.permissions)
            .map_err(|e| AppError::Database(e.to_string()))?;

        conn.execute(
            "INSERT INTO agent_states (
                id, workspace_id, task_id, conversation_id, run_id,
                objective, constraints_json, success_criteria_json,
                status, current_step, iteration, current_runtime, current_model_provider,
                plan_json, observations_json, artifacts_json, context_json, permissions_json,
                created_at, updated_at
             ) VALUES (
                ?1, ?2, ?3, ?4, ?5,
                ?6, ?7, ?8,
                ?9, ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17, ?18,
                ?19, ?20
             )
             ON CONFLICT(task_id) DO UPDATE SET
                workspace_id=excluded.workspace_id,
                conversation_id=excluded.conversation_id,
                run_id=excluded.run_id,
                objective=excluded.objective,
                constraints_json=excluded.constraints_json,
                success_criteria_json=excluded.success_criteria_json,
                status=excluded.status,
                current_step=excluded.current_step,
                iteration=excluded.iteration,
                current_runtime=excluded.current_runtime,
                current_model_provider=excluded.current_model_provider,
                plan_json=excluded.plan_json,
                observations_json=excluded.observations_json,
                artifacts_json=excluded.artifacts_json,
                context_json=excluded.context_json,
                permissions_json=excluded.permissions_json,
                updated_at=excluded.updated_at",
            params![
                state.identity.id,
                state.identity.workspace_id,
                state.identity.task_id,
                state.identity.conversation_id,
                state.identity.run_id,
                state.goal.objective,
                constraints,
                success_criteria,
                state.execution.status,
                state.execution.current_step,
                state.execution.iteration,
                state.execution.current_runtime,
                state.execution.current_model_provider,
                plan,
                observations,
                artifacts,
                context,
                permissions,
                state.created_at,
                state.updated_at,
            ],
        )
        .map_err(|e| AppError::Database(e.to_string()))?;
        Ok(())
    }
}

impl AgentState {
    pub fn id(&self) -> String {
        self.identity.id.clone()
    }
}

struct RawAgentStateRow {
    id: String,
    workspace_id: Option<String>,
    task_id: String,
    conversation_id: Option<String>,
    run_id: Option<String>,
    objective: String,
    constraints_json: String,
    success_criteria_json: String,
    status: String,
    current_step: Option<String>,
    iteration: i64,
    current_runtime: Option<String>,
    current_model_provider: Option<String>,
    plan_json: String,
    observations_json: String,
    artifacts_json: String,
    context_json: String,
    permissions_json: String,
    created_at: String,
    updated_at: String,
}

fn row_to_state(row: RawAgentStateRow) -> AgentState {
    AgentState {
        identity: AgentStateIdentity {
            id: row.id,
            workspace_id: row.workspace_id,
            task_id: row.task_id,
            conversation_id: row.conversation_id,
            run_id: row.run_id,
        },
        goal: AgentStateGoal {
            objective: row.objective,
            constraints: parse_vec(&row.constraints_json),
            success_criteria: parse_vec(&row.success_criteria_json),
        },
        execution: AgentStateExecution {
            status: row.status,
            current_step: row.current_step,
            iteration: row.iteration,
            current_runtime: row.current_runtime,
            current_model_provider: row.current_model_provider,
        },
        plan: serde_json::from_str(&row.plan_json).unwrap_or_default(),
        observations: serde_json::from_str(&row.observations_json).unwrap_or_default(),
        artifacts: serde_json::from_str::<Vec<AgentStateArtifactRef>>(&row.artifacts_json)
            .unwrap_or_default(),
        context: serde_json::from_str(&row.context_json).unwrap_or_default(),
        permissions: serde_json::from_str(&row.permissions_json).unwrap_or_default(),
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

fn parse_vec(raw: &str) -> Vec<String> {
    serde_json::from_str(raw).unwrap_or_default()
}

fn push_capped(target: &mut Vec<String>, value: &str, max: usize) {
    target.push(value.to_string());
    if target.len() > max {
        let drop = target.len() - max;
        target.drain(0..drop);
    }
}

/// Map settings agent_provider + endpoint kind to AgentState execution labels.
pub fn runtime_labels(agent_provider: &str, ica_endpoint_kind: &str) -> (&'static str, String) {
    if crate::services::ica::uses_agno_agent_runtime(agent_provider) {
        let provider = match ica_endpoint_kind.trim().to_ascii_lowercase().as_str() {
            "ollama" => "ollama",
            "custom" => "custom",
            _ => "ica",
        };
        ("agno", provider.to_string())
    } else {
        ("bob_shell", "bob".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;

    fn test_db() -> Database {
        let db = Database::new_in_memory().expect("db");
        db.run_migrations().expect("migrations");
        db
    }

    fn seed_task(db: &Database) -> (String, String) {
        use crate::models::conversation::CreateConversationInput;
        use crate::models::task::CreateTaskInput;
        use crate::services::conversation::ConversationService;
        use crate::services::task::TaskService;

        let conversation = ConversationService::new()
            .create(
                db,
                CreateConversationInput {
                    title: "AgentState test".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conversation");
        let task = TaskService::new()
            .create(
                db,
                CreateTaskInput {
                    objective: "Fix tests".into(),
                    project_id: None,
                    conversation_id: Some(conversation.id.clone()),
                    mode: Some("agent".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .expect("task");
        (task.id, conversation.id)
    }

    #[test]
    fn begin_and_finish_dual_write_persists_compact_state() {
        let db = test_db();
        let (task_id, conversation_id) = seed_task(&db);
        let store = AgentStateStore::new();
        let started = store
            .begin_run(
                &db,
                BeginAgentStateInput {
                    task_id: task_id.clone(),
                    conversation_id: Some(conversation_id.clone()),
                    workspace_id: Some("proj-1".into()),
                    run_id: Some("run-1".into()),
                    objective: "Fix failing tests".into(),
                    current_runtime: "agno".into(),
                    current_model_provider: "ollama".into(),
                },
            )
            .expect("begin");
        assert_eq!(started.execution.status, "running");
        assert_eq!(started.execution.iteration, 1);
        assert_eq!(started.execution.current_runtime.as_deref(), Some("agno"));
        assert_eq!(
            started.execution.current_model_provider.as_deref(),
            Some("ollama")
        );

        let resumed = store
            .begin_run(
                &db,
                BeginAgentStateInput {
                    task_id: task_id.clone(),
                    conversation_id: Some(conversation_id),
                    workspace_id: Some("proj-1".into()),
                    run_id: Some("run-2".into()),
                    objective: "Fix failing tests".into(),
                    current_runtime: "agno".into(),
                    current_model_provider: "ica".into(),
                },
            )
            .expect("resume begin");
        assert_eq!(resumed.identity.id, started.identity.id);
        assert_eq!(resumed.execution.iteration, 2);
        assert_eq!(resumed.identity.run_id.as_deref(), Some("run-2"));
        assert_eq!(
            resumed.execution.current_model_provider.as_deref(),
            Some("ica")
        );

        let finished = store
            .finish_run(&db, &task_id, "completed", None, Some("All tests green."))
            .expect("finish")
            .expect("state");
        assert_eq!(finished.execution.status, "completed");
        assert_eq!(
            finished
                .observations
                .recent_observations
                .last()
                .map(String::as_str),
            Some("All tests green.")
        );
        let checkpoint = store
            .latest_checkpoint(&db, &finished.identity.id)
            .expect("checkpoint")
            .expect("present");
        assert_eq!(checkpoint.reason, "run_completed");
        assert!(checkpoint.sequence >= 2);
    }

    #[test]
    fn runtime_labels_separate_agno_endpoints_from_bob_shell() {
        assert_eq!(runtime_labels("ica", "ollama"), ("agno", "ollama".into()));
        assert_eq!(runtime_labels("ica", "custom"), ("agno", "custom".into()));
        assert_eq!(runtime_labels("ica", "ica"), ("agno", "ica".into()));
        assert_eq!(runtime_labels("bob", "ica"), ("bob_shell", "bob".into()));
    }
}
