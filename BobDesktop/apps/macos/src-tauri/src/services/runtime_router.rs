//! RuntimeRouter (Phase F) — select Bob Shell vs Agno and checkpoint before switch.
//!
//! The harness owns AgentState. Runtimes only reason/act/observe. Switching
//! provider mid-task must snapshot AgentState first so either runtime can
//! resume from the same durable state (no BobState ↔ AgnoState sync).

use crate::db::Database;
use crate::error::AppResult;
use crate::models::agent_state::AgentState;
use crate::services::agent_state::{runtime_labels, AgentStateStore};
use crate::services::agent_state_contracts::agent_runtime_for_provider;

/// Harness-level agent runtime (not the model endpoint).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentRuntimeKind {
    BobShell,
    Agno,
}

impl AgentRuntimeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BobShell => "bob_shell",
            Self::Agno => "agno",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label.trim().to_ascii_lowercase().as_str() {
            "bob_shell" | "bob" => Some(Self::BobShell),
            "agno" | "ica" => Some(Self::Agno),
            _ => None,
        }
    }

    pub fn uses_shell_resume(self) -> bool {
        matches!(self, Self::BobShell)
    }

    pub fn agent_provider_flag(self) -> &'static str {
        match self {
            Self::BobShell => "bob",
            Self::Agno => "ica",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RuntimeSelection {
    pub runtime: AgentRuntimeKind,
    pub model_provider: String,
    pub switched: bool,
    pub previous_runtime: Option<String>,
    #[cfg(test)]
    pub checkpoint_id: Option<String>,
}

pub struct RuntimeRouter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkMode {
    Ask,
    Plan,
    Orchestrator,
}

impl WorkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Plan => "plan",
            Self::Orchestrator => "orchestrator",
        }
    }
}

/// Select a work mode from the requested outcome. Capabilities and permissions
/// are deliberately excluded: using several skills or MCP servers does not by
/// itself require orchestration.
pub fn route_work_mode(selected_mode: &str, prompt: &str) -> WorkMode {
    match selected_mode.trim().to_ascii_lowercase().as_str() {
        "ask" | "quick_chat" => return WorkMode::Ask,
        "plan" | "planning" => return WorkMode::Plan,
        "orchestrator" | "agent" | "code" => return WorkMode::Orchestrator,
        "auto" | "" => {}
        _ => return WorkMode::Orchestrator,
    }

    let text = prompt.to_lowercase();
    let coordinates_work = [
        "en parallèle",
        "en parallele",
        "in parallel",
        "parallelize",
        "parallelise",
        "plusieurs agents",
        "multiple agents",
        "subagents",
        "sub-agents",
        "sous-agents",
        "coordonne",
        "coordinate",
        "workstreams",
        "chantiers indépendants",
        "frontend, backend",
        "front-end, back-end",
        "frontend et backend",
        "frontend and backend",
    ]
    .iter()
    .any(|marker| text.contains(marker));
    let changes_something = [
        "corrige",
        "répare",
        "repare",
        "modifie",
        "mets à jour",
        "met à jour",
        "ajoute",
        "supprime",
        "crée",
        "cree",
        "implémente",
        "implemente",
        "déploie",
        "deploie",
        "fix ",
        "update ",
        "modify ",
        "edit ",
        "add ",
        "remove ",
        "delete ",
        "create ",
        "implement ",
        "deploy ",
        "write ",
        "refactor ",
        "build ",
    ]
    .iter()
    .any(|marker| text.contains(marker));
    let asks_for_answer = [
        "explique",
        "analyse",
        "compare",
        "résume",
        "resume",
        "recherche",
        "cherche",
        "inspecte",
        "lis ",
        "audit",
        "diagnostique",
        "qu'est-ce",
        "comment ",
        "pourquoi ",
        "explain",
        "analyze",
        "analyse",
        "compare",
        "summarize",
        "research",
        "find ",
        "inspect",
        "review",
        "what ",
        "why ",
        "how ",
        "?",
    ]
    .iter()
    .any(|marker| text.contains(marker));
    let asks_for_plan = [
        "plan ",
        "planifier",
        "planification",
        "planning",
        "roadmap",
        "feuille de route",
        "design ",
        "concevoir",
        "conçois",
        "strategie",
        "stratégie",
    ]
    .iter()
    .any(|marker| text.contains(marker));
    if asks_for_plan {
        WorkMode::Plan
    } else if coordinates_work {
        WorkMode::Orchestrator
    } else if asks_for_answer && !changes_something {
        WorkMode::Ask
    } else {
        WorkMode::Orchestrator
    }
}

/// Explicit capability-pack agents and teams require Agno's native Agent/Team
/// runtime. Skills, workflows and ordinary mentions do not change runtimes.
pub fn agent_provider_for_prompt<'a>(configured_provider: &'a str, _prompt: &str) -> &'a str {
    // Pack agents are supported by both runtimes. The Composer's selected
    // runtime is authoritative: Bob Shell delegates with spawn_subagent while
    // Agno materializes named Agent/Team members.
    configured_provider
}

impl RuntimeRouter {
    pub fn new() -> Self {
        Self
    }

    /// Map Composer / settings `agent_provider` to harness runtime.
    pub fn resolve(agent_provider: &str) -> AgentRuntimeKind {
        match agent_runtime_for_provider(agent_provider) {
            "agno" => AgentRuntimeKind::Agno,
            _ => AgentRuntimeKind::BobShell,
        }
    }

    pub fn resolve_with_model(
        agent_provider: &str,
        ica_endpoint_kind: &str,
    ) -> (AgentRuntimeKind, String) {
        let (runtime_label, model) = runtime_labels(agent_provider, ica_endpoint_kind);
        let runtime = AgentRuntimeKind::from_label(runtime_label)
            .unwrap_or_else(|| Self::resolve(agent_provider));
        (runtime, model)
    }

    /// Before launching a run: if AgentState already has a different runtime,
    /// checkpoint and record the switch so resume stays durable.
    pub fn prepare_run(
        &self,
        db: &Database,
        task_id: &str,
        agent_provider: &str,
        ica_endpoint_kind: &str,
    ) -> AppResult<RuntimeSelection> {
        let (runtime, model_provider) = Self::resolve_with_model(agent_provider, ica_endpoint_kind);
        let store = AgentStateStore::new();
        let existing = store.get_by_task_id(db, task_id)?;

        let previous_runtime = existing
            .as_ref()
            .and_then(|state| state.execution.current_runtime.clone());
        let switched = previous_runtime
            .as_deref()
            .and_then(AgentRuntimeKind::from_label)
            .is_some_and(|prev| prev != runtime);

        #[cfg(test)]
        let mut checkpoint_id = None;
        if switched {
            if let Some(state) = existing.as_ref() {
                let checkpoint = store.checkpoint(
                    db,
                    &state.identity.id,
                    &format!(
                        "runtime_switch_{}_to_{}",
                        previous_runtime.as_deref().unwrap_or("unknown"),
                        runtime.as_str()
                    ),
                )?;
                tracing::info!(
                    task_id = %task_id,
                    from = ?previous_runtime,
                    to = %runtime.as_str(),
                    checkpoint = %checkpoint.id,
                    "RuntimeRouter checkpointed AgentState before runtime switch"
                );
                #[cfg(test)]
                {
                    checkpoint_id = Some(checkpoint.id);
                }
            }
        }

        Ok(RuntimeSelection {
            runtime,
            model_provider,
            switched,
            previous_runtime,
            #[cfg(test)]
            checkpoint_id,
        })
    }

    /// Whether Shell `--resume` is appropriate for this selection.
    pub fn should_use_shell_resume(selection: &RuntimeSelection) -> bool {
        selection.runtime.uses_shell_resume()
    }

    /// Continuation hint when switching runtimes on an existing AgentState.
    pub fn switch_continuation_note(
        selection: &RuntimeSelection,
        state: Option<&AgentState>,
    ) -> Option<String> {
        if !selection.switched {
            return None;
        }
        let mut lines = vec![
            format!(
                "Runtime switch: {} → {} (AgentState checkpointed; do not assume the previous runtime session).",
                selection
                    .previous_runtime
                    .as_deref()
                    .unwrap_or("unknown"),
                selection.runtime.as_str()
            ),
        ];
        if let Some(state) = state {
            if !state.goal.objective.trim().is_empty() {
                lines.push(format!("objective: {}", state.goal.objective.trim()));
            }
            if !state.plan.pending_steps.is_empty() {
                lines.push(format!(
                    "pending_steps: {}",
                    state.plan.pending_steps.join("; ")
                ));
            }
        }
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::agent_state::BeginAgentStateInput;
    use crate::models::conversation::CreateConversationInput;
    use crate::models::task::CreateTaskInput;
    use crate::services::conversation::ConversationService;
    use crate::services::task::TaskService;

    fn test_db() -> Database {
        let db = Database::new_in_memory().expect("db");
        db.run_migrations().expect("migrations");
        db
    }

    fn seed_task(db: &Database) -> String {
        let conversation = ConversationService::new()
            .create(
                db,
                CreateConversationInput {
                    title: "Router".into(),
                    project_id: None,
                    conversation_type: None,
                    business_mode: None,
                    bob_mode: Some("agent".into()),
                },
            )
            .expect("conv");
        TaskService::new()
            .create(
                db,
                CreateTaskInput {
                    objective: "Switch runtimes safely".into(),
                    project_id: None,
                    conversation_id: Some(conversation.id),
                    mode: Some("agent".into()),
                    permission_policy: None,
                    budget: None,
                    max_time: None,
                    schedule_id: None,
                },
            )
            .expect("task")
            .id
    }

    #[test]
    fn explicit_agent_and_team_mentions_keep_the_selected_runtime() {
        assert_eq!(
            agent_provider_for_prompt("bob", "@agent:ecc/architect"),
            "bob"
        );
        assert_eq!(
            agent_provider_for_prompt("ica", "@team:demo/reviewers"),
            "ica"
        );
        assert_eq!(agent_provider_for_prompt("bob", "question simple"), "bob");
    }

    #[test]
    fn resolves_provider_to_runtime_kind() {
        assert_eq!(RuntimeRouter::resolve("bob"), AgentRuntimeKind::BobShell);
        assert_eq!(RuntimeRouter::resolve("ica"), AgentRuntimeKind::Agno);
        assert_eq!(RuntimeRouter::resolve("ICA"), AgentRuntimeKind::Agno);
    }

    #[test]
    fn prepare_run_checkpoints_when_switching_from_bob_shell_to_agno() {
        let db = test_db();
        let task_id = seed_task(&db);
        AgentStateStore::new()
            .begin_run(
                &db,
                BeginAgentStateInput {
                    task_id: task_id.clone(),
                    conversation_id: None,
                    workspace_id: None,
                    run_id: Some("run-bob".into()),
                    objective: "Switch runtimes safely".into(),
                    current_runtime: "bob_shell".into(),
                    current_model_provider: "bob".into(),
                },
            )
            .expect("begin bob");

        let selection = RuntimeRouter::new()
            .prepare_run(&db, &task_id, "ica", "ollama")
            .expect("prepare");
        assert_eq!(selection.runtime, AgentRuntimeKind::Agno);
        assert_eq!(selection.model_provider, "ollama");
        assert!(selection.switched);
        assert_eq!(selection.previous_runtime.as_deref(), Some("bob_shell"));
        assert!(selection.checkpoint_id.is_some());

        let latest = AgentStateStore::new()
            .latest_checkpoint(
                &db,
                &AgentStateStore::new()
                    .get_by_task_id(&db, &task_id)
                    .unwrap()
                    .unwrap()
                    .identity
                    .id,
            )
            .unwrap()
            .unwrap();
        assert!(latest.reason.contains("runtime_switch_bob_shell_to_agno"));
    }

    #[test]
    fn prepare_run_does_not_checkpoint_when_runtime_unchanged() {
        let db = test_db();
        let task_id = seed_task(&db);
        AgentStateStore::new()
            .begin_run(
                &db,
                BeginAgentStateInput {
                    task_id: task_id.clone(),
                    conversation_id: None,
                    workspace_id: None,
                    run_id: Some("run-1".into()),
                    objective: "Stay on Agno".into(),
                    current_runtime: "agno".into(),
                    current_model_provider: "ica".into(),
                },
            )
            .expect("begin");

        let selection = RuntimeRouter::new()
            .prepare_run(&db, &task_id, "ica", "ica")
            .expect("prepare");
        assert!(!selection.switched);
        assert!(selection.checkpoint_id.is_none());
    }

    #[test]
    fn auto_routes_by_outcome_and_coordination_instead_of_capability_count() {
        assert_eq!(
            route_work_mode("auto", "Crée un plan pour refactorer cette API"),
            WorkMode::Plan
        );
        assert_eq!(
            route_work_mode(
                "auto",
                "Planifier les changements frontend et backend en parallèle"
            ),
            WorkMode::Plan
        );
        assert_eq!(
            route_work_mode("plugin_builder", "Crée un plugin"),
            WorkMode::Orchestrator
        );
        assert_eq!(
            route_work_mode("auto", "Utilise GitHub pour m’expliquer ce repository"),
            WorkMode::Ask
        );
        assert_eq!(
            route_work_mode(
                "auto",
                "Utilise PDF et Data Analytics pour comparer ces documents"
            ),
            WorkMode::Ask
        );
        assert_eq!(
            route_work_mode(
                "auto",
                "Analyse cinq services en parallèle et consolide les risques"
            ),
            WorkMode::Orchestrator
        );
        assert_eq!(
            route_work_mode("auto", "Corrige ce bug et lance les tests"),
            WorkMode::Orchestrator
        );
        assert_eq!(
            route_work_mode("auto", "Modifie frontend, backend et DB en parallèle"),
            WorkMode::Orchestrator
        );
    }

    #[test]
    fn explicit_mode_always_wins_over_auto_routing() {
        assert_eq!(
            route_work_mode("ask", "Modifie frontend et backend en parallèle"),
            WorkMode::Ask
        );
        assert_eq!(
            route_work_mode("plan", "Explique ce repository"),
            WorkMode::Plan
        );
        assert_eq!(
            route_work_mode("orchestrator", "Bonjour"),
            WorkMode::Orchestrator
        );
    }
}
