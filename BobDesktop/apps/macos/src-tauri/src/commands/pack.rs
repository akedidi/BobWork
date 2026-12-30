use crate::db::Database;
use crate::error::{AppError, AppResult};
use crate::packs::manager::PackManager;
use crate::packs::model::ComponentKind;
use crate::packs::model::{CapabilityPack, InstallSelection, InstalledPack, OperationPlan};
use crate::packs::workflow::{
    compile_open_workflow, RejectExternalNodes, RunState, WorkflowEngine, WorkflowGraph,
    WorkflowRun,
};
use crate::services::scheduler::SchedulerService;
use crate::services::{bob::BobService, plugin_mcp::PluginMcpService};
use chrono::Utc;
use rusqlite::params;
use serde_json::Value;
use std::path::PathBuf;
use tauri::State;

fn manager() -> AppResult<PackManager> {
    PackManager::from_environment(None, "user").map_err(AppError::Plugin)
}

fn bob_path(service: &BobService) -> AppResult<String> {
    service
        .get_binary_path()
        .or_else(|| service.detect().path)
        .ok_or_else(|| AppError::BobNotFound("Bob Shell non détecté".into()))
}

fn pack_mcp_manifest(pack: &InstalledPack) -> AppResult<Value> {
    let mut servers = serde_json::Map::new();
    let mut needs_network = false;
    let mut needs_command = false;
    for component in pack
        .components
        .iter()
        .filter(|component| component.kind == ComponentKind::Mcp)
    {
        let definition = component
            .metadata
            .get("mcpDefinition")
            .cloned()
            .ok_or_else(|| {
                AppError::ValidationFailed(format!(
                    "Le composant MCP {} ne conserve pas sa définition d’origine",
                    component.id
                ))
            })?;
        needs_network |= definition.get("url").and_then(Value::as_str).is_some();
        needs_command |= definition.get("command").and_then(Value::as_str).is_some();
        servers.insert(component.name.clone(), definition);
    }
    let mut permissions = vec![serde_json::json!({"type": "mcp.connect"})];
    if needs_network {
        permissions.push(serde_json::json!({"type": "network.request"}));
    }
    if needs_command {
        permissions.push(serde_json::json!({"type": "command.execute"}));
    }
    Ok(serde_json::json!({
        "slug": format!("capability-pack-{}", pack.pack_id),
        "permissions": permissions,
        "mcpServers": servers,
    }))
}

fn mcp_marker(manager: &PackManager, pack: &InstalledPack) -> PathBuf {
    manager
        .home()
        .join("packs")
        .join(&pack.pack_id)
        .join("mcp-projection.json")
}

fn require_no_active_mcp(manager: &PackManager, pack: &InstalledPack) -> AppResult<()> {
    if mcp_marker(manager, pack).exists() {
        return Err(AppError::ValidationFailed(
            "Retirez les serveurs MCP du pack avant sa désactivation, mise à jour ou suppression."
                .into(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub async fn activate_capability_pack_mcp(
    pack_id: String,
    approved: bool,
    bob_service: State<'_, BobService>,
) -> AppResult<Vec<crate::models::plugin::PluginMcpStatus>> {
    if !approved {
        return Err(AppError::PermissionDenied(
            "L’activation MCP d’un pack exige une approbation explicite distincte.".into(),
        ));
    }
    let manager = manager()?;
    let pack = manager.get(&pack_id).map_err(AppError::Plugin)?;
    if mcp_marker(&manager, &pack).exists() {
        return Err(AppError::ValidationFailed(
            "Les serveurs MCP sont déjà projetés. Retirez-les avant une nouvelle activation."
                .into(),
        ));
    }
    if !pack.enabled {
        return Err(AppError::ValidationFailed(
            "Activez le pack avant de projeter ses serveurs MCP.".into(),
        ));
    }
    let manifest = pack_mcp_manifest(&pack)?;
    if manifest["mcpServers"]
        .as_object()
        .is_none_or(|servers| servers.is_empty())
    {
        return Err(AppError::ValidationFailed(
            "Ce pack ne contient aucun serveur MCP.".into(),
        ));
    }
    let errors = PluginMcpService::validate_schema(&manifest);
    if !errors.is_empty() {
        return Err(AppError::ValidationFailed(errors.join("; ")));
    }
    let bundle = manager
        .installed_bundle_dir(&pack)
        .map_err(AppError::Plugin)?;
    let service = PluginMcpService::new();
    let planned = service.status(
        &format!("capability-pack-{}", pack.pack_id),
        &manifest,
        &bundle,
    )?;
    if planned.iter().any(|server| server.configured) {
        return Err(AppError::ValidationFailed(
            "Collision MCP : un nom qualifié existe déjà. Aucun serveur du pack n’a été écrasé."
                .into(),
        ));
    }
    let bob = bob_path(&bob_service)?;
    service.sync(
        &bob,
        &format!("capability-pack-{}", pack.pack_id),
        &manifest,
        &bundle,
        true,
    )?;
    let marker = mcp_marker(&manager, &pack);
    if let Err(error) = std::fs::write(&marker, serde_json::to_vec(&manifest)?) {
        let _ = service.remove(
            &bob,
            &format!("capability-pack-{}", pack.pack_id),
            &manifest,
            &bundle,
        );
        return Err(AppError::Io(error.to_string()));
    }
    service.status(
        &format!("capability-pack-{}", pack.pack_id),
        &manifest,
        &bundle,
    )
}

#[tauri::command]
pub async fn deactivate_capability_pack_mcp(
    pack_id: String,
    bob_service: State<'_, BobService>,
) -> AppResult<()> {
    let manager = manager()?;
    let pack = manager.get(&pack_id).map_err(AppError::Plugin)?;
    let marker = mcp_marker(&manager, &pack);
    if !marker.is_file() {
        return Err(AppError::ValidationFailed(
            "Aucune projection MCP de ce pack n’a été enregistrée ; suppression refusée.".into(),
        ));
    }
    let manifest: Value = serde_json::from_slice(&std::fs::read(&marker)?)?;
    let bundle = manager
        .installed_bundle_dir(&pack)
        .map_err(AppError::Plugin)?;
    PluginMcpService::new().remove(
        &bob_path(&bob_service)?,
        &format!("capability-pack-{}", pack.pack_id),
        &manifest,
        &bundle,
    )?;
    std::fs::remove_file(marker)?;
    Ok(())
}

#[tauri::command]
pub async fn get_capability_packs(db: State<'_, Database>) -> AppResult<Vec<InstalledPack>> {
    let manager = manager()?;
    let packs = manager.list().map_err(AppError::Plugin)?;
    for pack in &packs {
        project_pack_to_database(&db, &manager, pack)?;
    }
    Ok(packs)
}

#[tauri::command]
pub async fn install_capability_pack(
    source: String,
    profile: Option<String>,
    approve_sensitive: Option<bool>,
    db: State<'_, Database>,
) -> AppResult<InstalledPack> {
    let manager = manager()?;
    let resolved = manager.resolve(source.trim()).map_err(AppError::Plugin)?;
    let selection = InstallSelection {
        profile: profile.unwrap_or_else(|| "core".into()),
        ..Default::default()
    };
    let preview = manager
        .plan(&resolved, &selection, true)
        .map_err(AppError::Plugin)?;
    ensure_pack_install_approved(&preview, approve_sensitive.unwrap_or(false))?;
    manager
        .install(&resolved, &selection, false)
        .map_err(AppError::Plugin)?;
    let installed = manager.get(&preview.pack.id).map_err(AppError::Plugin)?;
    project_pack_to_database(&db, &manager, &installed)?;
    Ok(installed)
}

/// Extract an explicit conversational install request. A URL on its own is
/// treated as discussion/reference material; an install verb is required so a
/// pasted repository can never mutate the local catalog accidentally.
pub(crate) fn capability_pack_install_source(message: &str) -> Option<String> {
    let lower = message.to_ascii_lowercase();
    let explicit_install = [
        "installe le pack",
        "installe ce pack",
        "installe l'agentic pack",
        "installe l’agentic pack",
        "installe le pack agentique",
        "veuillez installer le pack",
        "je veux installer le pack",
        "peux-tu installer le pack",
        "peux tu installer le pack",
        "install this pack",
        "install the agentic pack",
        "install the capability pack",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase));
    if !explicit_install || lower.contains("comment installer") {
        return None;
    }
    let source = regex::Regex::new(
        r#"(?i)(https?://(?:www\.)?github\.com/[a-z0-9_.-]+/[a-z0-9_.-]+(?:\.git)?(?:[/?#][^\s<>]*)?|github:[a-z0-9_.-]+/[a-z0-9_.-]+(?:@[a-z0-9._/-]+)?)"#,
    )
    .expect("valid capability-pack source regex")
    .captures(message)?
    .get(1)?
    .as_str()
    .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}'));
    Some(crate::packs::manager::normalize_pack_source(source))
}

/// Install a pack requested explicitly in a conversation. The host performs
/// the same plan, security scan, immutable copy and database projection as the
/// Packs screen. Declared MCP servers and hooks remain inactive; later runtime
/// actions are still governed by Composer permissions.
pub(crate) fn install_capability_pack_from_prompt(
    db: &Database,
    source: &str,
) -> AppResult<(InstalledPack, OperationPlan)> {
    let manager = manager()?;
    let resolved = manager.resolve(source).map_err(AppError::Plugin)?;
    let selection = InstallSelection {
        profile: "core".into(),
        ..Default::default()
    };
    let preview = manager
        .plan(&resolved, &selection, true)
        .map_err(AppError::Plugin)?;
    // The user's explicit imperative is the install approval. Installation
    // copies and registers content only; MCP servers and hooks are never
    // activated by this path.
    manager
        .install(&resolved, &selection, false)
        .map_err(AppError::Plugin)?;
    let installed = manager.get(&preview.pack.id).map_err(AppError::Plugin)?;
    project_pack_to_database(db, &manager, &installed)?;
    Ok((installed, preview))
}

fn ensure_pack_install_approved(plan: &OperationPlan, approved: bool) -> AppResult<()> {
    if (!plan.sensitive_permissions.is_empty() || !plan.executable_files.is_empty()) && !approved {
        return Err(AppError::PermissionDenied(format!(
            "Une approbation distincte est requise pour {} permission(s) sensible(s) et {} fichier(s) exécutable(s).",
            plan.sensitive_permissions.len(),
            plan.executable_files.len()
        )));
    }
    Ok(())
}

#[tauri::command]
pub async fn plan_capability_pack(
    source: String,
    profile: Option<String>,
) -> AppResult<OperationPlan> {
    let manager = manager()?;
    let resolved = manager.resolve(source.trim()).map_err(AppError::Plugin)?;
    manager
        .plan(
            &resolved,
            &InstallSelection {
                profile: profile.unwrap_or_else(|| "core".into()),
                ..Default::default()
            },
            true,
        )
        .map_err(AppError::Plugin)
}

#[tauri::command]
pub async fn plan_capability_pack_upgrade(pack_id: String) -> AppResult<OperationPlan> {
    let manager = manager()?;
    let installed = manager.get(&pack_id).map_err(AppError::Plugin)?;
    require_no_active_mcp(&manager, &installed)?;
    let resolved = manager
        .resolve(&installed.source)
        .map_err(AppError::Plugin)?;
    manager
        .upgrade(
            &pack_id,
            &resolved,
            &InstallSelection {
                profile: installed.profile,
                ..Default::default()
            },
            true,
        )
        .map_err(AppError::Plugin)
}

#[tauri::command]
pub async fn upgrade_capability_pack(
    pack_id: String,
    approve_sensitive: Option<bool>,
    db: State<'_, Database>,
) -> AppResult<InstalledPack> {
    let manager = manager()?;
    let installed = manager.get(&pack_id).map_err(AppError::Plugin)?;
    require_no_active_mcp(&manager, &installed)?;
    let resolved = manager
        .resolve(&installed.source)
        .map_err(AppError::Plugin)?;
    let selection = InstallSelection {
        profile: installed.profile,
        ..Default::default()
    };
    let preview = manager
        .plan(&resolved, &selection, true)
        .map_err(AppError::Plugin)?;
    ensure_pack_install_approved(&preview, approve_sensitive.unwrap_or(false))?;
    manager
        .upgrade(&pack_id, &resolved, &selection, false)
        .map_err(AppError::Plugin)?;
    let upgraded = manager.get(&pack_id).map_err(AppError::Plugin)?;
    project_pack_to_database(&db, &manager, &upgraded)?;
    Ok(upgraded)
}

#[tauri::command]
pub async fn toggle_capability_pack(
    pack_id: String,
    enabled: bool,
    db: State<'_, Database>,
) -> AppResult<InstalledPack> {
    let manager = manager()?;
    if !enabled {
        require_no_active_mcp(&manager, &manager.get(&pack_id).map_err(AppError::Plugin)?)?;
    }
    let pack = manager
        .set_enabled(&pack_id, enabled, false)
        .map_err(AppError::Plugin)?;
    project_pack_to_database(&db, &manager, &pack)?;
    Ok(pack)
}

#[tauri::command]
pub async fn doctor_capability_pack(pack_id: String) -> AppResult<Value> {
    manager()?.doctor(&pack_id).map_err(AppError::Plugin)
}

#[tauri::command]
pub async fn remove_capability_pack(pack_id: String, db: State<'_, Database>) -> AppResult<Value> {
    let manager = manager()?;
    require_no_active_mcp(&manager, &manager.get(&pack_id).map_err(AppError::Plugin)?)?;
    let result = manager.remove(&pack_id, false).map_err(AppError::Plugin)?;
    let connection = db.connection();
    connection.execute(
        "DELETE FROM schedules WHERE plugin_or_mode LIKE ?1",
        params![format!("workflow:{pack_id}/%")],
    )?;
    connection.execute("DELETE FROM capability_packs WHERE id=?1", params![pack_id])?;
    Ok(result)
}

#[tauri::command]
pub async fn inspect_capability_pack(source: String) -> AppResult<CapabilityPack> {
    let manager = manager()?;
    let resolved = manager.resolve(source.trim()).map_err(AppError::Plugin)?;
    manager.inspect(&resolved).map_err(AppError::Plugin)
}

#[tauri::command]
pub async fn get_capability_workflow_graph(component_id: String) -> AppResult<WorkflowGraph> {
    let manager = manager()?;
    let (pack, component, source) = manager
        .component_instructions(&component_id, ComponentKind::Workflow)
        .map_err(AppError::Plugin)?;
    if component.compatibility.level == crate::packs::model::CompatibilityLevel::Unsupported {
        return Err(AppError::ValidationFailed(format!(
            "{} is not an Open Workflow 1.x definition",
            component.id
        )));
    }
    compile_open_workflow(&pack.pack_id, &source)
        .map_err(|errors| AppError::ValidationFailed(errors.join("; ")))
}

pub(crate) fn installed_graph(
    manager: &PackManager,
    component_id: &str,
) -> AppResult<WorkflowGraph> {
    let (pack, component, source) = manager
        .component_instructions(component_id, ComponentKind::Workflow)
        .map_err(AppError::Plugin)?;
    if component.compatibility.level == crate::packs::model::CompatibilityLevel::Unsupported {
        return Err(AppError::ValidationFailed(format!(
            "{} is not an Open Workflow 1.x definition",
            component.id
        )));
    }
    compile_open_workflow(&pack.pack_id, &source)
        .map_err(|errors| AppError::ValidationFailed(errors.join("; ")))
}

#[tauri::command]
pub async fn run_capability_workflow(
    component_id: String,
    input: Option<Value>,
    db: State<'_, Database>,
) -> AppResult<WorkflowRun> {
    let manager = manager()?;
    let graph = installed_graph(&manager, &component_id)?;
    WorkflowEngine::validate_executable(&graph, &[])
        .map_err(|errors| AppError::ValidationFailed(errors.join("; ")))?;
    let run = WorkflowEngine::new(manager.home())
        .start(
            &graph,
            input.unwrap_or_else(|| serde_json::json!({})),
            &mut RejectExternalNodes,
        )
        .map_err(AppError::Plugin)?;
    project_workflow_run(&db, &run)?;
    Ok(run)
}

#[tauri::command]
pub async fn get_capability_workflow_run(
    run_id: String,
    db: State<'_, Database>,
) -> AppResult<WorkflowRun> {
    let manager = manager()?;
    let run = WorkflowEngine::new(manager.home())
        .load(&run_id)
        .map_err(AppError::Plugin)?;
    project_workflow_run(&db, &run)?;
    Ok(run)
}

#[tauri::command]
pub async fn resume_capability_workflow(
    run_id: String,
    approved: bool,
    db: State<'_, Database>,
) -> AppResult<WorkflowRun> {
    let manager = manager()?;
    let engine = WorkflowEngine::new(manager.home());
    let current = engine.load(&run_id).map_err(AppError::Plugin)?;
    if current.state == RunState::WaitingApproval && !approved {
        return Err(AppError::PermissionDenied(
            "Ce workflow attend une approbation explicite.".into(),
        ));
    }
    let graph = engine.load_graph(&run_id).map_err(AppError::Plugin)?;
    let run = engine
        .resume(&graph, &run_id, &mut RejectExternalNodes)
        .map_err(AppError::Plugin)?;
    project_workflow_run(&db, &run)?;
    Ok(run)
}

#[tauri::command]
pub async fn cancel_capability_workflow(
    run_id: String,
    db: State<'_, Database>,
) -> AppResult<WorkflowRun> {
    let manager = manager()?;
    let run = WorkflowEngine::new(manager.home())
        .cancel(&run_id)
        .map_err(AppError::Plugin)?;
    project_workflow_run(&db, &run)?;
    Ok(run)
}

fn state_name(state: &RunState) -> AppResult<String> {
    Ok(serde_json::to_value(state)?
        .as_str()
        .unwrap_or("unknown")
        .to_string())
}

/// Mirror the durable file checkpoint into SQLite for desktop history and
/// future scheduling. The JSON file remains the recovery source when the app
/// is closed mid-run; this projection is idempotently rebuilt on every read.
pub(crate) fn project_workflow_run(db: &Database, run: &WorkflowRun) -> AppResult<()> {
    let mut connection = db.connection();
    let transaction = connection.transaction()?;
    let state = state_name(&run.state)?;
    let terminal = matches!(
        run.state,
        RunState::Completed | RunState::Failed | RunState::Cancelled
    );
    transaction.execute(
        "INSERT INTO workflow_runs
         (id,workflow_id,workflow_version,state,input_json,output_json,error_json,active_node,permissions_json,created_at,updated_at,completed_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'[]',?9,?10,?11)
         ON CONFLICT(id) DO UPDATE SET state=excluded.state,output_json=excluded.output_json,
         error_json=excluded.error_json,active_node=excluded.active_node,updated_at=excluded.updated_at,
         completed_at=excluded.completed_at",
        params![
            run.id,
            run.workflow_id,
            run.workflow_version,
            state,
            serde_json::to_string(&run.input)?,
            run.output.as_ref().map(serde_json::to_string).transpose()?,
            run.error.as_ref().map(|error| serde_json::json!({"message": error}).to_string()),
            (!terminal).then(|| run.next_node.to_string()),
            run.created_at,
            run.updated_at,
            terminal.then_some(run.updated_at.as_str()),
        ],
    )?;
    transaction.execute(
        "DELETE FROM workflow_step_runs WHERE run_id=?1",
        params![run.id],
    )?;
    for (index, step) in run.steps.iter().enumerate() {
        transaction.execute(
            "INSERT INTO workflow_step_runs
             (id,run_id,node_id,attempt,state,output_json,error_json,started_at,completed_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                format!("{}:{}:{}:{}", run.id, step.node_id, step.attempt, index),
                run.id,
                step.node_id,
                step.attempt,
                state_name(&step.state)?,
                step.output
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
                step.error
                    .as_ref()
                    .map(|error| serde_json::json!({"message": error}).to_string()),
                step.started_at,
                step.completed_at,
            ],
        )?;
    }
    transaction.execute(
        "DELETE FROM workflow_events WHERE run_id=?1",
        params![run.id],
    )?;
    transaction.execute(
        "INSERT INTO workflow_events (run_id,event_type,payload_json,created_at)
         VALUES (?1,'state_snapshot',?2,?3)",
        params![
            run.id,
            serde_json::to_string(&serde_json::json!({
                "state": state,
                "nextNode": run.next_node,
                "stepCount": run.steps.len(),
            }))?,
            run.updated_at,
        ],
    )?;
    transaction.execute(
        "DELETE FROM workflow_checkpoints WHERE run_id=?1",
        params![run.id],
    )?;
    transaction.execute(
        "INSERT INTO workflow_checkpoints (id,run_id,sequence,state_json,created_at)
         VALUES (?1,?2,?3,?4,?5)",
        params![
            format!("{}:checkpoint:{}", run.id, run.steps.len()),
            run.id,
            run.steps.len() as i64,
            serde_json::to_string(run)?,
            run.updated_at,
        ],
    )?;
    transaction.execute(
        "DELETE FROM workflow_approvals WHERE run_id=?1",
        params![run.id],
    )?;
    if run.state == RunState::WaitingApproval {
        if let Some(step) = run.steps.last() {
            transaction.execute(
                "INSERT INTO workflow_approvals
                 (id,run_id,node_id,state,request_json,created_at)
                 VALUES (?1,?2,?3,'pending',?4,?5)",
                params![
                    format!("{}:{}:approval", run.id, step.node_id),
                    run.id,
                    step.node_id,
                    serde_json::json!({"explicitApprovalRequired": true}).to_string(),
                    step.started_at,
                ],
            )?;
        }
    }
    transaction.commit()?;
    Ok(())
}

pub(crate) fn project_pack_to_database(
    db: &Database,
    manager: &PackManager,
    pack: &InstalledPack,
) -> AppResult<()> {
    let mut connection = db.connection();
    let transaction = connection.transaction()?;
    let now = Utc::now().to_rfc3339();
    let source = serde_json::json!({
        "requested": pack.source,
        "resolvedRef": pack.resolved_ref,
        "commit": pack.commit,
    });
    transaction.execute(
        "INSERT INTO capability_packs (id,schema_version,version,source_json,adapter,manifest_json,enabled,installed_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
         ON CONFLICT(id) DO UPDATE SET schema_version=excluded.schema_version,version=excluded.version,
         source_json=excluded.source_json,adapter=excluded.adapter,manifest_json=excluded.manifest_json,
         enabled=excluded.enabled,updated_at=excluded.updated_at",
        params![
            pack.pack_id,
            pack.schema_version.to_string(),
            pack.pack_version,
            serde_json::to_string(&source)?,
            pack.adapter,
            serde_json::to_string(pack)?,
            pack.enabled,
            pack.installed_at,
            now,
        ],
    )?;
    transaction.execute(
        "DELETE FROM pack_components WHERE pack_id=?1",
        params![pack.pack_id],
    )?;
    transaction.execute(
        "DELETE FROM workflow_definitions WHERE pack_id=?1",
        params![pack.pack_id],
    )?;
    let mut projected_workflows = Vec::new();
    for component in &pack.components {
        let kind = serde_json::to_value(&component.kind)?;
        let compatibility = serde_json::to_value(&component.compatibility.level)?;
        transaction.execute(
            "INSERT INTO pack_components (id,pack_id,kind,definition_json,compatibility,source_path)
             VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                component.id,
                pack.pack_id,
                kind.as_str().unwrap_or("unknown"),
                serde_json::to_string(component)?,
                compatibility.as_str().unwrap_or("unsupported"),
                component.source_path,
            ],
        )?;
        if component.kind != ComponentKind::Workflow
            || component.compatibility.level == crate::packs::model::CompatibilityLevel::Unsupported
        {
            continue;
        }
        let Ok(raw) = manager.component_source(pack, component) else {
            continue;
        };
        let Ok(graph) = compile_open_workflow(&pack.pack_id, &raw) else {
            continue;
        };
        projected_workflows.push(graph.id.clone());
        let conformance = serde_json::to_value(&graph.compatibility.level)?;
        transaction.execute(
            "INSERT INTO workflow_definitions (id,pack_id,active_version,created_at,updated_at)
             VALUES (?1,?2,?3,?4,?4)",
            params![graph.id, pack.pack_id, graph.version, now],
        )?;
        transaction.execute(
            "INSERT INTO workflow_versions
             (workflow_id,version,dsl_version,validator_version,conformance,graph_json,source_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                graph.id,
                graph.version,
                graph.dsl_version,
                graph.validator_version,
                conformance.as_str().unwrap_or("unsupported"),
                serde_json::to_string(&graph)?,
                serde_json::to_string(&serde_json::json!({
                    "componentId": component.id,
                    "sourcePath": component.source_path,
                    "raw": raw,
                }))?,
            ],
        )?;
        for (index, trigger) in graph.triggers.iter().enumerate() {
            let kind = if trigger.get("cron").is_some() {
                "cron"
            } else if trigger.get("every").is_some() {
                "interval"
            } else if trigger.get("on").is_some() {
                "event"
            } else {
                "schedule"
            };
            transaction.execute(
                "INSERT INTO workflow_triggers
                 (id,workflow_id,kind,configuration_json,enabled)
                 VALUES (?1,?2,?3,?4,0)",
                params![
                    format!("{}:trigger:{}", graph.id, index),
                    graph.id,
                    kind,
                    serde_json::to_string(trigger)?,
                ],
            )?;
            let expression = trigger
                .get("cron")
                .or_else(|| trigger.get("every"))
                .and_then(Value::as_str);
            if let Some(expression) = expression {
                let schedule_id = format!("workflow-trigger:{}:{}", graph.id, index);
                let next_run = SchedulerService::next_run_for_expression(expression, "UTC", None);
                transaction.execute(
                    "INSERT INTO schedules
                     (id,name,instructions,plugin_or_mode,cron_or_event,timezone,next_run,
                      offline_behavior,overlap_policy,state,created_at,updated_at)
                     VALUES (?1,?2,?3,?4,?5,'UTC',?6,'run_on_wake','queue','paused',?7,?7)
                     ON CONFLICT(id) DO UPDATE SET name=excluded.name,instructions=excluded.instructions,
                     plugin_or_mode=excluded.plugin_or_mode,cron_or_event=excluded.cron_or_event,
                     next_run=excluded.next_run,updated_at=excluded.updated_at",
                    params![
                        schedule_id,
                        format!("Workflow {}", graph.id),
                        format!("Exécuter le workflow installé {}", graph.id),
                        format!("workflow:{}", graph.id),
                        expression,
                        next_run,
                        now,
                    ],
                )?;
            }
        }
    }
    // A pack update may remove a workflow. Do not leave an executable orphan
    // in the real scheduler after its definition disappeared.
    let workflow_schedule_prefix = format!("workflow:{}/%", pack.pack_id);
    let stale_schedule_ids = {
        let mut statement = transaction.prepare(
            "SELECT id,substr(plugin_or_mode,10) FROM schedules
             WHERE plugin_or_mode LIKE ?1",
        )?;
        let ids = statement
            .query_map(params![workflow_schedule_prefix], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .filter_map(Result::ok)
            .filter(|(_, workflow_id)| !projected_workflows.contains(workflow_id))
            .map(|(schedule_id, _)| schedule_id)
            .collect::<Vec<_>>();
        ids
    };
    for schedule_id in stale_schedule_ids {
        transaction.execute("DELETE FROM schedules WHERE id=?1", params![schedule_id])?;
    }
    transaction.commit()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packs::model::{compatibility, CompatibilityLevel, ComponentKind, PackComponent};
    use crate::packs::workflow::StepRun;
    use std::collections::BTreeMap;
    use std::fs;

    fn operation_plan(sensitive: Vec<String>, executables: Vec<String>) -> OperationPlan {
        OperationPlan {
            operation: "install".into(),
            pack: CapabilityPack {
                schema_version: "1.0".into(),
                id: "fixture".into(),
                name: "Fixture".into(),
                version: "1.0.0".into(),
                description: String::new(),
                source: crate::packs::model::PackSource {
                    requested: "local".into(),
                    resolved_ref: "/tmp/fixture".into(),
                    commit: None,
                },
                adapter: "agent-skills".into(),
                components: vec![],
                dependencies: vec![],
                permissions: vec![],
                warnings: vec![],
                metadata: BTreeMap::new(),
            },
            destination: "/tmp/destination".into(),
            file_count: 1,
            total_bytes: 1,
            executable_files: executables,
            sensitive_permissions: sensitive,
            selected_component_count: 1,
            excluded_component_count: 0,
            selection: InstallSelection::default(),
            dry_run: true,
        }
    }

    #[test]
    fn prompt_install_requires_an_explicit_command_and_accepts_browser_urls() {
        assert_eq!(
            capability_pack_install_source(
                "Installe le pack agentique https://github.com/affaan-m/ecc"
            )
            .as_deref(),
            Some("github:affaan-m/ecc")
        );
        assert_eq!(
            capability_pack_install_source("Install this pack github:affaan-m/ecc@main").as_deref(),
            Some("github:affaan-m/ecc@main")
        );
        assert!(
            capability_pack_install_source("À quoi sert https://github.com/affaan-m/ecc ?")
                .is_none()
        );
        assert!(capability_pack_install_source(
            "Comment installer le pack https://github.com/affaan-m/ecc ?"
        )
        .is_none());
    }

    #[test]
    fn sensitive_installation_requires_a_distinct_approval() {
        let sensitive = operation_plan(vec!["shell".into()], vec![]);
        assert!(matches!(
            ensure_pack_install_approved(&sensitive, false),
            Err(AppError::PermissionDenied(_))
        ));
        assert!(ensure_pack_install_approved(&sensitive, true).is_ok());
        let executable = operation_plan(vec![], vec!["scripts/run.sh".into()]);
        assert!(ensure_pack_install_approved(&executable, false).is_err());
        assert!(ensure_pack_install_approved(&operation_plan(vec![], vec![]), false).is_ok());
    }

    #[test]
    fn projects_manifest_and_typed_components_to_existing_database() {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let pack = InstalledPack {
            schema_version: 1,
            pack_id: "fixture".into(),
            pack_version: "1.0.0".into(),
            source: "local".into(),
            resolved_ref: "/tmp/fixture".into(),
            commit: Some("abc".into()),
            installed_at: "2026-09-20T00:00:00Z".into(),
            profile: "core".into(),
            adapter: "agent-skills".into(),
            enabled: true,
            components: vec![PackComponent {
                id: "fixture/example".into(),
                kind: ComponentKind::Skill,
                name: "Example".into(),
                description: String::new(),
                source_path: "SKILL.md".into(),
                compatibility: compatibility(CompatibilityLevel::Native, vec![]),
                metadata: BTreeMap::new(),
            }],
            dependencies: vec![],
            permissions: vec![],
            warnings: vec![],
            files: vec![],
            projections: vec![],
        };
        let manager = PackManager::for_test_home(tempfile::tempdir().unwrap().path().to_path_buf());
        project_pack_to_database(&db, &manager, &pack).unwrap();
        let connection = db.connection();
        let pack_count: i64 = connection
            .query_row("SELECT COUNT(*) FROM capability_packs", [], |row| {
                row.get(0)
            })
            .unwrap();
        let component_kind: String = connection
            .query_row("SELECT kind FROM pack_components", [], |row| row.get(0))
            .unwrap();
        assert_eq!(pack_count, 1);
        assert_eq!(component_kind, "skill");
    }

    #[test]
    fn projects_components_with_the_same_id_across_kinds() {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let shared_id = "fixture/shared";
        let pack = InstalledPack {
            schema_version: 1,
            pack_id: "fixture".into(),
            pack_version: "1.0.0".into(),
            source: "local".into(),
            resolved_ref: "/tmp/fixture".into(),
            commit: None,
            installed_at: "2026-09-20T00:00:00Z".into(),
            profile: "core".into(),
            adapter: "ecc".into(),
            enabled: true,
            components: vec![
                PackComponent {
                    id: shared_id.into(),
                    kind: ComponentKind::Agent,
                    name: "Shared agent".into(),
                    description: String::new(),
                    source_path: "agents/shared.md".into(),
                    compatibility: compatibility(CompatibilityLevel::Native, vec![]),
                    metadata: BTreeMap::new(),
                },
                PackComponent {
                    id: shared_id.into(),
                    kind: ComponentKind::Skill,
                    name: "Shared skill".into(),
                    description: String::new(),
                    source_path: "skills/shared/SKILL.md".into(),
                    compatibility: compatibility(CompatibilityLevel::Native, vec![]),
                    metadata: BTreeMap::new(),
                },
            ],
            dependencies: vec![],
            permissions: vec![],
            warnings: vec![],
            files: vec![],
            projections: vec![],
        };
        let manager = PackManager::for_test_home(tempfile::tempdir().unwrap().path().to_path_buf());

        project_pack_to_database(&db, &manager, &pack).unwrap();

        let component_count: i64 = db
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM pack_components WHERE pack_id='fixture' AND id=?1",
                params![shared_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(component_count, 2);
    }

    #[test]
    fn projects_compiled_workflow_version_and_disabled_trigger() {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let manager = PackManager::for_test_home(temp.path().to_path_buf());
        let workflow_path = temp
            .path()
            .join("packs/fixture/1.0.0/bundle/workflows/release.yaml");
        fs::create_dir_all(workflow_path.parent().unwrap()).unwrap();
        fs::write(
            &workflow_path,
            r#"
document:
  dsl: '1.0.0'
  namespace: tests
  name: release
  version: '1.2.0'
schedule:
  cron: '0 9 * * 1'
do:
  - prepare:
      set:
        ready: true
"#,
        )
        .unwrap();
        let pack = InstalledPack {
            schema_version: 1,
            pack_id: "fixture".into(),
            pack_version: "1.0.0".into(),
            source: "local".into(),
            resolved_ref: "/tmp/fixture".into(),
            commit: None,
            installed_at: "2026-09-20T00:00:00Z".into(),
            profile: "core".into(),
            adapter: "agent-plugins-v1".into(),
            enabled: true,
            components: vec![PackComponent {
                id: "fixture/release".into(),
                kind: ComponentKind::Workflow,
                name: "Release".into(),
                description: String::new(),
                source_path: "workflows/release.yaml".into(),
                compatibility: compatibility(CompatibilityLevel::Emulated, vec![]),
                metadata: BTreeMap::new(),
            }],
            dependencies: vec![],
            permissions: vec![],
            warnings: vec![],
            files: vec![],
            projections: vec![],
        };

        project_pack_to_database(&db, &manager, &pack).unwrap();

        let connection = db.connection();
        let active_version: String = connection
            .query_row(
                "SELECT active_version FROM workflow_definitions WHERE id='fixture/release'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let (dsl, validator): (String, String) = connection
            .query_row(
                "SELECT dsl_version,validator_version FROM workflow_versions WHERE workflow_id='fixture/release'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        let (kind, enabled): (String, i64) = connection
            .query_row(
                "SELECT kind,enabled FROM workflow_triggers WHERE workflow_id='fixture/release'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(active_version, "1.2.0");
        assert_eq!(dsl, "1.0.0");
        assert!(validator.starts_with("bob-work-ows-"));
        assert_eq!((kind.as_str(), enabled), ("cron", 0));
        let (schedule_state, expression, mode, next_run): (String, String, String, Option<String>) =
            connection
                .query_row(
                    "SELECT state,cron_or_event,plugin_or_mode,next_run FROM schedules
                 WHERE id='workflow-trigger:fixture/release:0'",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .unwrap();
        assert_eq!(schedule_state, "paused");
        assert_eq!(expression, "0 9 * * 1");
        assert_eq!(mode, "workflow:fixture/release");
        assert!(next_run.is_some());

        drop(connection);
        crate::services::scheduler::SchedulerService::new()
            .update_state(&db, "workflow-trigger:fixture/release:0", "active")
            .unwrap();
        let connection = db.connection();
        let trigger_enabled: i64 = connection
            .query_row(
                "SELECT enabled FROM workflow_triggers WHERE workflow_id='fixture/release'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(trigger_enabled, 1);
    }

    #[test]
    fn projects_durable_run_steps_checkpoint_and_approval() {
        let db = Database::new_in_memory().unwrap();
        db.run_migrations().unwrap();
        let run = WorkflowRun {
            id: "run-1".into(),
            workflow_id: "fixture/release".into(),
            workflow_version: "1.2.0".into(),
            state: RunState::WaitingApproval,
            input: serde_json::json!({"release": "v1"}),
            context: serde_json::json!({}),
            output: None,
            error: None,
            next_node: 1,
            steps: vec![StepRun {
                node_id: "approve".into(),
                attempt: 1,
                state: RunState::WaitingApproval,
                output: None,
                error: None,
                started_at: "2026-09-20T10:00:00Z".into(),
                completed_at: None,
            }],
            created_at: "2026-09-20T10:00:00Z".into(),
            updated_at: "2026-09-20T10:00:01Z".into(),
        };

        project_workflow_run(&db, &run).unwrap();
        project_workflow_run(&db, &run).unwrap();

        let connection = db.connection();
        let state: String = connection
            .query_row(
                "SELECT state FROM workflow_runs WHERE id='run-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(state, "waiting_approval");
        for table in [
            "workflow_step_runs",
            "workflow_events",
            "workflow_checkpoints",
            "workflow_approvals",
        ] {
            let count: i64 = connection
                .query_row(
                    &format!("SELECT COUNT(*) FROM {table} WHERE run_id='run-1'"),
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "{table} projection must be idempotent");
        }
    }
}
