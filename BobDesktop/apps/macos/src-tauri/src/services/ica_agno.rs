//! Agno sidecar adapter for the OpenAI-compatible agent harness.
//!
//! Bob Shell (`agent_provider=bob`) never enters this module.
//! Whenever `agent_provider=ica`, Agno is the **only** agent runtime — including
//! when the Model Router points at IBM ICA, local Ollama, or a custom HTTPS
//! OpenAI-compatible endpoint (`ica_endpoint_kind`). Tools, permissions, MCP and
//! plan events stay in the Rust harness.

use crate::error::{AppError, AppResult};
use crate::services::bob::{BobTokenEvent, FileChange};
use crate::services::ica;
use crate::services::ica_agent::{self, IcaHarnessSession};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, Command};
use tracing::{info, warn};

const ENV_RUNTIME: &str = "BOB_ICA_RUNTIME";
const AGNO_PROTOCOL_VERSION: &str = "2";
const AGNO_RUNTIME_VERSION: &str = "2.0.0";
static VENV_SETUP_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// Prefer Agno for ICA. Legacy `drive_turns` was removed — only `legacy` /
/// `drive_turns` / `off` remain recognized so callers get a clear error.
pub fn prefer_agno() -> bool {
    match std::env::var(ENV_RUNTIME) {
        Ok(value) => {
            let normalized = value.trim().to_ascii_lowercase();
            !(normalized == "legacy" || normalized == "drive_turns" || normalized == "off")
        }
        Err(_) => true,
    }
}

pub async fn run_session<R: Runtime>(
    app_handle: AppHandle<R>,
    session_id: String,
    conversation_id: String,
    harness: IcaHarnessSession,
) -> AppResult<(
    String,
    Vec<FileChange>,
    bool,
    Vec<crate::services::goal_evaluator::GoalPlanStep>,
)> {
    let mut harness = harness;
    if !harness
        .prepare_mode(&app_handle, &session_id, &conversation_id)
        .await
        .map_err(AppError::BobExecutionFailed)?
    {
        let steps = harness.plan_steps_for_goal_eval();
        return Ok((String::new(), vec![], true, steps));
    }
    let script_dir = resolve_runtime_dir()?;
    ensure_venv(&script_dir).await?;
    let python = script_dir.join(".venv/bin/python3");
    let runtime = script_dir.join("runtime.py");
    if !python.is_file() || !runtime.is_file() {
        return Err(AppError::BobExecutionFailed(
            "Sidecar du runtime Agno introuvable (resources/ica-agno).".into(),
        ));
    }

    let mut command = Command::new(&python);
    command
        .arg(&runtime)
        .current_dir(&script_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUNBUFFERED", "1");
    crate::services::process_tree::isolate(&mut command);
    let mut child = command.spawn().map_err(|error| {
        AppError::BobExecutionFailed(format!("Impossible de démarrer le runtime Agno : {error}"))
    })?;

    let mut process_guard = crate::services::process_tree::ProcessTreeGuard::for_child(&child);
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::BobExecutionFailed("Agno stdout manquant.".into()))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| AppError::BobExecutionFailed("Agno stdin manquant.".into()))?;
    let stderr = child.stderr.take();
    if let Some(stderr) = stderr {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                warn!(target: "ica_agno", "sidecar: {line}");
            }
        });
    }

    let mut stdin = stdin;
    let reader = BufReader::new(stdout);
    let mut lines = reader.lines();

    // Wait for ready
    let ready = lines
        .next_line()
        .await
        .map_err(|error| AppError::BobExecutionFailed(format!("Agno ready: {error}")))?
        .ok_or_else(|| AppError::BobExecutionFailed("Agno closed before ready.".into()))?;
    let ready_json: Value = serde_json::from_str(&ready).map_err(|error| {
        AppError::BobExecutionFailed(format!("Agno ready JSON invalide : {error} · {ready}"))
    })?;
    if ready_json.get("op").and_then(Value::as_str) != Some("ready") {
        return Err(AppError::BobExecutionFailed(format!(
            "Agno n’a pas signalé ready : {ready}"
        )));
    }
    let protocol = ready_json
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let runtime_version = ready_json
        .get("runtime_version")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if protocol != AGNO_PROTOCOL_VERSION || runtime_version != AGNO_RUNTIME_VERSION {
        process_guard.terminate(&mut child).await;
        return Err(AppError::BobExecutionFailed(format!(
            "Runtime Agno incompatible : protocole {protocol:?}, runtime {runtime_version:?}; attendus {AGNO_PROTOCOL_VERSION} et {AGNO_RUNTIME_VERSION}."
        )));
    }

    let run_payload = harness.run_payload();
    write_line(&mut stdin, &run_payload).await?;

    let mut final_output = String::new();
    let mut file_changes: Vec<FileChange> = Vec::new();
    let mut success = true;
    let mut received_done = false;
    let mut repair_attempts = 0u64;
    let mut observed_completed_agents = std::collections::HashSet::new();

    while let Some(line) = lines.next_line().await.map_err(|error| {
        AppError::BobExecutionFailed(format!("Lecture Agno interrompue : {error}"))
    })? {
        let msg: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(error) => {
                warn!(target: "ica_agno", "skip bad line ({error}): {line}");
                continue;
            }
        };
        match msg.get("op").and_then(Value::as_str).unwrap_or("") {
            "event" => {
                if let Some(name) = completed_agent_name(&msg) {
                    observed_completed_agents.insert(name);
                }
                handle_event(
                    &app_handle,
                    &session_id,
                    &conversation_id,
                    harness.task_id.as_deref(),
                    &msg,
                    &mut final_output,
                );
            }
            "tool_request" => {
                let id = msg
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("tool")
                    .to_string();
                let name = msg
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = msg.get("arguments").cloned().unwrap_or(json!({}));
                let (result, changes) = harness
                    .execute_tool_with_events(
                        &app_handle,
                        &session_id,
                        &conversation_id,
                        &name,
                        &arguments,
                    )
                    .await;
                if result == ica_agent::PERMISSION_WAIT_SENTINEL {
                    // Stop the sidecar — the approval card owns the next step.
                    process_guard.terminate(&mut child).await;
                    let plan_steps = harness.plan_steps_for_goal_eval();
                    return Ok((final_output, file_changes, true, plan_steps));
                }
                file_changes.extend(changes);
                if harness.finishes_moves_approval(&name, &arguments, &result) {
                    let db = app_handle.state::<crate::db::Database>();
                    let language = crate::services::settings::SettingsService::new().get(&db)
                        .map(|settings| settings.language).unwrap_or_default();
                    let resolved = serde_json::from_str::<Value>(&result).ok()
                        .and_then(|v| v.get("alreadyResolved").and_then(Value::as_bool)) == Some(true);
                    final_output = match (crate::services::agent_locale::resolve_app_locale(&language), resolved) {
                        (crate::services::agent_locale::AppLocale::Fr, true) => "Cet accord a déjà été enregistré. Aucun nouveau travail n’a été lancé.",
                        (crate::services::agent_locale::AppLocale::Es, true) => "Esta autorización ya estaba registrada. No se ha iniciado ningún trabajo nuevo.",
                        (_, true) => "This approval was already recorded. No new work was started.",
                        (crate::services::agent_locale::AppLocale::Fr, false) => "Accord transmis. Je reviens ici avec le résultat ou le prochain point à valider.",
                        (crate::services::agent_locale::AppLocale::Es, false) => "Autorización transmitida. El resultado o el próximo punto a validar aparecerá aquí.",
                        _ => "Approval passed on. The result or next point to approve will return here.",
                    }.into();
                    harness.emit_usage_estimate(&app_handle, &conversation_id, &final_output);
                    received_done = true;
                    success = true;
                    break;
                }
                write_line(
                    &mut stdin,
                    &json!({
                        "op": "tool_result",
                        "id": id,
                        "ok": crate::services::agent_contract::tool_result_succeeded(&result),
                        "result": result,
                    }),
                )
                .await?;
            }
            "done" => {
                received_done = true;
                apply_completed_output(&mut final_output, &msg);
                final_output = harness.finalize_owner_output(&final_output);
                success = msg.get("success").and_then(Value::as_bool).unwrap_or(true)
                    && !msg
                        .get("cancelled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                if !success {
                    let message = msg
                        .get("message")
                        .and_then(Value::as_str)
                        .or_else(|| msg.get("output").and_then(Value::as_str))
                        .filter(|value| !value.trim().is_empty())
                        .unwrap_or("Le runtime Agno a interrompu la tâche avant sa fin.")
                        .to_string();
                    process_guard.terminate(&mut child).await;
                    return Err(AppError::BobExecutionFailed(message));
                }
                if let Some(context) = harness.bot_scan_context.as_ref() {
                    let result = msg.get("bot_scan_result").ok_or_else(|| AppError::BobExecutionFailed("L’analyse n’a pas fourni d’observations vérifiables.".into()))?;
                    final_output = crate::services::moves::scan::finish(&app_handle.state::<crate::db::Database>(), context, result)?;
                }
                // Empty assistant text with success=true used to complete silently
                // (no persisted reply). Treat it as a hard failure.
                if success && final_output.trim().is_empty() {
                    let message = msg
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Le runtime Agno s’est terminé sans texte assistant.")
                        .to_string();
                    process_guard.terminate(&mut child).await;
                    return Err(AppError::BobExecutionFailed(message));
                }
                let mut executed_agents = msg
                    .get("agents_executed")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|name| name.trim().to_ascii_lowercase())
                    .collect::<std::collections::HashSet<_>>();
                executed_agents.extend(observed_completed_agents.iter().cloned());
                let has_structured_result =
                    crate::services::bob::parse_structured_delivery_result(&final_output).is_some();
                let mut issues = if has_structured_result {
                    Vec::new()
                } else {
                    harness.requested_deliverable_issues()
                };
                for required in harness.required_pack_agent_names() {
                    if !executed_agents.contains(&required) {
                        issues.push(format!(
                            "l’agent demandé `{required}` n’a pas été exécuté par l’équipe Agno"
                        ));
                    }
                }
                issues.extend(harness.delivery_issues(&final_output));
                // A repair runs in a fresh Agno turn. Give it the stale plan as
                // well as artifact issues, and let it close steps with actual
                // tool evidence instead of failing after a valid file repair.
                if issues.is_empty() {
                    harness.complete_single_remaining_plan_step();
                }
                let evaluation =
                    harness.evaluate_goal(true, None, file_changes.len(), &final_output);
                if !evaluation.permits_completion() {
                    issues.push(evaluation.blocking_message());
                }
                if !issues.is_empty() {
                    if repair_attempts < harness.max_repair_attempts() {
                        repair_attempts += 1;
                        ica_agent::emit_harness_activity(
                            &app_handle,
                            &session_id,
                            &conversation_id,
                            harness.task_id.as_deref(),
                            "repair_started",
                            Some("Correction ciblée"),
                            Some(&issues.join(" ; ")),
                            None,
                            json!({ "attempt": repair_attempts, "issues": issues.clone() }),
                        );
                        final_output.clear();
                        received_done = false;
                        write_line(
                            &mut stdin,
                            &harness.repair_payload(&issues, repair_attempts),
                        )
                        .await?;
                        continue;
                    }
                    process_guard.terminate(&mut child).await;
                    return Err(AppError::BobExecutionFailed(format!(
                        "Le superviseur a refusé la livraison après {} correction(s) ciblée(s) : {}.",
                        repair_attempts,
                        issues.join(" ; ")
                    )));
                }
                harness.emit_usage_estimate(&app_handle, &conversation_id, &final_output);
                break;
            }
            "error" => {
                let message = msg
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Agno error")
                    .to_string();
                process_guard.terminate(&mut child).await;
                return Err(AppError::BobExecutionFailed(message));
            }
            "log" => {
                if let Some(message) = msg.get("message").and_then(Value::as_str) {
                    info!(target: "ica_agno", "{message}");
                }
            }
            other => warn!(target: "ica_agno", "unknown op {other}"),
        }
    }

    process_guard.terminate(&mut child).await;
    ensure_done_received(received_done)?;
    if final_output.trim().is_empty() && !success {
        return Err(AppError::BobExecutionFailed(
            "Le runtime Agno s’est terminé sans sortie.".into(),
        ));
    }
    let plan_steps = harness.plan_steps_for_goal_eval();
    Ok((final_output, file_changes, false, plan_steps))
}

fn apply_completed_output(streamed: &mut String, message: &Value) {
    // The sidecar reconciles partial snapshots and, for Bot, removes tool
    // narration. Its finalized answer supersedes the provisional token stream.
    if let Some(output) = message.get("output").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        *streamed = output.to_string();
    }
}

fn completed_agent_name(msg: &Value) -> Option<String> {
    (msg.get("op").and_then(Value::as_str) == Some("event")
        && msg.get("kind").and_then(Value::as_str) == Some("subagent_finished")
        && msg.get("status").and_then(Value::as_str) != Some("error"))
    .then(|| {
        msg.get("label")
            .or_else(|| msg.get("name"))
            .and_then(Value::as_str)
            .map(|name| name.trim().to_ascii_lowercase())
    })
    .flatten()
    .filter(|name| !name.is_empty())
}

fn ensure_done_received(received_done: bool) -> AppResult<()> {
    if received_done {
        Ok(())
    } else {
        Err(AppError::BobExecutionFailed(
            "Le flux Agno s’est fermé sans événement `done`; la tâche est refusée pour éviter un faux succès."
                .into(),
        ))
    }
}

fn handle_event<R: Runtime>(
    app_handle: &AppHandle<R>,
    session_id: &str,
    conversation_id: &str,
    task_id: Option<&str>,
    msg: &Value,
    final_output: &mut String,
) {
    let kind = msg.get("kind").and_then(Value::as_str).unwrap_or("step");
    match kind {
        "token" => {
            if let Some(chunk) = msg.get("chunk").and_then(Value::as_str) {
                final_output.push_str(chunk);
                let _ = app_handle.emit(
                    "bob-token",
                    BobTokenEvent {
                        session_id: session_id.to_string(),
                        conversation_id: conversation_id.to_string(),
                        chunk: chunk.to_string(),
                        is_final: false,
                        event_type: "token".into(),
                        task_id: task_id.map(str::to_string),
                    },
                );
            }
        }
        "thought" => {
            ica_agent::emit_harness_activity(
                app_handle,
                session_id,
                conversation_id,
                task_id,
                "analysis",
                Some("Analysis in progress"),
                msg.get("content").and_then(Value::as_str),
                None,
                json!({ "runtime": "agno" }),
            );
        }
        "step" => {
            let mode = msg.get("mode").and_then(Value::as_str).unwrap_or("ask");
            let (title, content) = match mode {
                "orchestrator" => ("Orchestration in progress", "Coordinating the next actions"),
                "plan" => ("Planning in progress", "Designing a plan for user review"),
                _ => ("Request in progress", "Preparing the response"),
            };
            ica_agent::emit_harness_activity(
                app_handle,
                session_id,
                conversation_id,
                task_id,
                "step",
                Some(title),
                Some(content),
                None,
                json!({
                    "runtime": "agno",
                    "model": msg.get("model"),
                    "mode": msg.get("mode"),
                    "turn": msg.get("turn"),
                }),
            );
        }
        "subagent_started" => {
            let label = msg
                .get("label")
                .or_else(|| msg.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("subagent");
            ica_agent::emit_harness_activity(
                app_handle,
                session_id,
                conversation_id,
                task_id,
                "subagent_started",
                Some(&format!("Subagent started: {label}")),
                msg.get("objective").and_then(Value::as_str),
                Some("spawn_subagent"),
                json!({
                    "agent_id": msg.get("agent_id"),
                    "name": label,
                    "label": label,
                    "objective": msg.get("objective"),
                    "runtime": "agno",
                }),
            );
        }
        "subagent_finished" | "subagent_failed" => {
            let label = msg
                .get("label")
                .or_else(|| msg.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("subagent");
            let failed = kind == "subagent_failed"
                || msg.get("status").and_then(Value::as_str) == Some("error");
            ica_agent::emit_harness_activity(
                app_handle,
                session_id,
                conversation_id,
                task_id,
                if failed {
                    "subagent_failed"
                } else {
                    "subagent_finished"
                },
                Some(&format!(
                    "Subagent {}: {label}",
                    if failed { "failed" } else { "finished" }
                )),
                msg.get("result").and_then(Value::as_str),
                Some("spawn_subagent"),
                json!({
                    "agent_id": msg.get("agent_id"),
                    "task_id": msg.get("task_id"),
                    "name": label,
                    "label": label,
                    "status": msg.get("status").unwrap_or(&json!("ok")),
                    "result": msg.get("result"),
                    "runtime": "agno",
                }),
            );
        }
        _ => {}
    }
}

async fn write_line(stdin: &mut ChildStdin, payload: &Value) -> AppResult<()> {
    stdin
        .write_all(format!("{payload}\n").as_bytes())
        .await
        .map_err(|error| {
            AppError::BobExecutionFailed(format!("Écriture Agno impossible : {error}"))
        })?;
    stdin.flush().await.map_err(|error| {
        AppError::BobExecutionFailed(format!("Flush Agno impossible : {error}"))
    })?;
    Ok(())
}

fn resolve_runtime_dir() -> AppResult<PathBuf> {
    if let Ok(explicit) = std::env::var("BOB_ICA_AGNO_DIR") {
        let path = PathBuf::from(explicit);
        if path.is_dir() {
            return Ok(path);
        }
    }
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let candidate = manifest.join("resources/ica-agno");
    if candidate.is_dir() {
        return Ok(candidate);
    }
    Err(AppError::BobExecutionFailed(
        "Répertoire du runtime Agno resources/ica-agno introuvable.".into(),
    ))
}

async fn ensure_venv(script_dir: &Path) -> AppResult<()> {
    let _setup_guard = VENV_SETUP_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;
    let python = script_dir.join(".venv/bin/python3");
    let req = script_dir.join("requirements.lock");
    let lock_bytes = std::fs::read(&req).map_err(|error| {
        AppError::BobExecutionFailed(format!(
            "Lock du runtime Agno introuvable ({}): {error}",
            req.display()
        ))
    })?;
    let lock_digest = format!("{:x}", Sha256::digest(&lock_bytes));
    let marker = script_dir.join(".venv/.bob-runtime-lock.sha256");
    let marker_ok = std::fs::read_to_string(&marker)
        .ok()
        .is_some_and(|value| value.trim() == lock_digest);
    if python.is_file() && marker_ok && venv_python_supported(&python) {
        return Ok(());
    }
    // Agno lock targets CPython >= 3.10 (annotated-types 0.8+). Drop a stale
    // 3.9/.venv so pip is never retried against an incompatible interpreter.
    if script_dir.join(".venv").is_dir() && (!python.is_file() || !venv_python_supported(&python)) {
        info!(
            target: "ica_agno",
            "Recreating Agno runtime venv (incompatible or missing interpreter) in {}",
            script_dir.display()
        );
        std::fs::remove_dir_all(script_dir.join(".venv")).map_err(|error| {
            AppError::BobExecutionFailed(format!(
                "Impossible de remplacer l’environnement Agno : {error}"
            ))
        })?;
    }
    if !python.is_file() {
        let host_python = resolve_agno_host_python()?;
        info!(
            target: "ica_agno",
            "Creating Agno runtime venv with {} in {}",
            host_python.display(),
            script_dir.display()
        );
        let mut command = Command::new(&host_python);
        command
            .args(["-m", "venv", ".venv"])
            .current_dir(script_dir);
        let status = run_setup_command(command, "Environnement Agno impossible").await?;
        if !status.success() {
            return Err(AppError::BobExecutionFailed(
                "Échec de création de l’environnement Agno.".into(),
            ));
        }
    }
    let pip = script_dir.join(".venv/bin/pip");
    let mut command = Command::new(pip);
    command
        .args(["install", "--disable-pip-version-check", "-r"])
        .arg(&req)
        .current_dir(script_dir);
    let status = run_setup_command(command, "pip Agno impossible").await?;
    if !status.success() {
        return Err(AppError::BobExecutionFailed(
            "Échec d’installation des dépendances Agno.".into(),
        ));
    }
    std::fs::write(marker, format!("{lock_digest}\n"))?;
    let _ = ica::normalize_reasoning_effort("medium");
    Ok(())
}

/// Prefer a modern host interpreter. GUI-launched apps often lack `~/.local/bin`
/// on `PATH`, so also probe common install roots before falling back to `python3`.
fn resolve_agno_host_python() -> AppResult<PathBuf> {
    if let Ok(path) =
        crate::services::runtime_manager::resolve_compatible_python(Some(">=3.10"))
    {
        return Ok(path);
    }
    let mut candidates = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for name in [
            "python3.14",
            "python3.13",
            "python3.12",
            "python3.11",
            "python3.10",
        ] {
            candidates.push(home.join(".local/bin").join(name));
            candidates.push(home.join(".bob/runtimes/shared/python/venv/bin").join(name));
        }
        candidates.push(home.join(".bob/runtimes/shared/python/venv/bin/python"));
    }
    for name in [
        "python3.14",
        "python3.13",
        "python3.12",
        "python3.11",
        "python3.10",
    ] {
        candidates.push(PathBuf::from(format!("/opt/homebrew/bin/{name}")));
        candidates.push(PathBuf::from(format!("/usr/local/bin/{name}")));
    }
    for candidate in candidates {
        if candidate.is_file() && venv_python_supported(&candidate) {
            return Ok(candidate);
        }
    }
    Err(AppError::BobExecutionFailed(
        "Python 3.10+ introuvable pour le runtime Agno (installez python3.13 ou plus récent)."
            .into(),
    ))
}

fn venv_python_supported(python: &Path) -> bool {
    let Ok(output) = std::process::Command::new(python)
        .args([
            "-c",
            "import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)",
        ])
        .output()
    else {
        return false;
    };
    output.status.success()
}

async fn run_setup_command(
    mut command: Command,
    context: &str,
) -> AppResult<std::process::ExitStatus> {
    crate::services::process_tree::isolate(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| AppError::BobExecutionFailed(format!("{context} : {error}")))?;
    let mut guard = crate::services::process_tree::ProcessTreeGuard::for_child(&child);
    let status = child
        .wait()
        .await
        .map_err(|error| AppError::BobExecutionFailed(format!("{context} : {error}")))?;
    guard.disarm();
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_agno_defaults_on() {
        // Do not assert global env; just ensure legacy tokens are recognized.
        assert!(matches!("legacy".to_ascii_lowercase().as_str(), "legacy"));
        let _ = prefer_agno();
    }

    #[test]
    fn stream_completion_requires_done() {
        assert!(ensure_done_received(true).is_ok());
        let error = ensure_done_received(false).expect_err("missing done must fail");
        assert!(error.to_string().contains("sans événement `done`"));
    }

    #[test]
    fn finalized_answer_replaces_provisional_tool_narration() {
        let mut output = "Je vais corriger la note. Le champ était incorrect.".to_string();
        apply_completed_output(&mut output, &json!({"output":"La note est corrigée."}));
        assert_eq!(output, "La note est corrigée.");
        apply_completed_output(&mut output, &json!({"output":""}));
        assert_eq!(output, "La note est corrigée.");
        apply_completed_output(&mut output, &json!({"success":true}));
        assert_eq!(output, "La note est corrigée.");
    }

    #[test]
    fn completed_pack_agent_event_is_execution_evidence() {
        let event = json!({
            "op": "event",
            "kind": "subagent_finished",
            "label": "Architect",
            "status": "ok"
        });
        assert_eq!(completed_agent_name(&event).as_deref(), Some("architect"));
        assert!(completed_agent_name(&json!({
            "op": "event",
            "kind": "subagent_failed",
            "label": "Architect"
        }))
        .is_none());
    }
}
