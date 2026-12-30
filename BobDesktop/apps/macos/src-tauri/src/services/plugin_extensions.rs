use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::models::plugin::{
    PluginBrowserStatus, PluginExtensionStatus, PluginHookStatus, PluginIntegrationStatus,
    PluginScheduleTemplate,
};
use crate::services::bob::BobService;
use crate::services::chrome_mcp::{ChromeMcpService, CHROME_MCP_NAME};
use crate::services::computer_use_mcp::{ComputerUseMcpService, COMPUTER_USE_MCP_NAME};
use crate::services::plugin_mcp::PluginMcpService;
use crate::services::settings::SettingsService;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

pub struct PluginExtensionService;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedPluginHook {
    pub plugin_id: String,
    pub manifest: Value,
    pub id: String,
    pub name: String,
    pub event: String,
    pub runtime: String,
    pub path: PathBuf,
    pub bundle_dir: PathBuf,
    pub args: Vec<String>,
    pub required: bool,
    pub timeout_seconds: u64,
}

impl PluginExtensionService {
    pub fn new() -> Self {
        Self
    }

    pub fn validate_schema(manifest: &Value) -> Vec<String> {
        let permissions = manifest
            .get("permissions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let has_permission = |permission: &str| {
            permissions
                .iter()
                .any(|value| value.get("type").and_then(Value::as_str) == Some(permission))
        };
        let mcp_servers = manifest.get("mcpServers").and_then(Value::as_object);
        let mut errors = vec![];

        if let Some(value) = manifest
            .get("integrations")
            .filter(|value| !value.is_null())
        {
            let Some(integrations) = value.as_array() else {
                return vec!["integrations must be a JSON array".into()];
            };
            if integrations.len() > 16 {
                errors.push("A plugin cannot declare more than 16 integrations".into());
            }
            for integration in integrations {
                let provider = integration
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !valid_slug(provider) {
                    errors.push(format!("Invalid integration provider: {}", provider));
                }
                let auth_type = integration
                    .get("authType")
                    .and_then(Value::as_str)
                    .unwrap_or("mcp");
                if !matches!(auth_type, "mcp" | "oauth" | "token") {
                    errors.push(format!("Invalid authentication type for {}", provider));
                }
                if integration
                    .get("scopes")
                    .is_some_and(|value| !value.is_array())
                {
                    errors.push(format!("Integration {} scopes must be an array", provider));
                }
                let mcp_server = integration.get("mcpServer").and_then(Value::as_str);
                if auth_type == "mcp" {
                    let Some(server_id) = mcp_server else {
                        errors.push(format!(
                            "Integration {} must reference an MCP server",
                            provider
                        ));
                        continue;
                    };
                    if !valid_slug(server_id)
                        || mcp_servers.is_none_or(|servers| !servers.contains_key(server_id))
                    {
                        errors.push(format!(
                            "Integration {} references an unknown MCP server: {}",
                            provider, server_id
                        ));
                    }
                } else if auth_type == "oauth" {
                    if let Some(server_id) = mcp_server {
                        if !valid_slug(server_id)
                            || mcp_servers.is_none_or(|servers| !servers.contains_key(server_id))
                        {
                            errors.push(format!(
                                "Integration {} references an unknown MCP server: {}",
                                provider, server_id
                            ));
                        }
                    } else if crate::services::integration_catalog::integration_scopes(provider)
                        .is_none()
                    {
                        // Unknown OAuth providers would be simulated — refuse.
                        // First-party catalog integrations (Outlook, OneNote, …)
                        // may rely on Bob Work’s OAuth vault without a plugin MCP.
                        errors.push(format!(
                            "Integration {} must reference an MCP server; Bob Work never simulates OAuth",
                            provider
                        ));
                    }
                }
            }
        }

        if let Some(value) = manifest.get("browserExtensions") {
            let Some(extensions) = value.as_array() else {
                errors.push("browserExtensions must be a JSON array".into());
                return errors;
            };
            if extensions.len() > 8 {
                errors.push("A plugin cannot declare more than 8 browser capabilities".into());
            }
            for extension in extensions {
                let id = extension
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let capability = extension
                    .get("capability")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !valid_slug(id) {
                    errors.push(format!("Invalid browser capability id: {}", id));
                }
                if !matches!(capability, "browser" | "computer_use" | "chrome") {
                    errors.push(format!("Invalid browser capability: {}", capability));
                }
                if !has_permission("browser.control") {
                    errors.push(format!(
                        "Browser capability {} requires browser.control permission",
                        id
                    ));
                }
                if matches!(capability, "computer_use" | "chrome") {
                    let server_id = extension.get("mcpServer").and_then(Value::as_str);
                    let uses_builtin_control = matches!(
                        (capability, server_id),
                        ("chrome", Some(name)) if name == CHROME_MCP_NAME
                    ) || matches!(
                        (capability, server_id),
                        ("computer_use", Some(name)) if name == COMPUTER_USE_MCP_NAME
                    );
                    if !uses_builtin_control
                        && (server_id.is_none()
                            || server_id.is_some_and(|server_id| {
                                mcp_servers.is_none_or(|servers| !servers.contains_key(server_id))
                            }))
                    {
                        errors.push(format!(
                            "Browser capability {} needs a compatible MCP server; control is never simulated",
                            id
                        ));
                    }
                }
            }
        }

        if let Some(value) = manifest.get("hooks") {
            let Some(hooks) = value.as_array() else {
                errors.push("hooks must be a JSON array".into());
                return errors;
            };
            if !hooks.is_empty()
                && (!has_permission("hook.execute") || !has_permission("command.execute"))
            {
                errors.push(
                    "Plugin hooks require hook.execute and command.execute permissions".into(),
                );
            }
            if !hooks.is_empty() && manifest.get("bundlePath").and_then(Value::as_str).is_none() {
                errors.push(
                    "Plugin hooks are allowed only in a validated local agentic bundle".into(),
                );
            }
            if hooks.len() > 16 {
                errors.push("A plugin cannot declare more than 16 hooks".into());
            }
            let entrypoints = manifest
                .get("entrypoints")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for hook in hooks {
                let id = hook.get("id").and_then(Value::as_str).unwrap_or_default();
                let event = hook
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let entrypoint = hook
                    .get("entrypoint")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !valid_slug(id) {
                    errors.push(format!("Invalid hook id: {}", id));
                }
                if !matches!(event, "before_task" | "after_task" | "task_error" | "session_start" | "session_resume" | "session_end") {
                    errors.push(format!("Invalid hook event for {}: {}", id, event));
                }
                if !entrypoints.iter().any(|candidate| {
                    candidate.get("name").and_then(Value::as_str) == Some(entrypoint)
                }) {
                    errors.push(format!("Hook {} references an unknown entrypoint", id));
                }
                if hook
                    .get("args")
                    .is_some_and(|value| !safe_string_array(value, 32, 2048))
                {
                    errors.push(format!("Hook {} has invalid arguments", id));
                }
            }
        }

        if let Some(value) = manifest.get("scheduledTaskTemplates") {
            let Some(templates) = value.as_array() else {
                errors.push("scheduledTaskTemplates must be a JSON array".into());
                return errors;
            };
            if templates.len() > 16 {
                errors.push("A plugin cannot declare more than 16 scheduled task templates".into());
            }
            for template in templates {
                let id = template
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !valid_slug(id) {
                    errors.push(format!("Invalid scheduled task template id: {}", id));
                }
                for field in ["name", "instructions", "cronOrEvent"] {
                    if template
                        .get(field)
                        .and_then(Value::as_str)
                        .is_none_or(|value| value.trim().is_empty())
                    {
                        errors.push(format!("Scheduled task template {} needs {}", id, field));
                    }
                }
            }
        }

        if let Some(value) = manifest.get("workflows") {
            let Some(workflows) = value.as_array() else {
                errors.push("workflows must be a JSON array".into());
                return errors;
            };
            if workflows.len() > 32 {
                errors.push("A plugin cannot declare more than 32 workflows".into());
            }
            let mut seen_ids = std::collections::HashSet::new();
            for workflow in workflows {
                // Open Workflow Specification / Serverless Workflow 1.0
                // https://open-workflow-specification.org/
                let Some(document) = workflow.get("document").and_then(Value::as_object) else {
                    errors.push(
                        "Each workflow must be an Open Workflow Specification document with a `document` object".into(),
                    );
                    continue;
                };
                let id = document
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !valid_ows_name(id) {
                    errors.push(format!("Invalid Open Workflow document.name: {}", id));
                } else if !seen_ids.insert(id.to_string()) {
                    errors.push(format!("Duplicate workflow document.name: {}", id));
                }
                let dsl = document
                    .get("dsl")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !dsl.starts_with("1.") {
                    errors.push(format!(
                        "Workflow {} must use Open Workflow DSL 1.x (document.dsl), got `{}`",
                        id, dsl
                    ));
                }
                for field in ["namespace", "version"] {
                    if document
                        .get(field)
                        .and_then(Value::as_str)
                        .is_none_or(|value| value.trim().is_empty())
                    {
                        errors.push(format!(
                            "Workflow {} document needs `{}` (Open Workflow Specification)",
                            id, field
                        ));
                    }
                }
                if let Some(namespace) = document.get("namespace").and_then(Value::as_str) {
                    if !valid_ows_name(namespace) {
                        errors.push(format!("Workflow {} has an invalid document.namespace", id));
                    }
                }
                let Some(tasks) = workflow.get("do").and_then(Value::as_array) else {
                    errors.push(format!(
                        "Workflow {} needs a `do` task list (Open Workflow Specification)",
                        id
                    ));
                    continue;
                };
                if tasks.is_empty() {
                    errors.push(format!("Workflow {} `do` needs at least one task", id));
                }
                if tasks.len() > 32 {
                    errors.push(format!("Workflow {} cannot declare more than 32 tasks", id));
                }
                let mut seen_tasks = std::collections::HashSet::new();
                for task_item in tasks {
                    let Some(map) = task_item.as_object() else {
                        errors.push(format!("Workflow {} tasks must be single-key objects", id));
                        continue;
                    };
                    if map.len() != 1 {
                        errors.push(format!(
                            "Workflow {} each `do` item must have exactly one task name key",
                            id
                        ));
                        continue;
                    }
                    let (task_name, task_body) = map.iter().next().unwrap();
                    if !valid_ows_name(task_name) {
                        errors.push(format!(
                            "Invalid task name `{}` in workflow {}",
                            task_name, id
                        ));
                    } else if !seen_tasks.insert(task_name.clone()) {
                        errors.push(format!(
                            "Duplicate task name `{}` in workflow {}",
                            task_name, id
                        ));
                    }
                    if !task_body.is_object() {
                        errors.push(format!(
                            "Workflow {} task `{}` must be an object",
                            id, task_name
                        ));
                    }
                }
                if let Some(schedule) = workflow.get("schedule") {
                    let Some(schedule_obj) = schedule.as_object() else {
                        errors.push(format!(
                            "Workflow {} schedule must be an object (cron|every|after|on)",
                            id
                        ));
                        continue;
                    };
                    let has_trigger = ["cron", "every", "after", "on"]
                        .iter()
                        .any(|key| schedule_obj.contains_key(*key));
                    if !has_trigger {
                        errors.push(format!(
                            "Workflow {} schedule needs cron, every, after, or on",
                            id
                        ));
                    }
                    if let Some(cron) = schedule_obj.get("cron") {
                        if cron.as_str().is_none_or(|value| value.trim().is_empty()) {
                            errors.push(format!(
                                "Workflow {} schedule.cron must be a non-empty string",
                                id
                            ));
                        }
                    }
                }
            }
        }

        validate_delivery_contract(manifest, &mut errors);
        errors.sort();
        errors.dedup();
        errors
    }

    pub fn status(
        &self,
        plugin_id: &str,
        manifest: &Value,
        db: &Database,
        bob: &BobService,
    ) -> AppResult<PluginExtensionStatus> {
        let mcp = self.mcp_status_by_id(plugin_id, manifest, db)?;
        let tests = crate::services::connection_test::ConnectionTestService::new()
            .list(db)
            .unwrap_or_default();
        let settings = SettingsService::new().get(db)?;
        let integrations = manifest
            .get("integrations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|integration| {
                let provider = integration
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let name = integration
                    .get("displayName")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| friendly_name(&provider));
                let auth_type = integration
                    .get("authType")
                    .and_then(Value::as_str)
                    .unwrap_or("mcp")
                    .to_string();
                let required = !integration
                    .get("optional")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let scopes = string_array(integration.get("scopes"));
                let last_test = tests
                    .get(
                        &crate::services::connection_test::ConnectionTestService::integration_key(
                            &provider,
                        ),
                    )
                    .map(|record| record.summary());
                let (state, message) = if let Some(server_id) =
                    integration.get("mcpServer").and_then(Value::as_str)
                {
                    match mcp.get(server_id) {
                        Some(status) => integration_state_from_mcp(status, &auth_type),
                        _ => (
                            "disconnected".into(),
                            "Le connecteur MCP autorisé doit être configuré.".into(),
                        ),
                    }
                } else if bob.has_integration_credential(&provider) {
                    match last_test.as_ref() {
                        Some(test) if test.ok => (
                            "connected".into(),
                            if test.message.is_empty() {
                                "Compte authentifié et testé.".into()
                            } else {
                                test.message.clone()
                            },
                        ),
                        Some(test) => (
                            "failed".into(),
                            format!(
                                "Compte enregistré dans le coffre, dernier test en échec : {}",
                                test.message
                            ),
                        ),
                        None => (
                            "connected".into(),
                            "Autorisation enregistrée dans le coffre. Testez la connexion pour confirmer.".into(),
                        ),
                    }
                } else {
                    (
                        "disconnected".into(),
                        "Cette intégration doit être autorisée avant utilisation.".into(),
                    )
                };
                PluginIntegrationStatus {
                    provider,
                    name,
                    auth_type,
                    scopes,
                    state,
                    required,
                    message,
                }
            })
            .collect();

        let browser_extensions = manifest
            .get("browserExtensions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|extension| {
                let id = extension
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("browser")
                    .to_string();
                let name = extension
                    .get("displayName")
                    .and_then(Value::as_str)
                    .unwrap_or("Navigateur")
                    .to_string();
                let capability = extension
                    .get("capability")
                    .and_then(Value::as_str)
                    .unwrap_or("browser")
                    .to_string();
                let required = extension
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let enabled_in_settings = match capability.as_str() {
                    "computer_use" => settings.computer_use_enabled,
                    "chrome" => settings.chrome_control_enabled,
                    _ => settings.web_enabled,
                };
                let mcp_ready = match capability.as_str() {
                    "chrome" => ChromeMcpService::new().is_enabled(),
                    "computer_use" => ComputerUseMcpService::new().is_enabled(),
                    _ => extension
                        .get("mcpServer")
                        .and_then(Value::as_str)
                        .map(|server_id| mcp.get(server_id).is_some_and(|status| status.enabled))
                        .unwrap_or(true),
                };
                let (state, message) = if !enabled_in_settings {
                    (
                        "disabled".into(),
                        match capability.as_str() {
                            "computer_use" => {
                                "Réglages → Accès & permissions : activez « Contrôle de l’ordinateur » (Contrôle bureau macOS) avant toute configuration MCP ou Accessibilité.".into()
                            }
                            "chrome" => {
                                "Réglages → Accès & permissions : activez « Contrôle Chrome » avant toute configuration MCP ou Automatisation.".into()
                            }
                            _ => {
                                "Cette capacité est désactivée dans Réglages → Accès & permissions.".into()
                            }
                        },
                    )
                } else if !mcp_ready {
                    (
                        "disconnected".into(),
                        if capability == "chrome" {
                            "Activez le contrôle Chrome dans les réglages pour installer le serveur MCP intégré.".into()
                        } else if capability == "computer_use" {
                            "Activez « Contrôle de l’ordinateur » dans les réglages pour installer bob-work-computer-use.".into()
                        } else {
                            "L’extension ou le serveur MCP compatible n’est pas actif.".into()
                        },
                    )
                } else if capability == "chrome" {
                    let (automation, automation_message) =
                        ChromeMcpService::probe_chrome_automation();
                    if automation == "granted" {
                        ("ready".into(), automation_message)
                    } else {
                        (
                            "disconnected".into(),
                            format!(
                                "MCP Chrome installé, mais Automatisation macOS non accordée. {automation_message}"
                            ),
                        )
                    }
                } else if capability == "computer_use" {
                    let (accessibility, accessibility_message) =
                        ComputerUseMcpService::probe_accessibility();
                    if accessibility == "granted" {
                        ("ready".into(), accessibility_message)
                    } else {
                        (
                            "disconnected".into(),
                            format!(
                                "MCP Computer Use installé, mais Accessibilité macOS non accordée. {accessibility_message}"
                            ),
                        )
                    }
                } else {
                    (
                        "ready".into(),
                        "Accès web activé et outil compatible actif.".into(),
                    )
                };
                PluginBrowserStatus {
                    id,
                    name,
                    capability,
                    state,
                    required,
                    message,
                }
            })
            .collect();

        Ok(PluginExtensionStatus {
            integrations,
            browser_extensions,
            hooks: parse_hooks(manifest),
            scheduled_task_templates: parse_schedule_templates(manifest),
        })
    }

    /// Live readiness for each declared `resources[]` entry (API keys, MCP, etc.).
    pub fn resource_status(
        &self,
        plugin_id: &str,
        manifest: &Value,
        db: &Database,
        bob: &BobService,
    ) -> AppResult<Vec<crate::models::plugin::PluginResourceStatus>> {
        use crate::models::plugin::PluginResourceStatus;
        use crate::services::settings::SettingsService;

        let settings = SettingsService::new().get(db)?;
        let mcp = self.mcp_status_by_id(plugin_id, manifest, db)?;
        let bob_ready = bob.detect().found;

        let resources = manifest
            .get("resources")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        let mut out = Vec::new();
        for (index, resource) in resources.iter().enumerate() {
            let kind = resource
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("mcp")
                .to_string();
            let label = resource
                .get("label")
                .and_then(Value::as_str)
                .or_else(|| resource.get("provider").and_then(Value::as_str))
                .unwrap_or(kind.as_str())
                .to_string();
            let optional = resource
                .get("optional")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let env_key = resource
                .get("env")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    resource
                        .get("notes")
                        .and_then(Value::as_str)
                        .and_then(extract_env_key_hint)
                });
            let mcp_server = resource
                .get("mcpServer")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| {
                    if kind != "mcp" || optional {
                        return None;
                    }
                    manifest
                        .get("mcpServers")
                        .and_then(Value::as_object)
                        .into_iter()
                        .flatten()
                        .find(|(_, server)| {
                            server
                                .get("required")
                                .and_then(Value::as_bool)
                                .unwrap_or(true)
                        })
                        .map(|(id, _)| id.clone())
                });

            let (state, message, setup_hint) = match kind.as_str() {
                "api-public" => (
                    "ready".into(),
                    "Ready · Public API, no key required.".into(),
                    None,
                ),
                "api-key" => {
                    let key = env_key.clone().unwrap_or_else(|| "API_KEY".into());
                    if api_key_available(&key) {
                        (
                            "ready".into(),
                            format!("Clé détectée ({key}) — fallback / enrichissement actif."),
                            None,
                        )
                    } else if optional {
                        (
                            "needs_key".into(),
                            format!("Définissez {key} pour activer cette source."),
                            Some(format!(
                                "Configurez {key} dans Intégrations → APIs (mode variable d’environnement)."
                            )),
                        )
                    } else {
                        (
                            "needs_key".into(),
                            format!("Clé API requise ({key})."),
                            Some(format!(
                                "Ajoutez {key} dans Intégrations → APIs (mode variable d’environnement)."
                            )),
                        )
                    }
                }
                "mcp" => {
                    if let Some(server_id) = mcp_server.as_deref() {
                        match mcp.get(server_id) {
                            Some(status) if status.enabled => match status.last_test.as_ref() {
                                Some(test) if test.ok => {
                                    ("ready".into(), "Serveur MCP du plugin testé.".into(), None)
                                }
                                Some(test) => (
                                    "needs_setup".into(),
                                    format!("Dernier test MCP en échec : {}", test.message),
                                    Some(
                                        "Relancez le test MCP ou vérifiez la configuration.".into(),
                                    ),
                                ),
                                None => (
                                    "ready".into(),
                                    "Serveur MCP installé · connexion non testée.".into(),
                                    None,
                                ),
                            },
                            Some(status) if status.configured => (
                                "inactive".into(),
                                "Serveur MCP installé mais désactivé.".into(),
                                Some("Activez le plugin ou le serveur MCP associé.".into()),
                            ),
                            _ => (
                                "needs_setup".into(),
                                "Serveur MCP du plugin non configuré.".into(),
                                Some("Activez le plugin pour installer le MCP local.".into()),
                            ),
                        }
                    } else if let Some(key) = env_key.as_deref() {
                        // Optional remote MCP pointed by env URL.
                        if api_key_available(key) {
                            (
                                "ready".into(),
                                format!("URL distante détectée ({key})."),
                                None,
                            )
                        } else if optional {
                            (
                                "inactive".into(),
                                "Aucun MCP distant configuré.".into(),
                                Some(format!(
                                    "Ajoutez un serveur dans Intégrations → MCP, ou définissez {key}."
                                )),
                            )
                        } else {
                            (
                                "needs_setup".into(),
                                "MCP distant requis non configuré.".into(),
                                Some(format!("Configurez {key} ou un serveur MCP distant.")),
                            )
                        }
                    } else if optional {
                        (
                            "inactive".into(),
                            "Non configuré.".into(),
                            Some("Ajoutez un serveur MCP dans Intégrations si besoin.".into()),
                        )
                    } else {
                        ("needs_setup".into(), "MCP à configurer.".into(), None)
                    }
                }
                "bundled-python" => {
                    let notes = resource.get("notes").and_then(Value::as_str).unwrap_or("");
                    let script = resource.get("script").and_then(Value::as_str);
                    if crate::services::plugin_local_runtime::host_runtime_available("python3") {
                        let message = if !notes.is_empty() {
                            notes.to_string()
                        } else if let Some(script) = script {
                            format!("Bundled Python script: {script}.")
                        } else {
                            "Bundled Python script in the plugin.".into()
                        };
                        ("ready".into(), message, None)
                    } else if optional {
                        (
                            "inactive".into(),
                            "Python 3.10+ missing — bundled scripts unavailable.".into(),
                            Some("Install Python 3 (python.org or `brew install python`).".into()),
                        )
                    } else {
                        (
                            "needs_setup".into(),
                            "Python 3.10+ required to run bundled scripts.".into(),
                            Some("Install Python 3 (python.org or `brew install python`).".into()),
                        )
                    }
                }
                "bundled-assets" => {
                    let notes = resource
                        .get("notes")
                        .and_then(Value::as_str)
                        .unwrap_or("Indexed bundled assets in the plugin.");
                    ("ready".into(), notes.to_string(), None)
                }
                "shared-runtime" => {
                    let runtime_id = resource
                        .get("runtimeId")
                        .and_then(Value::as_str)
                        .unwrap_or("shared.diagram");
                    let notes = resource.get("notes").and_then(Value::as_str).unwrap_or("");
                    shared_runtime_resource_status(db, runtime_id, notes, optional)
                }
                "stdio-cli" | "bundled-bin" | "shell" | "node-cli" | "host-cli" => {
                    let plugin_name = manifest
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(plugin_id);
                    crate::services::plugin_local_runtime::resource_readiness(
                        plugin_name,
                        manifest,
                        resource,
                        &kind,
                        optional,
                    )
                }
                "bob-llm" => {
                    if bob_ready {
                        (
                            "always_on".into(),
                            "Bob Shell detected — synthesis via Bob LLM.".into(),
                            None,
                        )
                    } else {
                        (
                            "needs_setup".into(),
                            "Bob Shell not found for synthesis.".into(),
                            Some("Install or connect Bob Shell in Settings.".into()),
                        )
                    }
                }
                "web-search" => {
                    if settings.web_enabled {
                        (
                            "ready".into(),
                            "Web access enabled in Settings.".into(),
                            None,
                        )
                    } else if optional {
                        (
                            "inactive".into(),
                            "Web access disabled.".into(),
                            Some("Enable Web access in Settings → Access & permissions.".into()),
                        )
                    } else {
                        (
                            "needs_setup".into(),
                            "Web access required but disabled.".into(),
                            Some("Enable Web access in Settings.".into()),
                        )
                    }
                }
                "web-reference" => {
                    if resource_https_url(resource).is_some() {
                        (
                            "ready".into(),
                            format!(
                                "Référence officielle embarquée — Bob peut la consulter{} (aucune connexion à configurer).",
                                if optional { " si le sujet l’exige" } else { "" }
                            ),
                            None,
                        )
                    } else {
                        (
                            "needs_setup".into(),
                            "Référence web sans URL https valide.".into(),
                            None,
                        )
                    }
                }
                "database" => {
                    let connection_id = resource
                        .get("connectionId")
                        .and_then(Value::as_str)
                        .or_else(|| resource.get("provider").and_then(Value::as_str));
                    match connection_id.and_then(|id| {
                        crate::services::db_connection::DbConnectionService::new()
                            .get_by_id(db, id)
                            .ok()
                            .flatten()
                    }) {
                        Some(connection) if connection.enabled => (
                            "ready".into(),
                            format!("Connexion DB « {} » prête.", connection.name),
                            None,
                        ),
                        Some(_) => (
                            "inactive".into(),
                            "Connexion DB désactivée.".into(),
                            Some("Activez-la dans Intégrations → DB.".into()),
                        ),
                        None => (
                            "needs_setup".into(),
                            "Aucune connexion DB liée.".into(),
                            Some("Liez une connexion dans le détail du plugin ou créez-en une dans Intégrations → DB.".into()),
                        ),
                    }
                }
                "pdf" | "spreadsheet" | "file" => {
                    ("ready".into(), "Fichier ressource du plugin.".into(), None)
                }
                other => (
                    "inactive".into(),
                    format!("Source « {other} » déclarée."),
                    None,
                ),
            };

            let configure_tab = match kind.as_str() {
                "api-key" => Some("apis".into()),
                "mcp" => Some("mcp".into()),
                "oauth" => Some("integrations".into()),
                "database" => Some("db".into()),
                _ => None,
            };
            let configure_url = match (kind.as_str(), env_key.as_deref()) {
                ("web-reference", _) => resource_https_url(resource),
                ("api-key", Some("FINNHUB_API_KEY")) => {
                    Some("https://finnhub.io/api/v1/quote".into())
                }
                _ => None,
            };

            out.push(PluginResourceStatus {
                id: format!("{kind}-{index}"),
                label,
                kind,
                optional,
                state,
                message,
                setup_hint,
                configure_tab,
                env_key,
                configure_url,
            });
        }

        let overlay = crate::services::plugin_user_resources::PluginUserResourceService::new();
        if let Ok(files) = overlay.list_files(plugin_id) {
            for file in files {
                out.push(PluginResourceStatus {
                    id: format!("file-{}", file.id),
                    label: file.file_name,
                    kind: file.kind,
                    optional: true,
                    state: "ready".into(),
                    message: "Fichier uploadé pour ce plugin.".into(),
                    setup_hint: None,
                    configure_tab: None,
                    env_key: None,
                    configure_url: Some(file.path),
                });
            }
        }
        if let Ok(linked) = overlay.list_linked_databases(plugin_id) {
            for link in linked {
                let connection = crate::services::db_connection::DbConnectionService::new()
                    .get_by_id(db, &link.connection_id)
                    .ok()
                    .flatten();
                let (state, message, setup_hint): (&str, String, Option<String>) =
                    match connection.as_ref() {
                        Some(item) if item.enabled => (
                            "ready",
                            format!("Connexion DB « {} » liée.", item.name),
                            None,
                        ),
                        Some(_) => (
                            "inactive",
                            "Connexion DB liée mais désactivée.".into(),
                            Some("Activez-la dans Intégrations → DB.".into()),
                        ),
                        None => (
                            "needs_setup",
                            "Connexion DB liée introuvable.".into(),
                            Some("Recréez la connexion dans Intégrations → DB.".into()),
                        ),
                    };
                out.push(PluginResourceStatus {
                    id: format!("database-{}", link.connection_id),
                    label: connection
                        .as_ref()
                        .map(|item| item.name.clone())
                        .unwrap_or(link.name),
                    kind: "database".into(),
                    optional: true,
                    state: state.to_string(),
                    message,
                    setup_hint,
                    configure_tab: Some("db".into()),
                    env_key: None,
                    configure_url: None,
                });
            }
        }

        Ok(out)
    }

    pub fn prepare_hooks(&self, manifest: &Value) -> AppResult<Vec<PreparedPluginHook>> {
        let Some(hooks) = manifest.get("hooks").and_then(Value::as_array) else {
            return Ok(vec![]);
        };
        if hooks.is_empty() {
            return Ok(vec![]);
        }
        let bundle_dir = manifest
            .get("bundlePath")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .ok_or_else(|| {
                AppError::Plugin("Hooks are allowed only in a local agentic bundle".into())
            })?;
        let bundle_dir = std::fs::canonicalize(bundle_dir)?;
        let entrypoints = manifest
            .get("entrypoints")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut prepared = vec![];
        for hook in hooks {
            if hook.get("enabled").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let entrypoint_name = hook
                .get("entrypoint")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Plugin("Hook entrypoint is missing".into()))?;
            let entrypoint = entrypoints
                .iter()
                .find(|candidate| {
                    candidate.get("name").and_then(Value::as_str) == Some(entrypoint_name)
                })
                .ok_or_else(|| AppError::Plugin("Hook entrypoint is unknown".into()))?;
            let runtime = entrypoint
                .get("runtime")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(
                runtime,
                "python3" | "bash" | "sh" | "zsh" | "node" | "binary"
            ) {
                return Err(AppError::Plugin("Unsupported hook runtime".into()));
            }
            let relative = entrypoint
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(|| AppError::Plugin("Hook path is missing".into()))?;
            let relative = Path::new(relative);
            if relative.is_absolute()
                || relative
                    .components()
                    .any(|component| !matches!(component, Component::Normal(_)))
            {
                return Err(AppError::Plugin("Unsafe hook path".into()));
            }
            let joined = bundle_dir.join(relative);
            crate::security::path_validation::validate_symlink(&joined, &[bundle_dir.clone()])
                .map_err(|error| AppError::Plugin(error.to_string()))?;
            let path =
                crate::security::path_validation::validate_path(&joined, &[bundle_dir.clone()])
                    .map_err(|error| AppError::Plugin(error.to_string()))?;
            if !path.is_file() {
                return Err(AppError::Plugin(
                    "Hook path must remain inside its bundle".into(),
                ));
            }
            prepared.push(PreparedPluginHook {
                plugin_id: manifest
                    .get("slug")
                    .and_then(Value::as_str)
                    .unwrap_or("local-plugin")
                    .to_string(),
                manifest: manifest.clone(),
                id: hook
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("hook")
                    .to_string(),
                name: hook
                    .get("displayName")
                    .and_then(Value::as_str)
                    .unwrap_or(entrypoint_name)
                    .to_string(),
                event: hook
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or("before_task")
                    .to_string(),
                runtime: runtime.to_string(),
                path,
                bundle_dir: bundle_dir.clone(),
                args: string_array(hook.get("args")),
                required: hook
                    .get("required")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                timeout_seconds: hook
                    .get("timeoutSeconds")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .clamp(1, 120),
            });
        }
        Ok(prepared)
    }

    fn mcp_status_by_id(
        &self,
        plugin_id: &str,
        manifest: &Value,
        db: &Database,
    ) -> AppResult<HashMap<String, crate::models::plugin::PluginMcpStatus>> {
        if !PluginMcpService::has_servers(manifest) {
            return Ok(HashMap::new());
        }
        let bundle_dir = PluginMcpService::bundle_dir(manifest)?;
        let tests = crate::services::connection_test::ConnectionTestService::new()
            .list(db)
            .unwrap_or_default();
        Ok(PluginMcpService::new()
            .status(plugin_id, manifest, &bundle_dir)?
            .into_iter()
            .map(|mut status| {
                status.last_test = tests
                    .get(
                        &crate::services::connection_test::ConnectionTestService::plugin_mcp_key(
                            plugin_id, &status.id,
                        ),
                    )
                    .or_else(|| {
                        tests.get(
                            &crate::services::connection_test::ConnectionTestService::mcp_key(
                                &status.id,
                            ),
                        )
                    })
                    .map(|record| record.summary());
                (status.id.clone(), status)
            })
            .collect())
    }
}

fn validate_delivery_contract(manifest: &Value, errors: &mut Vec<String>) {
    let Some(value) = manifest
        .get("deliveryContract")
        .or_else(|| manifest.get("deliverableContract"))
    else {
        return;
    };
    let Some(contract) = value.as_object() else {
        errors.push("deliveryContract must be a JSON object".into());
        return;
    };
    let clauses = std::iter::once(contract).chain(
        contract
            .get("rules")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object),
    );
    if contract.get("rules").is_some_and(|rules| !rules.is_array()) {
        errors.push("deliveryContract.rules must be a JSON array".into());
    } else if contract
        .get("rules")
        .and_then(Value::as_array)
        .is_some_and(|rules| rules.iter().any(|rule| !rule.is_object()))
    {
        errors.push("deliveryContract.rules entries must be JSON objects".into());
    }
    for clause in clauses {
        for key in ["whenAny", "whenAll", "requiredFormats"] {
            if let Some(value) = clause.get(key) {
                let valid = value.as_str().is_some()
                    || value.as_array().is_some_and(|items| {
                        items
                            .iter()
                            .all(|item| item.as_str().is_some_and(|text| !text.trim().is_empty()))
                    });
                if !valid {
                    errors.push(format!("deliveryContract.{key} must contain strings"));
                }
            }
        }
        for key in [
            "requireAction",
            "requiresWorkspaceChange",
            "requireDesignIr",
        ] {
            if clause.get(key).is_some_and(|value| !value.is_boolean()) {
                errors.push(format!("deliveryContract.{key} must be a boolean"));
            }
        }
        if let Some(groups) = clause.get("requiredAnyOf") {
            let valid = groups.as_array().is_some_and(|groups| {
                groups.iter().all(|group| {
                    let formats = group
                        .as_object()
                        .and_then(|object| object.get("formats"))
                        .unwrap_or(group);
                    formats.as_array().is_some_and(|formats| {
                        !formats.is_empty()
                            && formats.iter().all(|format| {
                                format.as_str().is_some_and(|text| !text.trim().is_empty())
                            })
                    })
                })
            });
            if !valid {
                errors.push(
                    "deliveryContract.requiredAnyOf must contain non-empty format groups".into(),
                );
            }
        }
    }
}

fn integration_state_from_mcp(
    status: &crate::models::plugin::PluginMcpStatus,
    auth_type: &str,
) -> (String, String) {
    if !status.configured {
        return (
            "disconnected".into(),
            "Le connecteur MCP autorisé doit être configuré.".into(),
        );
    }
    if !status.enabled {
        return (
            "disabled".into(),
            "Le connecteur est installé mais désactivé.".into(),
        );
    }
    match status.last_test.as_ref() {
        Some(test) if test.ok => (
            "connected".into(),
            if test.message.is_empty() {
                "Connexion MCP testée avec succès.".into()
            } else {
                test.message.clone()
            },
        ),
        Some(test) => (
            "failed".into(),
            if test.message.is_empty() {
                "Dernier test de connexion MCP en échec.".into()
            } else {
                format!("Dernier test en échec : {}", test.message)
            },
        ),
        None if auth_type == "oauth" => (
            "configured".into(),
            "Connecteur MCP prêt. Le compte OAuth n’est pas encore authentifié — testez ou connectez le fournisseur.".into(),
        ),
        None => (
            "configured".into(),
            "Outils MCP installés, connexion non testée.".into(),
        ),
    }
}

fn parse_hooks(manifest: &Value) -> Vec<PluginHookStatus> {
    manifest
        .get("hooks")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|hook| PluginHookStatus {
            id: hook
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("hook")
                .to_string(),
            name: hook
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("Action automatique")
                .to_string(),
            event: hook
                .get("event")
                .and_then(Value::as_str)
                .unwrap_or("before_task")
                .to_string(),
            enabled: hook.get("enabled").and_then(Value::as_bool) != Some(false),
            required: hook
                .get("required")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        })
        .collect()
}

fn parse_schedule_templates(manifest: &Value) -> Vec<PluginScheduleTemplate> {
    manifest
        .get("scheduledTaskTemplates")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|template| PluginScheduleTemplate {
            id: template
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("schedule")
                .to_string(),
            name: template
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Tâche planifiée")
                .to_string(),
            description: template
                .get("description")
                .and_then(Value::as_str)
                .map(str::to_string),
            instructions: template
                .get("instructions")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            cron_or_event: template
                .get("cronOrEvent")
                .and_then(Value::as_str)
                .unwrap_or("every day")
                .to_string(),
            plugin_or_mode: template
                .get("pluginOrMode")
                .and_then(Value::as_str)
                .map(str::to_string),
            offline_behavior: template
                .get("offlineBehavior")
                .and_then(Value::as_str)
                .unwrap_or("run_on_wake")
                .to_string(),
            overlap_policy: template
                .get("overlapPolicy")
                .and_then(Value::as_str)
                .unwrap_or("queue")
                .to_string(),
        })
        .collect()
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn safe_string_array(value: &Value, max_items: usize, max_length: usize) -> bool {
    value.as_array().is_some_and(|values| {
        values.len() <= max_items
            && values.iter().all(|value| {
                value.as_str().is_some_and(|value| {
                    value.len() <= max_length
                        && !value.contains('\0')
                        && !value.contains('\n')
                        && !value.contains('\r')
                })
            })
    })
}

fn valid_slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
        && !value.starts_with('-')
        && !value.ends_with('-')
        && !value.contains("--")
}

/// Open Workflow Specification document/task identifiers (namespace, name, task keys).
fn valid_ows_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric()
                || character == '-'
                || character == '_'
                || character == '.'
        })
        && !value.starts_with('.')
        && !value.ends_with('.')
}

fn friendly_name(provider: &str) -> String {
    provider
        .split('-')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn env_var_present(key: &str) -> bool {
    std::env::var(key)
        .ok()
        .is_some_and(|value| !value.trim().is_empty())
}

fn shared_runtime_resource_status(
    db: &Database,
    runtime_id: &str,
    notes: &str,
    optional: bool,
) -> (String, String, Option<String>) {
    let status: Option<String> = db
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT status FROM runtime_registry WHERE runtime_id = ?1",
            rusqlite::params![runtime_id],
            |row| row.get(0),
        )
        .ok();
    let detail = if notes.is_empty() {
        format!("Runtime partagé `{runtime_id}`.")
    } else {
        notes.to_string()
    };
    let settings_hint = Some(
        "Installez ou mettez à jour le runtime dans Réglages → Données locales → Runtimes.".into(),
    );
    match status.as_deref() {
        Some("installed") => ("ready".into(), detail, None),
        Some("installing") | Some("updating") => (
            "needs_setup".into(),
            "Installation du runtime partagé en cours.".into(),
            settings_hint,
        ),
        Some("broken") => (
            "needs_setup".into(),
            format!("Runtime partagé en erreur — {detail}"),
            settings_hint,
        ),
        _ if optional => (
            "inactive".into(),
            format!("Non installé — {detail}"),
            settings_hint,
        ),
        _ => (
            "needs_setup".into(),
            format!("Runtime partagé requis non installé — {detail}"),
            settings_hint,
        ),
    }
}

fn resource_https_url(resource: &Value) -> Option<String> {
    let raw = resource.get("url").and_then(Value::as_str)?.trim();
    if raw.len() > 2048 {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    (parsed.scheme() == "https").then(|| parsed.to_string())
}

fn api_key_available(key: &str) -> bool {
    if env_var_present(key) || env_var_present(&format!("BOB_{key}")) {
        return true;
    }
    let workspace = crate::services::workspace::WorkspaceService::new();
    workspace.mcp_env_key_present(key) || workspace.mcp_env_key_present(&format!("BOB_{key}"))
}

fn extract_env_key_hint(notes: &str) -> Option<String> {
    for token in notes.split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '/') {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
        if cleaned
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            && cleaned.contains('_')
            && cleaned.len() >= 6
            && (cleaned.contains("KEY") || cleaned.contains("TOKEN") || cleaned.contains("URL"))
        {
            return Some(cleaned.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_simulated_oauth_and_unsafe_hooks() {
        let manifest = serde_json::json!({
            "permissions": [],
            "integrations": [{"provider":"microsoft-graph","authType":"oauth","scopes":["mail.read"]}],
            "hooks": [{"id":"prepare","event":"before_task","entrypoint":"prepare"}]
        });
        let errors = PluginExtensionService::validate_schema(&manifest);
        assert!(errors
            .iter()
            .any(|error| error.contains("never simulates OAuth")));
        assert!(errors.iter().any(|error| error.contains("hook.execute")));
    }

    #[test]
    fn accepts_first_party_oauth_without_plugin_mcp() {
        let manifest = serde_json::json!({
            "permissions": [{"type":"network.request"}],
            "integrations": [{
                "provider": "onenote",
                "displayName": "Microsoft OneNote",
                "authType": "oauth",
                "scopes": ["Notes.Read", "Notes.ReadWrite"],
                "optional": true
            }]
        });
        assert!(PluginExtensionService::validate_schema(&manifest).is_empty());
    }

    #[test]
    fn validates_delivery_contract_schema() {
        let valid = serde_json::json!({
            "deliveryContract": {
                "rules": [{
                    "whenAny": ["diagramme"],
                    "requireAction": true,
                    "requiredFormats": ["svg", "png"],
                    "requiredAnyOf": [{"label":"source", "formats":["d2", "mmd"]}]
                }]
            }
        });
        assert!(PluginExtensionService::validate_schema(&valid).is_empty());

        let invalid = serde_json::json!({
            "deliveryContract": {
                "rules": "always",
                "requiredFormats": ["pdf", 42],
                "requiresWorkspaceChange": "yes"
            }
        });
        let errors = PluginExtensionService::validate_schema(&invalid);
        assert!(errors.iter().any(|error| error.contains("rules")));
        assert!(errors.iter().any(|error| error.contains("requiredFormats")));
        assert!(errors
            .iter()
            .any(|error| error.contains("requiresWorkspaceChange")));
    }

    #[test]
    fn accepts_builtin_computer_use_mcp_without_local_plugin_server() {
        let manifest = serde_json::json!({
            "permissions": [{"type":"browser.control"}],
            "browserExtensions": [{
                "id": "desktop",
                "displayName": "Contrôle bureau",
                "capability": "computer_use",
                "mcpServer": "bob-work-computer-use",
                "required": true
            }]
        });
        assert!(PluginExtensionService::validate_schema(&manifest).is_empty());
    }

    #[test]
    fn accepts_builtin_chrome_mcp_without_local_plugin_server() {
        let manifest = serde_json::json!({
            "permissions": [{"type":"browser.control"}],
            "browserExtensions": [{
                "id": "chrome",
                "displayName": "Contrôle Google Chrome",
                "capability": "chrome",
                "mcpServer": "bob-work-chrome-control",
                "required": true
            }]
        });
        assert!(PluginExtensionService::validate_schema(&manifest).is_empty());
    }

    #[test]
    fn accepts_a_complete_agentic_extension_manifest() {
        let manifest = serde_json::json!({
            "bundlePath": "/tmp/example",
            "permissions": [
                {"type":"mcp.connect"}, {"type":"command.execute"},
                {"type":"hook.execute"}, {"type":"browser.control"}
            ],
            "entrypoints": [{"name":"prepare","runtime":"python3","path":"scripts/prepare.py"}],
            "mcpServers": {"cloud":{"command":"python3","args":["mcp/server.py"]}},
            "integrations": [{"provider":"cloud-account","authType":"oauth","mcpServer":"cloud","scopes":["read"]}],
            "browserExtensions": [{"id":"cloud-console","displayName":"Console cloud","capability":"computer_use","mcpServer":"cloud"}],
            "hooks": [{"id":"prepare","displayName":"Préparer le contexte","event":"before_task","entrypoint":"prepare"}],
            "scheduledTaskTemplates": [{"id":"weekly-review","name":"Revue cloud","instructions":"Analyse les changements.","cronOrEvent":"every week"}],
            "workflows": [{
                "document": {
                    "dsl": "1.0.0",
                    "namespace": "bob.work.plugins",
                    "name": "weekly-cloud-review",
                    "version": "1.0.0",
                    "title": "Weekly cloud review",
                    "summary": "Review architecture drift and prepare a summary."
                },
                "schedule": { "cron": "0 9 * * 1" },
                "do": [
                    {
                        "collect": {
                            "set": { "phase": "collect" },
                            "metadata": { "description": "Collect signals" }
                        }
                    },
                    {
                        "summarize": {
                            "call": "http",
                            "with": {
                                "method": "get",
                                "endpoint": { "uri": "https://example.com/summary" }
                            },
                            "metadata": { "description": "Summarize findings" }
                        }
                    }
                ]
            }]
        });
        assert!(PluginExtensionService::validate_schema(&manifest).is_empty());
    }

    #[test]
    fn refuses_invalid_workflows() {
        let missing_document = serde_json::json!({
            "workflows": [{"do": [{"only": {"set": {"ok": true}}}]}]
        });
        let errors = PluginExtensionService::validate_schema(&missing_document);
        assert!(errors
            .iter()
            .any(|error| error.contains("Open Workflow Specification document")));

        let missing_do = serde_json::json!({
            "workflows": [{
                "document": {
                    "dsl": "1.0.0",
                    "namespace": "bob.work",
                    "name": "broken",
                    "version": "1.0.0"
                }
            }]
        });
        let errors = PluginExtensionService::validate_schema(&missing_do);
        assert!(errors.iter().any(|error| error.contains("`do` task list")));

        let bad_dsl = serde_json::json!({
            "workflows": [{
                "document": {
                    "dsl": "0.8",
                    "namespace": "bob.work",
                    "name": "legacy",
                    "version": "1.0.0"
                },
                "do": [{"only": {"set": {"ok": true}}}]
            }]
        });
        let errors = PluginExtensionService::validate_schema(&bad_dsl);
        assert!(errors.iter().any(|error| error.contains("DSL 1.x")));
    }

    fn temp_db() -> crate::db::Database {
        let db = crate::db::Database::new_in_memory().expect("in-memory db");
        db.run_migrations().expect("migrations");
        db
    }

    fn temp_bob() -> (std::path::PathBuf, crate::services::bob::BobService) {
        let root =
            std::env::temp_dir().join(format!("bob-work-browser-ext-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("temp dir");
        (root.clone(), crate::services::bob::BobService::new(&root))
    }

    fn browser_manifest(capability: &str, required: bool) -> serde_json::Value {
        serde_json::json!({
            "permissions": [{"type":"browser.control"}],
            "browserExtensions": [{
                "id": "desktop-control",
                "displayName": "Contrôle bureau",
                "capability": capability,
                "required": required
            }]
        })
    }

    fn set_computer_use_enabled(db: &crate::db::Database, enabled: bool) {
        crate::services::settings::SettingsService::new()
            .update_key(
                db,
                "computer_use_enabled",
                if enabled { "true" } else { "false" },
            )
            .expect("update computer_use_enabled");
    }

    fn set_chrome_control_enabled(db: &crate::db::Database, enabled: bool) {
        crate::services::settings::SettingsService::new()
            .update_key(
                db,
                "chrome_control_enabled",
                if enabled { "true" } else { "false" },
            )
            .expect("update chrome_control_enabled");
    }

    fn set_web_enabled(db: &crate::db::Database, enabled: bool) {
        crate::services::settings::SettingsService::new()
            .update_key(db, "web_enabled", if enabled { "true" } else { "false" })
            .expect("update web_enabled");
    }

    #[test]
    fn browser_extension_requires_computer_use_setting() {
        let db = temp_db();
        let (_root, bob) = temp_bob();
        let manifest = browser_manifest("computer_use", true);
        set_computer_use_enabled(&db, false);

        let status = PluginExtensionService::new()
            .status("plugin-desktop", &manifest, &db, &bob)
            .expect("status");
        assert_eq!(status.browser_extensions.len(), 1);
        assert_eq!(status.browser_extensions[0].state, "disabled");
        assert!(status.browser_extensions[0]
            .message
            .to_lowercase()
            .contains("réglages"));

        set_computer_use_enabled(&db, true);
        let status = PluginExtensionService::new()
            .status("plugin-desktop", &manifest, &db, &bob)
            .expect("status");
        // Setting on: ready only if MCP + Accessibilité OK; otherwise disconnected
        // (MCP missing and/or TCC denied) — never pretend ready without TCC.
        let state = status.browser_extensions[0].state.as_str();
        let message = status.browser_extensions[0].message.to_lowercase();
        assert!(matches!(state, "disconnected" | "ready"));
        assert_ne!(state, "disabled");
        if state == "ready" {
            assert!(message.contains("accessibilité") || message.contains("accord"));
        } else {
            assert!(
                message.contains("bob-work-computer-use")
                    || message.contains("accessibilité")
                    || message.contains("autorisez")
            );
        }
    }

    #[test]
    fn browser_extension_requires_chrome_control_setting() {
        let db = temp_db();
        let (_root, bob) = temp_bob();
        let manifest = browser_manifest("chrome", true);
        set_chrome_control_enabled(&db, false);

        let status = PluginExtensionService::new()
            .status("plugin-chrome", &manifest, &db, &bob)
            .expect("status");
        assert_eq!(status.browser_extensions[0].state, "disabled");

        set_chrome_control_enabled(&db, true);
        let status = PluginExtensionService::new()
            .status("plugin-chrome", &manifest, &db, &bob)
            .expect("status");
        let state = status.browser_extensions[0].state.as_str();
        let message = status.browser_extensions[0].message.to_lowercase();
        assert!(matches!(state, "disconnected" | "ready"));
        assert_ne!(state, "disabled");
        if state == "ready" {
            assert!(message.contains("automatisation") || message.contains("accord"));
        } else {
            assert!(
                message.contains("chrome")
                    || message.contains("automatisation")
                    || message.contains("autorisez")
            );
        }
    }

    #[test]
    fn generic_browser_extension_follows_web_setting() {
        let db = temp_db();
        let (_root, bob) = temp_bob();
        let manifest = browser_manifest("browser", false);
        set_web_enabled(&db, false);

        let status = PluginExtensionService::new()
            .status("plugin-browser", &manifest, &db, &bob)
            .expect("status");
        assert_eq!(status.browser_extensions[0].state, "disabled");

        set_web_enabled(&db, true);
        let status = PluginExtensionService::new()
            .status("plugin-browser", &manifest, &db, &bob)
            .expect("status");
        assert_eq!(status.browser_extensions[0].state, "ready");
    }

    #[test]
    fn mcp_integration_state_distinguishes_configured_connected_and_failed() {
        let base = crate::models::plugin::PluginMcpStatus {
            id: "s".into(),
            name: "S".into(),
            description: None,
            transport: "stdio".into(),
            tools: vec![],
            configured: true,
            enabled: true,
            required: true,
            last_test: None,
        };
        let (state, message) = integration_state_from_mcp(&base, "oauth");
        assert_eq!(state, "configured");
        assert!(message.contains("OAuth") || message.contains("authentifié"));

        let mut tested = base.clone();
        tested.last_test = Some(crate::models::plugin::ConnectionTestSummary {
            ok: true,
            message: "ok".into(),
            tested_at: "now".into(),
            tools: vec![],
        });
        assert_eq!(integration_state_from_mcp(&tested, "mcp").0, "connected");

        tested.last_test = Some(crate::models::plugin::ConnectionTestSummary {
            ok: false,
            message: "refused".into(),
            tested_at: "now".into(),
            tools: vec![],
        });
        let (failed_state, failed_message) = integration_state_from_mcp(&tested, "mcp");
        assert_eq!(failed_state, "failed");
        assert!(failed_message.contains("refused"));
    }

    #[test]
    fn web_reference_sources_are_ready_documentation_not_inactive_connectors() {
        let db = temp_db();
        let (_root, bob) = temp_bob();
        let manifest = serde_json::json!({
            "resources": [
                {
                    "kind": "web-reference",
                    "label": "IBM Garage",
                    "url": "https://www.ibm.com/garage",
                    "optional": true
                },
                {
                    "kind": "web-reference",
                    "label": "Broken",
                    "url": "javascript:alert(1)",
                    "optional": true
                }
            ]
        });
        let status = PluginExtensionService::new()
            .resource_status("builtin-ibm-agentic-designer", &manifest, &db, &bob)
            .expect("status");
        assert_eq!(status[0].state, "ready");
        assert!(status[0]
            .configure_url
            .as_deref()
            .is_some_and(|url| url.starts_with("https://www.ibm.com/garage")));
        assert!(status[0].message.contains("Référence officielle"));
        assert_eq!(status[1].state, "needs_setup");
        assert!(status[1].configure_url.is_none());
    }
}
