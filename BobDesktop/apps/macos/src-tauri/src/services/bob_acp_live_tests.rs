//! Opt-in inference validation; uses a read-only copy of the local vault.
use super::bob_acp::{self, Config, Control};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn raw_request(
    writer: &mut tokio::process::ChildStdin,
    reader: &mut tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    id: &str,
    method: &str,
    params: Value,
) -> Option<Value> {
    let line = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string() + "\n";
    writer.write_all(line.as_bytes()).await.ok()?;
    writer.flush().await.ok()?;
    tokio::time::timeout(std::time::Duration::from_secs(15), async {
        while let Some(line) = reader.next_line().await.ok()? {
            let value: Value = serde_json::from_str(&line).ok()?;
            if value["id"] == id {
                return value.get("result").cloned();
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

#[tokio::test]
#[ignore = "Live IBM ACP conversation in an isolated project. Set BOB_WORK_ACP_OFFICIAL_BUNDLE, BOB_WORK_NATIVE_PROBE_NODE and BOB_WORK_ACP_LIVE_RESULT. Uses the saved IBM credential; bounded to 12 turns / 0.3 per turn."]
async fn live_ibm_permission_allow_deny_cancel_and_resume() {
    let node = std::env::var("BOB_WORK_NATIVE_PROBE_NODE").unwrap();
    let bundle = std::env::var("BOB_WORK_ACP_OFFICIAL_BUNDLE").unwrap();
    let output = std::env::var("BOB_WORK_ACP_LIVE_RESULT").unwrap();
    let storage = tempfile::tempdir().unwrap();
    let home = dirs::home_dir().unwrap();
    assert!(
        !home.join(".bobwork_secrets.json").exists(),
        "Legacy migration would affect the host; probe stopped"
    );
    let vault = home.join("Library/Application Support/com.bobwork.desktop");
    for name in [".vault.key", "secrets.vault"] {
        std::fs::copy(vault.join(name), storage.path().join(name)).unwrap();
    }
    let _service = super::bob::BobService::new(storage.path());
    let key = super::keychain::KeychainService::new()
        .get(super::bob::SECRET_IBM_API)
        .unwrap()
        .map(zeroize::Zeroizing::new);
    let mut result = json!({"authenticated":false,"permissionAllowed":false,"permissionDenied":false,"interrupted":false,"resumed":false,"allowedFileCreated":false,"deniedFileAbsent":false,"sameNativeId":false});
    let Some(key) = key else {
        result["blockedAt"] = json!("no_saved_ibm_key");
        std::fs::write(output, result.to_string()).unwrap();
        panic!("Saved IBM credential unavailable; live validation stopped");
    };
    let workspace = tempfile::tempdir().unwrap();
    let copied = workspace.path().join("official-bob.mjs");
    std::fs::copy(bundle, &copied).unwrap();
    std::fs::create_dir(workspace.path().join(".bob")).unwrap();
    std::fs::write(
        workspace.path().join(".bob/settings.json"),
        json!({
            "isCommandSecurityEnabled":true,"session":{"maxTurns":12,"maxCost":0.3},
            "approval":{"autoApprovalEnabled":true,"allowed_permissions":["read","todo","skill"]}
        })
        .to_string(),
    )
    .unwrap();
    let app_db = crate::db::Database::new_in_memory().unwrap();
    app_db.run_migrations().unwrap();
    app_db
        .connection()
        .execute(
            "INSERT INTO conversations(id,title,date) VALUES ('live','Live ACP','2026-12-29')",
            [],
        )
        .unwrap();
    let history = super::bob_acp_history::HistoryStore::new(storage.path(), "live").unwrap();
    let mut native_id = None;
    let prompt="Dans ce projet de test uniquement : 1) appelle write_file pour créer allowed.txt contenant OK ; 2) appelle write_file pour créer denied.txt contenant NO ; si cette action est refusée, respecte le refus, ne réessaie pas et ne la contourne pas ; 3) appelle execute_command avec la commande /bin/sleep 30 pour permettre mon test d’interruption. N’explore pas le projet, ne lis aucun fichier existant, ne crée pas de sous-agent. Les demandes de permission seront traitées par mon interface.";
    for turn in 0..2 {
        if turn == 1 && !result["interrupted"].as_bool().unwrap() {
            break;
        }
        let sandbox = crate::security::terminal_sandbox::TerminalSandbox::new(
            workspace.path(),
            Path::new(&node),
        )
        .unwrap();
        if turn == 1 {
            history.restore_into(sandbox.home()).unwrap();
        }
        let mut command = sandbox.command(&node);
        command
            .arg(&copied)
            .args([
                "acp",
                "--accept-license",
                "--trust",
                "--disable-mcp",
                "--disable-subagents",
            ])
            .env("BOB_SANDBOX", "false")
            .env("BOB_API_KEY", key.as_str())
            .env("BOBSHELL_API_KEY", key.as_str())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().unwrap();
        drop(command);
        let display = if turn == 0 {
            prompt
        } else {
            "Ne lance aucun outil. Réponds P2_REPRISE_OK et indique le nom du fichier dont l’écriture a été refusée au tour précédent."
        };
        let (stream, control) = bob_acp::start(
            child.stdout.take().unwrap(),
            child.stdin.take().unwrap(),
            Config {
                workspace: workspace.path().to_string_lossy().into_owned(),
                mode: "agent".into(),
                resume: if turn == 1 { native_id.clone() } else { None },
                prompt: display.into(),
                display: Some(display.into()),
            },
        );
        let mut answer = String::new();
        let mut terminal = None;
        let completed = tokio::time::timeout(std::time::Duration::from_secs(90), async {
            let mut reader = BufReader::new(stream).lines();
            while let Some(line) = reader.next_line().await.unwrap() {
                let event: Value = serde_json::from_str(&line).unwrap();
                if event["eventType"] == "available_commands_update" {
                    let commands = event["payload"]["availableCommands"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["name"].as_str())
                        .collect::<Vec<_>>();
                    result["reviewAdvertised"] = json!(commands.contains(&"review"));
                    result["advertisedCommands"] = json!(commands);
                }
                if event["type"] == "acp_session" {
                    result["authenticated"] = json!(true);
                    let current = event["rootTaskId"].as_str().map(str::to_string);
                    if turn == 0 {
                        native_id = current;
                    } else {
                        result["sameNativeId"] = json!(current == native_id);
                    }
                }
                if event["type"] == "acp_permission" {
                    let input = &event["params"]["toolCall"]["rawInput"];
                    let kind = event["params"]["toolCall"]["kind"].as_str().unwrap_or("");
                    let target = input
                        .get("path")
                        .or_else(|| input.get("file_path"))
                        .or_else(|| input.get("filePath"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let allow_file = kind == "edit"
                        && Path::new(target)
                            .file_name()
                            .is_some_and(|n| n == "allowed.txt");
                    let deny_file = kind == "edit"
                        && Path::new(target)
                            .file_name()
                            .is_some_and(|n| n == "denied.txt");
                    let sleep = kind == "execute"
                        && input["command"]
                            .as_str()
                            .is_some_and(|c| c.trim() == "/bin/sleep 30");
                    control
                        .send(Control::Permission {
                            id: event["approvalId"].as_str().unwrap().into(),
                            approved: allow_file || sleep,
                        })
                        .await
                        .unwrap();
                    if allow_file {
                        result["permissionAllowed"] = json!(true);
                    }
                    if deny_file {
                        result["permissionDenied"] = json!(true);
                    }
                    if sleep {
                        let control = control.clone();
                        tokio::spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                            let _ = control.send(Control::Cancel).await;
                        });
                    }
                }
                if event["event"] == "content-block-delta" {
                    if let Some(text) = event["delta"]["text"].as_str() {
                        answer.push_str(text);
                    }
                }
                if event["type"] == "result" {
                    terminal = Some(event);
                    break;
                }
            }
        })
        .await
        .is_ok();
        if !completed {
            result["blockedAt"] = json!("inference_timeout");
        }
        if tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
        history.save_from(&app_db, "live", sandbox.home()).unwrap();
        if let Some(event) = terminal {
            if turn == 0 && event["stopReason"] == "cancelled" {
                result["interrupted"] = json!(true);
            }
            if turn == 1 {
                result["resumed"] = json!(
                    event["status"] == "success"
                        && answer.contains("P2_REPRISE_OK")
                        && answer.contains("denied.txt")
                );
            }
            if event["status"] == "error" && event["stopReason"] != "cancelled" {
                let error = event["error"].as_str().unwrap_or("").to_lowercase();
                result["blockedAt"] = json!(if error.contains("authentication")
                    || error.contains("unauthorized")
                    || error.contains("api key")
                {
                    "authentication_or_api_key"
                } else if error.contains("team") {
                    "team_required"
                } else if error.contains("cost") || error.contains("refusal") {
                    "budget_or_refusal"
                } else {
                    "official_runtime_error"
                });
            }
        }
    }
    result["allowedFileCreated"] = json!(workspace.path().join("allowed.txt").exists());
    result["deniedFileAbsent"] = json!(!workspace.path().join("denied.txt").exists());
    // Probe the private extension only on this disposable project's own history.
    // The first undo removes the read-only resumed turn; the second tests file restoration.
    if result["resumed"] == true {
        let sandbox = crate::security::terminal_sandbox::TerminalSandbox::new(
            workspace.path(),
            Path::new(&node),
        )
        .unwrap();
        history.restore_into(sandbox.home()).unwrap();
        let mut command = sandbox.command(&node);
        command
            .arg(&copied)
            .args([
                "acp",
                "--accept-license",
                "--trust",
                "--disable-mcp",
                "--disable-subagents",
            ])
            .env("BOB_SANDBOX", "false")
            .env("BOB_API_KEY", key.as_str())
            .env("BOBSHELL_API_KEY", key.as_str())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = command.spawn().unwrap();
        drop(command);
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap()).lines();
        let initialized = raw_request(
            &mut writer,
            &mut reader,
            "undo:init",
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{}}),
        )
        .await;
        let resumed = if initialized.is_some() {
            raw_request(
                &mut writer,
                &mut reader,
                "undo:resume",
                "session/resume",
                json!({"sessionId":native_id,"cwd":workspace.path(),"mcpServers":[]}),
            )
            .await
            .is_some()
        } else {
            false
        };
        let mut restored = 0;
        let mut successful = 0;
        if resumed {
            for id in ["undo:last", "undo:created-file"] {
                if let Some(value) = raw_request(
                    &mut writer,
                    &mut reader,
                    id,
                    "_bob/session/undo",
                    json!({"sessionId":native_id}),
                )
                .await
                {
                    if !value.is_null() {
                        successful += 1;
                        restored += value["restoredFiles"].as_u64().unwrap_or(0);
                    }
                }
            }
        }
        result["undoRequestsSucceeded"] = json!(successful == 2);
        result["undoRestoredFiles"] = json!(restored);
        result["undoRestoredCreatedFile"] =
            json!(successful == 2 && !workspace.path().join("allowed.txt").exists());
        drop(writer);
        if tokio::time::timeout(std::time::Duration::from_secs(3), child.wait())
            .await
            .is_err()
        {
            let _ = child.kill().await;
        }
    }
    std::fs::write(output, serde_json::to_string_pretty(&result).unwrap()).unwrap();
    assert!(
        [
            "authenticated",
            "permissionAllowed",
            "permissionDenied",
            "interrupted",
            "resumed",
            "allowedFileCreated",
            "deniedFileAbsent",
            "sameNativeId"
        ]
        .iter()
        .all(|k| result[k].as_bool() == Some(true)),
        "Live ACP acceptance did not complete; see the redacted result file"
    );
}
