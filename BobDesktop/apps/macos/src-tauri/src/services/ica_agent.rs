//! Agno-backed agent harness for OpenAI-compatible model endpoints.
//!
//! Entered whenever `agent_provider=ica` (see `uses_agno_agent_runtime`). That
//! IPC flag selects Agno for IBM ICA, local Ollama, and custom HTTPS endpoints;
//! `ica_endpoint_kind` only chooses the Model Router credentials/URL. Bob Shell
//! never enters this module.

use crate::error::{AppError, AppResult};
use crate::services::bob::{
    mode_allows_execution, BobActivityEvent, BobRunOptions, BobService, BobSession,
    BobSessionDoneEvent, FileChange, PackAgentRuntimeDefinition,
};
use crate::services::ica;
use crate::services::mcp_gateway::{DiscoveredMcpTool, McpGatewayService};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager};
use tokio::sync::oneshot;
use tracing::{error, info};

const MAX_AGENT_TURNS: i64 = 100;
const TOOL_OUTPUT_CHARS: usize = 24_000;
// Artifact exporters, document renderers and plugin validation commands can
// legitimately take several minutes. Keep this aligned with the bridge's
// normal command budget instead of terminating Agno work after 90 seconds.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);
const WEB_FETCH_CHARS: usize = 20_000;
const DEFAULT_READ_ONLY_WEB_FETCH_BUDGET: u64 = 24;
#[cfg(test)]
const HISTORY_MESSAGES: usize = 12;
#[cfg(test)]
const HISTORY_CHARS: usize = 8_000;
const MAX_NATIVE_MCP_TOOLS: usize = 48;
const MAX_MCP_SERVERS_PROBED: usize = 16;
/// Returned to the Agno loop when a composer permission card was emitted.
pub(crate) const PERMISSION_WAIT_SENTINEL: &str = "__BOB_WORK_PERMISSION_WAIT__";

fn read_only_web_fetch_budget() -> u64 {
    read_only_web_fetch_budget_from(
        std::env::var("BOB_WORK_READ_ONLY_WEB_FETCH_BUDGET")
            .ok()
            .as_deref(),
    )
}

fn read_only_web_fetch_budget_from(value: Option<&str>) -> u64 {
    value
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(DEFAULT_READ_ONLY_WEB_FETCH_BUDGET)
}

fn deliverable_paths_from_changes(changes: &[FileChange]) -> Vec<String> {
    crate::services::bob::filter_accessible_deliverable_paths(
        changes
            .iter()
            .filter(|change| matches!(change.change_type.as_str(), "created" | "modified"))
            .map(|change| change.path.clone())
            .collect(),
    )
}

pub fn start_streaming_session<R: tauri::Runtime>(
    service: &BobService,
    app_handle: tauri::AppHandle<R>,
    session_id: String,
    conversation_id: String,
    mode: String,
    prompt: String,
    project_path: Option<String>,
    options: BobRunOptions,
) -> AppResult<()> {
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    {
        let mut sessions = service.sessions.lock().unwrap();
        sessions.insert(
            session_id.clone(),
            BobSession {
                id: session_id.clone(),
                conversation_id: conversation_id.clone(),
                mode: mode.clone(),
                cancel_tx: Some(cancel_tx),
                stdin_tx: None,
                acp_tx: None,
                uses_acp: false,
                task_id: options.task_id.clone(),
                run_id: options.run_id.clone(),
            },
        );
    }
    if let Some(task_id) = options.task_id.as_deref() {
        service.set_task_approval(task_id, options.task_approval.clone());
        service.set_permission_resume_template(
            task_id,
            crate::services::bob::PendingBobLaunch {
                session_id: session_id.clone(),
                conversation_id: conversation_id.clone(),
                mode: mode.clone(),
                prompt: prompt.clone(),
                project_path: project_path.clone(),
                options: options.clone(),
            },
        );
    }

    tauri::async_runtime::spawn(async move {
        // Match Bob Shell's lifecycle: snapshot before before_task hooks so
        // hook-created artifacts, command outputs and model edits are all
        // published from one final workspace diff.
        let initial_workspace =
            crate::services::bob::snapshot_workspace(project_path.as_deref().map(Path::new));
        let mut cancelled_before_hook = false;
        let before_hook = if options.sandbox_mode || !mode_allows_execution(&mode) {
            // Bob disables host-side plugin hooks in sandbox mode as well.
            Ok(())
        } else {
            tokio::select! {
                _ = &mut cancel_rx => {
                    cancelled_before_hook = true;
                    Ok(())
                }
                result = crate::services::bob::run_plugin_hooks(
                    &app_handle,
                    &options.plugin_hooks,
                    "before_task",
                    &session_id,
                    &conversation_id,
                    options.task_id.as_deref(),
                    options.run_id.as_deref(),
                ) => result,
            }
        };
        let mut outcome = if cancelled_before_hook {
            RunOutcome {
                success: false,
                output: String::new(),
                error: None,
                cancelled: true,
                awaiting_permission: false,
                file_changes: vec![],
            }
        } else {
            match before_hook {
                Err(error) => RunOutcome {
                    success: false,
                    output: String::new(),
                    error: Some(error),
                    cancelled: false,
                    awaiting_permission: false,
                    file_changes: vec![],
                },
                Ok(()) => tokio::select! {
                    _ = &mut cancel_rx => RunOutcome {
                        success: false,
                        output: String::new(),
                        error: None,
                        cancelled: true,
                        awaiting_permission: false,
                        file_changes: vec![],
                    },
                    result = run_agent(
                        app_handle.clone(),
                        session_id.clone(),
                        conversation_id.clone(),
                        mode.clone(),
                        prompt,
                        project_path.clone(),
                        options.clone(),
                    ) => result.unwrap_or_else(|error| {
                        error!("Agno agent failed: {error}");
                        RunOutcome {
                            success: false,
                            output: String::new(),
                            error: Some(error.to_string()),
                            cancelled: false,
                            awaiting_permission: false,
                            file_changes: vec![],
                        }
                    }),
                },
            }
        };

        let hook_event = if outcome.success {
            "after_task"
        } else {
            "task_error"
        };
        if !options.sandbox_mode
            && mode_allows_execution(&mode)
            && !outcome.cancelled
            && !outcome.awaiting_permission
        {
            tokio::select! {
                _ = &mut cancel_rx => {
                    outcome.success = false;
                    outcome.cancelled = true;
                    outcome.error = None;
                }
                result = crate::services::bob::run_plugin_hooks(
                    &app_handle,
                    &options.plugin_hooks,
                    hook_event,
                    &session_id,
                    &conversation_id,
                    options.task_id.as_deref(),
                    options.run_id.as_deref(),
                ) => if let Err(error) = result {
                    outcome.success = false;
                    outcome.error = Some(error);
                }
            }
        }

        let file_changes = crate::services::bob::filter_published_file_changes(
            crate::services::bob::workspace_file_changes(
                project_path.as_deref().map(Path::new),
                &initial_workspace,
            ),
        );
        let (file_changes, _removed_unauthorized) =
            crate::services::bob::revert_unauthorized_workspace_writes(
                file_changes,
                !permission_group_allowed(&options, "edit"),
            );
        outcome.file_changes = file_changes;

        if outcome.success && !outcome.cancelled && !outcome.awaiting_permission {
            // Agno may finish after its last todo_write without publishing a
            // closing todo snapshot. Record the mode so a Plan proposal never
            // completes its future implementation steps in the live/history UI.
            emit_harness_activity(
                &app_handle,
                &session_id,
                &conversation_id,
                options.task_id.as_deref(),
                "session_completed",
                Some("Tâche terminée"),
                None,
                None,
                json!({ "status": "success", "runtime": "agno", "mode": mode }),
            );
        }

        let mut deliverable_paths = deliverable_paths_from_changes(&outcome.file_changes);
        let _ = crate::services::bob::supervise_delivery_publication(
            &mut deliverable_paths,
            &mut outcome.file_changes,
            &outcome.output,
            project_path.as_deref().map(Path::new),
            options.task_id.as_deref(),
        );
        let display_output =
            crate::services::bob::strip_machine_payloads_for_display(&outcome.output);
        let display_output = crate::services::bob::strip_redundant_deliverable_links(
            &display_output,
            &deliverable_paths,
        );
        let display_output = crate::services::bob::append_verified_deliverable_links(
            &display_output,
            &deliverable_paths,
        );

        let _ = app_handle.emit(
            "bob-session-done",
            BobSessionDoneEvent {
                        awaiting_permission: outcome.awaiting_permission, outcome: None,
                session_id: session_id.clone(),
                conversation_id: conversation_id.clone(),
                success: outcome.success,
                full_output: display_output,
                error: outcome.error,
                task_id: options.task_id.clone(),
                run_id: options.run_id.clone(),
                shell_task_id: None,
                workspace_path: project_path,
                deliverable_paths,
                file_changes: outcome.file_changes,
                cancelled: outcome.cancelled,
                agent_provider: Some("ica".into()),
                mode: Some(mode.clone()),
            }.normalized(),
        );
        let service = app_handle.state::<BobService>();
        service.sessions.lock().unwrap().remove(&session_id);
        if let Some(task_id) = options.task_id.as_deref() {
            if let Some((group, duration)) = service.take_permission_grant(task_id) {
                let db = app_handle.state::<crate::db::Database>();
                let _ = service.start_composer_permission_resume(
                    app_handle.clone(),
                    &db,
                    task_id,
                    &group,
                    &duration,
                );
                let _ = app_handle.emit("task-updated", task_id);
            } else if outcome.awaiting_permission {
                // Keep resume template + task approval until the user decides.
            } else if service.session_id_for_task(task_id).is_none() {
                service.clear_task_approval(task_id);
                service.clear_permission_resume(task_id);
            }
        }
    });

    Ok(())
}

struct RunOutcome {
    success: bool,
    output: String,
    error: Option<String>,
    cancelled: bool,
    awaiting_permission: bool,
    file_changes: Vec<FileChange>,
}

impl RunOutcome {
    fn from_evaluation(output: String, awaiting_permission: bool, evaluation: &crate::services::goal_evaluator::GoalEvaluation, file_changes: Vec<FileChange>) -> Self {
        let (success, error) = if awaiting_permission { (false, None) } else { evaluation.constrain_outcome(true, None) };
        Self { success, output, error, cancelled: false, awaiting_permission, file_changes }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IcaMode {
    Ask,
    Plan,
    Orchestrator,
    Worker,
}

fn ica_mode(mode: &str) -> IcaMode {
    match mode.trim().to_ascii_lowercase().as_str() {
        "ask" | "quick_chat" => IcaMode::Ask,
        "plan" | "planning" => IcaMode::Plan,
        "worker" | "subagent" => IcaMode::Worker,
        _ => IcaMode::Orchestrator,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PlanTodo {
    id: String,
    content: String,
    status: String,
}

#[derive(Clone)]
pub(crate) struct AgentContext {
    workspace: PathBuf,
    initial_workspace: crate::services::bob::WorkspaceSnapshot,
    objective: String,
    mode: String,
    web_enabled: bool,
    allowed_permissions: Vec<String>,
    auto_approval: bool,
    todos: Vec<PlanTodo>,
    subagents_enabled: bool,
    auto_condense: bool,
    context_window: u64,
    allowed_roots: Vec<PathBuf>,
    skill_guides: String,
    plugin_manifests: Vec<Value>,
    pack_agents: Vec<PackAgentRuntimeDefinition>,
    extra_env: HashMap<String, String>,
    command_sandbox: Option<Arc<crate::security::terminal_sandbox::TerminalSandbox>>,
    mcp_enabled: bool,
    /// Discovered local MCP tools (Bob Shell catalog). Exposed via list/use_mcp_tool only
    /// on the Agno path (native `mcp__…` names exceed Bedrock's 64-char limit).
    mcp_catalog: Vec<DiscoveredMcpTool>,
    /// Present when this context is a spawned Agno worker (status-frame identity).
    #[cfg(test)]
    subagent_id: Option<String>,
    #[cfg(test)]
    subagent_label: Option<String>,
}

#[derive(Clone)]
pub(crate) struct LlmSession {
    credentials: ica::IcaCredentials,
    model: String,
    effort: String,
}

struct EcosystemContext {
    allowed_roots: Vec<PathBuf>,
    skill_guides: String,
    extra_env: HashMap<String, String>,
    mcp_catalog: Vec<DiscoveredMcpTool>,
    mcp_guide: String,
}

fn permission_group_allowed(options: &BobRunOptions, group: &str) -> bool {
    options.task_approval.auto_approval_enabled
        && options
            .task_approval
            .allowed_permissions
            .iter()
            .any(|item| item == group)
}

fn load_ecosystem<R: tauri::Runtime>(
    db: &crate::db::Database,
    workspace: &Path,
    prompt: &str,
    options: &BobRunOptions,
    app_handle: &tauri::AppHandle<R>,
) -> EcosystemContext {
    use tauri::Manager;

    let mut allowed_roots = vec![workspace.to_path_buf()];
    allowed_roots.extend(crate::services::ica_catalog::allowed_agent_roots());
    for root in crate::services::ica_catalog::skill_search_roots(Some(workspace), &[]) {
        if root.exists() {
            allowed_roots.push(root);
        }
    }
    for hook in &options.plugin_hooks {
        if hook.bundle_dir.exists() {
            allowed_roots.push(hook.bundle_dir.clone());
        }
    }
    for attachment in &options.attachment_paths {
        let path = PathBuf::from(attachment);
        if path.exists() {
            allowed_roots.push(path);
        }
    }
    allowed_roots.sort();
    allowed_roots.dedup();

    let mut extra_env = HashMap::new();
    for (key, value) in
        crate::services::workspace::WorkspaceService::new().mcp_env_for_bob_process()
    {
        extra_env.insert(key, value);
    }
    for (key, value) in &options.db_environment {
        extra_env.insert(key.clone(), value.clone());
    }
    if let Some(bob) = app_handle.try_state::<BobService>() {
        for (key, secret) in bob.integration_process_environment(&options.integration_ids) {
            extra_env.insert(key, secret.to_string());
        }
    }
    apply_mcp_host_context(&mut extra_env, options.allow_visible_chrome);

    let skill_allowed = permission_group_allowed(options, "skill");
    let mut skill_guides = String::new();
    // An explicit composer mention is itself the user's selection of that
    // installed resource. Preload its read-only guide even when autonomous
    // skill discovery is disabled; the `skill` permission still gates
    // list_skills/load_skill and every effectful tool remains independently
    // permission checked.
    let mut slugs = crate::services::ica_catalog::collect_mentioned_slugs(prompt);
    for hook in &options.plugin_hooks {
        if let Some(slug) = hook
            .manifest
            .get("slug")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            slugs.push(slug.to_string());
        } else {
            slugs.push(hook.plugin_id.clone());
        }
    }
    slugs.sort();
    slugs.dedup();

    if !slugs.is_empty() {
        let search_roots =
            crate::services::ica_catalog::skill_search_roots(Some(workspace), &allowed_roots);
        let guides = crate::services::ica_catalog::load_guides_for_slugs(&slugs, &search_roots);
        for (_, dir, _) in &guides {
            allowed_roots.push(dir.clone());
        }
        allowed_roots.sort();
        allowed_roots.dedup();

        skill_guides = guides
            .iter()
            .map(|(slug, dir, content)| {
                let kind = if crate::services::ica_catalog::is_ica_skill_slug(slug) {
                    "ICA skill"
                } else if dir.join(".bob-work-plugin.json").is_file()
                    || dir.join(".bob-work-plugin-id").is_file()
                {
                    "Bob Work plugin"
                } else {
                    "Bob Work skill"
                };
                format!(
                    "\n\n## {kind} `{slug}` (auto-loaded mention)\nRoot: {}\nRead every contract or reference file named by this guide before implementing, using paths relative to this root.\n\n{}",
                    dir.display(),
                    crate::services::ica_catalog::truncate_guide(content)
                )
            })
            .collect();
    }

    if skill_allowed {
        // Progressive disclosure: short catalog + tools list_skills / load_skill.
        let catalog = crate::services::workspace::WorkspaceService::new()
            .list_skills(workspace.to_str())
            .into_iter()
            .take(40)
            .map(|skill| {
                format!(
                    "- `{}` ({}) — {}",
                    skill.slug,
                    skill.scope,
                    skill.description.chars().take(100).collect::<String>()
                )
            })
            .collect::<Vec<_>>();
        if !catalog.is_empty() {
            skill_guides.push_str(
                "\n\n## Skills catalog (progressive)\n\
Use `list_skills` to search, then `load_skill` with a slug for the full SKILL.md and resources.\n",
            );
            skill_guides.push_str(&catalog.join("\n"));
        }
    }

    // Only describe integrations selected in the current prompt. BobRunOptions
    // also contains the globally available connectors, which must not cause all
    // connector guides to be injected into every Agno request.
    if let Some(bob) = app_handle.try_state::<BobService>() {
        let lines: Vec<String> = options
            .integration_ids
            .iter()
            .filter_map(|id| {
                let skill = crate::services::ica_catalog::integration_skill_slug(id)?;
                if !slugs.iter().any(|slug| slug == skill) || !bob.has_integration_credential(id) {
                    return None;
                }
                Some(format!(
                    "- `{id}` connected (skill `{skill}`; tokens available in run_command env)"
                ))
            })
            .collect();
        if !lines.is_empty() {
            skill_guides.push_str("\n\n## Connected integrations\n");
            skill_guides.push_str(&lines.join("\n"));
        }
    }

    let (mcp_catalog, mcp_guide) = if options.mcp_enabled {
        // A resumed run (e.g. after an approval) carries a control prompt; the
        // original objective still decides which MCP servers are in scope.
        discover_session_mcp(
            options
                .objective
                .as_deref()
                .filter(|objective| !objective.trim().is_empty())
                .unwrap_or(prompt),
            &options.attachment_paths,
            options.allow_visible_chrome,
            !options.sandbox_mode,
            &extra_env,
        )
    } else {
        (Vec::new(), String::new())
    };

    let _ = db;
    EcosystemContext {
        allowed_roots,
        skill_guides,
        extra_env,
        mcp_catalog,
        mcp_guide,
    }
}

fn apply_mcp_host_context(env: &mut HashMap<String, String>, allow_visible_chrome: bool) {
    // Match Bob Shell: prompt consent is authoritative and overrides any
    // inherited host config; test/prod AppleScript sockets must stay distinct.
    env.insert(
        "BOB_WORK_ALLOW_VISIBLE_CHROME".into(),
        if allow_visible_chrome { "1" } else { "0" }.into(),
    );
    env.extend(crate::app_identity::runtime_identity_env());
    #[cfg(target_os = "macos")]
    env.insert(
        "BOB_WORK_APPLESCRIPT_SOCKET".into(),
        crate::macos_applescript_bridge::socket_path_string(),
    );
}

fn host_mcp_server_map() -> serde_json::Map<String, Value> {
    let mut servers = serde_json::Map::new();
    let Some(home) = dirs::home_dir() else {
        return servers;
    };
    for path in [
        home.join(".bob/settings/mcp.json"),
        home.join(".bob/settings/mcp_settings.json"),
    ] {
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&content) else {
            continue;
        };
        let Some(map) = json
            .get("mcpServers")
            .or_else(|| json.get("servers"))
            .and_then(Value::as_object)
        else {
            continue;
        };
        for (name, server) in map {
            if server
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            // ICA gateway only speaks local stdio MCP (same as McpGatewayService).
            if server.get("url").and_then(Value::as_str).is_some() {
                continue;
            }
            if server
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .is_empty()
            {
                continue;
            }
            servers.insert(name.clone(), server.clone());
        }
    }
    servers
}

fn discover_session_mcp(
    prompt: &str,
    attachment_paths: &[String],
    chrome_enabled: bool,
    computer_use_enabled: bool,
    extra_env: &HashMap<String, String>,
) -> (Vec<DiscoveredMcpTool>, String) {
    let host = host_mcp_server_map();
    if host.is_empty() {
        return (
            Vec::new(),
            "\n\n## MCP\nNo local stdio MCP servers are configured in ~/.bob/settings/mcp.json."
                .into(),
        );
    }
    let plan = crate::services::mcp_lazy::plan_mcp_for_prompt(
        prompt,
        attachment_paths,
        chrome_enabled,
        computer_use_enabled,
    );
    let wants_chrome = prompt.to_ascii_lowercase().contains("chrome")
        || prompt
            .to_ascii_lowercase()
            .contains("builtin-chrome-control");
    if wants_chrome && !chrome_enabled {
        return (
            Vec::new(),
            "\n\n## MCP / Chrome\n\
Le plugin `@plugin:builtin-chrome-control` est mentionné, mais le contrôle Chrome est désactivé.\n\
Activez **Réglages → Contrôle de Chrome**, puis relancez. N’utilisez pas `web_fetch` pour cette tâche.\n"
                .into(),
        );
    }
    if plan.mode == crate::services::mcp_lazy::McpLoadMode::None {
        return (
            Vec::new(),
            format!(
                "\n\n## MCP\nLazy plan skipped MCP for this prompt ({})",
                plan.reason
            ),
        );
    }
    let filtered = crate::services::mcp_lazy::apply_mcp_plan(&host, &plan);
    let mut names: Vec<String> = filtered.keys().cloned().collect();
    names.sort();
    if names.len() > MAX_MCP_SERVERS_PROBED {
        names.truncate(MAX_MCP_SERVERS_PROBED);
    }
    let catalog = McpGatewayService::discover_catalog(&names, extra_env, MAX_NATIVE_MCP_TOOLS);
    let mut guide = format!(
        "\n\n## MCP (Bob Work native)\nLazy plan: {} ({:?}).\nServers probed: {}.\nUse `list_mcp_tools` / `use_mcp_tool` (server + tool). Listing only discovers tools; when the requested operation needs one, call `use_mcp_tool` yourself after discovery and use its result. Do not report that execution is unavailable merely because native `mcp__…` function names are absent: they are intentionally not registered on the Agno path (Bedrock tool-name length limit).\nOnly call `list_mcp_tools` with a server name from **Servers probed** above (or omit the server to list those). Never invent server names such as bob-work-image, bob-work-media, bob-work-attachments, or skill/plugin slugs. If the answer needs only an attached file already in the prompt, read that file — do not probe MCP.\n",
        plan.reason,
        plan.mode,
        if names.is_empty() {
            "(none)".into()
        } else {
            names.join(", ")
        }
    );
    if catalog.is_empty() {
        guide.push_str(
            "No tools could be listed from those servers. Use `list_mcp_tools` with a server name, or `use_mcp_tool` with tool=\"list\".\n",
        );
    } else {
        guide.push_str(&format!(
            "{} tool(s) discoverable this session (via list_mcp_tools):\n",
            catalog.len()
        ));
        for entry in catalog.iter().take(36) {
            let desc = if entry.description.is_empty() {
                String::new()
            } else {
                format!(" — {}", truncate(&entry.description, 120))
            };
            guide.push_str(&format!("- `{}.{}`{}\n", entry.server, entry.tool, desc));
        }
        if catalog.len() > 36 {
            guide.push_str(&format!(
                "- … +{} more (call list_mcp_tools)\n",
                catalog.len() - 36
            ));
        }
    }
    (catalog, guide)
}

async fn run_agent<R: tauri::Runtime>(
    app_handle: tauri::AppHandle<R>,
    session_id: String,
    conversation_id: String,
    mode: String,
    prompt: String,
    project_path: Option<String>,
    options: BobRunOptions,
) -> AppResult<RunOutcome> {
    use tauri::Manager;

    let db = app_handle.state::<crate::db::Database>();
    let settings = crate::services::settings::SettingsService::new().get(&db)?;
    let api_url = if options.ica_api_url.is_empty() {
        &settings.ica_api_url
    } else {
        &options.ica_api_url
    };
    let credentials = ica::resolve_credentials(api_url)?;
    let model = crate::services::ica::resolve_session_model(
        Some(options.ica_model.as_str()).filter(|value| !value.trim().is_empty()),
        &settings.ica_default_model,
    );
    let model = if model.trim().is_empty() {
        let listed = ica::list_models(&credentials).await?;
        ica::preferred_default_model(&listed, "")
            .ok_or_else(|| AppError::ValidationFailed("Aucun modèle ICA n’est configuré.".into()))?
    } else {
        model
    };
    let effort = crate::services::ica::resolve_session_effort(
        Some(options.ica_reasoning_effort.as_str()).filter(|value| !value.trim().is_empty()),
        &settings.ica_reasoning_effort,
    );
    let workspace = project_path
        .as_deref()
        .map(PathBuf::from)
        .filter(|path| path.is_dir())
        .ok_or_else(|| {
            AppError::ValidationFailed("Un espace de travail est requis pour l’agent Agno.".into())
        })?;

    let model_windows = ica::load_model_windows(&db);
    let context_window = ica::context_window_for(&model, &model_windows);
    let completion_token_budget = ica::completion_token_budget(&model, &effort, context_window);
    let initial_workspace = crate::services::bob::snapshot_workspace(Some(&workspace));
    let ecosystem = load_ecosystem(&db, &workspace, &prompt, &options, &app_handle);
    let command_sandbox = if options.sandbox_mode {
        let sandbox = crate::security::terminal_sandbox::TerminalSandbox::with_extra_reads(
            &workspace,
            Path::new("/bin/sh"),
            &ecosystem.allowed_roots,
        )?;
        crate::services::bob::link_sandbox_host_bob_platform(sandbox.home())?;
        Some(Arc::new(sandbox))
    } else {
        None
    };
    let ctx = AgentContext {
        workspace: workspace.clone(),
        initial_workspace: initial_workspace.clone(),
        objective: options.objective.clone().unwrap_or_else(|| prompt.clone()),
        mode: mode.clone(),
        web_enabled: settings.web_enabled,
        allowed_permissions: options.task_approval.allowed_permissions.clone(),
        auto_approval: options.task_approval.auto_approval_enabled,
        todos: Vec::new(),
        subagents_enabled: options.subagents_enabled,
        auto_condense: settings.auto_condense_enabled,
        context_window,
        allowed_roots: ecosystem.allowed_roots,
        skill_guides: format!("{}{}", ecosystem.skill_guides, ecosystem.mcp_guide),
        plugin_manifests: options.plugin_manifests.clone(),
        pack_agents: options.pack_agents.clone(),
        extra_env: ecosystem.extra_env,
        command_sandbox,
        mcp_enabled: options.mcp_enabled && settings.mcp_enabled,
        mcp_catalog: ecosystem.mcp_catalog,
        #[cfg(test)]
        subagent_id: None,
        #[cfg(test)]
        subagent_label: None,
    };

    let locale = crate::services::agent_locale::resolve_app_locale(&settings.language);
    let conv_service = crate::services::conversation::ConversationService::new();
    let context_state = conv_service
        .context_state(&db, &conversation_id)
        .unwrap_or_default();
    let history = conv_service
        .get_messages(&db, &conversation_id)
        .unwrap_or_default()
        .into_iter()
        .map(|item| (item.author, item.content))
        .collect::<Vec<_>>();
    let llm = LlmSession {
        credentials,
        model: model.clone(),
        effort: effort.clone(),
    };
    let sending_condense = crate::services::bob_context::is_native_condense_command(&prompt);
    let mut summary = context_state.summary.clone();
    let seconds_since_last = context_state
        .last_condensed_at
        .as_deref()
        .and_then(|value| {
            chrono::DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|when| {
                    (chrono::Utc::now() - when.with_timezone(&chrono::Utc)).num_seconds() as f64
                })
        });
    let budgets = crate::services::context_builder::ContextBudgets::from_settings(
        settings.auto_condense_threshold,
        Some(settings.context_hot_budget_tokens),
        Some(settings.context_memory_budget_tokens),
        Some(settings.context_agent_state_budget_tokens),
        Some(
            settings
                .context_reserve_completion_tokens
                .max(u64::from(completion_token_budget)),
        ),
    );
    let agent_state_block = options.task_id.as_deref().and_then(|task_id| {
        crate::services::agent_state::AgentStateStore::new()
            .get_by_task_id(&db, task_id)
            .ok()
            .flatten()
            .map(|state| {
                let mut block = crate::services::context_builder::agent_state_projection(
                    &state.goal.objective,
                    &state.execution.status,
                    state.execution.current_step.as_deref(),
                    &state.goal.constraints,
                    &state.context.unresolved_issues,
                );
                // Phase E: keep pending steps in the AgentState budget slice.
                if !state.plan.pending_steps.is_empty() {
                    block.push_str("\npending_steps: ");
                    block.push_str(&state.plan.pending_steps.join("; "));
                }
                block
            })
    });
    let hot_messages = history
        .iter()
        .map(
            |(author, content)| crate::services::context_builder::HotMessage {
                author: author.clone(),
                content: content.clone(),
            },
        )
        .collect::<Vec<_>>();

    let request_with_app_state = format!(
        "{}{}",
        prompt,
        crate::services::mcp_apps::model_context(&db, &conversation_id)
    );
    let mut built = crate::services::context_builder::ContextBuilder::build(
        crate::services::context_builder::ContextBuildInput {
            context_window,
            budgets: budgets.clone(),
            agent_state_block: agent_state_block.clone(),
            warm_summary: (!summary.trim().is_empty()).then_some(summary.clone()),
            hot_messages: hot_messages.clone(),
            instructions_and_request: request_with_app_state.clone(),
        },
    );
    info!(
        "ContextBuilder composition session={} util={:.3} hot={}/{} warm_tok={} prompt_tok={} safety_net={}",
        session_id,
        built.composition.utilization,
        built.composition.hot_messages_included,
        built.composition.hot_messages_available,
        built.composition.warm_memory_tokens,
        built.composition.prompt_tokens,
        built.needs_safety_net_compaction
    );

    if sending_condense
        || crate::services::context_builder::safety_net_should_compact(
            ctx.auto_condense,
            &built,
            false,
            seconds_since_last,
            crate::services::agent_state_contracts::ICA_AUTO_CONDENSE_COOLDOWN_SECS,
        )
    {
        if let Ok(next_summary) = condense_history(&llm, &history, &summary).await {
            if !next_summary.trim().is_empty() {
                summary = next_summary;
                let _ = conv_service.save_context_summary(
                    &db,
                    &conversation_id,
                    &summary,
                    &[],
                    context_state.version,
                );
                let _ = conv_service.mark_context_condensed(&db, &conversation_id);
                built = crate::services::context_builder::ContextBuilder::build(
                    crate::services::context_builder::ContextBuildInput {
                        context_window,
                        budgets,
                        agent_state_block,
                        warm_summary: Some(summary.clone()),
                        hot_messages,
                        instructions_and_request: request_with_app_state.clone(),
                    },
                );
            }
        }
        if sending_condense {
            return Ok(RunOutcome {
                success: true,
                output: "Contexte ICA condensé.".into(),
                error: None,
                cancelled: false,
                awaiting_permission: false,
                file_changes: vec![],
            });
        }
    }
    let instructions = system_prompt(&ctx, locale.as_str(), &effort);
    let user_prompt = built.user_prompt;
    let max_turns = options
        .max_turns
        .filter(|value| *value > 0)
        .unwrap_or(MAX_AGENT_TURNS)
        .min(MAX_AGENT_TURNS);

    info!(
        "Starting Agno agent session {} model={} effort={} mode={} endpoint_kind={} runtime=agno",
        session_id, model, effort, mode, settings.ica_endpoint_kind
    );

    if !crate::services::ica_agno::prefer_agno() {
        return Err(AppError::BobExecutionFailed(
            "L’ancien runtime interne (drive_turns) a été retiré. Retirez BOB_ICA_RUNTIME=legacy (Agno est le seul chemin)."
                .into(),
        ));
    }

    let mut harness = IcaHarnessSession::new(
        ctx,
        llm,
        options.task_id.clone(),
        instructions,
        user_prompt,
        max_turns,
    );
    harness.language = locale.as_str().to_string();
    harness.bot_scan_context = crate::services::moves::scan::context_for_conversation(&db, &conversation_id)?;
    // ContextBuilder may prepend history and state to the model prompt. Agent
    // routing must only inspect the current user request, otherwise words such
    // as "document" in prior context can spuriously force a Verifier.
    harness.current_user_prompt = harness.ctx.objective.clone();
    harness.request_requires_verifier =
        prompt_requires_independent_verifier(&harness.current_user_prompt);
    let (assistant_output, _tool_file_changes, awaiting_permission, plan_steps) =
        crate::services::ica_agno::run_session(
            app_handle.clone(),
            session_id.clone(),
            conversation_id.clone(),
            harness,
        )
        .await?;
    // Commands such as the Designer Sketch exporter create binary files outside
    // write_file. Diff the whole conversation workspace so every real output is
    // attached to the assistant message and can drive inline HTML previews.
    let file_changes = crate::services::bob::filter_published_file_changes(
        crate::services::bob::workspace_file_changes(Some(&workspace), &initial_workspace),
    );
    let (file_changes, _removed_unauthorized) =
        crate::services::bob::revert_unauthorized_workspace_writes(
            file_changes,
            !permission_group_allowed(&options, "edit"),
        );

    let evaluation = crate::services::goal_evaluator::GoalEvaluator::evaluate(
        &crate::services::goal_evaluator::GoalEvalInput {
            mode: mode.clone(),
            objective: options
                .task_id
                .as_deref()
                .and_then(|task_id| {
                    crate::services::task::TaskService::new()
                        .get_by_id(&db, task_id)
                        .ok()
                        .flatten()
                        .map(|task| task.objective)
                })
                .unwrap_or_else(|| prompt.clone()),
            cancelled: false,
            awaiting_permission,
            runtime_success: !awaiting_permission,
            error: None,
            plan_steps: plan_steps.clone(),
            file_changes_count: file_changes.len(),
            output_excerpt: assistant_output.chars().take(800).collect(),
        },
    );
    info!(
        "GoalEvaluator session={} verdict={} pending={} reason={}",
        session_id,
        evaluation.verdict.as_str(),
        evaluation.pending_steps.len(),
        evaluation.reason
    );
    if let Some(task_id) = options.task_id.as_deref() {
        if let Err(error) = crate::services::agent_state::AgentStateStore::new()
            .apply_goal_evaluation(&db, task_id, &evaluation, &plan_steps)
        {
            tracing::warn!("GoalEvaluator dual-write failed: {error}");
        }
    }

    Ok(RunOutcome::from_evaluation(assistant_output.trim().to_string(), awaiting_permission, &evaluation, file_changes))
}

/// Session handle used by the Agno sidecar to execute harness tools with the
/// same permissions, path rules and activity/plan events as `drive_turns`.
pub(crate) struct IcaHarnessSession {
    ctx: AgentContext,
    llm: LlmSession,
    pub task_id: Option<String>,
    instructions: String,
    prompt: String,
    current_user_prompt: String,
    pub(crate) bot_scan_context: Option<Value>,
    max_turns: i64,
    request_requires_verifier: bool,
    moves_approval_needs_clarification: bool,
    successful_moves_controls: std::collections::HashSet<String>,
    language: String,
}

fn pack_agent_tools(agent: &PackAgentRuntimeDefinition, available: &[String]) -> Vec<String> {
    if agent.capabilities.is_empty() {
        return available.to_vec();
    }
    let permits = |name: &str| {
        agent
            .capabilities
            .iter()
            .any(|capability| match capability.as_str() {
                "read" => matches!(
                    name,
                    "read_file" | "list_dir" | "list_skills" | "load_skill"
                ),
                "search" => matches!(name, "grep" | "glob"),
                "edit" => matches!(name, "write_file" | "edit_file"),
                "execute" => name == "run_command",
                "web" => matches!(name, "web_fetch" | "web_search"),
                "mcp" => {
                    matches!(name, "list_mcp_tools" | "use_mcp_tool") || name.starts_with("mcp__")
                }
                "todo" => name == "todo_write",
                // Nested delegation is intentionally excluded here. Imported
                // members are autonomous leaves unless a future pack-team schema
                // explicitly declares and bounds their delegates.
                "delegate" => false,
                _ => false,
            })
    };
    available
        .iter()
        .filter(|name| permits(name))
        .cloned()
        .collect()
}

fn pack_agent_team_definition(
    agents: &[PackAgentRuntimeDefinition],
    available_tools: &[String],
    platform_instructions: &str,
    max_turns: i64,
) -> Value {
    let members = agents
        .iter()
        .take(16)
        .map(|agent| {
            json!({
                "id": agent.id,
                "name": agent.name,
                "role": if agent.description.trim().is_empty() { "Imported specialist" } else { agent.description.as_str() },
                "tool_names": pack_agent_tools(agent, available_tools),
                "declared_tools": agent.tools,
                "permissions": agent.permissions,
                "output_formats": agent.output_formats,
                "delivery_contract": agent.delivery_contract,
                "verification_policy": agent.verification_policy,
                "instructions": format!(
                    "You are the autonomous Bob Work member `{}` imported from `{}`. Follow the imported definition below for the delegated objective. Bob Work platform policy and composer permissions always take precedence. Return concrete evidence and never claim actions that your tools did not complete. Expected output formats: {}. Delivery contract: {}. Verification policy: {}.\n\n<imported-agent-definition>\n{}\n</imported-agent-definition>",
                    agent.name,
                    agent.id,
                    agent.output_formats.join(", "),
                    agent.delivery_contract,
                    agent.verification_policy,
                    agent.instructions
                ),
            })
        })
        .collect::<Vec<_>>();
    json!({
        "name": "Bob Work Agent Coordinator",
        "description": "Coordinates explicitly selected named agents from installed capability packs.",
        "mode": "tasks",
        "max_parallelism": agents.len().clamp(1, 16),
        "max_iterations": max_turns.clamp(1, MAX_AGENT_TURNS),
        "tool_names": available_tools.iter().filter(|name| matches!(name.as_str(), "todo_write" | "read_file" | "list_dir" | "write_file" | "edit_file" | "run_command")).cloned().collect::<Vec<_>>(),
        "instructions": format!(
            "{}\n\nYou coordinate explicitly selected capability-pack agents. Each listed member is a real autonomous Agno member with its own name and instructions. Delegate the user objective to the selected member, or split independent scopes among selected members. Do not replace their work with a generic Researcher/Implementer/Verifier team. Wait for every required member and synthesize their evidence. When a member is advisory or read-only and the user requested workspace deliverables, use your coordinator tools to write the member's final content to the requested files before completion.",
            platform_instructions
        ),
        "members": members,
    })
}

impl IcaHarnessSession {
    pub(crate) fn new(
        ctx: AgentContext,
        llm: LlmSession,
        task_id: Option<String>,
        instructions: String,
        prompt: String,
        max_turns: i64,
    ) -> Self {
        let request_requires_verifier = prompt_requires_independent_verifier(&prompt);
        Self {
            ctx,
            llm,
            task_id,
            instructions,
            current_user_prompt: prompt.clone(),
            bot_scan_context: None,
            prompt,
            max_turns,
            request_requires_verifier,
            moves_approval_needs_clarification: false,
            successful_moves_controls: Default::default(),
            language: "en".into(),
        }
    }

    pub(crate) async fn prepare_mode<R: tauri::Runtime>(
        &mut self,
        app: &tauri::AppHandle<R>,
        session: &str,
        conversation: &str,
    ) -> Result<bool, String> {
        if !matches!(ica_mode(&self.ctx.mode), IcaMode::Plan) {
            return Ok(true);
        }
        let (guide, _) = self
            .execute_tool_with_events(
                app,
                session,
                conversation,
                "use_skill",
                &json!({"skill_name": "create-plan"}),
            )
            .await;
        if guide == PERMISSION_WAIT_SENTINEL {
            return Ok(false);
        }
        if guide.starts_with("ERROR:") {
            return Err(guide);
        }
        self.instructions.push_str("\n\n");
        self.instructions.push_str(&guide);
        Ok(true)
    }

    pub(crate) fn run_payload(&self) -> Value {
        // Ask + trivial chat (hello/hi): no tools — same spirit as Bob MCP lazy None.
        let tool_names = if matches!(ica_mode(&self.ctx.mode), IcaMode::Ask)
            && crate::services::mcp_lazy::is_trivial_chat(&self.prompt)
        {
            Vec::new()
        } else {
            tool_definitions(&self.ctx)
                .into_iter()
                .filter_map(|tool| {
                    tool.pointer("/function/name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .filter(|name| name != "web_search" || local_web_base(&self.llm.credentials.api_url).is_some())
                .collect::<Vec<_>>()
        };
        // Bedrock / ICA reject function names longer than 64 characters.
        debug_assert!(
            tool_names.iter().all(|name| name.chars().count() <= 64),
            "Agno tool name exceeds Bedrock 64-char limit: {:?}",
            tool_names.iter().find(|name| name.chars().count() > 64)
        );
        let restricted = matches!(ica_mode(&self.ctx.mode), IcaMode::Ask | IcaMode::Plan);
        let user_disabled_generic_subagents = prompt_disables_generic_subagents(&self.prompt);
        let subagents_enabled = if self.is_moves_owner() {
            // The durable owner stays available in chat. Independent work is
            // launched through manage_moves, with its own lifecycle and policy.
            false
        } else if restricted {
            self.ctx.subagents_enabled
                && permission_allowed(&self.ctx, "subagent")
                && !user_disabled_generic_subagents
        } else {
            !self.ctx.pack_agents.is_empty()
                || (self.ctx.subagents_enabled
                    && matches!(ica_mode(&self.ctx.mode), IcaMode::Orchestrator)
                    && permission_allowed(&self.ctx, "subagent")
                    && !user_disabled_generic_subagents)
        };
        let require_verifier = subagents_enabled
            && matches!(ica_mode(&self.ctx.mode), IcaMode::Orchestrator)
            && self.request_requires_verifier;
        let tool_budgets =
            if matches!(ica_mode(&self.ctx.mode), IcaMode::Orchestrator) && !require_verifier {
                json!({ "web_fetch": read_only_web_fetch_budget(), "web_search": 6 })
            } else {
                json!({})
            };
        let mut payload = json!({
            "op": "run",
            "mode": self.ctx.mode,
            "model": self.llm.model,
            "api_url": self.llm.credentials.api_url,
            "api_key": self.llm.credentials.api_key,
            "effort": ica::normalize_reasoning_effort(&self.llm.effort),
            "reasoning_effort": ica::reasoning_effort_for_model(
                &self.llm.model,
                &self.llm.credentials.api_url,
                &self.llm.effort,
            ),
            "token_parameter": ica::completion_token_parameter(&self.llm.model),
            "max_tokens": ica::completion_token_budget(
                &self.llm.model,
                &self.llm.effort,
                self.ctx.context_window,
            ),
            "context_window": self.ctx.context_window,
            "instructions": self.instructions,
            "capability_context": self.ctx.skill_guides,
            "prompt": self.prompt,
            "tool_names": tool_names,
            "tool_budgets": tool_budgets,
            "subagents_enabled": subagents_enabled,
            "moves_owner": self.is_moves_owner(),
            "current_user_prompt": self.current_user_prompt,
            "bot_scan_context": self.bot_scan_context,
            "language": self.language,
            "require_verifier": require_verifier,
            "max_turns": self.max_turns,
        });
        if subagents_enabled && !restricted && !self.ctx.pack_agents.is_empty() {
            payload["team_definition"] = pack_agent_team_definition(
                &self.ctx.pack_agents,
                &tool_names,
                &self.instructions,
                self.max_turns,
            );
        }
        payload
    }

    /// Ask may report a blocker or missing evidence without producing artifacts.
    /// Declared artifacts still go through the normal delivery validator.
    pub(crate) fn delivery_issues(&self, output: &str) -> Vec<String> {
        if self.is_moves_owner() && crate::services::bob::strip_machine_payloads_for_display(output).trim().is_empty() {
            return vec!["La réponse finale ne contient aucun texte visible pour l’utilisateur. Donne le résultat ou le blocage, pas seulement une enveloppe technique.".into()];
        }
        if let Some(issue) = self.moves_memory_issue(output) {
            return vec![issue];
        }
        if matches!(ica_mode(&self.ctx.mode), IcaMode::Ask)
            && crate::services::bob::parse_structured_delivery_result(output)
                .is_some_and(|result| result.deliverables.is_empty())
        {
            return Vec::new();
        }
        crate::services::bob::structured_delivery_issues(
            output,
            Some(self.workspace()),
            !self.required_pack_agent_names().is_empty(),
        )
    }

    pub(crate) fn repair_payload(&self, issues: &[String], attempt: u64) -> Value {
        let mut payload = self.run_payload();
        if self.is_moves_owner() {
            if let Some(action) = self.requested_moves_memory_action() {
                if !self.successful_moves_controls.contains(action) {
                    payload["moves_control_repair"] = Value::String(action.into());
                    payload["language"] = Value::String(self.memory_control_language().into());
                    if let Some(scope) = crate::services::moves::chat::infer_named_scope(&self.current_user_prompt) {
                        payload["moves_memory_scope"] = Value::String(scope);
                    }
                }
            }
            payload["prompt"] = Value::String(format!(
                "Complete this conversational request using the owner-scoped manage_moves controls. Do not inspect files, create an implementation plan or delegate verification. A saved note requires a successful remember call; forgetting requires forget. If the intended note is ambiguous or the operation fails, explain the blocker or ask one question instead of claiming success. After the confirmed control, reply in one short sentence in the user's language, without internal ids, field names or tool names.\n\nOriginal user request:\n{}\n\nUnresolved issues:\n- {}",
                self.current_user_prompt, issues.join("\n- ")
            ));
            return payload;
        }
        let plan = self.ctx.todos.iter().map(|todo| json!({
            "id": todo.id, "content": todo.content, "status": todo.status
        })).collect::<Vec<_>>();
        payload["prompt"] = Value::String(format!(
            "CORRECTION CIBLÉE — tentative {attempt}. Ne rejoue pas le plan et ne recommence pas les étapes déjà valides. Inspecte le workspace existant, corrige uniquement les problèmes ci-dessous et vérifie les fichiers corrigés. Reprends les identifiants du plan courant avec todo_write : ne marque une étape terminée qu'après preuve par les outils, puis actualise le plan avant la réponse finale avec l’enveloppe <bob-result>. Ne laisse pas les étapes réellement achevées dans leur ancien état.\n\nObjectif et limites d'origine (toujours applicables) :\n{}\n\nPlan courant conservé par le harnais :\n{}\n\nGroupes disponibles dans cette reprise : {}. Cette disponibilité ne constitue aucun nouvel accord et n'élargit pas le périmètre demandé ; les contrôles d'outils restent autoritaires.\n\nProblèmes du superviseur :\n- {}",
            self.prompt,
            serde_json::to_string(&plan).unwrap_or_default(),
            self.ctx.allowed_permissions.join(", "),
            issues.join("\n- ")
        ));
        payload
    }

    fn is_moves_owner(&self) -> bool {
        self.ctx.extra_env.get("BOB_WORK_MOVES_CHAT").is_some_and(|v| v == "1")
    }

    fn requested_moves_memory_action(&self) -> Option<&'static str> {
        if !self.is_moves_owner() {
            return None;
        }
        let request = self.current_user_prompt.to_lowercase();
        if ["ne retiens", "ne mémorise", "ne memorise", "do not remember", "don't remember", "do not forget", "don't forget", "no recuerdes", "no memorices", "no olvides"].iter().any(|s| request.contains(s)) {
            return None;
        }
        if ["oublie cette note", "oublie la note", "oublie uniquement la note", "forget this note", "forget the note", "olvida esta nota", "olvida la nota"].iter().any(|s| request.contains(s)) {
            Some("forget")
        } else if ["retiens ", "mémorise ", "memorise ", "remember ", "corrige la note", "modifie la note", "mets à jour la note", "update the note", "recuerda ", "memoriza ", "actualiza la nota"].iter().any(|s| request.contains(s)) {
            Some("remember")
        } else {
            None
        }
    }

    fn memory_control_language(&self) -> &str {
        let request = self.current_user_prompt.to_lowercase();
        if ["retiens ", "mémorise ", "memorise ", "corrige la note", "modifie la note", "mets à jour la note", "oublie "].iter().any(|s| request.contains(s)) {
            "fr"
        } else if ["recuerda ", "memoriza ", "actualiza la nota", "olvida "].iter().any(|s| request.contains(s)) {
            "es"
        } else if ["remember ", "forget ", "update the note"].iter().any(|s| request.contains(s)) {
            "en"
        } else {
            &self.language
        }
    }

    pub(crate) fn finalize_owner_output(&self, output: &str) -> String {
        if self.is_moves_owner() && crate::services::bob::strip_machine_payloads_for_display(output).trim().is_empty() {
            if let Some(action) = self.requested_moves_memory_action().filter(|action| self.successful_moves_controls.contains(*action)) {
                return match (self.memory_control_language(), action) {
                    ("fr", "remember") => "La note est enregistrée.",
                    ("fr", _) => "La note est oubliée.",
                    ("es", "remember") => "La nota está guardada.",
                    ("es", _) => "La nota se ha olvidado.",
                    (_, "remember") => "The note is saved.",
                    _ => "The note is forgotten.",
                }.into();
            }
        }
        output.to_string()
    }

    fn moves_memory_issue(&self, output: &str) -> Option<String> {
        let action = self.requested_moves_memory_action()?;
        let reply = output.trim().to_lowercase();
        // A clarification or an honest blocker must not force a mutation.
        if self.successful_moves_controls.contains(action)
            || reply.ends_with('?')
            || ["je ne peux", "impossible", "i cannot", "i can't", "no puedo"].iter().any(|s| reply.starts_with(s))
        {
            return None;
        }
        Some(format!("La demande de mémoire n’a pas été enregistrée : aucun appel manage_moves {action} réussi pendant ce tour. Ne confirme pas une modification non effectuée."))
    }

    pub(crate) fn max_repair_attempts(&self) -> u64 {
        self.ctx
            .pack_agents
            .iter()
            .filter_map(|agent| {
                agent
                    .verification_policy
                    .get("maxRepairAttempts")
                    .and_then(Value::as_u64)
            })
            .max()
            .unwrap_or(1)
            .min(3)
    }

    /// An accepted owner approval is a complete conversational control turn.
    /// Do not let the model poll, dismiss or relaunch the delegated work while
    /// its asynchronous approval request is being consumed.
    pub(crate) fn finishes_moves_approval(&self, name: &str, args: &Value, result: &str) -> bool {
        matches!(ica_mode(&self.ctx.mode), IcaMode::Ask)
            && self.ctx.extra_env.get("BOB_WORK_MOVES_CHAT").is_some_and(|v| v == "1")
            && name == "manage_moves"
            && args.get("action").and_then(Value::as_str) == Some("approve")
            && serde_json::from_str::<Value>(result).is_ok_and(|value| {
                value.get("finishOwnerTurn").and_then(Value::as_bool) == Some(true)
                    && (value.get("queued").and_then(Value::as_bool) == Some(true)
                        || value.get("alreadyResolved").and_then(Value::as_bool) == Some(true))
            })
    }

    pub(crate) fn workspace(&self) -> &Path {
        &self.ctx.workspace
    }

    pub(crate) fn required_pack_agent_names(&self) -> Vec<String> {
        if !mode_allows_execution(&self.ctx.mode) {
            return vec![];
        }
        self.ctx
            .pack_agents
            .iter()
            .filter(|agent| {
                agent
                    .verification_policy
                    .get("requireAgentExecution")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
            })
            .map(|agent| agent.name.to_ascii_lowercase())
            .collect()
    }

    /// Check explicit outputs and the selected plugins' delivery contracts
    /// before Agno may report success. Model and team completion events only
    /// describe lifecycle; they are not evidence that artifacts exist or pass
    /// the format-specific validators.
    pub(crate) fn requested_deliverable_issues(&self) -> Vec<String> {
        if matches!(ica_mode(&self.ctx.mode), IcaMode::Ask | IcaMode::Plan) {
            return Vec::new();
        }
        crate::services::deliverable_contract::requested_deliverable_issues_with_plugins(
            &self.ctx.workspace,
            &self.ctx.initial_workspace,
            &self.ctx.objective,
            &self
                .ctx
                .todos
                .iter()
                .map(|todo| todo.content.clone())
                .collect::<Vec<_>>(),
            &self.ctx.skill_guides,
            &self.ctx.plugin_manifests,
        )
    }

    pub(crate) async fn execute_tool_with_events<R: tauri::Runtime>(
        &mut self,
        app_handle: &tauri::AppHandle<R>,
        session_id: &str,
        conversation_id: &str,
        name: &str,
        arguments: &Value,
    ) -> (String, Vec<FileChange>) {
        if name=="manage_moves" && self.moves_approval_needs_clarification && !matches!(arguments.get("action").and_then(Value::as_str),Some("status"|"recall"|"get_work"|"deny"|"cancel_work"|"pause"|"pause_goal"|"snooze_attention"|"mute_attention")) {
            return ("ERROR: Approval clarification is required in a new user reply. Do not retry or use other controls to bypass it. Ask the user in this chat.".into(),vec![]);
        }
        if let Some(blocked) = tool_blocked_by_mode(&self.ctx, name) {
            return (blocked, vec![]);
        }
        if matches!(name, "write_file" | "edit_file") {
            if let Some(path) = arguments.get("path").and_then(Value::as_str) {
                if let Err(error) = resolve_write_path(&self.ctx, path) {
                    return (error, vec![]);
                }
            }
        }
        let watcher_group = if name == "manage_watchers" {
            let read_only = crate::services::watchers::management_is_read_only(arguments);
            if !read_only
                && (!mode_allows_execution(&self.ctx.mode)
                    || conversation_id.starts_with("watcher-"))
            {
                return ("ERROR: Watcher mutations require an interactive Agent/Orchestrator run. Ask, Plan and watcher-triggered actions cannot modify watchers.".into(), vec![]);
            }
            Some(if read_only { "read" } else { "edit" })
        } else {
            None
        };
        let moves_group=(name=="manage_moves"&&arguments.get("action").and_then(Value::as_str)==Some("watch_file")).then_some("read");
        if let Some(group) = moves_group.or(watcher_group)
            .or_else(|| crate::services::permission_governance::tool_permission_group(name))
        {
            if !permission_allowed(&self.ctx, group) {
                self.emit_permission_card(app_handle, conversation_id, name, group, arguments);
                return (PERMISSION_WAIT_SENTINEL.to_string(), vec![]);
            }
        }

        let tool_id = format!("agno-{}", uuid::Uuid::new_v4());
        emit_activity(
            app_handle,
            session_id,
            conversation_id,
            self.task_id.as_deref(),
            "tool_started",
            Some(name),
            Some(&summarize_args(name, arguments)),
            Some(name),
            json!({
                "tool_id": tool_id,
                "parameters": arguments,
                "runtime": "agno",
            }),
        );
        let started = Instant::now();
        let before_command = if name == "run_command" {
            Some(crate::services::bob::snapshot_workspace(Some(
                &self.ctx.workspace,
            )))
        } else {
            None
        };
        let (mut result, mut changes) = if name == "manage_moves" {
            let db=app_handle.state::<crate::db::Database>();
            let result=crate::services::moves::chat::manage(&db,conversation_id,arguments);
            if arguments.get("action").and_then(Value::as_str)==Some("approve") && matches!(&result,Err(AppError::PermissionDenied(_))) {
                self.moves_approval_needs_clarification=true;
            }

            if let Ok(value) = &result {
                if let Some(action) = arguments.get("action").and_then(Value::as_str) {
                    self.successful_moves_controls.insert(action.to_string());
                }
                if value.get("created").and_then(Value::as_bool)==Some(true) {
                    if let Some(cid)=value.pointer("/agent/conversationId").and_then(Value::as_str) {
                        let _=app_handle.emit("conversation-updated",cid);
                    }
                }
            }
            let _=app_handle.emit("moves-context-changed", ());
            let _=app_handle.emit("moves-updated", ());
            (match result {Ok(value)=>value.to_string(),Err(error)=>format!("ERROR: {error}")},vec![])
        } else if matches!(name, "web_search" | "web_fetch") && local_web_base(&self.llm.credentials.api_url).is_some() {
            (tool_local_web(app_handle, &self.ctx, &self.llm.credentials, name, arguments, self.prompt.contains("job_watch:criteria")).await, vec![])
        } else if name == "manage_watchers" {
            let db = app_handle.state::<crate::db::Database>();
            let result = crate::services::watchers::WatcherService::manage(
                &db,
                arguments,
                mode_allows_execution(&self.ctx.mode),
            );
            let _ = app_handle.emit("watchers-updated", ());
            (
                match result {
                    Ok(value) => value.to_string(),
                    Err(error) => format!("ERROR: {error}"),
                },
                vec![],
            )
        } else {
            execute_tool(&mut self.ctx, name, arguments).await
        };
        if let Some(before) = before_command {
            changes =
                crate::services::bob::workspace_file_changes(Some(&self.ctx.workspace), &before);
        }
        if crate::services::agent_contract::tool_result_succeeded(&result)
            && matches!(name, "write_file" | "edit_file" | "run_command")
        {
            let paths = changes
                .iter()
                .filter(|change| matches!(change.change_type.as_str(), "created" | "modified"))
                .map(|change| PathBuf::from(&change.path))
                .collect::<Vec<_>>();
            let issues = crate::services::deliverable_contract::changed_artifact_issues(&paths);
            if !issues.is_empty() {
                result = format!(
                    "ERROR: validation immédiate du livrable : {}. Corrige ce fichier dans l’étape courante avant de continuer.",
                    issues.join(" ; ")
                );
            }
        }
        let failed = !crate::services::agent_contract::tool_result_succeeded(&result);
        let mut payload = json!({
            "tool_id": tool_id,
            "parameters": arguments,
            "elapsedMs": started.elapsed().as_millis(),
            "status": if failed { "error" } else { "ok" },
            "runtime": "agno",
        });
        if name == "todo_write" {
            if let Some(obj) = payload.as_object_mut() {
                obj.insert(
                    "todos".into(),
                    arguments.get("todos").cloned().unwrap_or(json!([])),
                );
                obj.insert(
                    "items".into(),
                    json!(self
                        .ctx
                        .todos
                        .iter()
                        .map(|item| json!({
                            "id": item.id,
                            "content": item.content,
                            "status": item.status,
                        }))
                        .collect::<Vec<_>>()),
                );
            }
        }
        let mcp_target = if name == "use_mcp_tool" {
            arguments
                .get("server")
                .and_then(Value::as_str)
                .zip(arguments.get("tool").and_then(Value::as_str))
                .map(|(server, tool)| {
                    (
                        server.to_string(),
                        tool.to_string(),
                        arguments.get("arguments").cloned().unwrap_or(json!({})),
                    )
                })
        } else {
            self.ctx
                .mcp_catalog
                .iter()
                .find(|entry| entry.native_name == name)
                .map(|entry| (entry.server.clone(), entry.tool.clone(), arguments.clone()))
        };
        if !failed {
            if let Some(structured) = structured_tool_result(&result) {
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("result".into(), structured);
                }
            }
            // UI references are generated by the host after actual tool
            // execution. Model-produced text cannot instantiate an MCP App.
            if let Some((server, tool, tool_args)) = &mcp_target {
                if !matches!(tool.as_str(), "list" | "tools/list") {
                    if let Ok(value) = serde_json::from_str::<Value>(&result) {
                        let db = app_handle.state::<crate::db::Database>();
                        match crate::services::mcp_apps::register(
                            &db,
                            conversation_id,
                            server,
                            tool,
                            tool_args,
                            &value,
                            &self.ctx.extra_env,
                        ) {
                            Ok(Some(reference)) => payload["mcpApp"] = reference,
                            Ok(None) => {}
                            Err(error) => tracing::debug!("MCP App unavailable: {error}"),
                        }
                    }
                }
            }
        }
        emit_activity(
            app_handle,
            session_id,
            conversation_id,
            self.task_id.as_deref(),
            if failed {
                "tool_error"
            } else {
                "tool_finished"
            },
            Some(name),
            Some(&tool_activity_receipt(name, &result)),
            Some(name),
            payload,
        );
        // MCP tools return their full JSON so the host can register the app
        // result; the model gets a bounded copy without UI-only `_meta`.
        if mcp_target.is_some() {
            if let Ok(value) = serde_json::from_str::<Value>(&result) {
                result = crate::services::mcp_apps::model_result(&value).to_string();
            }
            result = truncate(&result, TOOL_OUTPUT_CHARS);
        }
        (result, changes)
    }

    fn emit_permission_card<R: tauri::Runtime>(
        &self,
        app_handle: &tauri::AppHandle<R>,
        conversation_id: &str,
        tool_name: &str,
        group: &str,
        arguments: &Value,
    ) {
        let db = app_handle.state::<crate::db::Database>();
        let locale = match crate::services::settings::SettingsService::new().get(&db) {
            Ok(settings) => crate::services::agent_locale::resolve_app_locale(&settings.language),
            Err(_) => crate::services::agent_locale::AppLocale::En,
        };
        let label = crate::services::permission_governance::composer_group_label(group);
        let target = arguments
            .get("path")
            .or_else(|| arguments.get("file_path"))
            .or_else(|| arguments.get("command"))
            .or_else(|| arguments.get("query"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let description =
            crate::services::agent_locale::bob_wants_tool_description(locale, tool_name, label);
        crate::services::bob::emit_composer_permission_card(
            app_handle,
            conversation_id,
            self.task_id.as_deref(),
            group,
            &description,
            target.as_deref().or(Some(tool_name)),
            target.clone().into_iter().collect(),
            if matches!(group, "edit" | "execute") {
                "high"
            } else {
                "medium"
            },
        );
        if let Some(task_id) = self.task_id.as_deref() {
            let _ = app_handle.emit("task-updated", task_id);
        }
    }

    /// Estimate + emit context / ICA usage (Agno does not return OpenAI usage mid-stream).
    pub(crate) fn emit_usage_estimate<R: tauri::Runtime>(
        &self,
        app_handle: &tauri::AppHandle<R>,
        conversation_id: &str,
        output: &str,
    ) {
        use tauri::Manager;
        let blob = format!("{}\n{}\n{}", self.instructions, self.prompt, output);
        let estimated = crate::services::bob_context::estimate_tokens(&blob);
        let completion_estimate = crate::services::bob_context::estimate_tokens(output);
        let delta = ica::IcaTokenDelta {
            prompt_tokens: estimated.saturating_sub(completion_estimate),
            completion_tokens: completion_estimate,
            total_tokens: estimated,
        };
        let tokens = delta.total_tokens.max(1);
        let window = self.ctx.context_window.max(1);
        let db = app_handle.state::<crate::db::Database>();
        let snapshot = ica::record_usage(&db, &self.llm.model, &delta);
        let _ = crate::services::conversation::ConversationService::new().save_context_usage(
            &db,
            conversation_id,
            tokens,
            window,
        );
        let _ = app_handle.emit(
            "bob-context-usage",
            json!({
                "conversationId": conversation_id,
                "tokens": tokens,
                "window": window,
                "runtime": "agno",
            }),
        );
        let _ = app_handle.emit("ica-usage-updated", snapshot);
    }

    pub(crate) fn plan_steps_for_goal_eval(
        &self,
    ) -> Vec<crate::services::goal_evaluator::GoalPlanStep> {
        self.ctx
            .todos
            .iter()
            .map(|todo| crate::services::goal_evaluator::GoalPlanStep {
                id: todo.id.clone(),
                content: todo.content.clone(),
                status: todo.status.clone(),
            })
            .collect()
    }

    /// Agno can emit a verified successful `done` immediately after its final
    /// answer without another `todo_write`. Close only that single stale tail
    /// step; multiple open steps still represent an incomplete plan.
    pub(crate) fn complete_single_remaining_plan_step(&mut self) -> bool {
        mode_allows_execution(&self.ctx.mode) && complete_single_open_todo(&mut self.ctx.todos)
    }

    pub(crate) fn evaluate_goal(
        &self,
        runtime_success: bool,
        error: Option<String>,
        file_changes_count: usize,
        output: &str,
    ) -> crate::services::goal_evaluator::GoalEvaluation {
        crate::services::goal_evaluator::GoalEvaluator::evaluate(
            &crate::services::goal_evaluator::GoalEvalInput {
                mode: self.ctx.mode.clone(),
                objective: self.ctx.objective.clone(),
                cancelled: false,
                awaiting_permission: false,
                runtime_success,
                error,
                plan_steps: self.plan_steps_for_goal_eval(),
                file_changes_count,
                output_excerpt: output.chars().take(800).collect(),
            },
        )
    }
}

fn prompt_disables_generic_subagents(prompt: &str) -> bool {
    let normalized = prompt
        .to_lowercase()
        .replace(['’', '\''], "'")
        .replace(['-', '_'], " ");
    [
        "sans sous agent",
        "sans aucun sous agent",
        "ni sous agent",
        "ni sous agents",
        "n'utilise pas de sous agent",
        "ne pas utiliser de sous agent",
        "without subagent",
        "without sub agent",
        "do not use subagents",
        "do not use sub agents",
        "no subagents",
        "no sub agents",
    ]
    .iter()
    .any(|phrase| normalized.contains(phrase))
}

fn prompt_requires_independent_verifier(prompt: &str) -> bool {
    let user_scope = prompt
        .split("CONTRAT DE RÉSULTAT BOB WORK")
        .next()
        .unwrap_or(prompt);
    let mut normalized = user_scope
        .to_lowercase()
        .replace(['’', '\''], "'")
        .replace(['-', '_'], " ");
    // Remove explicit read-only clauses before matching mutation verbs. An
    // instruction such as "ne modifie rien" must not create an implementation
    // team merely because it contains the stem "modif". Artifact requests in
    // the same prompt still match the output terms below.
    let read_only_phrases = [
        "ne modifie rien",
        "ne modifier rien",
        "sans rien modifier",
        "sans modifier",
        "n'edite rien",
        "sans editer",
        "do not modify",
        "don't modify",
        "without modifying",
        "do not edit",
        "don't edit",
        "without editing",
    ];
    let explicitly_read_only = read_only_phrases
        .iter()
        .any(|phrase| normalized.contains(phrase));
    for phrase in read_only_phrases {
        normalized = normalized.replace(phrase, " ");
    }
    let explicit_creation = [
        "crée",
        "cree",
        "create",
        "build",
        "implement",
        "corrig",
        "fix ",
        "génèr",
        "gener",
        "produit",
    ]
    .iter()
    .any(|term| normalized.contains(term));
    if explicitly_read_only && !explicit_creation {
        return false;
    }
    [
        "crée",
        "cree",
        "create",
        "build",
        "implement",
        "modifie",
        "modifier",
        "edit ",
        "update ",
        "mets à jour",
        "corrig",
        "fix ",
        "génèr",
        "gener",
        "produit",
        "fichier",
        " file",
        "code",
        "html",
        "ppt",
        "powerpoint",
        "visualis",
        "dashboard",
        "présentation",
        "presentation",
        "document",
        "excel",
        "word",
        "pdf",
    ]
    .iter()
    .any(|term| normalized.contains(term))
}

fn complete_single_open_todo(todos: &mut [PlanTodo]) -> bool {
    let open = todos
        .iter()
        .enumerate()
        .filter(|(_, todo)| matches!(todo.status.as_str(), "pending" | "in_progress"))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    if let [index] = open.as_slice() {
        todos[*index].status = "completed".into();
        true
    } else {
        false
    }
}

fn structured_tool_result(result: &str) -> Option<Value> {
    fn contains_structured_content(value: &Value) -> bool {
        let Some(object) = value.as_object() else {
            return false;
        };
        if object.contains_key("structuredContent") || object.contains_key("structured_content") {
            return true;
        }
        ["result", "data", "output", "value"]
            .iter()
            .filter_map(|key| object.get(*key))
            .any(contains_structured_content)
    }

    let value: Value = serde_json::from_str(result).ok()?;
    if !contains_structured_content(&value) {
        return None;
    }
    (serde_json::to_vec(&value).ok()?.len() <= 1_000_000).then_some(value)
}

pub(crate) fn emit_harness_activity<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    session_id: &str,
    conversation_id: &str,
    task_id: Option<&str>,
    event_type: &str,
    title: Option<&str>,
    content: Option<&str>,
    tool_name: Option<&str>,
    payload: Value,
) {
    emit_activity(
        app_handle,
        session_id,
        conversation_id,
        task_id,
        event_type,
        title,
        content,
        tool_name,
        payload,
    );
}

#[cfg(test)]
fn with_subagent_payload(ctx: &AgentContext, mut payload: Value) -> Value {
    let Some(object) = payload.as_object_mut() else {
        return payload;
    };
    if let Some(id) = ctx.subagent_id.as_deref() {
        object
            .entry("agent_id")
            .or_insert_with(|| Value::String(id.to_string()));
    }
    if let Some(name) = ctx.subagent_label.as_deref() {
        object
            .entry("name")
            .or_insert_with(|| Value::String(name.to_string()));
    }
    payload
}

async fn condense_history(
    llm: &LlmSession,
    history: &[(String, String)],
    previous_summary: &str,
) -> AppResult<String> {
    let mut digest = String::new();
    if !previous_summary.trim().is_empty() {
        digest.push_str("Previous summary:\n");
        digest.push_str(previous_summary.trim());
        digest.push_str("\n\n");
    }
    for (author, content) in history
        .iter()
        .rev()
        .take(24)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        if author != "user" && author != "assistant" {
            continue;
        }
        digest.push_str(author);
        digest.push_str(": ");
        digest.push_str(content);
        digest.push('\n');
    }
    condense_text(llm, &digest).await
}

async fn condense_text(llm: &LlmSession, digest: &str) -> AppResult<String> {
    let request = vec![
        json!({
            "role": "system",
            "content": "Summarize this agent transcript for a later turn. Keep goals, decisions, file paths and open TODOs. Drop raw tool dumps. Max 600 words."
        }),
        json!({
            "role": "user",
            "content": truncate(digest, 24_000),
        }),
    ];
    let completion =
        ica::chat_completion(&llm.credentials, &llm.model, &request, None, "low").await?;
    Ok(completion
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string())
}

#[cfg(test)]
fn conversation_chat_messages(
    history: &[(String, String)],
    current_prompt: &str,
    summary: &str,
) -> Vec<Value> {
    let current = current_prompt.trim();
    let mut pairs: Vec<(String, String)> = history
        .iter()
        .filter_map(|(author, content)| {
            let role = match author.as_str() {
                "user" | "assistant" => author.clone(),
                _ => return None,
            };
            let trimmed = content.trim();
            if trimmed.is_empty() {
                return None;
            }
            Some((role, trimmed.to_string()))
        })
        .collect();
    if pairs
        .last()
        .is_some_and(|(author, content)| author == "user" && content == current)
    {
        pairs.pop();
    }
    let start = pairs.len().saturating_sub(HISTORY_MESSAGES);
    let mut messages = Vec::new();
    if !summary.trim().is_empty() {
        messages.push(json!({
            "role": "user",
            "content": format!("Condensed prior context:\n{}", truncate(summary.trim(), 6_000)),
        }));
        messages.push(json!({
            "role": "assistant",
            "content": "Understood. Continuing from the condensed context.",
        }));
    }
    messages.extend(pairs.into_iter().skip(start).map(|(role, content)| {
        json!({
            "role": role,
            "content": truncate(&content, HISTORY_CHARS),
        })
    }));
    messages.push(json!({
        "role": "user",
        "content": current_prompt,
    }));
    messages
}

fn system_prompt(ctx: &AgentContext, locale: &str, effort: &str) -> String {
    let policy = crate::services::agent_locale::reply_language_policy(
        crate::services::agent_locale::resolve_app_locale(locale),
    );
    let effort = ica::normalize_reasoning_effort(effort);
    let effort_hint = match effort {
        "low" => "Reasoning effort is low: prefer the shortest correct path and avoid extra exploration.",
        "high" => "Reasoning effort is high: inspect thoroughly, verify results, and only finish when the task is complete.",
        _ => "Reasoning effort is medium: balance speed with enough verification.",
    };
    let mode = ica_mode(&ctx.mode);
    let mode_name = match mode {
        IcaMode::Ask => "Ask",
        IcaMode::Plan => "Plan",
        IcaMode::Orchestrator => "Orchestrator",
        IcaMode::Worker => "Worker",
    };
    let mode_rules = if ctx.extra_env.get("BOB_WORK_MOVES_CHAT").is_some_and(|v|v=="1") {
        "- You are the conversational Bot owner, not an implementation worker. Read/search may gather context. manage_moves is allowed for owner-scoped internal notes, responsibilities, delegation and approval decisions; it does not grant account or filesystem permissions. Delegate requested implementation using launch mode agent under normal permissions. Never write files or execute commands inline. Acknowledging a confirmed delegation completes this chat turn; the delegated work has a separate lifecycle and returns later. Do not poll for its completion."
    } else { match mode {
        IcaMode::Ask => {
            "- Ask mode is read-only: analyze code, explain concepts and answer at the requested level of detail, respecting the user's brevity preferences. Use Mermaid when it clarifies the answer. You cannot write or modify files, run any commands (even read-only commands), update todos, or change mode. No skill, plugin, MCP tool, imported agent or workaround may bypass this scope. For a change request, decline clearly and tell the user to switch to Agent/Orchestrator themselves, even if they explicitly request edits. Only an explore subagent with file read/search tools is allowed. For anything about Bob's features, tools, modes, configuration, capabilities, pricing or behavior, always call search_ibm_docs with library_name: bob first. State only facts supported by its results. If it returns no results or is unavailable, say so explicitly and do not answer from memory. Pure workspace code explanations do not require product documentation. For greetings, reply directly."
        }
        IcaMode::Plan => {
            "- Plan mode: act as an inquisitive technical leader. Start every planning session by calling use_skill with skill_name: create-plan before responding (the harness performs this first call). Gather requirements, research the actual codebase using only explore subagents, confirm design intent and draft an actionable plan for user review. You may edit only planning documents ending in .md or .txt. You cannot run commands or implement the solution, including through MCP, skills or imported agents. Use todo_write to track planning work; revise the proposed plan when new evidence warrants it. Keep future implementation tasks pending. Wait for the user to review and approve the plan, then recommend that they switch to Agent/Orchestrator for implementation. Approval alone does not lift the current mode restrictions."
        }
        IcaMode::Orchestrator => {
            "- Orchestrator mode: act as the manager of specialist agents, not as the implementer. When following todos, use todo_write as you progress; mark a task in_progress only in the same update that marks the previous task completed, never as a standalone update before starting work. Decompose the objective, delegate independent work in parallel, pass research evidence to implementers, and delegate terminal verification to a verifier. Merge their results. If critical evidence invalidates the current architecture, mark obsolete work blocked or failed, replace the strategy, and delegate a new task set autonomously. Do not claim specialist work that was not emitted by the Agno Team runtime."
        }
        IcaMode::Worker => {
            "- Worker mode: you are a delegated sub-agent. Complete only the assigned objective. Do not spawn further sub-agents. Return a concise result."
        }
    }};
    let local_now = chrono::Local::now();
    let timezone = std::env::var("TZ")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::fs::read_link("/etc/localtime").ok().and_then(|path| {
                path.to_string_lossy()
                    .split("/zoneinfo/")
                    .nth(1)
                    .map(str::to_string)
            })
        })
        .unwrap_or_else(|| local_now.offset().to_string());
    format!(
        "{policy}\n\nYou are the Bob Work Agno agent using the model provider selected by the user. \
You are a local software agent: think, use tools, then answer. \
Workspace: {}.\n\
Current local date and time: {} ({timezone}). Resolve relative dates such as today, yesterday, and tomorrow from this value.\n\
Mode: {mode_name}.\n\
{effort_hint}\n\
Rules:\n\
- Use tools to read, search, edit and run commands instead of inventing file contents.\n\
- Use calculate for arithmetic on amounts, quantities, discounts and percentages. Do not compute business totals mentally; verify source assumptions separately.\n\
- `web_fetch` is the direct background web tool. Use it for web research even when Chrome control is disabled; Chrome is only needed when the user explicitly asks to operate Chrome.\n\
- Never claim a file was created or changed unless a file tool succeeded, or `run_command` created it and a later read/list/validation command verified that it exists. Do not invent workspace paths or markdown file links.\n\
- Verify ordinary text files using read_file. Do not request shell permission merely to list or reread a text file; reserve run_command for executable tests or format validation.
\
- Use the exact filename the user gave; do not rename (notes2.txt must stay notes2.txt).\n\
- Stay inside the workspace. Never touch secrets, SSH keys or vault files.\n\
- Prefer surgical edits over rewriting whole files.\n\
- Treat each roadmap or delegated task as a validation boundary: do not mark it completed until every artifact named by that step exists and its format validator passes. Fix a rejected artifact inside the same step; never restart the completed roadmap.\n\
- After tools succeed, give a concise final answer with what changed.\n\
- In execution modes, use the native approval gate for local file edits and commands explicitly requested by the user: call the concrete tool. If its permission is missing, Bob Work pauses before executing and creates the approval request. Do not replace that gate with a question only in assistant text or finish while merely asking for permission. After a native approval, continue the authorized action without asking for the same approval again in prose. Tool availability never broadens the user's file, command or external-action limits.\n\
{}\n\
- Skills: explicit @skill/@plugin/integration mentions are preloaded above. Permission `skill` is required only for autonomous discovery with `list_skills` / `load_skill`.\n\
- Skills and plugins do not select the work mode; permission groups still apply to every tool they expose.\n\
- A skill or plugin is a local capability guide, not an MCP server. Never call list_mcp_tools with a skill or plugin slug unless its loaded guide explicitly names that MCP server. Integration mentions may require MCP discovery and execution.\n\
{mode_rules}\n\
If a tool returns ERROR because of the current mode, tell the user clearly what is blocked and which mode to switch to — do not pretend the action succeeded. \
If a tool returns ERROR because of composer permissions, say which permission is missing and that they can enable it in the Composer Permissions menu. \
Otherwise adapt and continue. Composer permission groups: \
read, edit, execute, mcp, skill, todo, and subagent must be auto-approved or the tool returns ERROR.{}",
        ctx.workspace.display(),
        local_now.format("%Y-%m-%d %H:%M:%S %:z"),
        if matches!(mode, IcaMode::Ask) {
            "Read-only conversational result: return ordinary text grounded in the sources. State blockers and missing evidence honestly. Do not produce a <bob-result> envelope or claim artifact verification. Do not describe internal repair or supervisor instructions as results."
        } else {
            crate::services::bob::STRUCTURED_DELIVERY_APPENDIX
        },
        ctx.skill_guides,
    )
}

fn tool_definitions(ctx: &AgentContext) -> Vec<Value> {
    let mode = ica_mode(&ctx.mode);
    // Mode chooses the work pattern; permissions separately gate effects.
    let can_edit = matches!(
        mode,
        IcaMode::Plan | IcaMode::Orchestrator | IcaMode::Worker
    );
    let can_run = matches!(mode, IcaMode::Orchestrator | IcaMode::Worker);
    // Subagents are Agno Team members — no spawn_subagent tool on this path.
    let mut tools = vec![
        serde_json::from_str(include_str!("../../resources/ica-agno/calculator-tool.json")).expect("valid shared calculator schema"),
        fn_tool("manage_watchers", "Manage persistent Bob Work macOS watchers. list/get/runs/status are read-only; create/update/enable/disable/delete/test require Agent/Orchestrator and Edit. Test executes the saved action.", json!({"type":"object","properties":{"action":{"type":"string","enum":["list","get","runs","status","create","update","enable","disable","delete","test"]},"id":{"type":"string"},"input":{"type":"object","additionalProperties":true}},"required":["action"]})),
        fn_tool(
            "use_skill",
            "Load a skill workflow. Plan sessions must start with skill_name: create-plan.",
            json!({"type": "object", "properties": {"skill_name": {"type": "string"}}, "required": ["skill_name"]}),
        ),
        fn_tool(
            "search_ibm_docs",
            "Search connected IBM documentation. Use library_name: bob before answering Bob product questions. If unavailable or empty, disclose it and never guess.",
            json!({"type": "object", "properties": {"library_name": {"type": "string"}, "query": {"type": "string"}, "top_k": {"type": "integer"}}, "required": ["library_name", "query"]}),
        ),
        fn_tool(
            "read_file",
            "Read a UTF-8 text file from the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "offset": { "type": "integer", "minimum": 1 },
                    "limit": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"]
            }),
        ),
        fn_tool(
            "list_dir",
            "List files and directories in a workspace path.",
            json!({
                "type": "object",
                "properties": {
                    "path": { "type": "string", "default": "." }
                }
            }),
        ),
        fn_tool(
            "glob",
            "Find files by glob pattern relative to the workspace.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["pattern"]
            }),
        ),
        fn_tool(
            "grep",
            "Search file contents for a regex or literal string.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string" },
                    "path": { "type": "string" },
                    "glob": { "type": "string" }
                },
                "required": ["pattern"]
            }),
        ),
        fn_tool(
            "todo_write",
            "Create or update the execution plan / todo list shown in Bob Work. Prefer structured todos with status. At least two items are required for the Implementation Plan card.",
            json!({
                "type": "object",
                "properties": {
                    "todos": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string" },
                                "content": { "type": "string" },
                                "status": {
                                    "type": "string",
                                    "enum": ["pending", "in_progress", "completed", "cancelled"]
                                }
                            },
                            "required": ["content", "status"]
                        }
                    },
                    "items": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Legacy string-only list; all steps become pending."
                    }
                }
            }),
        ),
        fn_tool(
            "list_skills",
            "List available Bob Work / ICA skills (slug, scope, short description). Use load_skill for the full SKILL.md.",
            json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Optional filter on slug, name, or description."
                    }
                }
            }),
        ),
        fn_tool(
            "load_skill",
            "Load a skill or plugin guide by slug (SKILL.md body + resource file list). Requires permission `skill`.",
            json!({
                "type": "object",
                "properties": {
                    "slug": { "type": "string" }
                },
                "required": ["slug"]
            }),
        ),
    ];
    if can_edit {
        tools.extend([
            fn_tool(
                "write_file",
                "Create or overwrite a UTF-8 text file in the workspace. Use the exact path the user gave. If they did not specify content, pass an empty string — do not ask first.",
                json!({
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Exact relative path (e.g. notes2.txt). Do not rename."
                        },
                        "content": {
                            "type": "string",
                            "description": "File body. Use \"\" when the user did not specify content."
                        }
                    },
                    "required": ["path", "content"]
                }),
            ),
            fn_tool(
                "edit_file",
                "Replace a unique string in a workspace file.",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "old_string": { "type": "string" },
                        "new_string": { "type": "string" },
                        "replace_all": { "type": "boolean" }
                    },
                    "required": ["path", "old_string", "new_string"]
                }),
            ),
        ]);
    }
    if can_run {
        tools.push(fn_tool(
            "run_command",
            "Run a shell command in the workspace directory.",
            json!({
                "type": "object",
                "properties": {
                    "command": { "type": "string" }
                },
                "required": ["command"]
            }),
        ));
    }
    if ctx.web_enabled {
        tools.push(fn_tool(
            "web_search",
            "Search the public web using the configured local inference server. Results are leads, not verified job listings; open the primary URLs with web_fetch.",
            json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
        ));
        tools.push(fn_tool(
            "web_fetch",
            "Fetch a public HTTP(S) URL and return text content.",
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string" }
                },
                "required": ["url"]
            }),
        ));
    }
    if ctx.mcp_enabled {
        tools.push(fn_tool(
            "list_mcp_tools",
            "Discover Bob Work MCP servers and tools for this session. Discovery does not execute a tool; follow it with use_mcp_tool when the task requires the discovered capability.",
            json!({
                "type": "object",
                "properties": {
                    "server": {
                        "type": "string",
                        "description": "Optional server name. Omit to list all session servers."
                    }
                }
            }),
        ));
        tools.push(fn_tool(
            "use_mcp_tool",
            "Execute a Bob Work MCP tool by server + tool name and return its result. Pass tool=\"list\" only to discover tools for one server.",
            json!({
                "type": "object",
                "properties": {
                    "server": { "type": "string" },
                    "tool": { "type": "string" },
                    "arguments": { "type": "object" }
                },
                "required": ["server"]
            }),
        ));
        // Do not register per-tool `mcp__server__tool` functions on the Agno path:
        // Bedrock rejects names longer than 64 chars (Office MCP servers exceed that).
        // Progressive access stays via list_mcp_tools / use_mcp_tool + lazy catalog.
    }
    if ctx.extra_env.get("BOB_WORK_MOVES_CHAT").is_some_and(|v| v == "1") {
        if let Ok(spec)=serde_json::from_str::<Value>(include_str!("../../resources/ica-agno/moves-tool.json")) { tools.push(spec); }
    }
    // The conversational owner coordinates durable jobs rather than entering a
    // long implementation plan in the chat. Workers keep the full normal toolset.
    if ctx.extra_env.get("BOB_WORK_MOVES_CHAT").is_some_and(|v|v=="1") {
        tools.retain(|tool|tool.pointer("/function/name").and_then(Value::as_str).is_some_and(|name|matches!(name,"manage_moves"|"calculate"|"read_file"|"list_dir"|"grep"|"list_skills"|"load_skill"|"use_skill"|"list_mcp_tools"|"use_mcp_tool"|"web_fetch"|"web_search")));
    }
    tools.retain(|tool| {
        tool.pointer("/function/name")
            .and_then(Value::as_str)
            .is_some_and(|name| tool_blocked_by_mode(ctx, name).is_none())
    });
    tools
}

fn fn_tool(name: &str, description: &str, parameters: Value) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": parameters
        }
    })
}

fn permission_allowed(ctx: &AgentContext, group: &str) -> bool {
    ctx.auto_approval && ctx.allowed_permissions.iter().any(|item| item == group)
}

fn tool_blocked_by_mode(ctx: &AgentContext, name: &str) -> Option<String> {
    let mode = ica_mode(&ctx.mode);
    match name {
        "run_command" if crate::services::permission_governance::mode_blocks_group(&ctx.mode, "execute") => Some(
            "ERROR: Ask and Plan modes cannot run commands. Switch to Agent/Orchestrator to implement or execute commands.".into(),
        ),
        "todo_write" | "switch_mode" if matches!(mode, IcaMode::Ask) => Some(
            "ERROR: Ask mode is read-only. Switch to Agent/Orchestrator yourself for actions outside this scope.".into(),
        ),
        "write_file" | "edit_file" if matches!(mode, IcaMode::Ask) => Some(
            "ERROR: Ask mode is read-only. It cannot create or edit files. \
Tell the user to switch to Agent/Orchestrator to implement."
                .into(),
        ),
        "switch_mode" if crate::services::permission_governance::mode_blocks_group(&ctx.mode, "mode") => Some("ERROR: Plan mode cannot change its own permissions or switch to an execution mode.".into()),
        "spawn_subagent" => Some(
            "ERROR: spawn_subagent is unavailable in the Agno runtime; delegate to the available Agno Team members. Ask and Plan allow only Explore."
                .into(),
        ),
        _ => None,
    }
}

async fn execute_tool(
    ctx: &mut AgentContext,
    name: &str,
    arguments: &Value,
) -> (String, Vec<FileChange>) {
    if let Some(error) = tool_blocked_by_mode(ctx, name) {
        return (error, vec![]);
    }
    match name {
        "calculate" => (arguments.get("expression").and_then(Value::as_str).ok_or_else(||"Missing numeric expression".to_string()).and_then(crate::services::calculator::calculate).map(|v|v.to_string()).unwrap_or_else(|e|format!("ERROR: {e}")), vec![]),
        "read_file" => (tool_read_file(ctx, arguments), vec![]),
        "list_dir" => (tool_list_dir(ctx, arguments), vec![]),
        "glob" => (tool_glob(ctx, arguments), vec![]),
        "grep" => (tool_grep(ctx, arguments), vec![]),
        "write_file" => tool_write_file(ctx, arguments),
        "edit_file" => tool_edit_file(ctx, arguments),
        "run_command" => (tool_run_command(ctx, arguments).await, vec![]),
        "use_mcp_tool" => (tool_use_mcp(ctx, arguments), vec![]),
        "list_mcp_tools" => (tool_list_mcp(ctx, arguments), vec![]),
        "web_fetch" => (tool_web_fetch(ctx, arguments).await, vec![]),
        "web_search" => ("ERROR: this provider has no configured local web search service.".into(), vec![]),
        "todo_write" => (tool_todo_write(ctx, arguments), vec![]),
        "list_skills" => (tool_list_skills(ctx, arguments), vec![]),
        "load_skill" => (tool_load_skill(ctx, arguments), vec![]),
        "use_skill" => (
            tool_load_skill(ctx, &json!({"slug": arguments.get("skill_name")})),
            vec![],
        ),
        "search_ibm_docs" => (tool_search_ibm_docs(ctx, arguments), vec![]),
        other if other.starts_with("mcp__") => (tool_native_mcp(ctx, other, arguments), vec![]),
        other => (format!("ERROR: unknown tool {other}"), vec![]),
    }
}

fn require_permission(ctx: &AgentContext, group: &str) -> Result<(), String> {
    if permission_allowed(ctx, group) {
        Ok(())
    } else {
        Err(format!(
            "ERROR: permission '{group}' is not auto-approved for this task. \
Tell the user which permission is missing and that they can enable it in the Composer Permissions menu — do not pretend the action succeeded."
        ))
    }
}

fn resolve_workspace_path(ctx: &AgentContext, raw: &str) -> Result<PathBuf, String> {
    resolve_allowed_path(ctx, raw, &ctx.allowed_roots)
}

fn resolve_write_path(ctx: &AgentContext, raw: &str) -> Result<PathBuf, String> {
    if matches!(ica_mode(&ctx.mode), IcaMode::Ask) {
        return Err(
            "ERROR: Ask mode is read-only. Switch to Agent/Orchestrator to edit files.".into(),
        );
    }
    if matches!(ica_mode(&ctx.mode), IcaMode::Plan)
        && !matches!(
            Path::new(raw).extension().and_then(|s| s.to_str()),
            Some("md" | "txt")
        )
    {
        return Err("ERROR: Plan mode may edit only .md/.txt planning documents. Switch to Agent/Orchestrator for implementation.".into());
    }
    let resolved = resolve_allowed_path(ctx, raw, &[ctx.workspace.clone()])?;
    if matches!(ica_mode(&ctx.mode), IcaMode::Plan)
        && !matches!(
            resolved.extension().and_then(|s| s.to_str()),
            Some("md" | "txt")
        )
    {
        return Err("ERROR: Plan mode may edit only .md/.txt planning documents. Switch to Agent/Orchestrator for implementation.".into());
    }
    Ok(resolved)
}

fn resolve_allowed_path(
    ctx: &AgentContext,
    raw: &str,
    roots: &[PathBuf],
) -> Result<PathBuf, String> {
    let given = Path::new(raw);
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        ctx.workspace.join(given)
    };
    crate::security::path_validation::validate_path(&joined, roots)
        .map_err(|error| format!("ERROR: {error}"))
}

fn image_format_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("JPEG")
    } else if bytes.starts_with(&[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n']) {
        Some("PNG")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("WEBP")
    } else if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        Some("GIF")
    } else if bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && (bytes[8..12].starts_with(b"heic")
            || bytes[8..12].starts_with(b"heif")
            || bytes[8..12].starts_with(b"mif1"))
    {
        Some("HEIC/HEIF")
    } else if bytes.starts_with(b"BM") {
        Some("BMP")
    } else {
        None
    }
}

fn tool_read_file(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "read") {
        return error;
    }
    let Some(path) = arguments.get("path").and_then(Value::as_str) else {
        return "ERROR: path is required".into();
    };
    let path = match resolve_workspace_path(ctx, path) {
        Ok(path) => path,
        Err(error) => return error,
    };
    match std::fs::read_to_string(&path) {
        Ok(content) => {
            let offset = arguments
                .get("offset")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize;
            let limit = arguments
                .get("limit")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            let lines: Vec<&str> = content.lines().collect();
            let start = offset.saturating_sub(1).min(lines.len());
            let end = limit
                .map(|limit| (start + limit).min(lines.len()))
                .unwrap_or(lines.len());
            truncate(&lines[start..end].join("\n"), TOOL_OUTPUT_CHARS)
        }
        Err(error) => {
            // Binary images: return sniffable metadata so Telegram photo
            // confirmations do not thrash inventing MCP image servers.
            if let Ok(bytes) = std::fs::read(&path) {
                if let Some(format) = image_format_from_bytes(&bytes) {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.display().to_string());
                    let ext = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    return format!(
                        "Binary image attachment `{name}` ({format}, {size} bytes, extension `.{ext}`). Answer format/name questions from this metadata; do not call MCP or web_fetch for local attachments.",
                        size = bytes.len()
                    );
                }
            }
            format!("ERROR: cannot read {}: {error}", path.display())
        }
    }
}

fn tool_list_dir(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "read") {
        return error;
    }
    let raw = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
    let path = match resolve_workspace_path(ctx, raw) {
        Ok(path) => path,
        Err(error) => return error,
    };
    match std::fs::read_dir(&path) {
        Ok(entries) => {
            let mut names = entries
                .flatten()
                .map(|entry| {
                    let suffix = if entry.path().is_dir() { "/" } else { "" };
                    format!("{}{suffix}", entry.file_name().to_string_lossy())
                })
                .collect::<Vec<_>>();
            names.sort();
            if names.is_empty() {
                "(empty)".into()
            } else {
                truncate(&names.join("\n"), TOOL_OUTPUT_CHARS)
            }
        }
        Err(error) => format!("ERROR: cannot list {}: {error}", path.display()),
    }
}

fn tool_glob(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "read") {
        return error;
    }
    let Some(pattern) = arguments.get("pattern").and_then(Value::as_str) else {
        return "ERROR: pattern is required".into();
    };
    let root = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
    let root = match resolve_workspace_path(ctx, root) {
        Ok(path) => path,
        Err(error) => return error,
    };
    let mut matches = Vec::new();
    collect_glob(&root, &ctx.workspace, pattern, &mut matches, 0);
    matches.sort();
    matches.truncate(400);
    if matches.is_empty() {
        "(no matches)".into()
    } else {
        truncate(&matches.join("\n"), TOOL_OUTPUT_CHARS)
    }
}

fn collect_glob(dir: &Path, workspace: &Path, pattern: &str, out: &mut Vec<String>, depth: u8) {
    if depth > 12 || out.len() >= 400 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == ".git" {
            continue;
        }
        let relative = path
            .strip_prefix(workspace)
            .map(|value| value.to_string_lossy().to_string())
            .unwrap_or_else(|_| path.to_string_lossy().to_string());
        if glob_match(pattern, &relative) || glob_match(pattern, name) {
            out.push(relative.clone());
        }
        if path.is_dir() {
            collect_glob(&path, workspace, pattern, out, depth + 1);
        }
    }
}

fn glob_match(pattern: &str, candidate: &str) -> bool {
    let pattern = pattern.trim_start_matches("./");
    let candidate = candidate.trim_start_matches("./");
    if pattern == "**/*" || pattern == "*" {
        return true;
    }
    if let Some(ext) = pattern.strip_prefix("**/*.") {
        return candidate.ends_with(&format!(".{ext}"))
            || Path::new(candidate)
                .extension()
                .is_some_and(|value| value == ext);
    }
    if let Some(ext) = pattern.strip_prefix("*.") {
        return candidate.ends_with(&format!(".{ext}"));
    }
    candidate == pattern
        || candidate.ends_with(pattern)
        || candidate.contains(pattern.trim_start_matches("**/"))
}

fn tool_grep(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "read") {
        return error;
    }
    let Some(pattern) = arguments.get("pattern").and_then(Value::as_str) else {
        return "ERROR: pattern is required".into();
    };
    let raw_path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
    let root = match resolve_workspace_path(ctx, raw_path) {
        Ok(path) => path,
        Err(error) => return error,
    };
    let glob = arguments.get("glob").and_then(Value::as_str);
    let regex = regex::RegexBuilder::new(pattern)
        .case_insensitive(true)
        .build();
    let mut hits = Vec::new();
    grep_walk(&root, &ctx.workspace, glob, &regex, pattern, &mut hits, 0);
    if hits.is_empty() {
        "(no matches)".into()
    } else {
        truncate(&hits.join("\n"), TOOL_OUTPUT_CHARS)
    }
}

fn grep_walk(
    dir: &Path,
    workspace: &Path,
    glob: Option<&str>,
    regex: &Result<regex::Regex, regex::Error>,
    literal: &str,
    out: &mut Vec<String>,
    depth: u8,
) {
    if depth > 12 || out.len() >= 200 {
        return;
    }
    if dir.is_file() {
        grep_file(dir, workspace, glob, regex, literal, out);
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("");
        if name.starts_with('.') || name == "node_modules" || name == "target" {
            continue;
        }
        if path.is_dir() {
            grep_walk(&path, workspace, glob, regex, literal, out, depth + 1);
        } else {
            grep_file(&path, workspace, glob, regex, literal, out);
        }
    }
}

fn grep_file(
    path: &Path,
    workspace: &Path,
    glob: Option<&str>,
    regex: &Result<regex::Regex, regex::Error>,
    literal: &str,
    out: &mut Vec<String>,
) {
    if out.len() >= 200 {
        return;
    }
    let relative = path
        .strip_prefix(workspace)
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string_lossy().to_string());
    if let Some(glob) = glob {
        if !glob_match(glob, &relative) {
            return;
        }
    }
    let Ok(content) = std::fs::read_to_string(path) else {
        return;
    };
    for (index, line) in content.lines().enumerate() {
        let matched = match regex {
            Ok(regex) => regex.is_match(line),
            Err(_) => line
                .to_ascii_lowercase()
                .contains(&literal.to_ascii_lowercase()),
        };
        if matched {
            out.push(format!("{relative}:{}:{line}", index + 1));
            if out.len() >= 200 {
                break;
            }
        }
    }
}

fn tool_write_file(ctx: &AgentContext, arguments: &Value) -> (String, Vec<FileChange>) {
    if let Err(error) = require_permission(ctx, "edit") {
        return (error, vec![]);
    }
    let Some(path) = arguments.get("path").and_then(Value::as_str) else {
        return ("ERROR: path is required".into(), vec![]);
    };
    let Some(content) = arguments.get("content").and_then(Value::as_str) else {
        return ("ERROR: content is required".into(), vec![]);
    };
    let path = match resolve_write_path(ctx, path) {
        Ok(path) => path,
        Err(error) => return (error, vec![]),
    };
    if let Some(parent) = path.parent() {
        if let Err(error) = std::fs::create_dir_all(parent) {
            return (
                format!("ERROR: cannot create {}: {error}", parent.display()),
                vec![],
            );
        }
    }
    let existed = path.exists();
    match std::fs::write(&path, content) {
        Ok(()) => (
            format!(
                "Wrote {} bytes to {}",
                content.len(),
                display_rel(ctx, &path)
            ),
            vec![FileChange {
                path: path.to_string_lossy().into_owned(),
                change_type: if existed {
                    "modified".into()
                } else {
                    "created".into()
                },
            }],
        ),
        Err(error) => (
            format!("ERROR: cannot write {}: {error}", path.display()),
            vec![],
        ),
    }
}

fn tool_edit_file(ctx: &AgentContext, arguments: &Value) -> (String, Vec<FileChange>) {
    if let Err(error) = require_permission(ctx, "edit") {
        return (error, vec![]);
    }
    let Some(path) = arguments.get("path").and_then(Value::as_str) else {
        return ("ERROR: path is required".into(), vec![]);
    };
    let Some(old) = arguments.get("old_string").and_then(Value::as_str) else {
        return ("ERROR: old_string is required".into(), vec![]);
    };
    let Some(new) = arguments.get("new_string").and_then(Value::as_str) else {
        return ("ERROR: new_string is required".into(), vec![]);
    };
    let replace_all = arguments
        .get("replace_all")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let path = match resolve_write_path(ctx, path) {
        Ok(path) => path,
        Err(error) => return (error, vec![]),
    };
    let original = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(error) => {
            return (
                format!("ERROR: cannot read {}: {error}", path.display()),
                vec![],
            )
        }
    };
    let count = original.matches(old).count();
    if count == 0 {
        return ("ERROR: old_string was not found".into(), vec![]);
    }
    if count > 1 && !replace_all {
        return (
            format!(
                "ERROR: old_string matched {count} times; pass replace_all=true or a unique string"
            ),
            vec![],
        );
    }
    let updated = if replace_all {
        original.replace(old, new)
    } else {
        original.replacen(old, new, 1)
    };
    match std::fs::write(&path, updated) {
        Ok(()) => (
            format!("Updated {}", display_rel(ctx, &path)),
            vec![FileChange {
                path: path.to_string_lossy().into_owned(),
                change_type: "modified".into(),
            }],
        ),
        Err(error) => (
            format!("ERROR: cannot write {}: {error}", path.display()),
            vec![],
        ),
    }
}

async fn tool_run_command(ctx: &AgentContext, arguments: &Value) -> String {
    if let Some(error) = tool_blocked_by_mode(ctx, "run_command") {
        return error;
    }
    if let Err(error) = require_permission(ctx, "execute") {
        return error;
    }
    let Some(command) = arguments.get("command").and_then(Value::as_str) else {
        return "ERROR: command is required".into();
    };
    if command.trim().is_empty() {
        return "ERROR: command is empty".into();
    }
    let mut process = if let Some(sandbox) = &ctx.command_sandbox {
        sandbox.command("/bin/sh")
    } else {
        let mut process = tokio::process::Command::new("sh");
        process.current_dir(&ctx.workspace);
        process
    };
    process
        .arg("-lc")
        .arg(command)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    crate::services::process_tree::isolate(&mut process);
    for (key, value) in &ctx.extra_env {
        process.env(key, value);
    }
    let child = match process.spawn() {
        Ok(child) => child,
        Err(error) => return format!("ERROR: cannot start command: {error}"),
    };
    let mut process_guard = crate::services::process_tree::ProcessTreeGuard::for_child(&child);
    match tokio::time::timeout(COMMAND_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(output)) => {
            process_guard.disarm();
            let mut text = String::new();
            if !output.stdout.is_empty() {
                text.push_str(&String::from_utf8_lossy(&output.stdout));
            }
            if !output.stderr.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&String::from_utf8_lossy(&output.stderr));
            }
            let exit_code = output.status.code().unwrap_or(-1);
            if !output.status.success() {
                return truncate(
                    &format!(
                        "ERROR: command exited with status {exit_code}{}",
                        if text.trim().is_empty() {
                            String::new()
                        } else {
                            format!("\n{text}")
                        }
                    ),
                    TOOL_OUTPUT_CHARS,
                );
            }
            if text.trim().is_empty() {
                text = format!("exit {exit_code}");
            }
            truncate(&text, TOOL_OUTPUT_CHARS)
        }
        Ok(Err(error)) => format!("ERROR: command failed: {error}"),
        Err(_) => "ERROR: command timed out".into(),
    }
}

fn configured_mcp_server_names() -> Vec<String> {
    let mut names: Vec<String> = host_mcp_server_map().keys().cloned().collect();
    names.sort();
    names
}

fn reject_unknown_mcp_server(server: &str, catalog: &[DiscoveredMcpTool]) -> Option<String> {
    let in_catalog = catalog
        .iter()
        .any(|entry| entry.server.eq_ignore_ascii_case(server));
    if in_catalog {
        return None;
    }
    let host = host_mcp_server_map();
    if host
        .keys()
        .any(|name| name.eq_ignore_ascii_case(server))
    {
        return None;
    }
    let allowed = if catalog.is_empty() {
        let mut names: Vec<_> = host.keys().cloned().collect();
        names.sort();
        if names.is_empty() {
            "(none configured)".into()
        } else {
            names.join(", ")
        }
    } else {
        let mut names: Vec<_> = catalog
            .iter()
            .map(|entry| entry.server.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        names.sort();
        names.join(", ")
    };
    Some(format!(
        "ERROR: MCP server `{server}` does not exist. Never invent server names (bob-work-image, bob-work-files, bob-work-media, skill slugs, …). Allowed servers: {allowed}. If an attached file is already in the prompt, read it with read_file / answer from its path — do not probe MCP."
    ))
}

fn tool_list_mcp(ctx: &AgentContext, arguments: &Value) -> String {
    if !ctx.mcp_enabled {
        return "ERROR: MCP is disabled in Settings.".into();
    }
    if let Err(error) = require_permission(ctx, "mcp") {
        return error;
    }
    let filter = arguments
        .get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(server) = filter {
        if let Some(error) = reject_unknown_mcp_server(server, &ctx.mcp_catalog) {
            return error;
        }
        match McpGatewayService::list_local_tools(server, &ctx.extra_env) {
            Ok(tools) => {
                let names: Vec<_> = tools
                    .iter()
                    .filter(|tool| crate::services::mcp_gateway::model_visible(tool))
                    .filter_map(|tool| tool.get("name").and_then(Value::as_str))
                    .collect();
                if names.is_empty() {
                    format!("No tools listed for server `{server}`.")
                } else {
                    truncate(
                        &format!(
                            "Server `{server}` tools ({}):\n{}",
                            names.len(),
                            names
                                .iter()
                                .map(|name| format!("- {name}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        ),
                        TOOL_OUTPUT_CHARS,
                    )
                }
            }
            Err(error) => format!("ERROR: {error}"),
        }
    } else if ctx.mcp_catalog.is_empty() {
        let servers = configured_mcp_server_names();
        if servers.is_empty() {
            "Session MCP catalog empty and no local MCP servers are configured. Do not invent server names; answer with native tools only.".into()
        } else {
            format!(
                "Session MCP catalog is empty for this prompt (lazy plan skipped or no tools probed). Configured host servers (do not invent others): {}. Prefer native tools / attached file paths; only call list_mcp_tools with one of those names when the task truly needs MCP.",
                servers.join(", ")
            )
        }
    } else {
        let mut lines = Vec::new();
        let mut by_server: HashMap<String, Vec<&DiscoveredMcpTool>> = HashMap::new();
        for entry in &ctx.mcp_catalog {
            by_server
                .entry(entry.server.clone())
                .or_default()
                .push(entry);
        }
        let mut servers: Vec<_> = by_server.keys().cloned().collect();
        servers.sort();
        for server in servers {
            lines.push(format!("## {server}"));
            for entry in by_server.get(&server).into_iter().flatten() {
                lines.push(format!(
                    "- {} (`{}`) — {}",
                    entry.tool,
                    entry.native_name,
                    entry.effect.as_str()
                ));
            }
        }
        truncate(&lines.join("\n"), TOOL_OUTPUT_CHARS)
    }
}

fn tool_native_mcp(ctx: &AgentContext, native_name: &str, arguments: &Value) -> String {
    if !ctx.mcp_enabled {
        return "ERROR: MCP is disabled in Settings.".into();
    }
    if let Err(error) = require_permission(ctx, "mcp") {
        return error;
    }
    let Some(entry) = ctx
        .mcp_catalog
        .iter()
        .find(|item| item.native_name == native_name)
    else {
        return format!(
            "ERROR: MCP tool `{native_name}` is not in the session catalog. Call list_mcp_tools or use_mcp_tool."
        );
    };
    if matches!(ica_mode(&ctx.mode), IcaMode::Ask | IcaMode::Plan)
        && entry.effect != crate::services::mcp_gateway::McpToolEffect::Read
    {
        return format!(
            "ERROR: {} mode blocks MCP tool `{native_name}` because its effect is `{}`.",
            ctx.mode,
            entry.effect.as_str()
        );
    }
    match McpGatewayService::call_local_tool(
        &entry.server,
        &entry.tool,
        arguments.clone(),
        &ctx.extra_env,
    ) {
        Ok(value) => value.to_string(),
        Err(error) => format!("ERROR: {error}"),
    }
}

fn tool_search_ibm_docs(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "read") {
        return error;
    }
    if ctx.mcp_enabled {
        if let Some(entry) = ctx.mcp_catalog.iter().find(|entry| {
            entry.tool == "search_ibm_docs"
                && entry.effect == crate::services::mcp_gateway::McpToolEffect::Read
        }) {
            return match McpGatewayService::call_local_tool(&entry.server, &entry.tool, arguments.clone(), &ctx.extra_env) {
                Ok(value) => truncate(&value.to_string(), TOOL_OUTPUT_CHARS),
                Err(error) => format!("No IBM documentation results: {error}. Disclose this and do not answer Bob product questions from memory."),
            };
        }
    }
    "No IBM documentation results: search_ibm_docs is unavailable in this session. Disclose this explicitly and do not guess or answer Bob product questions from memory.".into()
}

fn tool_use_mcp(ctx: &AgentContext, arguments: &Value) -> String {
    if !ctx.mcp_enabled {
        return "ERROR: MCP is disabled in Settings.".into();
    }
    if let Err(error) = require_permission(ctx, "mcp") {
        return error;
    }
    let Some(server) = arguments
        .get("server")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return "ERROR: server is required".into();
    };
    if let Some(error) = reject_unknown_mcp_server(server, &ctx.mcp_catalog) {
        return error;
    }
    let tool = arguments
        .get("tool")
        .and_then(Value::as_str)
        .unwrap_or("list");
    let tool_args = arguments
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if matches!(ica_mode(&ctx.mode), IcaMode::Ask | IcaMode::Plan)
        && !matches!(tool, "list" | "tools/list")
    {
        let effect = ctx
            .mcp_catalog
            .iter()
            .find(|entry| {
                entry.server.eq_ignore_ascii_case(server) && entry.tool.eq_ignore_ascii_case(tool)
            })
            .map(|entry| entry.effect)
            .or_else(|| {
                McpGatewayService::list_local_tools(server, &ctx.extra_env)
                    .ok()
                    .and_then(|tools| tools.into_iter().find(|entry| entry["name"] == tool))
                    .map(|definition| crate::services::mcp_gateway::tool_effect(&definition, tool))
            });
        if effect != Some(crate::services::mcp_gateway::McpToolEffect::Read) {
            return format!("ERROR: {} mode blocks MCP tool `{server}/{tool}` because it is not declared read-only.", ctx.mode);
        }
    }
    // Prefer exact catalog server names; also accept fuzzy matches.
    let server = ctx
        .mcp_catalog
        .iter()
        .find(|entry| entry.server.eq_ignore_ascii_case(server))
        .map(|entry| entry.server.as_str())
        .unwrap_or(server);
    match McpGatewayService::call_local_tool(server, tool, tool_args, &ctx.extra_env) {
        Ok(mut value) => {
            if matches!(tool, "list" | "tools/list") {
                if let Some(tools) = value.get_mut("tools").and_then(Value::as_array_mut) {
                    tools.retain(crate::services::mcp_gateway::model_visible);
                }
            }
            value.to_string()
        }
        Err(error) => format!("ERROR: {error}"),
    }
}

async fn tool_web_fetch(ctx: &AgentContext, arguments: &Value) -> String {
    if !ctx.web_enabled {
        return "ERROR: web access is disabled in Settings.".into();
    }
    let Some(url) = arguments.get("url").and_then(Value::as_str) else {
        return "ERROR: url is required".into();
    };
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return "ERROR: only http(s) URLs are allowed".into();
    }
    match reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
    {
        Ok(client) => match client.get(url).send().await {
            Ok(response) => match response.text().await {
                Ok(text) => truncate(&text, WEB_FETCH_CHARS),
                Err(error) => format!("ERROR: cannot read body: {error}"),
            },
            Err(error) => format!("ERROR: fetch failed: {error}"),
        },
        Err(error) => format!("ERROR: {error}"),
    }
}

fn local_web_base(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    let local = match url.host()? {
        url::Host::Domain(host) => host.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    (local && matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none())
        .then(|| value.trim_end_matches('/').to_owned())
}

async fn tool_local_web<R: tauri::Runtime>(app: &tauri::AppHandle<R>, ctx: &AgentContext, credentials: &ica::IcaCredentials, name: &str, arguments: &Value, rendered_fallback: bool) -> String {
    if !ctx.web_enabled { return "ERROR: web access is disabled in Settings.".into(); }
    let Some(base) = local_web_base(&credentials.api_url) else {
        return "ERROR: this provider has no configured local web search service.".into();
    };
    let (operation, field) = if name == "web_search" { ("search", "query") } else { ("fetch", "url") };
    let Some(value) = arguments[field].as_str().map(str::trim).filter(|s| !s.is_empty() && s.len() <= if field=="query" {800} else {4096}) else {
        return format!("ERROR: a bounded {field} is required.");
    };
    let result = async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(65)).redirect(reqwest::redirect::Policy::none()).build()?;
        let response = client.post(format!("{base}/web/{operation}"))
            .bearer_auth(&credentials.api_key).json(&json!({field:value})).send().await?;
        let status=response.status();
        if !status.is_success() { return Ok(format!("ERROR: local web {operation} returned HTTP {}. No source was verified.", status.as_u16())); }
        let mut body:Value=response.json().await?;
        if body["ok"] != true { return Ok(format!("ERROR: {}", truncate(&body.to_string(),1500))); }
        if let Some(text)=body["content"].as_str() {
            let text=text.to_owned();
            if text.chars().count()>16000 { body["content"]=json!(truncate(&text,16000));body["truncated"]=json!(true); }
        }
        Ok::<String,reqwest::Error>(body.to_string())
    }.await;
    let raw=result.unwrap_or_else(|_|format!("ERROR: local web {operation} is unavailable. No source was verified."));
    if name=="web_fetch" && rendered_fallback {
        let body=serde_json::from_str::<Value>(&raw).ok();
        let text=body.as_ref().and_then(|v|v["content"].as_str()).unwrap_or("").to_lowercase();
        let unreadable=raw.starts_with("ERROR:") || body.as_ref().is_some_and(|v|v["ok"]!=true)
            || text.len()<350 || text.contains("enable javascript");
        if unreadable {
            return match crate::services::public_page_reader::read(app,value).await {
                Ok(page)=>page.to_string(),
                Err(error)=>json!({"ok":false,"url":value,"reader":"ephemeral_webview","error":{"code":"unreadable_page","message":error}}).to_string(),
            };
        }
    }
    raw
}

fn tool_todo_write(ctx: &mut AgentContext, arguments: &Value) -> String {
    if let Some(error) = tool_blocked_by_mode(ctx, "todo_write") {
        return error;
    }
    if let Err(error) = require_permission(ctx, "todo") {
        return error;
    }
    let todos = parse_plan_todos(arguments);
    for item in &todos {
        let was_completed = ctx
            .todos
            .iter()
            .find(|before| before.id == item.id)
            .is_some_and(|before| before.status == "completed");
        if item.status == "completed"
            && !was_completed
            && !matches!(ica_mode(&ctx.mode), IcaMode::Plan)
        {
            let issues = crate::services::deliverable_contract::roadmap_step_issues(
                &ctx.workspace,
                &ctx.initial_workspace,
                &item.content,
            );
            if !issues.is_empty() {
                return format!(
                    "ERROR: impossible de terminer l’étape `{}` : {}. L’étape reste ouverte ; corrige uniquement ces éléments puis réessaie.",
                    item.content,
                    issues.join(" ; ")
                );
            }
        }
    }
    ctx.todos = todos.clone();
    if todos.is_empty() {
        return "Todo list cleared.".into();
    }
    format!(
        "Todos:\n{}",
        todos
            .iter()
            .map(|item| format!(
                "- [{}] {} ({})",
                status_marker(&item.status),
                item.content,
                item.status
            ))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

fn tool_list_skills(ctx: &AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "skill") {
        return error;
    }
    let query = arguments
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let workspace = ctx.workspace.to_string_lossy();
    let skills =
        crate::services::workspace::WorkspaceService::new().list_skills(Some(workspace.as_ref()));
    let matched: Vec<_> = skills
        .iter()
        .filter(|skill| {
            query.is_empty()
                || skill.slug.to_ascii_lowercase().contains(&query)
                || skill.name.to_ascii_lowercase().contains(&query)
                || skill.description.to_ascii_lowercase().contains(&query)
        })
        .take(80)
        .collect();
    if matched.is_empty() {
        return if query.is_empty() {
            "No skills found on this machine.".into()
        } else {
            format!("No skills matched query `{query}`.")
        };
    }
    let body = matched
        .iter()
        .map(|skill| {
            format!(
                "- `{}` ({}) — {}",
                skill.slug,
                skill.scope,
                truncate(&skill.description, 140)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "Skills ({}). Call load_skill with a slug for the full SKILL.md:\n{}",
        matched.len(),
        body
    )
}

fn tool_load_skill(ctx: &mut AgentContext, arguments: &Value) -> String {
    if let Err(error) = require_permission(ctx, "skill") {
        return error;
    }
    let Some(slug) = arguments
        .get("slug")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return "ERROR: slug is required".into();
    };
    if slug == "create-plan" {
        return include_str!("../../resources/modes/create-plan.md").into();
    }
    let search_roots =
        crate::services::ica_catalog::skill_search_roots(Some(&ctx.workspace), &ctx.allowed_roots);
    let Some(dir) = crate::services::ica_catalog::resolve_skill_dir(slug, &search_roots) else {
        return format!(
            "ERROR: skill `{slug}` not found. Call list_skills to discover available slugs."
        );
    };
    if !ctx.allowed_roots.iter().any(|root| root == &dir) {
        ctx.allowed_roots.push(dir.clone());
    }
    let content = std::fs::read_to_string(dir.join("SKILL.md")).unwrap_or_else(|_| {
        crate::services::ica_catalog::load_guides_for_slugs(&[slug.to_string()], &search_roots)
            .into_iter()
            .next()
            .map(|(_, _, body)| body)
            .unwrap_or_default()
    });
    if content.trim().is_empty() {
        return format!(
            "ERROR: skill `{slug}` has an empty SKILL.md at {}.",
            dir.display()
        );
    }
    let mut resources = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.filter_map(Result::ok).take(40) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "SKILL.md" {
                continue;
            }
            let kind = if entry.path().is_dir() { "dir" } else { "file" };
            resources.push(format!("- ({kind}) {name}"));
        }
    }
    let resources = if resources.is_empty() {
        "(no extra resource files)".into()
    } else {
        resources.join("\n")
    };
    format!(
        "## Skill `{slug}`\nRoot: {}\n\n{}\n\n## Resources\n{}",
        dir.display(),
        crate::services::ica_catalog::truncate_guide(&content),
        resources
    )
}

fn parse_plan_todos(arguments: &Value) -> Vec<PlanTodo> {
    fn field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
        value.get(key).or_else(|| value.get(format!("\"{key}\"")))
    }

    if let Some(todos) = arguments.get("todos").and_then(Value::as_array) {
        return todos
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                if let Some(content) = value
                    .as_str()
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                {
                    return Some(PlanTodo {
                        id: format!("{}", index + 1),
                        content: content.to_string(),
                        status: "pending".into(),
                    });
                }
                let content = field(value, "content")
                    .or_else(|| field(value, "title"))
                    .or_else(|| field(value, "text"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|item| !item.is_empty())?;
                let id = field(value, "id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("{}", index + 1));
                let status = normalize_todo_status(
                    field(value, "status")
                        .or_else(|| field(value, "state"))
                        .and_then(Value::as_str)
                        .unwrap_or("pending"),
                );
                Some(PlanTodo {
                    id,
                    content: content.to_string(),
                    status,
                })
            })
            .collect();
    }
    arguments
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .enumerate()
                .filter_map(|(index, value)| {
                    let content = value.as_str()?.trim();
                    (!content.is_empty()).then(|| PlanTodo {
                        id: format!("{}", index + 1),
                        content: content.to_string(),
                        status: "pending".into(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn normalize_todo_status(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
        "in_progress" | "running" | "doing" => "in_progress".into(),
        "completed" | "complete" | "done" | "success" => "completed".into(),
        "cancelled" | "canceled" | "skipped" => "cancelled".into(),
        _ => "pending".into(),
    }
}

fn status_marker(status: &str) -> &'static str {
    match status {
        "completed" => "x",
        "in_progress" => "-",
        "cancelled" => "~",
        _ => " ",
    }
}

#[cfg(test)]
fn parse_arguments(value: Value) -> Value {
    match value {
        Value::String(raw) => serde_json::from_str(&raw).unwrap_or(json!({ "raw": raw })),
        other => other,
    }
}

fn summarize_args(name: &str, arguments: &Value) -> String {
    arguments
        .get("path")
        .and_then(Value::as_str)
        .or_else(|| arguments.get("command").and_then(Value::as_str))
        .or_else(|| arguments.get("pattern").and_then(Value::as_str))
        .or_else(|| arguments.get("url").and_then(Value::as_str))
        .or_else(|| arguments.get("objective").and_then(Value::as_str))
        .or_else(|| arguments.get("label").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(|| name.to_string())
}

fn display_rel(ctx: &AgentContext, path: &Path) -> String {
    path.strip_prefix(&ctx.workspace)
        .map(|value| value.display().to_string())
        .unwrap_or_else(|_| path.display().to_string())
}

fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        return value.to_string();
    }
    let mut out = value.chars().take(max).collect::<String>();
    out.push_str("\n…");
    out
}

// Web tools already bound their payload before serializing it. Cutting that
// JSON here corrupts the evidence later used by proactive publication.
fn tool_activity_receipt(name: &str, result: &str) -> String {
    if matches!(name,"web_search"|"web_fetch") && serde_json::from_str::<Value>(result).is_ok() {
        result.to_owned()
    } else {
        truncate(result,4_000)
    }
}

fn emit_activity<R: tauri::Runtime>(
    app_handle: &tauri::AppHandle<R>,
    session_id: &str,
    conversation_id: &str,
    task_id: Option<&str>,
    event_type: &str,
    title: Option<&str>,
    content: Option<&str>,
    tool_name: Option<&str>,
    payload: Value,
) {
    let activity = BobActivityEvent {
        session_id: session_id.to_string(),
        conversation_id: conversation_id.to_string(),
        task_id: task_id.map(str::to_string),
        event_type: event_type.to_string(),
        title: title.map(str::to_string),
        content: content.map(str::to_string),
        tool_name: tool_name.map(str::to_string),
        payload,
    };
    let _ = app_handle.emit("bob-activity", &activity);
    // Same implementation-plan persistence path as Bob Shell so Plan mode
    // (todo_write) updates ExecutionPlanCard for Agno and legacy histories alike.
    {
        let db = app_handle.state::<crate::db::Database>();
        let plan_updated = crate::services::conversation::ConversationService::new()
            .save_plan_activity(
                &db,
                conversation_id,
                event_type,
                title,
                content,
                tool_name,
                &activity.payload,
            );
        if matches!(plan_updated, Ok(true)) {
            let _ = app_handle.emit("conversation-plan-updated", conversation_id);
        }
    }
    if let Some(task_id) = task_id {
        let db = app_handle.state::<crate::db::Database>();
        let _ = crate::services::task::TaskService::new().add_event(
            &db,
            task_id,
            None,
            event_type,
            title,
            content,
            tool_name,
            &activity.payload,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_suspension_preserves_output_without_becoming_cancelled_or_failed() {
        use crate::services::goal_evaluator::{GoalEvalInput, GoalEvaluator};
        use crate::services::agent_contract::{run_status, RunStatus};
        let evaluation = GoalEvaluator::evaluate(&GoalEvalInput {
            mode: "agent".into(), objective: "Write a document".into(), cancelled: false,
            awaiting_permission: true, runtime_success: false, error: None,
            plan_steps: vec![], file_changes_count: 0, output_excerpt: "Please allow file access".into(),
        });
        let outcome = RunOutcome::from_evaluation("Please allow file access".into(), true, &evaluation, vec![]);
        assert!(!outcome.cancelled);
        assert!(!outcome.success);
        assert_eq!(outcome.error, None);
        assert_eq!(outcome.output, "Please allow file access");
        assert_eq!(run_status(outcome.success, outcome.cancelled, outcome.awaiting_permission, outcome.error.as_deref()), RunStatus::AwaitingApproval);
    }

    #[test]
    fn mcp_host_context_preserves_prompt_consent_and_app_identity() {
        let mut env = HashMap::from([
            ("BOB_WORK_ALLOW_VISIBLE_CHROME".to_string(), "1".to_string()),
            ("BOB_WORK_BUNDLE_ID".to_string(), "stale-production-app".to_string()),
        ]);
        apply_mcp_host_context(&mut env, false);
        assert_eq!(env["BOB_WORK_ALLOW_VISIBLE_CHROME"], "0");
        assert_eq!(env["BOB_WORK_BUNDLE_ID"], crate::app_identity::bundle_identifier());
        apply_mcp_host_context(&mut env, true);
        assert_eq!(env["BOB_WORK_ALLOW_VISIBLE_CHROME"], "1");
    }

    #[test]
    fn read_only_results_accept_blockers_but_still_validate_claimed_artifacts() {
        let make = |mode| IcaHarnessSession::new(
            test_ctx(mode, 0),
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/v1".into(), api_key: "test".into(),
                },
                model: "test".into(), effort: "low".into(),
            }, None, "instructions".into(), "Inspect status".into(), 10,
        );
        let ask = make("ask");
        let blocked = r#"Missing font name. <bob-result>{"deliverables":[],"verification":{"status":"blocked"}}</bob-result>"#;
        assert!(ask.delivery_issues(blocked).is_empty());
        assert!(ask.delivery_issues("The source does not name the font. Which font is required?").is_empty());
        assert!(!ask.delivery_issues(r#"<bob-result>{"deliverables":[{"path":"/nonexistent/moves-result.pdf"}],"verification":{"status":"passed"}}</bob-result>"#).is_empty());
        assert!(!make("agent").delivery_issues(blocked).is_empty());
        assert!(!system_prompt(&test_ctx("ask",0), "fr", "low").contains("CONTRAT DE RÉSULTAT"));
        assert!(system_prompt(&test_ctx("agent",0), "fr", "low").contains("CONTRAT DE RÉSULTAT"));
    }

    #[test]
    fn conversational_owner_can_acknowledge_delegation_without_faking_worker_completion() {
        let mut ctx=test_ctx("ask",0);
        ctx.extra_env.insert("BOB_WORK_MOVES_CHAT".into(),"1".into());
        ctx.objective="Lance deux analyses et vérifie les sources en arrière-plan, puis confirme la délégation".into();
        let make=|ctx| IcaHarnessSession::new(ctx,LlmSession {
            credentials:crate::services::ica::IcaCredentials {api_url:"https://example.invalid/v1".into(),api_key:"test".into()},
            model:"test".into(),effort:"low".into(),
        },None,"instructions".into(),"Delegate".into(),10);
        assert!(make(ctx.clone()).evaluate_goal(true,None,0,"Les deux analyses sont déléguées ; je reviendrai avec leurs résultats.").permits_completion());
        ctx.mode="orchestrator".into();ctx.extra_env.clear();
        assert!(!make(ctx).evaluate_goal(true,None,0,"Les deux analyses sont déléguées.").permits_completion());
    }

    #[test]
    fn accepted_moves_approval_finishes_owner_turn_without_finishing_worker() {
        let mut ctx = test_ctx("ask", 0);
        ctx.extra_env.insert("BOB_WORK_MOVES_CHAT".into(), "1".into());
        let make = |ctx| IcaHarnessSession::new(ctx, LlmSession {
            credentials: crate::services::ica::IcaCredentials { api_url: "https://example.invalid/v1".into(), api_key: "test".into() },
            model: "test".into(), effort: "low".into(),
        }, None, "instructions".into(), "Approve current request".into(), 10);
        let owner = make(ctx.clone());
        let args = json!({"action":"approve","id":"permission"});
        let queued = r#"{"queued":true,"finishOwnerTurn":true}"#;
        assert!(owner.finishes_moves_approval("manage_moves", &args, queued));
        assert!(!owner.finishes_moves_approval("manage_moves", &args, "ERROR: approval rejected"));
        assert!(!owner.finishes_moves_approval("manage_moves", &args, r#"{"queued":false,"finishOwnerTurn":true}"#));
        assert!(!owner.finishes_moves_approval("manage_moves", &json!({"action":"launch"}), queued));
        assert!(!owner.finishes_moves_approval("other_tool", &args, queued));
        ctx.extra_env.clear();
        assert!(!make(ctx).finishes_moves_approval("manage_moves", &args, queued));
    }

    #[test]
    fn moves_owner_has_control_tools_without_implementation_planning_tools() {
        let mut ctx=test_ctx("agent",0);
        ctx.extra_env.insert("BOB_WORK_MOVES_CHAT".into(),"1".into());
        let tools=tool_definitions(&ctx);
        let names=tools.iter().filter_map(|t|t.pointer("/function/name").and_then(Value::as_str)).collect::<Vec<_>>();
        assert!(names.contains(&"manage_moves"));
        assert!(names.contains(&"calculate"));
        assert!(!names.contains(&"todo_write"));
        assert!(!names.contains(&"run_command"));
        assert!(!names.contains(&"write_file"));
    }

    #[test]
    fn moves_memory_confirmation_requires_the_matching_successful_control() {
        let mut ctx = test_ctx("ask", 0);
        ctx.extra_env.insert("BOB_WORK_MOVES_CHAT".into(), "1".into());
        let mut owner = IcaHarnessSession::new(ctx, LlmSession {
            credentials: crate::services::ica::IcaCredentials { api_url: "https://example.invalid/v1".into(), api_key: "test".into() },
            model: "test".into(), effort: "low".into(),
        }, None, "instructions".into(), "Retiens cette note : montants en euros.".into(), 10);
        assert!(!owner.delivery_issues("Note mémorisée.").is_empty());
        owner.successful_moves_controls.insert("status".into());
        assert!(!owner.delivery_issues("Note mémorisée.").is_empty());
        assert!(owner.delivery_issues("Quelle note veux-tu conserver ?").is_empty());
        assert!(owner.delivery_issues("Je ne peux pas enregistrer la note.").is_empty());
        let repair = owner.repair_payload(&["missing memory write".into()], 1);
        assert_eq!(repair["moves_control_repair"], "remember");
        assert_eq!(repair["language"], "fr", "latest user language overrides the English UI fallback");
        assert!(repair["prompt"].as_str().unwrap().contains("manage_moves"));
        assert!(!repair["prompt"].as_str().unwrap().contains("todo_write"));
        let payload = owner.run_payload();
        assert_eq!(payload["subagents_enabled"], false);
        assert!(payload.get("team_definition").is_none());
        owner.successful_moves_controls.insert("remember".into());
        assert!(owner.delivery_issues("Note mémorisée.").is_empty());
        let machine_only = r#"<bob-result>{"deliverables":[],"verification":{"status":"passed"}}</bob-result>"#;
        assert_eq!(owner.finalize_owner_output(machine_only), "La note est enregistrée.");
        assert!(owner.delivery_issues(machine_only).iter().any(|issue| issue.contains("texte visible")));
        owner.current_user_prompt = "Oublie cette note de test.".into();
        assert!(!owner.delivery_issues("Note oubliée.").is_empty());
        owner.successful_moves_controls.insert("forget".into());
        assert!(owner.delivery_issues("Note oubliée.").is_empty());
        owner.successful_moves_controls.clear();
        assert_eq!(owner.finalize_owner_output(machine_only), machine_only, "no native confirmation without a successful control");
        owner.current_user_prompt = "Que retiens-tu de cette discussion ?".into();
        assert!(owner.delivery_issues("La devise est l’euro.").is_empty());
        owner.current_user_prompt = "Ne mémorise aucune donnée de ce test.".into();
        assert!(owner.delivery_issues("Aucune note enregistrée.").is_empty());
        owner.ctx.extra_env.clear();
        owner.current_user_prompt = "Remember this note.".into();
        assert!(owner.delivery_issues("Noted.").is_empty());
    }

    #[test]
    fn glob_match_supports_star_and_extension() {
        assert!(glob_match("*.rs", "src/lib.rs"));
        assert!(glob_match("**/*.tsx", "apps/macos/src/App.tsx"));
        assert!(glob_match(
            "Composer.tsx",
            "components/Composer/Composer.tsx"
        ));
    }

    #[test]
    fn parse_arguments_accepts_json_string() {
        let parsed = parse_arguments(Value::String(r#"{"path":"README.md"}"#.into()));
        assert_eq!(parsed["path"], "README.md");
    }

    #[test]
    fn web_activity_receipts_remain_valid_beyond_the_display_preview_limit() {
        let body=json!({"ok":true,"url":"https://careers.example.test/job/42","content":format!("{}\nCDI à Paris. Architecte solutions.
Citation : \"bonjour\"", "préambule ".repeat(1200))}).to_string();
        for name in ["web_fetch","web_search"] {
            let receipt=tool_activity_receipt(name,&body);
            let value:Value=serde_json::from_str(&receipt).unwrap();
            assert!(value["content"].as_str().unwrap().contains("CDI à Paris"));
            assert_eq!(receipt,body);
        }
        assert!(tool_activity_receipt("read_file",&body).chars().count()<4100);
    }

    #[test]
    fn truncate_keeps_short_strings() {
        assert_eq!(truncate("hello", 10), "hello");
        assert!(truncate("abcdefghij", 4).starts_with("abcd"));
    }

    #[test]
    fn conversation_history_keeps_shared_context_then_current_prompt() {
        let history = vec![
            ("system".into(), "ignore".into()),
            ("user".into(), "Bonjour".into()),
            ("assistant".into(), "Salut".into()),
            ("user".into(), "Continue".into()),
        ];
        let messages = conversation_chat_messages(&history, "Continue", "");
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"], "Bonjour");
        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[2]["content"], "Continue");
        let condensed = conversation_chat_messages(&history, "Continue", "Keep the auth plan");
        assert!(condensed[0]["content"]
            .as_str()
            .unwrap()
            .contains("Keep the auth plan"));
    }

    fn test_ctx(mode: &str, _depth: u8) -> AgentContext {
        AgentContext {
            workspace: PathBuf::from("/tmp"),
            initial_workspace: crate::services::bob::WorkspaceSnapshot::new(),
            objective: String::new(),
            mode: mode.into(),
            web_enabled: false,
            allowed_permissions: vec![
                "read".into(),
                "edit".into(),
                "execute".into(),
                "todo".into(),
                "subagent".into(),
            ],
            auto_approval: true,
            todos: Vec::new(),
            subagents_enabled: true,
            auto_condense: true,
            context_window: 128_000,
            allowed_roots: vec![PathBuf::from("/tmp")],
            skill_guides: String::new(),
            plugin_manifests: Vec::new(),
            pack_agents: Vec::new(),
            extra_env: HashMap::new(),
            command_sandbox: None,
            mcp_enabled: false,
            mcp_catalog: Vec::new(),
            subagent_id: None,
            subagent_label: None,
        }
    }

    fn tool_names(ctx: &AgentContext) -> Vec<String> {
        tool_definitions(ctx)
            .iter()
            .filter_map(|tool| {
                tool.pointer("/function/name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect()
    }

    #[tokio::test]
    async fn restricted_modes_reject_even_read_only_shell_commands() {
        for mode in ["ask", "plan"] {
            let ctx = test_ctx(mode, 0);
            for command in ["pwd", "rg TODO .", "touch bypass.txt"] {
                let result = tool_run_command(&ctx, &json!({"command": command})).await;
                assert!(result.starts_with("ERROR: Ask and Plan modes cannot run commands"));
            }
        }
    }

    #[test]
    fn plan_builtin_skill_loads_without_external_installation() {
        let mut ctx = test_ctx("plan", 0);
        ctx.allowed_permissions.push("skill".into());
        let guide = tool_load_skill(&mut ctx, &json!({"slug": "create-plan"}));
        assert!(guide.contains("# Create Plan"));
        assert!(guide.contains("## Step 1") && guide.contains("## Step 6"));
        assert!(guide.contains("Only after the user confirms the plan"));
        ctx.allowed_permissions.retain(|group| group != "skill");
        assert!(tool_load_skill(&mut ctx, &json!({"slug": "create-plan"}))
            .starts_with("ERROR: permission 'skill'"));
    }

    #[test]
    fn documentation_unavailable_never_falls_back_to_product_memory() {
        let result = tool_search_ibm_docs(
            &test_ctx("ask", 0),
            &json!({"library_name": "bob", "query": "pricing"}),
        );
        assert!(result.contains("No IBM documentation results") && result.contains("do not guess"));
    }

    #[test]
    fn restricted_modes_block_effectful_and_unknown_mcp_tools() {
        use crate::services::mcp_gateway::McpToolEffect;
        for mode in ["ask", "plan"] {
            let mut ctx = test_ctx(mode, 0);
            ctx.mcp_enabled = true;
            ctx.allowed_permissions.push("mcp".into());
            ctx.mcp_catalog = vec![DiscoveredMcpTool {
                server: "fixture".into(),
                tool: "write_file".into(),
                description: String::new(),
                native_name: "mcp__fixture__write_file".into(),
                effect: McpToolEffect::Write,
            }];
            for tool in ["write_file", "unknown"] {
                assert!(
                    tool_use_mcp(&ctx, &json!({"server": "fixture", "tool": tool}))
                        .contains("blocks MCP tool")
                );
            }
            assert!(
                tool_native_mcp(&ctx, "mcp__fixture__write_file", &json!({}))
                    .contains("blocks MCP tool")
            );
        }
    }

    #[test]
    fn ica_mode_maps_bob_slugs() {
        assert_eq!(ica_mode("ask"), IcaMode::Ask);
        assert_eq!(ica_mode("plan"), IcaMode::Plan);
        assert_eq!(ica_mode("agent"), IcaMode::Orchestrator);
        assert_eq!(ica_mode("orchestrator"), IcaMode::Orchestrator);
        assert_eq!(ica_mode("worker"), IcaMode::Worker);
    }

    #[test]
    fn verified_success_closes_one_stale_todo() {
        let mut todos = vec![PlanTodo {
            id: "research".into(),
            content: "Rechercher les actualités".into(),
            status: "in_progress".into(),
        }];

        assert!(complete_single_open_todo(&mut todos));
        assert_eq!(todos[0].status, "completed");
    }

    #[test]
    fn verified_success_keeps_multiple_open_todos_visible() {
        let mut todos = vec![
            PlanTodo {
                id: "research".into(),
                content: "Rechercher".into(),
                status: "in_progress".into(),
            },
            PlanTodo {
                id: "summary".into(),
                content: "Résumer".into(),
                status: "pending".into(),
            },
        ];

        assert!(!complete_single_open_todo(&mut todos));
        assert_eq!(todos[0].status, "in_progress");
        assert_eq!(todos[1].status, "pending");
    }

    #[test]
    fn orchestrator_prompt_defines_manager_authority_and_replanning() {
        let prompt = system_prompt(&test_ctx("orchestrator", 0), "en", "medium");
        assert!(prompt.contains("manager of specialist agents"));
        assert!(prompt.contains("delegate independent work in parallel"));
        assert!(prompt.contains("mark obsolete work blocked or failed"));
        assert!(prompt.contains("not as the implementer"));
    }

    #[test]
    fn ask_tools_are_read_only() {
        let ctx = test_ctx("ask", 0);
        let names = tool_names(&ctx);
        for allowed in [
            "read_file",
            "grep",
            "glob",
            "list_skills",
            "load_skill",
            "use_skill",
            "search_ibm_docs",
        ] {
            assert!(names.contains(&allowed.into()), "missing {allowed}");
        }
        for denied in [
            "write_file",
            "edit_file",
            "run_command",
            "todo_write",
            "switch_mode",
            "spawn_subagent",
        ] {
            assert!(!names.contains(&denied.into()), "exposed {denied}");
            assert!(
                tool_blocked_by_mode(&ctx, denied).is_some(),
                "dispatch allows {denied}"
            );
        }
    }

    #[test]
    fn plan_exposes_planning_tools_without_commands() {
        let names = tool_names(&test_ctx("plan", 0));
        for allowed in [
            "write_file",
            "edit_file",
            "todo_write",
            "use_skill",
            "read_file",
        ] {
            assert!(names.contains(&allowed.into()));
        }
        assert!(!names.contains(&"run_command".into()));
        assert!(!names.contains(&"spawn_subagent".into()));
    }

    #[test]
    fn orchestrator_exposes_shell_without_legacy_spawn_tool() {
        let parent = tool_names(&test_ctx("orchestrator", 0));
        let worker = tool_names(&test_ctx("worker", 1));
        assert!(parent.contains(&"run_command".into()));
        assert!(parent.contains(&"list_skills".into()));
        assert!(!parent.contains(&"spawn_subagent".into()));
        assert!(worker.contains(&"run_command".into()));
        assert!(!worker.contains(&"spawn_subagent".into()));
    }

    #[test]
    fn with_subagent_payload_tags_worker_identity() {
        let mut ctx = test_ctx("worker", 1);
        ctx.subagent_id = Some("ica-subagent-1".into());
        ctx.subagent_label = Some("Analyse frontend".into());
        let payload = with_subagent_payload(&ctx, json!({ "turn": 2 }));
        assert_eq!(payload["agent_id"], "ica-subagent-1");
        assert_eq!(payload["name"], "Analyse frontend");
        assert_eq!(payload["turn"], 2);
    }

    #[test]
    fn parse_plan_todos_supports_structured_and_legacy_items() {
        let structured = parse_plan_todos(&json!({
            "todos": [
                { "id": "a", "content": "Inspect", "status": "completed" },
                { "id": "b", "content": "Draft", "status": "in-progress" },
                { "content": "Review", "status": "pending" }
            ]
        }));
        assert_eq!(structured.len(), 3);
        assert_eq!(structured[0].status, "completed");
        assert_eq!(structured[1].status, "in_progress");
        assert_eq!(structured[2].id, "3");

        let legacy = parse_plan_todos(&json!({
            "items": ["One", "Two", ""]
        }));
        assert_eq!(legacy.len(), 2);
        assert!(legacy.iter().all(|item| item.status == "pending"));

        let quoted_keys = parse_plan_todos(&json!({
            "todos": [
                { "\"id\"": "step1", "\"content\"": "Inspect", "\"status\"": "in_progress" }
            ]
        }));
        assert_eq!(quoted_keys.len(), 1);
        assert_eq!(quoted_keys[0].id, "step1");
        assert_eq!(quoted_keys[0].content, "Inspect");
        assert_eq!(quoted_keys[0].status, "in_progress");
    }

    #[test]
    fn plan_proposal_can_be_revised_after_research() {
        let mut ctx = test_ctx("plan", 0);
        assert!(!tool_todo_write(
            &mut ctx,
            &json!({"todos": [{"id": "1", "content": "Inspect", "status": "pending"}]})
        )
        .starts_with("ERROR:"));
        assert!(!tool_todo_write(&mut ctx, &json!({"todos": [{"id": "new", "content": "Revise design after research", "status": "pending"}]})).starts_with("ERROR:"));
        assert_eq!(ctx.todos[0].content, "Revise design after research");
    }

    #[test]
    fn system_prompt_embeds_low_medium_high_effort_hints() {
        let ctx = test_ctx("orchestrator", 0);
        let low = system_prompt(&ctx, "en", "low");
        let medium = system_prompt(&ctx, "en", "medium");
        let high = system_prompt(&ctx, "en", "high");
        assert!(low.contains("Reasoning effort is low"));
        assert!(medium.contains("Reasoning effort is medium"));
        assert!(high.contains("Reasoning effort is high"));
        assert!(low.contains("shortest correct path"));
        assert!(high.contains("inspect thoroughly"));
    }

    #[test]
    fn system_prompt_accepts_verified_command_generated_artifacts() {
        let prompt = system_prompt(&test_ctx("orchestrator", 0), "en", "high");
        assert!(prompt.contains("`run_command` created it"));
        assert!(prompt.contains("verified that it exists"));
    }

    #[tokio::test]
    async fn command_failure_is_reported_as_tool_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.workspace = dir.path().to_path_buf();
        ctx.allowed_roots = vec![dir.path().to_path_buf()];
        let result = tool_run_command(&ctx, &json!({ "command": "exit 7" })).await;
        assert!(
            result.starts_with("ERROR: command exited with status 7"),
            "{result}"
        );
    }

    #[test]
    fn plan_limits_edits_to_documents_and_never_runs_commands() {
        for mode in ["ask", "quick_chat", "plan", "planning"] {
            let ctx = test_ctx(mode, 0);
            assert!(tool_blocked_by_mode(&ctx, "run_command").is_some());
            assert!(!tool_names(&ctx).contains(&"run_command".into()));
        }
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = test_ctx("plan", 0);
        ctx.workspace = dir.path().into();
        ctx.allowed_roots = vec![dir.path().into()];
        for path in [
            "src/main.rs",
            "script.sh",
            "index.html",
            "package.json",
            "code.py",
            "plan.md.js",
        ] {
            let (result, changes) =
                tool_write_file(&ctx, &json!({"path": path, "content": "forbidden"}));
            assert!(result.starts_with("ERROR: Plan mode"), "{path}: {result}");
            assert!(changes.is_empty());
            assert!(!dir.path().join(path).exists());
        }
        for path in ["design-plan.md", "requirements.txt"] {
            let (result, changes) =
                tool_write_file(&ctx, &json!({"path": path, "content": "Proposed plan"}));
            assert!(!result.starts_with("ERROR:"), "{result}");
            assert_eq!(changes.len(), 1);
        }
        let (result, _) = tool_edit_file(
            &ctx,
            &json!({"path": "design-plan.md", "old_string": "Proposed", "new_string": "Revised"}),
        );
        assert!(!result.starts_with("ERROR:"));
        std::fs::write(dir.path().join("app.ts"), "original").unwrap();
        let (result, changes) = tool_edit_file(
            &ctx,
            &json!({"path": "app.ts", "old_string": "original", "new_string": "changed"}),
        );
        assert!(result.starts_with("ERROR: Plan mode"));
        assert!(changes.is_empty());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("app.ts")).unwrap(),
            "original"
        );
        let orch = test_ctx("orchestrator", 0);
        assert!(tool_blocked_by_mode(&orch, "write_file").is_none());
        assert!(tool_blocked_by_mode(&orch, "run_command").is_none());
    }

    #[test]
    #[cfg(unix)]
    fn plan_rejects_document_symlinks_to_implementation_files() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = test_ctx("plan", 0);
        ctx.workspace = dir.path().into();
        ctx.allowed_roots = vec![dir.path().into()];
        let target = dir.path().join("app.ts");
        std::fs::write(&target, "original").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("plan.md")).unwrap();

        let (result, changes) =
            tool_write_file(&ctx, &json!({"path": "plan.md", "content": "changed"}));
        assert!(result.starts_with("ERROR: Plan mode"), "{result}");
        assert!(changes.is_empty());
        let (result, changes) = tool_edit_file(
            &ctx,
            &json!({"path": "plan.md", "old_string": "original", "new_string": "changed"}),
        );
        assert!(result.starts_with("ERROR: Plan mode"), "{result}");
        assert!(changes.is_empty());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "original");
    }

    #[test]
    fn system_prompt_tells_model_to_surface_mode_blocks() {
        let ask = system_prompt(&test_ctx("ask", 0), "en", "medium");
        assert!(ask.contains("search_ibm_docs") && ask.contains("library_name: bob"));
        assert!(ask.contains("do not answer from memory"));
        assert!(ask.contains("switch to Agent/Orchestrator themselves"));
        let plan = system_prompt(&test_ctx("plan", 0), "en", "medium");
        assert!(plan.contains("create-plan") && plan.contains("user review"));
        assert!(plan.contains("cannot run commands or implement"));
    }

    #[test]
    fn mcp_tool_requires_permission_and_setting() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.mcp_enabled = true;
        assert!(tool_blocked_by_mode(&ctx, "use_mcp_tool").is_none());
        assert!(require_permission(&ctx, "mcp").is_err());
        ctx.allowed_permissions.push("mcp".into());
        assert!(require_permission(&ctx, "mcp").is_ok());
        assert!(tool_names(&ctx).contains(&"use_mcp_tool".into()));
        assert!(tool_names(&ctx).contains(&"list_mcp_tools".into()));
        let ask = test_ctx("ask", 0);
        assert!(tool_blocked_by_mode(&ask, "use_mcp_tool").is_none());
    }

    #[test]
    fn native_mcp_tools_are_not_expanded_into_llm_schema() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.mcp_enabled = true;
        ctx.allowed_permissions.push("mcp".into());
        ctx.mcp_catalog = vec![DiscoveredMcpTool {
            server: "bw-bob-work-microsoft-powerpoint-office-tools".into(),
            tool: "list_pptx_slides".into(),
            description: "List slides".into(),
            native_name: "mcp__bw_bob_work_microsoft_powerpoint_office_tools__list_pptx_slides"
                .into(),
            effect: crate::services::mcp_gateway::McpToolEffect::Read,
        }];
        let names = tool_names(&ctx);
        assert!(names.contains(&"list_mcp_tools".into()));
        assert!(names.contains(&"use_mcp_tool".into()));
        assert!(
            !names.iter().any(|name| name.starts_with("mcp__")),
            "native mcp__ tools must stay out of the Agno LLM schema (Bedrock 64-char limit): {names:?}"
        );
        assert!(names.iter().all(|name| name.chars().count() <= 64));
    }

    #[test]
    fn skill_permission_gates_ecosystem_guides() {
        let mut options = BobRunOptions {
            mcp_enabled: true,
            integration_ids: vec!["github".into()],
            task_approval: crate::services::bob::TaskApprovalConfig {
                auto_approval_enabled: true,
                allowed_permissions: vec!["read".into()],
            },
            ..Default::default()
        };
        assert!(!permission_group_allowed(&options, "skill"));
        options
            .task_approval
            .allowed_permissions
            .push("skill".into());
        assert!(permission_group_allowed(&options, "skill"));
    }

    #[test]
    fn todo_write_requires_todo_permission() {
        let mut ctx = test_ctx("plan", 0);
        ctx.allowed_permissions.retain(|item| item != "todo");
        let denied = tool_todo_write(
            &mut ctx,
            &json!({
                "todos": [
                    { "id": "1", "content": "Inspect", "status": "pending" },
                    { "id": "2", "content": "Draft", "status": "in_progress" }
                ]
            }),
        );
        assert!(denied.starts_with("ERROR: permission 'todo'"));
        assert!(ctx.todos.is_empty());
    }

    #[test]
    fn todo_write_updates_shared_plan_for_execution_card() {
        let mut ctx = test_ctx("plan", 0);
        let result = tool_todo_write(
            &mut ctx,
            &json!({
                "todos": [
                    { "id": "inspect", "content": "Inspect workspace", "status": "completed" },
                    { "id": "draft", "content": "Draft plan", "status": "in_progress" }
                ]
            }),
        );
        assert!(result.contains("Inspect workspace"));
        assert_eq!(ctx.todos.len(), 2);
        assert_eq!(ctx.todos[0].id, "inspect");
        assert_eq!(ctx.todos[0].status, "completed");
        assert_eq!(ctx.todos[1].status, "in_progress");
    }

    #[test]
    fn write_file_requires_edit_permission() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.workspace = dir.path().to_path_buf();
        ctx.allowed_roots = vec![dir.path().to_path_buf()];
        ctx.allowed_permissions.retain(|item| item != "edit");
        let (denied, changes) =
            tool_write_file(&ctx, &json!({ "path": "note.md", "content": "hello" }));
        assert!(denied.starts_with("ERROR: permission 'edit'"));
        assert!(changes.is_empty());
        assert!(!dir.path().join("note.md").exists());
    }

    #[test]
    fn write_file_succeeds_with_edit_permission() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.workspace = dir.path().to_path_buf();
        ctx.allowed_roots = vec![dir.path().to_path_buf()];
        let (ok, changes) =
            tool_write_file(&ctx, &json!({ "path": "note.md", "content": "hello agno" }));
        assert!(!ok.starts_with("ERROR:"), "{ok}");
        assert_eq!(changes.len(), 1);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("note.md")).unwrap(),
            "hello agno"
        );
    }

    #[test]
    fn generated_html_and_sketch_are_published_as_deliverables() {
        let dir = tempfile::tempdir().expect("tempdir");
        let html = dir.path().join("preview.html");
        let sketch = dir.path().join("olympics.sketch");
        std::fs::write(&html, "<!doctype html><html><body>Olympics</body></html>").unwrap();
        std::fs::write(&sketch, b"PK\x03\x04sketch").unwrap();

        let paths = deliverable_paths_from_changes(&[
            FileChange {
                path: html.to_string_lossy().into_owned(),
                change_type: "created".into(),
            },
            FileChange {
                path: sketch.to_string_lossy().into_owned(),
                change_type: "created".into(),
            },
            FileChange {
                path: dir
                    .path()
                    .join("removed.txt")
                    .to_string_lossy()
                    .into_owned(),
                change_type: "deleted".into(),
            },
        ]);

        assert_eq!(
            paths,
            vec![
                sketch.to_string_lossy().into_owned(),
                html.to_string_lossy().into_owned()
            ]
        );
    }

    #[test]
    fn mcp_use_blocked_when_setting_disabled() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.allowed_permissions.push("mcp".into());
        ctx.mcp_enabled = false;
        let result = tool_use_mcp(
            &ctx,
            &json!({ "server": "bob-work-github", "tool": "gh_status" }),
        );
        assert!(result.starts_with("ERROR:"), "{result}");
    }

    #[test]
    fn native_mcp_unknown_tool_is_rejected() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.mcp_enabled = true;
        ctx.allowed_permissions.push("mcp".into());
        ctx.mcp_catalog = vec![];
        let result = tool_native_mcp(&ctx, "mcp__missing__tool", &json!({}));
        assert!(result.contains("not in the session catalog"));
    }

    #[test]
    fn invented_mcp_server_names_are_rejected() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.mcp_enabled = true;
        ctx.allowed_permissions.push("mcp".into());
        ctx.mcp_catalog = vec![];
        for server in [
            "bob-work-image",
            "bob-work-files",
            "bob-work-media",
            "bob-work-attachments",
        ] {
            let listed = tool_list_mcp(&ctx, &json!({ "server": server }));
            assert!(
                listed.contains("does not exist") && listed.contains("Never invent"),
                "list should reject `{server}`: {listed}"
            );
            let used = tool_use_mcp(
                &ctx,
                &json!({ "server": server, "tool": "list" }),
            );
            assert!(
                used.contains("does not exist"),
                "use should reject `{server}`: {used}"
            );
        }
    }

    #[test]
    fn read_file_reports_jpeg_metadata_for_binary_images() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("telegram-upload-test.jpg");
        // Minimal JPEG SOI + APP0 marker bytes
        std::fs::write(&path, [0xFFu8, 0xD8, 0xFF, 0xE0, 0x00, 0x10]).unwrap();
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.workspace = dir.path().to_path_buf();
        ctx.allowed_roots = vec![dir.path().to_path_buf()];
        let result = tool_read_file(
            &ctx,
            &json!({ "path": path.to_string_lossy() }),
        );
        assert!(result.contains("JPEG"), "{result}");
        assert!(result.contains("Binary image"), "{result}");
        assert!(!result.starts_with("ERROR:"), "{result}");
    }

    #[test]
    fn system_prompt_embeds_skill_and_plugin_guides() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.skill_guides = "\n\n## Bob Work skill `planning`\nPlan carefully.\n\n## Bob Work plugin `edge-help`\nHelp edge.".into();
        let prompt = system_prompt(&ctx, "en", "medium");
        assert!(prompt.contains("Bob Work skill `planning`"));
        assert!(prompt.contains("Bob Work plugin `edge-help`"));
        assert!(prompt.contains("permission groups still apply"));
    }

    #[test]
    fn plan_mode_exposes_todo_and_mcp_without_shell() {
        let mut ctx = test_ctx("plan", 0);
        ctx.mcp_enabled = true;
        ctx.allowed_permissions.push("mcp".into());
        let names = tool_names(&ctx);
        assert!(names.contains(&"todo_write".into()));
        assert!(names.contains(&"write_file".into()));
        assert!(names.contains(&"list_mcp_tools".into()));
        assert!(names.contains(&"use_mcp_tool".into()));
        assert!(!names.contains(&"run_command".into()));
    }

    #[test]
    fn agno_run_payload_tool_names_match_harness_definitions() {
        // IcaHarnessSession::run_payload feeds Agno; keep the contract explicit.
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.mcp_enabled = true;
        ctx.allowed_permissions.push("mcp".into());
        ctx.mcp_catalog = vec![DiscoveredMcpTool {
            server: "bob-work-github".into(),
            tool: "gh_status".into(),
            description: "GitHub status".into(),
            native_name: "mcp__bob_work_github__gh_status".into(),
            effect: crate::services::mcp_gateway::McpToolEffect::Read,
        }];
        let names = tool_names(&ctx);
        for expected in [
            "read_file",
            "todo_write",
            "write_file",
            "run_command",
            "list_mcp_tools",
            "use_mcp_tool",
            "list_skills",
            "load_skill",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
        assert!(!names.contains(&"spawn_subagent".into()));
        assert!(!names.contains(&"mcp__bob_work_github__gh_status".into()));
    }

    #[test]
    fn pack_coordinator_can_publish_for_a_read_only_specialist() {
        let agent = PackAgentRuntimeDefinition {
            id: "ecc/architect".into(),
            name: "architect".into(),
            capabilities: vec!["read".into(), "search".into()],
            ..Default::default()
        };
        let definition = pack_agent_team_definition(
            &[agent],
            &[
                "read_file".into(),
                "list_dir".into(),
                "grep".into(),
                "write_file".into(),
            ],
            "platform",
            4,
        );
        let coordinator_tools = definition["tool_names"].as_array().unwrap();
        assert!(coordinator_tools.iter().any(|tool| tool == "write_file"));
        let member_tools = definition["members"][0]["tool_names"].as_array().unwrap();
        assert!(!member_tools.iter().any(|tool| tool == "write_file"));
    }

    #[test]
    fn structured_mcp_output_is_preserved_for_native_renderers() {
        let result = json!({
            "content": [{"type":"text", "text":"summary"}],
            "structuredContent": {
                "schemaVersion": 1,
                "kind": "bob-map",
                "markers": []
            }
        })
        .to_string();
        let structured = structured_tool_result(&result).expect("structured result");
        assert_eq!(structured["structuredContent"]["kind"], "bob-map");
        assert!(structured_tool_result(r#"{"content":"plain"}"#).is_none());
    }

    #[test]
    fn delivery_repair_preserves_unfinished_plan_scope_and_permissions() {
        let mut ctx = test_ctx("agent", 0);
        ctx.allowed_permissions = vec!["read".into(), "todo".into()];
        ctx.todos = vec![
            PlanTodo { id: "read".into(), content: "Lire le signalement".into(), status: "completed".into() },
            PlanTodo { id: "fix".into(), content: "Corriger pricing.py".into(), status: "in_progress".into() },
            PlanTodo { id: "test".into(), content: "Exécuter les tests existants".into(), status: "pending".into() },
        ];
        let harness = IcaHarnessSession::new(ctx, LlmSession {
            credentials: crate::services::ica::IcaCredentials { api_url: "https://example.invalid/v1".into(), api_key: "test".into() },
            model: "fixture".into(), effort: "medium".into(),
        }, None, "Local agent".into(), "Corriger uniquement pricing.py ; test_pricing.py intouché.".into(), 12);
        let payload = harness.repair_payload(&["aucune modification du workspace".into()], 1);
        let prompt = payload["prompt"].as_str().unwrap();
        for expected in ["test_pricing.py intouché", "\"id\":\"fix\"", "\"status\":\"pending\"", "todo_write", "read, todo", "aucune modification du workspace"] {
            assert!(prompt.contains(expected), "lost repair context: {expected}");
        }
        assert_eq!(harness.plan_steps_for_goal_eval()[2].status, "pending");
        assert!(!permission_allowed(&harness.ctx, "edit"));
        assert!(!permission_allowed(&harness.ctx, "execute"));
        assert!(!harness.evaluate_goal(true, None, 1, "Correctif vérifié").permits_completion());
    }

    #[test]
    fn ask_hello_run_payload_omits_tools() {
        let ctx = test_ctx("ask", 0);
        let harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "claude-haiku-4-5".into(),
                effort: "medium".into(),
            },
            None,
            "You are Agno Ask.".into(),
            "hello".into(),
            4,
        );
        let payload = harness.run_payload();
        let tools = payload
            .get("tool_names")
            .and_then(|value| value.as_array())
            .cloned()
            .unwrap_or_default();
        assert!(
            tools.is_empty(),
            "Ask+hello must not register tools: {tools:?}"
        );
    }

    /// Rust sends the orchestration iteration budget to the Agno sidecar.
    #[test]
    fn run_payload_includes_max_turns_for_sidecar() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.skill_guides = "## Bob Work plugin `ibm-agentic-designer`\nDesigner contract.".into();
        let harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "claude-haiku-4-5".into(),
                effort: "medium".into(),
            },
            None,
            "instructions".into(),
            "Implement the work".into(),
            100,
        );
        let payload = harness.run_payload();
        assert_eq!(payload.get("max_turns").and_then(|v| v.as_i64()), Some(100));
        assert_eq!(
            payload.get("subagents_enabled").and_then(|v| v.as_bool()),
            Some(true)
        );
        assert!(payload
            .get("capability_context")
            .and_then(|v| v.as_str())
            .is_some_and(|value| value.contains("ibm-agentic-designer")));
    }

    #[test]
    fn selected_pack_agent_becomes_named_agno_team_member() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.subagents_enabled = false;
        ctx.pack_agents = vec![PackAgentRuntimeDefinition {
            id: "ecc/security-reviewer".into(),
            name: "Security Reviewer".into(),
            description: "Reviews application security".into(),
            instructions: "Inspect the implementation and report concrete vulnerabilities.".into(),
            capabilities: vec!["read".into(), "search".into()],
            ..Default::default()
        }];
        let harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/v1".into(),
                    api_key: "test".into(),
                },
                model: "custom-model".into(),
                effort: "high".into(),
            },
            None,
            "platform instructions".into(),
            "review this app".into(),
            100,
        );
        let payload = harness.run_payload();
        assert_eq!(payload["subagents_enabled"], json!(true));
        assert_eq!(
            payload["team_definition"]["members"][0]["name"],
            "Security Reviewer"
        );
        assert!(payload["team_definition"]["members"][0]["instructions"]
            .as_str()
            .is_some_and(|value| value.contains("concrete vulnerabilities")));
        let tools = payload["team_definition"]["members"][0]["tool_names"]
            .as_array()
            .expect("member tools");
        assert!(tools.iter().any(|tool| tool == "read_file"));
        assert!(tools.iter().any(|tool| tool == "grep"));
        assert!(!tools.iter().any(|tool| tool == "write_file"));
        assert!(!tools.iter().any(|tool| tool == "run_command"));
    }

    #[test]
    fn plan_payload_allows_only_builtin_explore() {
        let mut ctx = test_ctx("plan", 0);
        ctx.pack_agents = vec![PackAgentRuntimeDefinition {
            name: "Forbidden Implementer".into(),
            ..Default::default()
        }];
        ctx.todos.push(PlanTodo {
            id: "implement".into(),
            content: "Implement after approval".into(),
            status: "pending".into(),
        });
        let mut harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "gemini-3.1-pro-high".into(),
                effort: "high".into(),
            },
            None,
            "instructions".into(),
            "execute the fixed plan".into(),
            40,
        );
        let payload = harness.run_payload();
        assert!(payload.get("team_definition").is_none());
        assert_eq!(payload["require_verifier"], json!(false));
        assert!(harness.required_pack_agent_names().is_empty());
        assert!(!harness.complete_single_remaining_plan_step());
        assert_eq!(harness.ctx.todos[0].status, "pending");
        assert_eq!(
            payload.get("subagents_enabled").and_then(|v| v.as_bool()),
            Some(true)
        );
    }

    #[test]
    fn explicit_no_subagent_request_disables_generic_orchestrator_team() {
        let ctx = test_ctx("orchestrator", 0);
        let harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "gemini-3.1-pro-high".into(),
                effort: "medium".into(),
            },
            None,
            "instructions".into(),
            "@skill:agent-evalÉvalue ce résultat. Réponds en une ligne, sans plan ni sous-agent."
                .into(),
            40,
        );
        let payload = harness.run_payload();
        assert_eq!(payload["subagents_enabled"], json!(false));
        assert_eq!(payload["require_verifier"], json!(false));
    }

    #[test]
    fn verifier_is_reserved_for_tasks_that_build_or_change_artifacts() {
        assert!(!prompt_requires_independent_verifier(
            "Recherche les actualités IA d'hier et résume-les en dix points"
        ));
        assert!(!prompt_requires_independent_verifier(
            "Liste mes trois dépôts GitHub les plus récemment mis à jour"
        ));
        assert!(!prompt_requires_independent_verifier(
            "Liste mes trois dépôts GitHub les plus récemment mis à jour. Ne modifie rien."
        ));
        assert!(!prompt_requires_independent_verifier(
            "Inspect the repository without modifying any file"
        ));
        assert!(!prompt_requires_independent_verifier(
            "Fais une recherche web sur les actualités IA d'hier et résume-les en 10 points. Utilise des sources fiables.\n\nCONTRAT DE RÉSULTAT BOB WORK\n`deliverables` contient uniquement les fichiers finaux destinés à l’utilisateur."
        ));
        assert!(prompt_requires_independent_verifier(
            "Produis une visualisation HTML et une présentation PowerPoint"
        ));
        assert!(prompt_requires_independent_verifier(
            "Crée un rapport sans modifier les données sources"
        ));
    }

    #[test]
    fn read_only_orchestrator_uses_a_team_without_a_verifier() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.objective = "Recherche les actualités IA d'hier et résume-les en dix points".into();
        let mut harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "gemini-3.1-pro-high".into(),
                effort: "medium".into(),
            },
            None,
            "instructions".into(),
            "Global instructions mention a PowerPoint file and HTML visualization.\n\nRecherche les actualités IA d'hier et résume-les en dix points".into(),
            40,
        );
        harness.current_user_prompt = harness.ctx.objective.clone();
        harness.request_requires_verifier =
            prompt_requires_independent_verifier(&harness.current_user_prompt);
        let payload = harness.run_payload();
        assert_eq!(payload["subagents_enabled"], json!(true));
        assert_eq!(payload["require_verifier"], json!(false));
        assert_eq!(
            payload["tool_budgets"]["web_fetch"],
            json!(read_only_web_fetch_budget())
        );
    }

    #[test]
    fn web_fetch_budget_is_configurable_and_has_a_safe_default() {
        assert_eq!(read_only_web_fetch_budget_from(None), 24);
        assert_eq!(read_only_web_fetch_budget_from(Some("8")), 8);
        assert_eq!(read_only_web_fetch_budget_from(Some("0")), 24);
        assert_eq!(read_only_web_fetch_budget_from(Some("invalid")), 24);
    }

    #[test]
    fn local_web_credentials_are_never_sent_to_a_remote_search_host() {
        assert_eq!(local_web_base("http://127.0.0.1:8000/v1/"),Some("http://127.0.0.1:8000/v1".into()));
        assert!(local_web_base("http://[::1]:8000/v1").is_some());
        assert!(local_web_base("https://example.com/v1").is_none());
        assert!(local_web_base("http://localhost.example.com/v1").is_none());
        assert!(local_web_base("http://127.0.0.1@evil.example/v1").is_none());
        assert!(local_web_base("file:///tmp/search").is_none());
    }

    #[test]
    fn explicit_pack_agent_still_materializes_when_generic_subagents_are_disabled() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.pack_agents = vec![PackAgentRuntimeDefinition {
            id: "ecc/reviewer".into(),
            name: "Reviewer".into(),
            instructions: "Review the result.".into(),
            ..Default::default()
        }];
        let harness = IcaHarnessSession::new(
            ctx,
            LlmSession {
                credentials: crate::services::ica::IcaCredentials {
                    api_url: "https://example.invalid/ica/v1".into(),
                    api_key: "test".into(),
                },
                model: "custom-model".into(),
                effort: "medium".into(),
            },
            None,
            "instructions".into(),
            "Utilise @agent:ecc/reviewer sans autre sous-agent.".into(),
            40,
        );
        let payload = harness.run_payload();
        assert_eq!(payload["subagents_enabled"], json!(true));
        assert_eq!(payload["team_definition"]["members"][0]["name"], "Reviewer");
    }

    #[test]
    fn list_skills_requires_skill_permission() {
        let mut ctx = test_ctx("orchestrator", 0);
        ctx.allowed_permissions.retain(|item| item != "skill");
        let denied = tool_list_skills(&ctx, &json!({}));
        assert!(denied.starts_with("ERROR: permission 'skill'"));
        ctx.allowed_permissions.push("skill".into());
        // Empty catalog is fine — permission must pass.
        let ok = tool_list_skills(&ctx, &json!({ "query": "___none___" }));
        assert!(!ok.starts_with("ERROR: permission"));
    }

    #[test]
    fn load_skill_requires_skill_permission_and_resolves_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let skill_dir = dir.path().join("demo-skill");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: demo\ndescription: Demo skill\n---\n# Demo\nDo the thing.\n",
        )
        .unwrap();
        std::fs::write(skill_dir.join("notes.md"), "extra").unwrap();

        let mut ctx = test_ctx("orchestrator", 0);
        ctx.workspace = dir.path().to_path_buf();
        ctx.allowed_roots = vec![dir.path().to_path_buf()];
        ctx.allowed_permissions.retain(|item| item != "skill");
        let denied = tool_load_skill(&mut ctx, &json!({ "slug": "demo-skill" }));
        assert!(denied.starts_with("ERROR: permission 'skill'"));

        ctx.allowed_permissions.push("skill".into());
        let loaded = tool_load_skill(&mut ctx, &json!({ "slug": "demo-skill" }));
        assert!(loaded.contains("## Skill `demo-skill`"), "{loaded}");
        assert!(loaded.contains("Do the thing"), "{loaded}");
        assert!(loaded.contains("notes.md"), "{loaded}");
        assert!(ctx.allowed_roots.iter().any(|root| root == &skill_dir));
    }
}
