use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct MovesSettings {
    pub enabled: bool,
    pub instructions: String,
    pub autonomy: String,
    pub include_tasks: bool,
    pub include_projects: bool,
    pub include_conversations: bool,
    pub include_memory: bool,
    /// Opt-in evidence from configured MCP servers and OAuth integrations.
    #[serde(default = "default_include_integrations")]
    pub include_integrations: bool,
    pub project_ids: Vec<String>,
    pub daily_evaluation_limit: u32,
    pub daily_move_limit: u32,
    /// Soft tips (MCP / project / integration nudges without blockers): 1–2 / day.
    #[serde(default = "default_tip_daily_limit")]
    pub tip_daily_limit: u32,
    pub minimum_confidence: f64,
    pub quiet_hours_enabled: bool,
    pub quiet_start_hour: u32,
    pub quiet_end_hour: u32,
    pub timezone: String,
    pub notifications: bool,
    pub reminders_enabled: bool,
    pub approval_reminder_minutes: u32,
    pub blocker_reminder_minutes: u32,
    pub reminder_daily_limit: u32,
    pub project_ideas_enabled: bool,
    /// Client readiness flag only — no hosted always-on cloud in this build.
    #[serde(default)]
    pub cloud_always_on_opt_in: bool,
    /// Standing job-offer watch (final-client careers; ESN/SSII excluded).
    /// Soft-enabled from conversation history when master proactivity turns on
    /// and career intent is detected — not a mandatory per-watch setup gate.
    #[serde(default)]
    pub job_watch_enabled: bool,
    /// Optimistic concurrency token; callers must save the revision they loaded.
    pub revision: u64,
}

fn default_include_integrations() -> bool {
    true
}

fn default_tip_daily_limit() -> u32 {
    2
}

impl Default for MovesSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            instructions: String::new(),
            autonomy: "suggest".into(),
            include_tasks: true,
            include_projects: true,
            include_conversations: true,
            include_memory: false,
            include_integrations: true,
            project_ids: vec![],
            daily_evaluation_limit: 8,
            daily_move_limit: 6,
            tip_daily_limit: 2,
            minimum_confidence: 0.75,
            quiet_hours_enabled: true,
            quiet_start_hour: 22,
            quiet_end_hour: 8,
            timezone: "UTC".into(),
            notifications: true,
            reminders_enabled: true,
            approval_reminder_minutes: 15,
            blocker_reminder_minutes: 60,
            reminder_daily_limit: 4,
            project_ideas_enabled: true,
            cloud_always_on_opt_in: false,
            job_watch_enabled: false,
            revision: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveGoalInput {
    pub title: String,
    pub instruction: String,
    pub project_id: Option<String>,
    pub enabled: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveGoal {
    pub id: String,
    #[serde(flatten)]
    pub input: MoveGoalInput,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveSource {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub project_id: Option<String>,
    pub conversation_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub why_now: String,
    pub kind: String,
    pub priority: String,
    pub confidence: f64,
    pub action_prompt: String,
    /// Explicit chat jobs choose their work scope; legacy proposals keep None.
    #[serde(default)]
    pub execution_mode: Option<String>,
    #[serde(default)]
    pub owner_agent_id: Option<String>,
    #[serde(default)]
    pub source_quote: Option<String>,
    pub goal_id: Option<String>,
    pub project_id: Option<String>,
    pub sources: Vec<MoveSource>,
    /// Native evidence at proposal creation, independent of its presentation as
    /// a task or an attention item. Never recompute a previous move's version.
    #[serde(default)]
    pub evidence_keys: Vec<String>,
    /// A named subject is independent of a connected Bob Work project.
    #[serde(default)]
    pub scope_label: Option<String>,
    pub state: String,
    pub feedback: Option<String>,
    pub snoozed_until: Option<String>,
    pub conversation_id: Option<String>,
    pub task_id: Option<String>,
    pub result: Option<String>,
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveEvaluation {
    pub id: String,
    pub state: String,
    pub reason: String,
    pub created_at: String,
    pub ended_at: Option<String>,
    pub produced: u32,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MovesTelemetryDay {
    pub day: String,
    pub quiet_evaluations: u32,
    pub proposals: u32,
    pub tips: u32,
    pub digests: u32,
    pub silences: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovesSnapshot {
    pub settings: MovesSettings,
    pub goals: Vec<MoveGoal>,
    pub moves: Vec<Move>,
    pub evaluations: Vec<MoveEvaluation>,
    pub evaluations_today: u32,
    pub moves_today: u32,
    pub quiet_now: bool,
    pub local_runtime: bool,
    /// Always false in-repo: Dot runs only while Bob Work is open on this Mac.
    pub cloud_always_on_available: bool,
    #[serde(default)]
    pub telemetry_today: MovesTelemetryDay,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Discovery {
    pub moves: Vec<Proposal>,
    #[serde(default = "default_revisit")]
    pub revisit_minutes: u32,
}

fn default_revisit() -> u32 {
    180
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Proposal {
    pub title: String,
    pub summary: String,
    pub why_now: String,
    pub kind: String,
    pub priority: String,
    pub confidence: f64,
    pub action_prompt: String,
    pub source_ids: Vec<String>,
    pub goal_id: Option<String>,
    #[serde(default)]
    pub source_quote: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ContextSnapshot {
    pub sources: Vec<MoveSource>,
    pub goals: Vec<MoveGoal>,
    pub recent_moves: Vec<serde_json::Value>,
    pub fingerprint: String,
}
