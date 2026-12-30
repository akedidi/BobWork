// ============================================================
// Bob Work - Settings Service
// ============================================================
#![allow(dead_code)]

use crate::db::Database;
use crate::error::AppResult;
use crate::models::settings::AppSettings;
use chrono::Utc;
use rusqlite::params;

pub struct SettingsService;

impl SettingsService {
    pub fn new() -> Self {
        Self
    }

    pub fn get(&self, db: &Database) -> AppResult<AppSettings> {
        let conn = db.conn.lock().unwrap();
        let mut map = std::collections::HashMap::<String, String>::new();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, value) = row?;
            map.insert(key, value);
        }

        let get_val = |key: &str| -> Option<&String> { map.get(key) };
        let ica_endpoint_kind = get_val("ica_endpoint_kind")
            .and_then(|v| serde_json::from_str(v).ok())
            .or_else(|| get_val("ica_endpoint_kind").cloned())
            .map(|value: String| crate::services::ica::normalize_endpoint_kind(&value))
            .unwrap_or_else(|| {
                get_val("ica_api_url")
                    .and_then(|value| serde_json::from_str::<String>(value).ok())
                    .map(|url| crate::services::ica::infer_endpoint_kind(&url))
                    .unwrap_or_else(|| "ica".into())
            });
        let ica_api_url = get_val("ica_api_url")
            .and_then(|v| serde_json::from_str(v).ok())
            .or_else(|| get_val("ica_api_url").cloned())
            .map(|value: String| {
                if ica_endpoint_kind == "custom" && value.trim().is_empty() {
                    String::new()
                } else {
                    crate::services::ica::normalize_base_url(&value)
                }
            })
            .unwrap_or_else(|| crate::services::ica::DEFAULT_ICA_API_URL.to_string());

        Ok(AppSettings {
            theme: get_val("theme")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_else(|| "system".to_string()),
            language: get_val("language")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_else(|| "auto".to_string()),
            default_mode: get_val("default_mode")
                .and_then(|v| serde_json::from_str(v).ok())
                .map(|mode: String| {
                    if mode == "general_work" {
                        "agent".into()
                    } else {
                        mode
                    }
                })
                .unwrap_or_else(|| "agent".to_string()),
            sidebar_width: get_val("sidebar_width")
                .and_then(|v| v.parse().ok())
                .unwrap_or(260),
            inspector_width: get_val("inspector_width")
                .and_then(|v| v.parse().ok())
                .unwrap_or(340),
            sidebar_visible: get_val("sidebar_visible")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            inspector_visible: get_val("inspector_visible")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            font_size: get_val("font_size")
                .and_then(|v| v.parse().ok())
                .unwrap_or(15),
            reduced_motion: get_val("reduced_motion")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            permission_policy: get_val("permission_policy")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_else(|| "ask_for_important".to_string()),
            launch_at_login: get_val("launch_at_login")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            menu_bar_enabled: get_val("menu_bar_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            global_hotkey: get_val("global_hotkey").and_then(|v| serde_json::from_str(v).ok()),
            global_instructions: get_val("global_instructions")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default(),
            max_cost: get_val("max_cost")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0.0),
            mcp_enabled: get_val("mcp_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            subagents_enabled: get_val("subagents_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            web_enabled: get_val("web_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            notifications_enabled: get_val("notifications_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            notify_task_complete: get_val("notify_task_complete")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            voice_on_device: get_val("voice_on_device")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            retain_audio_recordings: get_val("retain_audio_recordings")
                .map(|v| v.as_str() == "true")
                .unwrap_or(true),
            task_retention_days: get_val("task_retention_days")
                .and_then(|v| v.parse().ok())
                .unwrap_or(30),
            telemetry_enabled: get_val("telemetry_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            computer_use_enabled: get_val("computer_use_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            chrome_control_enabled: get_val("chrome_control_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            sandbox_mode: get_val("sandbox_mode")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            bob_sandbox_engine: get_val("bob_sandbox_engine")
                .cloned()
                .filter(|value| value == "native" || value == "macos")
                .unwrap_or_else(|| "macos".into()),
            cross_conversation_context: get_val("cross_conversation_context")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            persistent_memory_enabled: get_val("persistent_memory_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            persistent_memory_engine: get_val("persistent_memory_engine")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_else(|| "local".to_string()),
            remote_control_enabled: get_val("remote_control_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            mcp_gateway_enabled: get_val("mcp_gateway_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            mcp_gateway_tools: get_val("mcp_gateway_tools")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default(),
            auto_condense_enabled: get_val("auto_condense_enabled")
                .map(|v| v.as_str() != "false")
                .unwrap_or(true),
            auto_condense_threshold: get_val("auto_condense_threshold")
                .and_then(|v| v.parse().ok())
                .filter(|value: &f64| value.is_finite() && *value > 0.0 && *value < 1.0)
                .unwrap_or(crate::services::bob_context::DEFAULT_AUTO_CONDENSE_THRESHOLD),
            context_hot_budget_tokens: get_val("context_hot_budget_tokens")
                .and_then(|v| v.parse().ok())
                .filter(|value: &u64| *value > 0)
                .unwrap_or(crate::services::context_builder::DEFAULT_HOT_BUDGET_TOKENS),
            context_memory_budget_tokens: get_val("context_memory_budget_tokens")
                .and_then(|v| v.parse().ok())
                .filter(|value: &u64| *value > 0)
                .unwrap_or(crate::services::context_builder::DEFAULT_MEMORY_BUDGET_TOKENS),
            context_agent_state_budget_tokens: get_val("context_agent_state_budget_tokens")
                .and_then(|v| v.parse().ok())
                .filter(|value: &u64| *value > 0)
                .unwrap_or(crate::services::context_builder::DEFAULT_AGENT_STATE_BUDGET_TOKENS),
            context_reserve_completion_tokens: get_val("context_reserve_completion_tokens")
                .and_then(|v| v.parse().ok())
                .filter(|value: &u64| *value > 0)
                .unwrap_or(crate::services::context_builder::DEFAULT_RESERVE_COMPLETION_TOKENS),
            location_enabled: get_val("location_enabled")
                .map(|v| v.as_str() == "true")
                .unwrap_or(false),
            current_latitude: get_val("current_latitude")
                .and_then(|v| serde_json::from_str(v).ok()),
            current_longitude: get_val("current_longitude")
                .and_then(|v| serde_json::from_str(v).ok()),
            current_location_updated_at: get_val("current_location_updated_at")
                .and_then(|v| serde_json::from_str(v).ok()),
            agent_provider: get_val("agent_provider")
                .and_then(|v| serde_json::from_str(v).ok())
                .or_else(|| get_val("agent_provider").cloned())
                .map(|value: String| {
                    if crate::services::ica::is_ica_provider(&value) {
                        "ica".into()
                    } else {
                        "bob".into()
                    }
                })
                .unwrap_or_else(|| "bob".to_string()),
            ica_api_url,
            ica_endpoint_kind,
            ica_profiles: get_val("ica_profiles")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default(),
            ica_default_model: get_val("ica_default_model")
                .and_then(|v| serde_json::from_str(v).ok())
                .or_else(|| get_val("ica_default_model").cloned())
                .unwrap_or_default(),
            ica_reasoning_effort: get_val("ica_reasoning_effort")
                .and_then(|v| serde_json::from_str::<String>(v).ok())
                .or_else(|| get_val("ica_reasoning_effort").cloned())
                .map(|value| crate::services::ica::normalize_reasoning_effort(&value).to_string())
                .unwrap_or_else(|| crate::services::ica::DEFAULT_ICA_REASONING_EFFORT.to_string()),
            ica_known_models: get_val("ica_known_models")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default(),
            ica_verified_url: get_val("ica_verified_url")
                .and_then(|v| serde_json::from_str(v).ok())
                .or_else(|| get_val("ica_verified_url").cloned())
                .unwrap_or_default(),
        })
    }

    pub fn get_raw(&self, db: &Database, key: &str) -> AppResult<Option<String>> {
        let conn = db.conn.lock().unwrap();
        let value = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .ok();
        Ok(value)
    }

    pub fn update_key(&self, db: &Database, key: &str, value: &str) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            params![key, value, now],
        )?;
        Ok(())
    }

    pub fn update_all(&self, db: &Database, settings: &AppSettings) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let conn = db.conn.lock().unwrap();
        let default_mode = if settings.default_mode == "general_work" {
            "agent"
        } else {
            &settings.default_mode
        };

        let updates = vec![
            ("theme", serde_json::to_string(&settings.theme).unwrap()),
            (
                "language",
                serde_json::to_string(&settings.language).unwrap(),
            ),
            ("default_mode", serde_json::to_string(default_mode).unwrap()),
            ("sidebar_width", settings.sidebar_width.to_string()),
            ("inspector_width", settings.inspector_width.to_string()),
            ("sidebar_visible", settings.sidebar_visible.to_string()),
            ("inspector_visible", settings.inspector_visible.to_string()),
            ("font_size", settings.font_size.to_string()),
            ("reduced_motion", settings.reduced_motion.to_string()),
            (
                "permission_policy",
                serde_json::to_string(&settings.permission_policy).unwrap(),
            ),
            ("launch_at_login", settings.launch_at_login.to_string()),
            ("menu_bar_enabled", settings.menu_bar_enabled.to_string()),
            (
                "global_instructions",
                serde_json::to_string(&settings.global_instructions).unwrap(),
            ),
            ("max_cost", settings.max_cost.to_string()),
            ("mcp_enabled", settings.mcp_enabled.to_string()),
            ("subagents_enabled", settings.subagents_enabled.to_string()),
            ("web_enabled", settings.web_enabled.to_string()),
            (
                "notifications_enabled",
                settings.notifications_enabled.to_string(),
            ),
            (
                "notify_task_complete",
                settings.notify_task_complete.to_string(),
            ),
            ("voice_on_device", settings.voice_on_device.to_string()),
            (
                "retain_audio_recordings",
                settings.retain_audio_recordings.to_string(),
            ),
            (
                "task_retention_days",
                settings.task_retention_days.to_string(),
            ),
            ("telemetry_enabled", settings.telemetry_enabled.to_string()),
            (
                "computer_use_enabled",
                settings.computer_use_enabled.to_string(),
            ),
            (
                "chrome_control_enabled",
                settings.chrome_control_enabled.to_string(),
            ),
            ("sandbox_mode", settings.sandbox_mode.to_string()),
            ("bob_sandbox_engine", if settings.bob_sandbox_engine == "native" { "native".into() } else { "macos".into() }),
            (
                "cross_conversation_context",
                settings.cross_conversation_context.to_string(),
            ),
            (
                "persistent_memory_enabled",
                settings.persistent_memory_enabled.to_string(),
            ),
            (
                "persistent_memory_engine",
                serde_json::to_string(&settings.persistent_memory_engine).unwrap(),
            ),
            (
                "remote_control_enabled",
                settings.remote_control_enabled.to_string(),
            ),
            (
                "mcp_gateway_enabled",
                settings.mcp_gateway_enabled.to_string(),
            ),
            (
                "mcp_gateway_tools",
                serde_json::to_string(&settings.mcp_gateway_tools).unwrap(),
            ),
            (
                "auto_condense_enabled",
                settings.auto_condense_enabled.to_string(),
            ),
            (
                "auto_condense_threshold",
                settings.auto_condense_threshold.to_string(),
            ),
            (
                "context_hot_budget_tokens",
                settings.context_hot_budget_tokens.to_string(),
            ),
            (
                "context_memory_budget_tokens",
                settings.context_memory_budget_tokens.to_string(),
            ),
            (
                "context_agent_state_budget_tokens",
                settings.context_agent_state_budget_tokens.to_string(),
            ),
            (
                "context_reserve_completion_tokens",
                settings.context_reserve_completion_tokens.to_string(),
            ),
            ("location_enabled", settings.location_enabled.to_string()),
            (
                "current_latitude",
                serde_json::to_string(&settings.current_latitude).unwrap(),
            ),
            (
                "current_longitude",
                serde_json::to_string(&settings.current_longitude).unwrap(),
            ),
            (
                "current_location_updated_at",
                serde_json::to_string(&settings.current_location_updated_at).unwrap(),
            ),
            (
                "agent_provider",
                serde_json::to_string(&settings.agent_provider).unwrap(),
            ),
            (
                "ica_api_url",
                serde_json::to_string(&if settings.ica_endpoint_kind == "custom"
                    && settings.ica_api_url.trim().is_empty()
                {
                    String::new()
                } else {
                    crate::services::ica::normalize_base_url(&settings.ica_api_url)
                })
                .unwrap(),
            ),
            (
                "ica_endpoint_kind",
                serde_json::to_string(&crate::services::ica::normalize_endpoint_kind(
                    &settings.ica_endpoint_kind,
                ))
                .unwrap(),
            ),
            (
                "ica_profiles",
                serde_json::to_string(&settings.ica_profiles).unwrap(),
            ),
            (
                "ica_default_model",
                serde_json::to_string(&settings.ica_default_model).unwrap(),
            ),
            (
                "ica_reasoning_effort",
                serde_json::to_string(&crate::services::ica::normalize_reasoning_effort(
                    &settings.ica_reasoning_effort,
                ))
                .unwrap(),
            ),
            (
                "ica_known_models",
                serde_json::to_string(&settings.ica_known_models).unwrap(),
            ),
            (
                "ica_verified_url",
                serde_json::to_string(&settings.ica_verified_url.trim()).unwrap(),
            ),
        ];

        for (key, value) in updates {
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
                params![key, value, now],
            )?;
        }

        if let Some(hotkey) = &settings.global_hotkey {
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
                params!["global_hotkey", serde_json::to_string(hotkey).unwrap(), now],
            )?;
        }

        Ok(())
    }
}
