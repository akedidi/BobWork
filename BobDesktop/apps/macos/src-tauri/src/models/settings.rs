use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub default_mode: String,
    pub sidebar_width: i64,
    pub inspector_width: i64,
    pub sidebar_visible: bool,
    pub inspector_visible: bool,
    pub font_size: i64,
    pub reduced_motion: bool,
    pub permission_policy: String,
    pub launch_at_login: bool,
    pub menu_bar_enabled: bool,
    pub global_hotkey: Option<String>,
    pub global_instructions: String,
    pub max_cost: f64,
    pub mcp_enabled: bool,
    pub subagents_enabled: bool,
    pub web_enabled: bool,
    pub notifications_enabled: bool,
    pub notify_task_complete: bool,
    pub voice_on_device: bool,
    pub retain_audio_recordings: bool,
    pub task_retention_days: i64,
    pub telemetry_enabled: bool,
    pub computer_use_enabled: bool,
    pub chrome_control_enabled: bool,
    /// Confine bob run to the connected workspace via Seatbelt (Computer Use
    /// forced off; Chrome/subagents follow settings via host bridge). `--trust`
    /// is passed so skill/plugin writes under host `~/.bob/skills` are not
    /// soft-blocked; other host paths stay denied by the OS sandbox.
    pub sandbox_mode: bool,
    #[serde(default = "default_bob_sandbox_engine")]
    pub bob_sandbox_engine: String,
    /// When true, Bob Work may retrieve short excerpts from other conversations
    /// (same project when applicable) to enrich the prompt.
    pub cross_conversation_context: bool,
    /// Native, user-controlled memories recalled across sessions.
    #[serde(default)]
    pub persistent_memory_enabled: bool,
    /// Storage/recall backend. `local` is built in; adapters may be added later.
    #[serde(default = "default_persistent_memory_engine")]
    pub persistent_memory_engine: String,
    /// Expose the authenticated mobile-control API through a Cloudflare Quick Tunnel.
    #[serde(default)]
    pub remote_control_enabled: bool,
    /// Publish only explicitly selected local MCP tools through the outbound tunnel.
    #[serde(default)]
    pub mcp_gateway_enabled: bool,
    #[serde(default)]
    pub mcp_gateway_tools: Vec<String>,
    /// Run Bob's native context condensation before a turn when usage is high.
    #[serde(default = "default_auto_condense_enabled")]
    pub auto_condense_enabled: bool,
    /// Trigger native /condense when context usage reaches this ratio (0–1).
    /// Phase C: safety-net ratio after ContextBuilder budgets (default 0.85).
    #[serde(default = "default_auto_condense_threshold")]
    pub auto_condense_threshold: f64,
    /// ContextBuilder Hot Context budget (tokens).
    #[serde(default = "default_context_hot_budget_tokens")]
    pub context_hot_budget_tokens: u64,
    /// ContextBuilder Warm Memory budget (tokens).
    #[serde(default = "default_context_memory_budget_tokens")]
    pub context_memory_budget_tokens: u64,
    /// ContextBuilder AgentState projection budget (tokens).
    #[serde(default = "default_context_agent_state_budget_tokens")]
    pub context_agent_state_budget_tokens: u64,
    /// Tokens reserved for completion / upcoming tool turns.
    #[serde(default = "default_context_reserve_completion_tokens")]
    pub context_reserve_completion_tokens: u64,
    /// User-controlled location capture for nearby searches and route origins.
    #[serde(default)]
    pub location_enabled: bool,
    #[serde(default)]
    pub current_latitude: Option<f64>,
    #[serde(default)]
    pub current_longitude: Option<f64>,
    #[serde(default)]
    pub current_location_updated_at: Option<String>,
    /// `bob` (Bob Shell) or `ica` (IBM Consulting Advantage LLM agent).
    #[serde(default = "default_agent_provider")]
    pub agent_provider: String,
    #[serde(default = "default_ica_api_url")]
    pub ica_api_url: String,
    /// Inference endpoint family. Historical `ica_*` field names remain on
    /// disk and over IPC for backward compatibility.
    #[serde(default = "default_ica_endpoint_kind")]
    pub ica_endpoint_kind: String,
    #[serde(default)]
    pub ica_profiles: std::collections::BTreeMap<String, InferenceProfile>,
    #[serde(default)]
    pub ica_default_model: String,
    #[serde(default = "default_ica_reasoning_effort")]
    pub ica_reasoning_effort: String,
    #[serde(default)]
    pub ica_known_models: Vec<String>,
    /// Base URL that last passed a live ICA prediction test.
    #[serde(default)]
    pub ica_verified_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InferenceProfile {
    pub api_url: String,
    pub default_model: String,
    pub reasoning_effort: String,
    pub known_models: Vec<String>,
    pub verified_url: String,
}

impl AppSettings {
    pub fn active_inference_profile(&self) -> InferenceProfile {
        InferenceProfile {
            api_url: self.ica_api_url.clone(),
            default_model: self.ica_default_model.clone(),
            reasoning_effort: self.ica_reasoning_effort.clone(),
            known_models: self.ica_known_models.clone(),
            verified_url: self.ica_verified_url.clone(),
        }
    }

    pub fn inference_profile(&self, kind: &str) -> InferenceProfile {
        if kind == self.ica_endpoint_kind {
            return self.active_inference_profile();
        }
        self.ica_profiles
            .get(kind)
            .cloned()
            .unwrap_or_else(|| InferenceProfile {
                api_url: match kind {
                    "ollama" => "http://127.0.0.1:11434/v1".into(),
                    "custom" => String::new(),
                    _ => crate::services::ica::DEFAULT_ICA_API_URL.into(),
                },
                reasoning_effort: "medium".into(),
                ..Default::default()
            })
    }

    pub fn select_inference_profile(&mut self, kind: &str) {
        let profile = self.inference_profile(kind);
        self.ica_endpoint_kind = kind.into();
        self.ica_api_url = profile.api_url;
        self.ica_default_model = profile.default_model;
        self.ica_reasoning_effort = profile.reasoning_effort;
        self.ica_known_models = profile.known_models;
        self.ica_verified_url = profile.verified_url;
    }
}

fn default_auto_condense_enabled() -> bool {
    true
}

fn default_bob_sandbox_engine() -> String { "macos".into() }

fn default_persistent_memory_engine() -> String {
    "local".to_string()
}

fn default_auto_condense_threshold() -> f64 {
    0.85
}

fn default_context_hot_budget_tokens() -> u64 {
    crate::services::context_builder::DEFAULT_HOT_BUDGET_TOKENS
}

fn default_context_memory_budget_tokens() -> u64 {
    crate::services::context_builder::DEFAULT_MEMORY_BUDGET_TOKENS
}

fn default_context_agent_state_budget_tokens() -> u64 {
    crate::services::context_builder::DEFAULT_AGENT_STATE_BUDGET_TOKENS
}

fn default_context_reserve_completion_tokens() -> u64 {
    crate::services::context_builder::DEFAULT_RESERVE_COMPLETION_TOKENS
}

fn default_agent_provider() -> String {
    "bob".to_string()
}

fn default_ica_api_url() -> String {
    crate::services::ica::DEFAULT_ICA_API_URL.to_string()
}

fn default_ica_endpoint_kind() -> String {
    "ica".to_string()
}

fn default_ica_reasoning_effort() -> String {
    "medium".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "system".to_string(),
            language: "auto".to_string(),
            default_mode: "agent".to_string(),
            sidebar_width: 260,
            inspector_width: 340,
            sidebar_visible: true,
            inspector_visible: true,
            font_size: 15,
            reduced_motion: false,
            permission_policy: "ask_for_important".to_string(),
            launch_at_login: false,
            menu_bar_enabled: true,
            global_hotkey: None,
            global_instructions: String::new(),
            max_cost: 0.0,
            mcp_enabled: true,
            subagents_enabled: true,
            web_enabled: true,
            notifications_enabled: true,
            notify_task_complete: true,
            voice_on_device: true,
            retain_audio_recordings: true,
            task_retention_days: 30,
            telemetry_enabled: false,
            computer_use_enabled: false,
            chrome_control_enabled: false,
            sandbox_mode: false,
            bob_sandbox_engine: default_bob_sandbox_engine(),
            cross_conversation_context: false,
            persistent_memory_enabled: false,
            persistent_memory_engine: "local".to_string(),
            remote_control_enabled: false,
            mcp_gateway_enabled: false,
            mcp_gateway_tools: Vec::new(),
            auto_condense_enabled: true,
            auto_condense_threshold: 0.85,
            context_hot_budget_tokens: default_context_hot_budget_tokens(),
            context_memory_budget_tokens: default_context_memory_budget_tokens(),
            context_agent_state_budget_tokens: default_context_agent_state_budget_tokens(),
            context_reserve_completion_tokens: default_context_reserve_completion_tokens(),
            location_enabled: false,
            current_latitude: None,
            current_longitude: None,
            current_location_updated_at: None,
            agent_provider: default_agent_provider(),
            ica_api_url: default_ica_api_url(),
            ica_endpoint_kind: default_ica_endpoint_kind(),
            ica_profiles: Default::default(),
            ica_default_model: String::new(),
            ica_reasoning_effort: default_ica_reasoning_effort(),
            ica_known_models: Vec::new(),
            ica_verified_url: String::new(),
        }
    }
}
